//! Execution plans as a tree, read from what `EXPLAIN` returns on each engine: PostgreSQL's text plan, MySQL's
//! `FORMAT=TREE`, MariaDB's table, SQLite's `EXPLAIN QUERY PLAN` and Oracle's `DBMS_XPLAN` listing.

use crate::result::{QueryResult, Value};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlanNode {
    /// What the step does, e.g. "Seq Scan on orders".
    pub operation: String,
    /// Conditions and other lines belonging to the step.
    pub details: Vec<String>,
    /// Cost up to and including this step, in the engine's own unit.
    pub cost: Option<f64>,
    pub rows: Option<f64>,
    /// Measured time of the step in milliseconds (`EXPLAIN ANALYZE`).
    pub time: Option<f64>,
    pub children: Vec<PlanNode>,
}

impl PlanNode {
    /// Cost of this step alone.
    pub fn own_cost(&self) -> Option<f64> {
        let below: f64 = self.children.iter().filter_map(|c| c.cost).sum();
        self.cost.map(|c| (c - below).max(0.0))
    }

    /// The table read from start to end by this step, if it does that.
    pub fn full_scan(&self) -> Option<&str> {
        let op = self.operation.as_str();
        let name = ["Seq Scan on ", "Parallel Seq Scan on ", "Table scan on ", "SCAN TABLE ", "SCAN ", "TABLE ACCESS FULL "]
            .iter()
            .chain(&["SEQ_SCAN on ", "Table Scan on ", "Clustered Index Scan on "])
            .find_map(|p| op.strip_prefix(p))?;
        // SQLite: "SCAN t USING COVERING INDEX i" doesn't read the table; "SCAN CONSTANT ROW" reads nothing
        if op.starts_with("SCAN ") && (op.contains(" USING ") || name.starts_with("CONSTANT") || name.starts_with('(')) {
            return None;
        }
        let name = name.split_whitespace().next()?;
        (!name.starts_with('<')).then_some(name)
    }

    /// Every step, parents first, with its depth.
    pub fn walk(&self) -> Vec<(usize, &PlanNode)> {
        fn go<'a>(n: &'a PlanNode, depth: usize, out: &mut Vec<(usize, &'a PlanNode)>) {
            out.push((depth, n));
            n.children.iter().for_each(|c| go(c, depth + 1, out));
        }
        let mut out = Vec::new();
        go(self, 0, &mut out);
        out
    }

    /// Advice about tables that are read completely, with the columns they are filtered by where the plan names them.
    pub fn hints(&self) -> Vec<String> {
        fn go(n: &PlanNode, above: &[String], out: &mut Vec<String>) {
            if let Some(table) = n.full_scan() {
                // PostgreSQL and Oracle keep the filter with the scan, MySQL puts it in the step above
                let filter = n.details.iter().chain(above).find_map(|d| d.strip_prefix("Filter: "));
                let columns = filter.map(filter_columns).unwrap_or_default();
                let hint = if columns.is_empty() {
                    format!("Every row of {table} is read.")
                } else {
                    format!("Every row of {table} is read. An index on ({}) may help.", columns.join(", "))
                };
                if !out.contains(&hint) {
                    out.push(hint);
                }
            }
            let own = [n.operation.clone()];
            let above: &[String] = if n.operation.starts_with("Filter: ") { &own } else { &[] };
            n.children.iter().for_each(|c| go(c, above, out));
        }
        let mut out = Vec::new();
        go(self, &[], &mut out);
        out
    }
}

/// Columns compared in a filter such as `((status = 'x'::text) AND (orders.total > 5))`.
fn filter_columns(filter: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut word = String::new(); // the identifier just read
    let mut chars = filter.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                // skip the literal; '' inside it is an escaped quote
                while let Some(c) = chars.next() {
                    if c == '\'' && chars.next_if_eq(&'\'').is_none() {
                        break;
                    }
                }
                word.clear();
            }
            '"' | '`' => {}
            c if c.is_alphanumeric() || c == '_' || c == '.' || c == '$' => word.push(c),
            '=' | '<' | '>' => {
                let name = word.rsplit('.').next().unwrap_or("").to_string();
                if name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') && !out.contains(&name) {
                    out.push(name);
                }
                word.clear();
            }
            // a space or bracket may stand between a column and its operator, another word may not
            ' ' | ')' => {
                if chars.peek().is_some_and(|n| n.is_alphanumeric() || *n == '_' || *n == '(' || *n == '\'') {
                    word.clear();
                }
            }
            _ => word.clear(),
        }
    }
    out
}

