//! Editing a result grid: which table a result came from, the pending changes
//! (updates / inserts / deletes) and the SQL that applies them.

use std::collections::{BTreeMap, BTreeSet};

use crate::connection::Engine;
use crate::driver::{ObjectKind, ObjectNode};
use crate::result::{QueryResult, Value};
use crate::sql::{TokenKind, tokenize};

/// The table behind an editable result.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TableSource {
    pub schema: Option<String>,
    pub table: String,
    /// Alias used in the original query (the filter text may refer to it).
    pub alias: Option<String>,
    /// Primary-key columns; empty means the grid is read-only.
    pub pk: Vec<String>,
}

impl TableSource {
    pub fn qualified(&self, engine: Engine) -> String {
        match &self.schema {
            Some(s) => format!("{}.{}", engine.quote_ident(s), engine.quote_ident(&self.table)),
            None => engine.quote_ident(&self.table),
        }
    }
}

fn unquote(s: &str) -> String {
    let b = s.as_bytes();
    if b.len() >= 2 && (b[0] == b'"' || b[0] == b'`') && b[b.len() - 1] == b[0] {
        let q = b[0] as char;
        s[1..s.len() - 1].replace(&format!("{q}{q}"), &q.to_string())
    } else {
        s.to_string()
    }
}

/// A parsed `SELECT * FROM [schema.]table [WHERE …] [ORDER BY …] [LIMIT …]`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SimpleSelect {
    pub schema: Option<String>,
    pub table: String,
    pub alias: Option<String>,
    /// Text of the WHERE condition, if any.
    pub filter: String,
    /// Trailing clauses (`ORDER BY …`, `LIMIT …`), without `;`.
    pub tail: String,
}

/// Recognise the single-table `SELECT *` shape; anything else is not editable.
pub fn parse_simple_select(sql: &str) -> Option<SimpleSelect> {
    let toks: Vec<_> = tokenize(sql).into_iter().filter(|t| !matches!(t.kind, TokenKind::Whitespace | TokenKind::Comment)).collect();
    let text = |i: usize| toks.get(i).map(|t| &sql[t.range.clone()]);
    let upper = |i: usize| text(i).map(str::to_ascii_uppercase).unwrap_or_default();
    let is_name = |i: usize| toks.get(i).is_some_and(|t| matches!(t.kind, TokenKind::Ident | TokenKind::QuotedIdent | TokenKind::Function));
    if upper(0) != "SELECT" || text(1) != Some("*") || upper(2) != "FROM" || !is_name(3) {
        return None;
    }
    let (schema, table, mut i) =
        if text(4) == Some(".") && is_name(5) { (Some(unquote(text(3)?)), unquote(text(5)?), 6) } else { (None, unquote(text(3)?), 4) };
    // optional alias: `orders o` / `orders AS o`
    let mut alias = None;
    if upper(i) == "AS" && is_name(i + 1) {
        alias = Some(unquote(text(i + 1)?));
        i += 2;
    } else if toks.get(i).is_some_and(|t| matches!(t.kind, TokenKind::Ident | TokenKind::QuotedIdent)) {
        alias = Some(unquote(text(i)?));
        i += 1;
    }
    let mut filter = String::new();
    let mut tail = String::new();
    let trim_tail = |start: usize| sql[start..].trim().trim_end_matches(';').trim().to_string();
    match upper(i).as_str() {
        "" | ";" => {}
        "WHERE" => {
            let start = toks[i].range.end;
            i += 1;
            let mut depth = 0i32;
            let mut end = sql.len();
            while let Some(t) = toks.get(i) {
                let s = &sql[t.range.clone()];
                match s {
                    "(" => depth += 1,
                    ")" => depth -= 1,
                    _ => {}
                }
                let u = s.to_ascii_uppercase();
                if depth == 0 && t.kind != TokenKind::String && matches!(u.as_str(), "ORDER" | "LIMIT" | "GROUP" | ";") {
                    if u == "GROUP" {
                        return None;
                    }
                    end = t.range.start;
                    if matches!(u.as_str(), "ORDER" | "LIMIT") {
                        tail = trim_tail(t.range.start);
                    }
                    break;
                }
                i += 1;
            }
            filter = sql[start..end].trim().to_string();
        }
        "ORDER" | "LIMIT" => {
            tail = trim_tail(toks[i].range.start);
        }
        _ => return None,
    }
    Some(SimpleSelect { schema, table, alias, filter, tail })
}

