//! Safety net in front of the database: which statements can destroy data in one go, and how many rows they would hit.

use crate::connection::Engine;
use crate::sql::{TokenKind, lexable, split_statements_for, tokenize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DangerKind {
    /// `DELETE` without `WHERE`.
    Delete,
    /// `UPDATE` without `WHERE`.
    Update,
    Truncate,
    Drop,
}

/// A statement the user should confirm before it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Danger {
    pub kind: DangerKind,
    /// What is dropped: `TABLE`, `SCHEMA`, … (empty for the other kinds).
    pub object: String,
    /// The target as written in the statement, e.g. `public."Orders"`.
    pub target: String,
    pub sql: String,
}

impl Danger {
    /// The question's first line, e.g. "DELETE without a WHERE clause changes every row of orders."
    pub fn describe(&self) -> String {
        match self.kind {
            DangerKind::Delete => format!("DELETE without a WHERE clause removes every row of {}.", self.target),
            DangerKind::Update => format!("UPDATE without a WHERE clause changes every row of {}.", self.target),
            DangerKind::Truncate => format!("TRUNCATE removes every row of {}.", self.target),
            DangerKind::Drop => format!("DROP {} permanently removes {}.", self.object, self.target),
        }
    }

    /// Whether the target is a table whose rows can be counted.
    fn hits_table(&self) -> bool {
        self.kind != DangerKind::Drop || self.object == "TABLE"
    }
}

/// A word or punctuation mark of a statement and its nesting depth.
struct Word<'a> {
    kind: TokenKind,
    text: &'a str,
    upper: String,
    depth: usize,
}

fn words(sql: &str) -> Vec<Word<'_>> {
    let mut depth = 0usize;
    tokenize(sql)
        .into_iter()
        .filter(|t| !matches!(t.kind, TokenKind::Whitespace | TokenKind::Comment))
        .map(|t| {
            let text = &sql[t.range];
            if text == ")" {
                depth = depth.saturating_sub(1);
            }
            let upper =
                if matches!(t.kind, TokenKind::String | TokenKind::QuotedIdent) { String::new() } else { text.to_ascii_uppercase() };
            let w = Word { kind: t.kind, text, upper, depth };
            if text == "(" {
                depth += 1;
            }
            w
        })
        .collect()
}