/// The plan in `r`, if it is the answer to an `EXPLAIN` in a form that is understood.
pub fn parse(r: &QueryResult) -> Option<PlanNode> {
    let head = r.sql.trim_start().get(..7).map(str::to_ascii_uppercase);
    let oracle = r.sql.contains("DBMS_XPLAN");
    if head.as_deref() != Some("EXPLAIN") && !oracle {
        return None;
    }
    let names: Vec<String> = r.columns.iter().map(|c| c.name.to_ascii_lowercase()).collect();
    let nodes = if oracle {
        oracle_table(&lines(r))
    } else if names == ["id", "parent", "notused", "detail"] {
        sqlite(r)
    } else if names.iter().any(|n| n == "select_type") {
        mariadb(r, &names)
    } else if names == ["explain_key", "explain_value"] {
        r.rows.first().and_then(|row| serde_json::from_str(&text(row.get(1)?)).ok()).map(|v| duckdb(&v)).unwrap_or_default()
    } else if names.iter().any(|n| n == "stmttext") {
        showplan(r, &names)
    } else if names.len() == 1 {
        text_tree(&lines(r))
    } else {
        return None;
    };
    single(nodes)
}

fn single(mut nodes: Vec<PlanNode>) -> Option<PlanNode> {
    match nodes.len() {
        0 => None,
        1 => nodes.pop(),
        _ => Some(PlanNode { operation: "Query".into(), children: nodes, ..Default::default() }),
    }
}

fn text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        v => v.to_string(),
    }
}

fn number(v: &Value) -> Option<f64> {
    text(v).trim().parse().ok()
}

fn lines(r: &QueryResult) -> Vec<String> {
    r.rows.iter().filter_map(|row| row.first()).flat_map(|v| text(v).lines().map(str::to_string).collect::<Vec<_>>()).collect()
}

/// Nest `(depth, node)` pairs given in reading order.
fn nest(items: Vec<(usize, PlanNode)>) -> Vec<PlanNode> {
    let mut stack: Vec<(usize, PlanNode)> = Vec::new();
    let mut roots = Vec::new();
    let close = |stack: &mut Vec<(usize, PlanNode)>, roots: &mut Vec<PlanNode>, depth: usize| {
        while stack.last().is_some_and(|(d, _)| *d >= depth) {
            let (_, done) = stack.pop().unwrap();
            match stack.last_mut() {
                Some((_, parent)) => parent.children.push(done),
                None => roots.push(done),
            }
        }
    };
    for (depth, node) in items {
        close(&mut stack, &mut roots, depth);
        stack.push((depth, node));
    }
    close(&mut stack, &mut roots, 0);
    roots
}

/// DuckDB's `FORMAT JSON`: a list of steps with their name, details and children.
fn duckdb(steps: &serde_json::Value) -> Vec<PlanNode> {
    let line = |v: &serde_json::Value| match v {
        serde_json::Value::String(s) => s.replace('\n', " "),
        serde_json::Value::Array(a) => {
            a.iter().map(|x| x.as_str().map_or_else(|| x.to_string(), String::from)).collect::<Vec<_>>().join(", ")
        }
        v => v.to_string(),
    };
    let mut out = Vec::new();
    for s in steps.as_array().into_iter().flatten() {
        let mut node = PlanNode { operation: s["name"].as_str().unwrap_or("").trim().into(), ..Default::default() };
        node.children = duckdb(&s["children"]);
        for (key, value) in s["extra_info"].as_object().into_iter().flatten() {
            let value = line(value);
            match key.as_str() {
                "Estimated Cardinality" => node.rows = value.trim_start_matches('~').parse().ok(),
                // written with its database and schema
                "Table" => node.operation = format!("{} on {}", node.operation, value.rsplit('.').next().unwrap_or(&value)),
                "Filters" => node.details.push(format!("Filter: {value}")),
                _ => node.details.push(format!("{key}: {value}")),
            }
        }
        out.push(node);
    }
    out
}