/// Find `table` in a navigator tree and return its primary-key columns.
pub fn find_table<'a>(tree: &'a [ObjectNode], schema: Option<&str>, table: &str) -> Option<&'a ObjectNode> {
    fn walk<'a>(nodes: &'a [ObjectNode], in_schema: Option<&str>, schema: Option<&str>, table: &str) -> Option<&'a ObjectNode> {
        for n in nodes {
            if matches!(n.kind, ObjectKind::Table | ObjectKind::View) {
                let schema_ok = match (schema, in_schema) {
                    (Some(want), Some(have)) => want.eq_ignore_ascii_case(have),
                    _ => true,
                };
                if schema_ok && n.name.eq_ignore_ascii_case(table) {
                    return Some(n);
                }
                continue;
            }
            let next = if n.kind == ObjectKind::Schema { Some(n.name.as_str()) } else { in_schema };
            if let Some(found) = walk(n.children.as_deref().unwrap_or(&[]), next, schema, table) {
                return Some(found);
            }
        }
        None
    }
    walk(tree, None, schema, table)
}

fn schema_name(tree: &[ObjectNode], name: &str) -> Option<String> {
    let schemas = || tree.iter().chain(tree.iter().flat_map(|n| n.children.iter().flatten())).filter(|n| n.kind == ObjectKind::Schema);
    schemas().find(|n| n.name == name).or_else(|| schemas().find(|n| n.name.eq_ignore_ascii_case(name))).map(|n| n.name.clone())
}

/// The editable source of `sql`, resolved against the navigator tree.
pub fn table_source(sql: &str, tree: &[ObjectNode]) -> Option<TableSource> {
    let sel = parse_simple_select(sql)?;
    let node = find_table(tree, sel.schema.as_deref(), &sel.table)?;
    let pk = if node.kind == ObjectKind::Table {
        node.children.iter().flatten().filter(|c| c.meta.contains("PK")).map(|c| c.name.clone()).collect()
    } else {
        Vec::new()
    };
    // as the catalog spells it: the generated SQL quotes it, which makes the case matter
    let schema = sel.schema.map(|s| schema_name(tree, &s).unwrap_or(s));
    Some(TableSource { schema, table: node.name.clone(), alias: sel.alias, pk })
}

/// A SQL literal for `v`.
pub fn sql_literal(v: &Value, engine: Engine) -> String {
    match v {
        Value::Null => "NULL".into(),
        Value::Bool(b) => match engine {
            // Oracle has BOOLEAN columns only since 23ai; 1 / 0 converts to them and suits NUMBER(1) flags
            Engine::Sqlite | Engine::SqlServer | Engine::Oracle => if *b { "1" } else { "0" }.into(),
            _ => if *b { "TRUE" } else { "FALSE" }.into(),
        },
        Value::Int(i) => i.to_string(),
        Value::Float(f) if f.is_finite() => f.to_string(),
        Value::Float(f) => format!("'{f}'"),
        // without the N, letters outside the server's code page turn into question marks
        Value::Text(s) if engine == Engine::SqlServer && !s.is_ascii() => format!("N'{}'", s.replace('\'', "''")),
        Value::Text(s) => format!("'{}'", s.replace('\'', "''")),
        Value::Bytes(b) => {
            let hex: String = b.iter().map(|x| format!("{x:02X}")).collect();
            match engine {
                Engine::Postgres => format!("'\\x{hex}'"),
                Engine::Oracle => format!("HEXTORAW('{hex}')"),
                Engine::SqlServer => format!("0x{hex}"),
                Engine::DuckDb => format!("from_hex('{hex}')"),
                _ => format!("X'{hex}'"),
            }
        }
    }
}