/// The dotted name starting at `i`, as written. Empty when there is none.
fn name_at(w: &[Word<'_>], mut i: usize) -> String {
    let mut out = String::new();
    while let Some(x) = w.get(i) {
        if matches!(x.kind, TokenKind::Operator | TokenKind::String | TokenKind::Number) {
            break;
        }
        out.push_str(x.text);
        if w.get(i + 1).is_none_or(|d| d.text != ".") {
            break;
        }
        out.push('.');
        i += 2;
    }
    out
}

/// Skip the words of `skip` from `i` on.
fn after(w: &[Word<'_>], mut i: usize, skip: &[&str]) -> usize {
    while w.get(i).is_some_and(|x| skip.contains(&x.upper.as_str())) {
        i += 1;
    }
    i
}

/// Every dangerous statement in `sql` (one statement, or a selection holding several).
pub fn dangers(sql: &str, engine: Engine) -> Vec<Danger> {
    if engine != Engine::SqlServer {
        return split_statements_for(sql, engine).into_iter().flat_map(|r| statement(&sql[r])).collect();
    }
    let lexed = lexable(sql, engine);
    let mut out = Vec::new();
    for batch in split_statements_for(sql, engine) {
        for part in tsql_parts(&lexed[batch.clone()]) {
            let own = &sql[batch.start + part.start..batch.start + part.end];
            // UPDATE STATISTICS changes no rows; a table can't have that name without quotes
            let found = statement(&lexed[batch.clone()][part]).into_iter().filter(|d| !d.target.eq_ignore_ascii_case("STATISTICS"));
            out.extend(found.map(|d| Danger { sql: own.trim().into(), ..d }));
        }
    }
    out
}

/// The statements of a T-SQL batch, which needs no `;` between them: cut wherever a verb can only start a new one.
fn tsql_parts(sql: &str) -> Vec<std::ops::Range<usize>> {
    let toks: Vec<_> = tokenize(sql).into_iter().filter(|t| !matches!(t.kind, TokenKind::Whitespace | TokenKind::Comment)).collect();
    let word = |i: usize| {
        toks.get(i)
            .filter(|t| !matches!(t.kind, TokenKind::String | TokenKind::QuotedIdent))
            .map_or(String::new(), |t| sql[t.range.clone()].to_ascii_uppercase())
    };
    let mut cuts = vec![0];
    let mut depth = 0usize;
    let mut verb = word(0);
    // defining a module doesn't run it; EXPLAIN runs nothing
    if !matches!(verb.as_str(), "CREATE" | "ALTER" | "EXPLAIN") {
        for (i, tok) in toks.iter().enumerate().skip(1) {
            let (w, before) = (word(i), word(i - 1));
            match w.as_str() {
                "(" => depth += 1,
                ")" => depth = depth.saturating_sub(1),
                _ => {}
            }
            let starts = match w.as_str() {
                "UPDATE" if matches!(word(i + 1).as_str(), "(" | "STATISTICS") => false,
                // MERGE … THEN DELETE, ON DELETE CASCADE, GRANT SELECT, DELETE
                "DELETE" | "UPDATE" => {
                    !matches!(before.as_str(), "THEN" | "ON" | "FOR" | "OF" | "AFTER" | "GRANT" | "DENY" | "REVOKE" | ",")
                }
                "DROP" => verb != "ALTER",
                "SELECT" | "INSERT" | "MERGE" | "TRUNCATE" | "ALTER" | "CREATE" | "EXEC" | "EXECUTE" | "DECLARE" | "WHILE" | "BEGIN"
                | "RETURN" | "PRINT" | "COMMIT" | "ROLLBACK" | ";" => true,
                _ => false,
            };
            if depth == 0 && starts {
                cuts.push(tok.range.start + usize::from(w == ";"));
                verb = if w == ";" { word(i + 1) } else { w };
            }
        }
    }
    cuts.push(sql.len());
    cuts.windows(2).map(|c| c[0]..c[1]).collect()
}

fn statement(sql: &str) -> Vec<Danger> {
    let w = words(sql);
    let is = |i: usize, s: &str| w.get(i).is_some_and(|x| x.upper == s);
    let danger = |kind, object: &str, target: String| Danger { kind, object: object.into(), target, sql: sql.into() };
    let mut start = after(&w, 0, &["("]);
    if is(start, "EXPLAIN") {
        // only EXPLAIN ANALYZE runs the statement
        let Some(verb) = (start..w.len()).find(|&i| {
            matches!(w[i].upper.as_str(), "SELECT" | "WITH" | "INSERT" | "UPDATE" | "DELETE" | "MERGE" | "CREATE")
                && w[i].depth == w[start].depth
        }) else {
            return Vec::new();
        };
        if !w[start..verb].iter().any(|x| matches!(x.upper.as_str(), "ANALYZE" | "ANALYSE")) {
            return Vec::new();
        }
        start = verb;
    }
    let Some(first) = w.get(start) else { return Vec::new() };
    match first.upper.as_str() {
        "DROP" => {
            // DROP [PUBLIC | MATERIALIZED | …] TABLE [IF EXISTS] name
            const KINDS: &[&str] = &[
                "TABLE",
                "VIEW",
                "INDEX",
                "SCHEMA",
                "DATABASE",
                "SEQUENCE",
                "FUNCTION",
                "PROCEDURE",
                "TRIGGER",
                "TYPE",
                "USER",
                "ROLE",
                "TABLESPACE",
                "PACKAGE",
                "EXTENSION",
                "DOMAIN",
                "SYNONYM",
                "EVENT",
                "POLICY",
                "SERVER",
            ];
            let kind = (start + 1..w.len().min(start + 5)).find(|&i| KINDS.contains(&w[i].upper.as_str())).unwrap_or(start + 1);
            let object = w.get(kind).map(|x| x.upper.clone()).unwrap_or_default();
            let at = after(&w, kind + 1, &["CONCURRENTLY", "IF", "EXISTS"]);
            vec![danger(DangerKind::Drop, &object, name_at(&w, at))]
        }
        "TRUNCATE" => vec![danger(DangerKind::Truncate, "", name_at(&w, after(&w, start + 1, &["TABLE", "ONLY"])))],
        "DELETE" | "UPDATE" | "WITH" => {
            let mut out = Vec::new();
            for i in start..w.len() {
                let kind = match w[i].upper.as_str() {
                    "DELETE" => DangerKind::Delete,
                    "UPDATE" => DangerKind::Update,
                    _ => continue,
                };
                // the statement itself, the body of a CTE, or what follows the CTEs; not FOR UPDATE, ON DELETE, DO UPDATE
                if i != start && !matches!(w[i - 1].text, "(" | ")") {
                    continue;
                }
                let depth = w[i].depth;
                let filtered = w[i..].iter().take_while(|x| x.depth >= depth).any(|x| x.depth == depth && x.upper == "WHERE");
                if filtered {
                    continue;
                }
                let at = after(&w, i + 1, &["LOW_PRIORITY", "QUICK", "IGNORE", "FROM", "ONLY"]);
                out.push(danger(kind, "", name_at(&w, at)));
            }
            out
        }
        _ => Vec::new(),
    }
}

/// A cheap query for the number of rows in the danger's table: the engine's own statistics, so that it is instant on
/// huge tables too; SQLite has none and DuckDB is quick, there the rows are counted. `None` when it isn't about a table. The query yields
/// NULL, a negative number or no row when the engine doesn't know.
pub fn row_estimate_query(d: &Danger, engine: Engine) -> Option<String> {
    if !d.hits_table() || d.target.is_empty() {
        return None;
    }
    let lit = |s: &str| format!("'{}'", s.replace('\'', "''"));
    let parts = split_name(&d.target);
    let (table, schema) = (parts.last()?, parts.len().checked_sub(2).map(|i| &parts[i]));
    Some(match engine {
        Engine::Sqlite | Engine::DuckDb => format!("SELECT count(*) FROM {}", d.target),
        Engine::Postgres => format!("SELECT reltuples::bigint FROM pg_catalog.pg_class WHERE oid = to_regclass({})", lit(&d.target)),
        // backslashes escape in MySQL strings
        Engine::MySql | Engine::MariaDb => format!(
            "SELECT table_rows FROM information_schema.tables WHERE table_schema = {} AND table_name = {}",
            schema.map_or("database()".into(), |s| lit(&s.0.replace('\\', "\\\\"))),
            lit(&table.0.replace('\\', "\\\\"))
        ),
        Engine::Oracle => {
            let stored = |(name, quoted): &(String, bool)| lit(&if *quoted { name.clone() } else { name.to_uppercase() });
            format!(
                "SELECT num_rows FROM all_tables WHERE owner = {} AND table_name = {}",
                schema.map_or("SYS_CONTEXT('USERENV','CURRENT_SCHEMA')".into(), stored),
                stored(table)
            )
        }
        Engine::SqlServer => {
            format!("SELECT SUM(rows) FROM sys.partitions WHERE index_id IN (0, 1) AND object_id = OBJECT_ID(N{})", lit(&d.target))
        }
        Engine::ClickHouse => return None,
    })
}

/// The parts of a dotted name without their quotes, and whether each was quoted.
fn split_name(name: &str) -> Vec<(String, bool)> {
    tokenize(name)
        .into_iter()
        .filter(|t| !matches!(t.kind, TokenKind::Operator | TokenKind::Whitespace | TokenKind::Comment))
        .map(|t| {
            let text = &name[t.range];
            match (t.kind, text.chars().next()) {
                (TokenKind::QuotedIdent, Some(q)) if text.len() >= 2 => {
                    (text[1..text.len() - 1].replace(&format!("{q}{q}"), &q.to_string()), true)
                }
                _ => (text.to_string(), false),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_dangers_inside_tsql_batches() {
        let found = |sql: &str| dangers(sql, Engine::SqlServer).into_iter().map(|d| (d.kind, d.target, d.sql)).collect::<Vec<_>>();
        let sql = "DECLARE @a int = 1\nDELETE FROM [order details]\nSELECT * FROM t WHERE a = @a; UPDATE t SET a = CASE WHEN b = 1 THEN 2 ELSE 3 END WHERE c = 1";
        assert_eq!(found(sql), [(DangerKind::Delete, "\"order details\"".into(), "DELETE FROM [order details]".into())]);
        assert_eq!(found("IF EXISTS (SELECT 1 FROM t WHERE a = 1) BEGIN DROP TABLE dbo.[t]; TRUNCATE TABLE u END").len(), 2);
        for harmless in [
            "MERGE t USING s ON t.a = s.a WHEN MATCHED THEN DELETE;",
            "CREATE PROC p AS DELETE FROM t",
            "EXPLAIN DELETE FROM t",
            "UPDATE STATISTICS t",
            "SELECT [delete] FROM t",
            "GRANT SELECT, DELETE ON t TO u",
            "WITH a AS (SELECT * FROM t) DELETE FROM a WHERE b = 1",
        ] {
            assert_eq!(found(harmless), [], "{harmless}");
        }
        assert_eq!(found("ALTER TABLE t DROP COLUMN a"), []);
        let d = &dangers("DELETE FROM dbo.[it's]", Engine::SqlServer)[0];
        assert!(row_estimate_query(d, Engine::SqlServer).unwrap().ends_with("OBJECT_ID(N'dbo.\"it''s\"')"));
    }

    fn found(sql: &str) -> Vec<(DangerKind, String)> {
        dangers(sql, Engine::Postgres).into_iter().map(|d| (d.kind, d.target)).collect()
    }

    #[test]
    fn finds_statements_that_hit_every_row() {
        use DangerKind::*;
        assert_eq!(found("delete from orders"), [(Delete, "orders".into())]);
        assert_eq!(found("/* x */ UPDATE ONLY public.\"Orders\" SET a = 1;"), [(Update, "public.\"Orders\"".into())]);
        assert_eq!(found("TRUNCATE TABLE a.b"), [(Truncate, "a.b".into())]);
        assert_eq!(found("drop table if exists t cascade"), [(Drop, "t".into())]);
        assert_eq!(found("DROP MATERIALIZED VIEW v"), [(Drop, "v".into())]);
        // a WHERE that belongs to a subquery doesn't protect the statement
        assert_eq!(found("update t set a = (select max(b) from u where u.id = 1)"), [(Update, "t".into())]);
        // several statements in one selection
        assert_eq!(found("select 1; delete from t; drop schema s"), [(Delete, "t".into()), (Drop, "s".into())]);
        // data-changing CTEs, and a statement behind harmless CTEs
        assert_eq!(found("with d as (delete from t returning *) select * from d where id = 1"), [(Delete, "t".into())]);
        assert_eq!(found("with x as (select 1 where true) delete from t"), [(Delete, "t".into())]);
        assert_eq!(found("explain (analyze, buffers) delete from t"), [(Delete, "t".into())]);
    }

    #[test]
    fn leaves_ordinary_statements_alone() {
        for sql in [
            "select * from t",
            "delete from t where id = 1",
            "update t set a = 1 where id in (select id from u)",
            "with d as (delete from t where id = 1 returning *) select * from d",
            "with x as (select 1) select * from t for update",
            "insert into t values (1) on conflict (id) do update set a = 1",
            "create table t (id int references u on delete cascade)",
            "select 'drop table t'",
            "-- drop table t",
            "explain delete from t",
            "insert into log values ('delete from t')",
            "",
        ] {
            assert_eq!(found(sql), [], "{sql}");
        }
    }

    #[test]
    fn estimates_use_each_engines_statistics() {
        let q = |sql: &str, e| row_estimate_query(&dangers(sql, e)[0], e);
        assert_eq!(q("delete from \"a b\"", Engine::Sqlite).unwrap(), "SELECT count(*) FROM \"a b\"");
        assert!(q("delete from s.\"O'x\"", Engine::Postgres).unwrap().ends_with("to_regclass('s.\"O''x\"')"));
        let my = q("truncate `my``db`.t", Engine::MySql).unwrap();
        assert!(my.contains("table_schema = 'my`db' AND table_name = 't'"), "{my}");
        assert!(q("delete from t", Engine::MariaDb).unwrap().contains("table_schema = database()"));
        assert!(q("delete from hr.emp", Engine::Oracle).unwrap().contains("owner = 'HR' AND table_name = 'EMP'"));
        assert_eq!(q("drop view v", Engine::Postgres), None);
    }
}