/// SQL Server's `SHOWPLAN_ALL`: a row for the statement, then one for each step with the id of the step above.
fn showplan(r: &QueryResult, names: &[String]) -> Vec<PlanNode> {
    let col = |name: &str| names.iter().position(|n| n == name);
    let (id, parent, op, kind) = (col("nodeid"), col("parent"), col("physicalop"), col("type"));
    let (argument, rows, cost) = (col("argument"), col("estimaterows"), col("totalsubtreecost"));
    let mut depths: Vec<(String, usize)> = Vec::new();
    let mut items = Vec::new();
    for row in &r.rows {
        let cell = |c: Option<usize>| c.and_then(|c| row.get(c)).map(text).unwrap_or_default();
        let above = cell(parent);
        let depth = depths.iter().rev().find(|(n, _)| *n == above).map_or(0, |(_, d)| d + 1);
        depths.push((cell(id), depth));
        // names come as [shop].[dbo].[orders].[PK_orders]
        let argument = cell(argument).replace(['[', ']'], "");
        let mut operation = cell(op);
        let mut details = Vec::new();
        if operation.is_empty() {
            operation = cell(kind);
        } else {
            let object = argument.split_once("OBJECT:(").and_then(|(_, o)| o.split([')', ' ']).next());
            if let Some(table) = object.and_then(|o| o.split('.').nth(2)) {
                operation = format!("{operation} on {table}");
            }
            if let Some((_, filter)) = argument.split_once("WHERE:") {
                details.push(format!("Filter: {filter}"));
            }
            if !argument.is_empty() {
                details.push(argument);
            }
        }
        let number = |c: Option<usize>| c.and_then(|c| row.get(c)).and_then(number);
        items.push((depth, PlanNode { operation, details, cost: number(cost), rows: number(rows), ..Default::default() }));
    }
    nest(items)
}

/// PostgreSQL's text format and MySQL's tree: steps start with `->`, PostgreSQL's first one without.
fn text_tree(lines: &[String]) -> Vec<PlanNode> {
    let mut items: Vec<(usize, PlanNode)> = Vec::new();
    for line in lines {
        let indent = line.len() - line.trim_start().len();
        let body = line.trim();
        if body.is_empty() {
            continue;
        }
        if let Some(step) = body.strip_prefix("->") {
            items.push((indent + 1, step_of(step.trim())));
        } else if items.is_empty() {
            // a first line without numbers isn't a plan (JSON, XML, YAML, the classic MySQL text)
            if !body.contains("(cost=") && !body.contains("(actual ") {
                return Vec::new();
            }
            items.push((0, step_of(body)));
        } else if indent == 0 {
            // "Planning Time: …", "Execution Time: …"
            items[0].1.details.push(body.to_string());
        } else if let Some((_, last)) = items.last_mut() {
            last.details.push(body.to_string());
        }
    }
    nest(items)
}

fn step_of(s: &str) -> PlanNode {
    let end = [s.find("(cost="), s.find("(actual "), s.find("(never executed")].into_iter().flatten().min().unwrap_or(s.len());
    let numbers = &s[end..];
    let after = |s: &str, key: &str| -> Option<f64> {
        let rest = &s[s.find(key)? + key.len()..];
        let number: &str = &rest[..rest.find([' ', ')']).unwrap_or(rest.len())];
        // "1.09..2.19" is start and end; the end counts
        number.rsplit("..").next()?.parse().ok()
    };
    let (estimate, actual) = numbers.split_at(numbers.find("(actual ").unwrap_or(numbers.len()));
    PlanNode {
        operation: s[..end].trim().to_string(),
        cost: after(estimate, "cost="),
        rows: after(actual, "rows=").or_else(|| after(estimate, "rows=")),
        time: after(actual, "time="),
        ..Default::default()
    }
}