/// [`sql_literal`] for a column of type `type_name`. SQL Server reads `2026-03-04 10:00` in its older date types as the
/// 3rd of April under some languages; the ISO form with a `T` always means the same.
pub fn column_literal(v: &Value, engine: Engine, type_name: &str) -> String {
    let old_date = engine == Engine::SqlServer && matches!(type_name, "datetime" | "smalldatetime");
    match v {
        Value::Text(s) if old_date => {
            let date =
                s.get(..10).filter(|d| d.bytes().zip(*b"0000-00-00").all(|(b, p)| if p == b'0' { b.is_ascii_digit() } else { b == p }));
            match (date, s.get(10..)) {
                (Some(d), Some("")) => sql_literal(&Value::Text(d.replace('-', "")), engine),
                (Some(d), Some(time)) if time.starts_with(' ') => sql_literal(&Value::Text(format!("{d}T{}", time.trim())), engine),
                _ => sql_literal(v, engine),
            }
        }
        _ => sql_literal(v, engine),
    }
}

/// Turn what the user typed into a value, guided by what the cell held before.
pub fn parse_input(text: &str, previous: &Value, type_name: &str) -> Value {
    let ty = type_name.to_ascii_lowercase();
    let numeric_col = ["int", "serial", "real", "float", "double", "numeric", "decimal"].iter().any(|k| ty.contains(k));
    let numeric = previous.is_numeric() || (numeric_col && !matches!(previous, Value::Text(_)));
    if numeric {
        if let Ok(i) = text.trim().parse::<i64>() {
            return Value::Int(i);
        }
        if let Ok(f) = text.trim().parse::<f64>() {
            return Value::Float(f);
        }
    }
    if matches!(previous, Value::Bool(_)) || ty == "bool" || ty == "boolean" {
        match text.trim().to_ascii_lowercase().as_str() {
            "true" | "t" | "1" | "yes" => return Value::Bool(true),
            "false" | "f" | "0" | "no" => return Value::Bool(false),
            _ => {}
        }
    }
    Value::Text(text.to_string())
}

/// Pending edits on one result. Rows are indexes into `QueryResult::rows`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChangeSet {
    pub updates: BTreeMap<(usize, usize), Value>,
    pub inserts: Vec<Vec<Value>>,
    pub deletes: BTreeSet<usize>,
}

impl ChangeSet {
    pub fn is_empty(&self) -> bool {
        self.updates.is_empty() && self.inserts.is_empty() && self.deletes.is_empty()
    }