/// `id, parent, notused, detail`; the parent of a top step is 0.
fn sqlite(r: &QueryResult) -> Vec<PlanNode> {
    let rows: Vec<(i64, i64, String)> = r
        .rows
        .iter()
        .filter_map(|row| match row.as_slice() {
            [Value::Int(id), Value::Int(parent), _, detail] => Some((*id, *parent, text(detail))),
            _ => None,
        })
        .collect();
    // parents always come first, so a row's depth is known when it is reached
    let mut depth = std::collections::HashMap::new();
    let items = rows
        .into_iter()
        .map(|(id, parent, operation)| {
            let d = depth.get(&parent).map_or(0, |d| d + 1);
            depth.insert(id, d);
            (d, PlanNode { operation, ..Default::default() })
        })
        .collect();
    nest(items)
}

/// One row per table read, in join order.
fn mariadb(r: &QueryResult, names: &[String]) -> Vec<PlanNode> {
    let col = |row: &[Value], name: &str| names.iter().position(|n| n == name).and_then(|i| row.get(i)).cloned().unwrap_or(Value::Null);
    r.rows
        .iter()
        .map(|row| {
            let (kind, table, key) = (text(&col(row, "type")), text(&col(row, "table")), text(&col(row, "key")));
            let operation = match kind.as_str() {
                "ALL" => format!("Table scan on {table}"),
                "" => text(&col(row, "select_type")),
                k if key.is_empty() => format!("{k} on {table}"),
                k => format!("{k} on {table} using {key}"),
            };
            let details = [("Ref", "ref"), ("Extra", "extra"), ("Possible keys", "possible_keys")]
                .into_iter()
                .map(|(label, c)| (label, text(&col(row, c))))
                .filter(|(_, v)| !v.is_empty())
                .map(|(label, v)| format!("{label}: {v}"))
                .collect();
            PlanNode { operation, details, rows: number(&col(row, "rows")), ..Default::default() }
        })
        .collect()
}