    /// Number of rows touched.
    pub fn len(&self) -> usize {
        let updated: BTreeSet<usize> = self.updates.keys().map(|(r, _)| *r).filter(|r| !self.deletes.contains(r)).collect();
        updated.len() + self.inserts.len() + self.deletes.len()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Set a cell. `row >= result.rows.len()` addresses an inserted row.
    pub fn set(&mut self, result: &QueryResult, row: usize, col: usize, value: Value) {
        let n = result.rows.len();
        if row >= n {
            if let Some(r) = self.inserts.get_mut(row - n) {
                r[col] = value;
            }
        } else if result.rows[row][col] == value {
            self.updates.remove(&(row, col));
        } else {
            self.updates.insert((row, col), value);
        }
    }

    /// The value shown for a cell (pending value if edited).
    pub fn get<'a>(&'a self, result: &'a QueryResult, row: usize, col: usize) -> &'a Value {
        let n = result.rows.len();
        if row >= n { &self.inserts[row - n][col] } else { self.updates.get(&(row, col)).unwrap_or(&result.rows[row][col]) }
    }

    pub fn add_row(&mut self, result: &QueryResult) -> usize {
        self.inserts.push(vec![Value::Null; result.columns.len()]);
        result.rows.len() + self.inserts.len() - 1
    }

    /// Delete a row (an inserted row is simply dropped). Deleting twice restores it.
    pub fn toggle_delete(&mut self, result: &QueryResult, row: usize) {
        let n = result.rows.len();
        if row >= n {
            if row - n < self.inserts.len() {
                self.inserts.remove(row - n);
            }
        } else if !self.deletes.remove(&row) {
            self.deletes.insert(row);
        }
    }

    /// `DELETE`, `UPDATE`, then `INSERT` statements that apply the changes.
    pub fn statements(&self, result: &QueryResult, source: &TableSource, engine: Engine) -> Result<Vec<String>, String> {
        let table = source.qualified(engine);
        let needs_key = !self.updates.is_empty() || !self.deletes.is_empty();
        let pk_idx: Vec<usize> = source
            .pk
            .iter()
            .map(|k| {
                result
                    .columns
                    .iter()
                    .position(|c| c.name.eq_ignore_ascii_case(k))
                    .ok_or_else(|| format!("Primary key column \"{k}\" is not in the result, so rows can't be identified."))
            })
            .collect::<Result<_, _>>()?;
        if needs_key && pk_idx.is_empty() {
            return Err(format!("\"{}\" has no primary key; rows can't be updated or deleted safely.", source.table));
        }
        let key = |row: usize| -> String {
            pk_idx
                .iter()
                .map(|&c| {
                    let v = &result.rows[row][c];
                    let col = engine.quote_ident(&result.columns[c].name);
                    let ty = &result.columns[c].type_name;
                    if v.is_null() { format!("{col} IS NULL") } else { format!("{col} = {}", column_literal(v, engine, ty)) }
                })
                .collect::<Vec<_>>()
                .join(" AND ")
        };
        let mut out = Vec::new();
        for &row in &self.deletes {
            out.push(format!("DELETE FROM {table} WHERE {}", key(row)));
        }
        let mut by_row: BTreeMap<usize, Vec<(usize, &Value)>> = BTreeMap::new();
        for (&(row, col), v) in &self.updates {
            if !self.deletes.contains(&row) {
                by_row.entry(row).or_default().push((col, v));
            }
        }
        for (row, cells) in by_row {
            let set = cells
                .iter()
                .map(|(c, v)| {
                    let col = &result.columns[*c];
                    format!("{} = {}", engine.quote_ident(&col.name), column_literal(v, engine, &col.type_name))
                })
                .collect::<Vec<_>>()
                .join(", ");
            out.push(format!("UPDATE {table} SET {set} WHERE {}", key(row)));
        }
        for row in &self.inserts {
            let cells: Vec<(usize, &Value)> = row.iter().enumerate().filter(|(_, v)| !v.is_null()).collect();
            if cells.is_empty() {
                out.push(match engine {
                    Engine::MySql | Engine::MariaDb => format!("INSERT INTO {table} () VALUES ()"),
                    // no DEFAULT VALUES in Oracle: name one column and let it take its default
                    Engine::Oracle => match result.columns.first() {
                        Some(c) => format!("INSERT INTO {table} ({}) VALUES (DEFAULT)", engine.quote_ident(&c.name)),
                        None => continue,
                    },
                    _ => format!("INSERT INTO {table} DEFAULT VALUES"),
                });
            } else {
                let cols = cells.iter().map(|(c, _)| engine.quote_ident(&result.columns[*c].name)).collect::<Vec<_>>().join(", ");
                let vals =
                    cells.iter().map(|(c, v)| column_literal(v, engine, &result.columns[*c].type_name)).collect::<Vec<_>>().join(", ");
                out.push(format!("INSERT INTO {table} ({cols}) VALUES ({vals})"));
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::Column;

    #[test]
    fn sql_server_literals() {
        let l = |v: &str, ty: &str| column_literal(&Value::Text(v.into()), Engine::SqlServer, ty);
        assert_eq!(l("2026-03-04 10:00:00.123", "datetime"), "'2026-03-04T10:00:00.123'");
        assert_eq!(l("2026-03-04", "smalldatetime"), "'20260304'");
        assert_eq!(l("2026-03-04 10:00", "nvarchar"), "'2026-03-04 10:00'");
        assert_eq!(l("żółw's", "nvarchar"), "N'żółw''s'");
        assert_eq!(sql_literal(&Value::Bytes(vec![1, 255]), Engine::SqlServer), "0x01FF");
    }

    fn result() -> QueryResult {
        QueryResult {
            columns: ["id", "name", "qty"].iter().map(|n| Column { name: n.to_string(), type_name: String::new() }).collect(),
            rows: vec![
                vec![Value::Int(1), Value::Text("a".into()), Value::Int(5)],
                vec![Value::Int(2), Value::Text("b".into()), Value::Null],
            ],
            ..Default::default()
        }
    }

    #[test]
    fn parses_simple_selects() {
        let s = parse_simple_select("SELECT * FROM \"public\".\"orders\" WHERE status = 'x' AND (a > 1) ORDER BY id LIMIT 5;").unwrap();
        assert_eq!(
            (s.schema.as_deref(), s.table.as_str(), s.filter.as_str(), s.tail.as_str()),
            (Some("public"), "orders", "status = 'x' AND (a > 1)", "ORDER BY id LIMIT 5")
        );
        assert_eq!(parse_simple_select("select * from t").unwrap().table, "t");
        assert_eq!(parse_simple_select("select * from t order by id desc;").unwrap().tail, "order by id desc");
        let a = parse_simple_select("SELECT * FROM orders o WHERE o.id > 1 ORDER BY o.id").unwrap();
        assert_eq!((a.table.as_str(), a.alias.as_deref(), a.filter.as_str()), ("orders", Some("o"), "o.id > 1"));
        assert_eq!(parse_simple_select("select * from t as x").unwrap().alias.as_deref(), Some("x"));
        assert!(parse_simple_select("select a from t").is_none());
        assert!(parse_simple_select("select * from t join u on 1=1").is_none());
        assert!(parse_simple_select("select * from t, u").is_none());
    }

    #[test]
    fn resolves_source_and_pk() {
        let tree = vec![ObjectNode::folder(
            "Tables",
            vec![ObjectNode {
                kind: ObjectKind::Table,
                name: "orders".into(),
                meta: String::new(),
                children: Some(vec![
                    ObjectNode::leaf(ObjectKind::Column, "id", "INTEGER · PK"),
                    ObjectNode::leaf(ObjectKind::Column, "x", "TEXT"),
                ]),
            }],
        )];
        let src = table_source("select * from Orders where x = 1", &tree).unwrap();
        assert_eq!((src.table.as_str(), src.pk.as_slice()), ("orders", &["id".to_string()][..]));
        assert!(table_source("select * from nope", &tree).is_none());
    }

    #[test]
    fn generates_dml() {
        let r = result();
        let src = TableSource { schema: None, table: "t".into(), alias: None, pk: vec!["id".into()] };
        let mut c = ChangeSet::default();
        c.set(&r, 0, 1, Value::Text("it's".into()));
        c.set(&r, 0, 2, Value::Int(5)); // unchanged → dropped
        c.toggle_delete(&r, 1);
        let new = c.add_row(&r);
        c.set(&r, new, 1, Value::Text("n".into()));
        assert_eq!(c.len(), 3);
        assert_eq!(c.get(&r, 0, 1), &Value::Text("it's".into()));
        assert_eq!(
            c.statements(&r, &src, Engine::Sqlite).unwrap(),
            vec![
                "DELETE FROM \"t\" WHERE \"id\" = 2",
                "UPDATE \"t\" SET \"name\" = 'it''s' WHERE \"id\" = 1",
                "INSERT INTO \"t\" (\"name\") VALUES ('n')",
            ]
        );
        let nopk = TableSource { pk: vec![], ..src.clone() };
        assert!(c.statements(&r, &nopk, Engine::Sqlite).is_err());
        assert_eq!(c.statements(&r, &src, Engine::MySql).unwrap()[0], "DELETE FROM `t` WHERE `id` = 2");
    }

    #[test]
    fn parses_typed_input() {
        assert_eq!(parse_input("42", &Value::Int(1), ""), Value::Int(42));
        assert_eq!(parse_input("4.5", &Value::Null, "numeric"), Value::Float(4.5));
        assert_eq!(parse_input("42", &Value::Text("x".into()), "text"), Value::Text("42".into()));
        assert_eq!(parse_input("yes", &Value::Bool(false), ""), Value::Bool(true));
        assert_eq!(parse_input("abc", &Value::Int(1), ""), Value::Text("abc".into()));
    }
}