/// `| Id | Operation | Name | Rows | Bytes | Cost (%CPU)| Time |`, nested by the indent of the operation; then
/// "Predicate Information" with lines like `   2 - filter("STATUS"='x')`.
fn oracle_table(lines: &[String]) -> Vec<PlanNode> {
    let cells = |l: &str| -> Vec<String> { l.trim().trim_matches('|').split('|').map(str::to_string).collect() };
    let Some(at) = lines.iter().position(|l| l.starts_with('|') && l.contains("Operation")) else { return Vec::new() };
    let head: Vec<String> = cells(&lines[at]).iter().map(|c| c.trim().to_string()).collect();
    let col = |row: &[String], name: &str| {
        head.iter().position(|h| h.starts_with(name)).and_then(|i| row.get(i)).map(|c| c.to_string()).unwrap_or_default()
    };
    // 12K, 3M …
    let amount = |s: String| -> Option<f64> {
        let s = s.split_whitespace().next()?.to_string();
        let (digits, factor) = match s.chars().last()? {
            'K' => (&s[..s.len() - 1], 1e3),
            'M' => (&s[..s.len() - 1], 1e6),
            'G' => (&s[..s.len() - 1], 1e9),
            _ => (s.as_str(), 1.0),
        };
        digits.parse::<f64>().ok().map(|n| n * factor)
    };
    let mut items = Vec::new();
    let mut ids = Vec::new();
    for l in lines[at + 1..].iter().filter(|l| l.starts_with('|')) {
        let row = cells(l);
        let op = col(&row, "Operation");
        ids.push(col(&row, "Id").trim_matches([' ', '*']).to_string());
        items.push((
            op.len() - op.trim_start().len(),
            PlanNode {
                operation: format!("{} {}", op.trim(), col(&row, "Name").trim()).trim().to_string(),
                rows: amount(col(&row, "Rows")),
                cost: amount(col(&row, "Cost")),
                ..Default::default()
            },
        ));
    }
    let mut current = None;
    for l in lines.iter().skip_while(|l| !l.starts_with("Predicate Information")).skip(1) {
        let l = l.trim();
        let mut rest = l;
        if let Some((id, r)) = l.split_once(" - ")
            && let Some(i) = ids.iter().position(|x| x == id.trim())
        {
            current = Some(i);
            rest = r;
        }
        let known = rest.starts_with("filter(") || rest.starts_with("access(");
        if let Some(i) = current.filter(|_| known) {
            let (kind, condition) = rest.split_once('(').unwrap_or((rest, ""));
            let label = if kind == "filter" { "Filter" } else { "Access" };
            items[i].1.details.push(format!("{label}: {}", condition.strip_suffix(')').unwrap_or(condition)));
        }
    }
    nest(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::Column;

    #[test]
    fn reads_showplan() {
        let names = ["StmtText", "NodeId", "Parent", "PhysicalOp", "Argument", "EstimateRows", "TotalSubtreeCost", "Type"];
        let row = |id: i64, parent: i64, op: Value, arg: &str, rows: f64, cost: f64, ty: &str| {
            vec![
                Value::Null,
                Value::Int(id),
                Value::Int(parent),
                op,
                Value::Text(arg.into()),
                Value::Float(rows),
                Value::Float(cost),
                Value::Text(ty.into()),
            ]
        };
        let op = |s: &str| Value::Text(s.into());
        let r = QueryResult {
            sql: "EXPLAIN SELECT 1".into(),
            columns: names.iter().map(|n| Column { name: n.to_string(), type_name: String::new() }).collect(),
            rows: vec![
                row(1, 0, Value::Null, "1", 5.0, 0.9, "SELECT"),
                row(2, 1, op("Nested Loops"), "", 5.0, 0.9, "PLAN_ROW"),
                row(
                    3,
                    2,
                    op("Clustered Index Scan"),
                    "OBJECT:([shop].[dbo].[orders].[PK_orders] AS [o]), WHERE:([shop].[dbo].[orders].[status]='x')",
                    5.0,
                    0.5,
                    "PLAN_ROW",
                ),
                row(4, 2, op("Index Seek"), "OBJECT:([shop].[dbo].[users].[ix]), SEEK:(x)", 1.0, 0.1, "PLAN_ROW"),
            ],
            ..Default::default()
        };
        let plan = parse(&r).unwrap();
        let steps: Vec<_> = plan.walk().into_iter().map(|(d, n)| (d, n.operation.as_str())).collect();
        assert_eq!(steps, [(0, "SELECT"), (1, "Nested Loops"), (2, "Clustered Index Scan on orders"), (2, "Index Seek on users")]);
        assert_eq!(plan.hints(), ["Every row of orders is read. An index on (status) may help."]);
        assert_eq!((plan.cost, plan.children[0].children[0].rows), (Some(0.9), Some(5.0)));
    }

    fn one_column(sql: &str, plan: &str) -> QueryResult {
        QueryResult {
            sql: sql.into(),
            columns: vec![Column { name: "QUERY PLAN".into(), type_name: "text".into() }],
            rows: plan.lines().map(|l| vec![Value::Text(l.into())]).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn postgres_text() {
        let r = one_column(
            "EXPLAIN ANALYZE SELECT 1",
            "Hash Join  (cost=1.09..52.19 rows=40 width=8) (actual time=0.031..0.540 rows=38 loops=1)
  Hash Cond: (o.customer_id = c.id)
  ->  Seq Scan on orders o  (cost=0.00..45.00 rows=40 width=8) (actual time=0.010..0.400 rows=38 loops=1)
        Filter: ((status = 'it''s > new'::text) AND (o.total > '5'::numeric))
        Rows Removed by Filter: 1962
  ->  Hash  (cost=1.04..1.04 rows=4 width=4) (never executed)
        ->  Index Only Scan using customers_pkey on customers c  (cost=0.00..1.04 rows=4 width=4)
Planning Time: 0.120 ms",
        );
        let p = parse(&r).unwrap();
        assert_eq!((p.operation.as_str(), p.cost, p.rows, p.time), ("Hash Join", Some(52.19), Some(38.0), Some(0.54)));
        assert_eq!(p.details, ["Hash Cond: (o.customer_id = c.id)", "Planning Time: 0.120 ms"]);
        assert_eq!(p.children.len(), 2);
        assert_eq!(p.children[1].children[0].operation, "Index Only Scan using customers_pkey on customers c");
        assert!((p.own_cost().unwrap() - 6.15).abs() < 1e-9);
        assert_eq!(p.hints(), ["Every row of orders is read. An index on (status, total) may help."]);
        assert_eq!(p.walk().iter().map(|(d, _)| *d).collect::<Vec<_>>(), [0, 1, 1, 2]);
    }

    #[test]
    fn mysql_tree() {
        let r = one_column(
            "EXPLAIN FORMAT=TREE SELECT 1",
            "-> Nested loop inner join  (cost=4.95 rows=9)
    -> Filter: (o.`status` = 'new')  (cost=1.15 rows=1)
        -> Table scan on o  (cost=1.15 rows=9)
    -> Single-row index lookup on c using PRIMARY (id=o.customer_id)  (cost=0.26 rows=1)",
        );
        let p = parse(&r).unwrap();
        assert_eq!(p.children.len(), 2);
        assert_eq!(p.children[0].children[0].cost, Some(1.15));
        assert_eq!(p.hints(), ["Every row of o is read. An index on (status) may help."]);
    }

    #[test]
    fn sqlite_rows() {
        let row = |id, parent, d: &str| vec![Value::Int(id), Value::Int(parent), Value::Int(0), Value::Text(d.into())];
        let columns = ["id", "parent", "notused", "detail"].map(|n| Column { name: n.into(), type_name: String::new() }).to_vec();
        let r = QueryResult {
            sql: "EXPLAIN QUERY PLAN SELECT 1".into(),
            columns,
            rows: vec![
                row(3, 0, "COMPOUND QUERY"),
                row(4, 3, "SCAN orders"),
                row(9, 3, "SCAN o USING COVERING INDEX i"),
                row(12, 0, "USE TEMP B-TREE FOR ORDER BY"),
            ],
            ..Default::default()
        };
        let p = parse(&r).unwrap();
        assert_eq!(p.operation, "Query");
        assert_eq!(p.children[0].children.len(), 2);
        assert_eq!(p.hints(), ["Every row of orders is read."]);
    }

    #[test]
    fn oracle_listing() {
        let r = one_column(
            "SELECT PLAN_TABLE_OUTPUT FROM TABLE(DBMS_XPLAN.DISPLAY())",
            "Plan hash value: 1

---------------------------------------------------------------------------
| Id  | Operation          | Name   | Rows  | Bytes | Cost (%CPU)| Time     |
---------------------------------------------------------------------------
|   0 | SELECT STATEMENT   |        |    12K|   200 |     5  (20)| 00:00:01 |
|*  1 |  HASH JOIN         |        |    12K|   200 |     5  (20)| 00:00:01 |
|*  2 |   TABLE ACCESS FULL| ORDERS |    10 |   100 |     2   (0)| 00:00:01 |
|   3 |   INDEX FULL SCAN  | C_PK   |     4 |   100 |     2   (0)| 00:00:01 |
---------------------------------------------------------------------------

Predicate Information (identified by operation id):
---------------------------------------------------

   1 - access(\"O\".\"C_ID\"=\"C\".\"ID\")
   2 - filter(\"O\".\"STATUS\"='x')",
        );
        let p = parse(&r).unwrap();
        assert_eq!((p.operation.as_str(), p.rows, p.cost), ("SELECT STATEMENT", Some(12000.0), Some(5.0)));
        assert_eq!(p.children[0].children[1].operation, "INDEX FULL SCAN C_PK");
        assert_eq!(p.hints(), ["Every row of ORDERS is read. An index on (STATUS) may help."]);
    }

    #[test]
    fn other_results_are_left_alone() {
        assert_eq!(parse(&one_column("SELECT 1", "-> x (cost=1 rows=1)")), None);
        assert_eq!(parse(&one_column("EXPLAIN (FORMAT JSON) SELECT 1", "[\n  {\n    \"Plan\": {}\n  }\n]")), None);
    }
}
