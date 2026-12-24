//! Compares two schemas, or the rows of two tables, and writes the SQL that makes the target like the source.
//! Nothing here runs that SQL.

use std::collections::HashMap;

use crate::connection::Engine;
use crate::driver::{ColumnInfo, ForeignKey, IndexInfo, TableInfo};
use crate::edit::column_literal;
use crate::result::{QueryResult, Value};

/// One difference between two schemas.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub table: String,
    /// "Add column email", "Drop table orders", …
    pub what: String,
    /// Statements that remove the difference; empty when it takes work by hand, which `what` then says.
    pub sql: Vec<String>,
    /// Running it can lose data or fail because of existing rows.
    pub risky: bool,
    /// Drops a table or a column.
    pub destroys: bool,
}

/// One side of a comparison.
pub struct Side<'a> {
    pub schema: Option<&'a str>,
    pub tables: &'a [(String, TableInfo)],
}

struct Writer<'a> {
    engine: Engine,
    source: &'a Side<'a>,
    target: &'a Side<'a>,
    out: Vec<Change>,
}

/// Everything that has to change in `target` to make it like `source`, in an order that respects foreign keys. CHECK
/// rules, comments, triggers and storage options aren't compared.
pub fn schemas(source: &Side, target: &Side, engine: Engine) -> Vec<Change> {
    let mut w = Writer { engine, source, target, out: Vec::new() };
    let find = |side: &Side, name: &str| side.tables.iter().position(|(n, _)| n == name);
    // keys go first: they would keep columns and tables from being changed
    for (name, new) in source.tables {
        if let Some(i) = find(target, name) {
            w.drop_keys(name, new, &target.tables[i].1);
        }
    }
    let mut dropped: Vec<&(String, TableInfo)> = target.tables.iter().filter(|(n, _)| find(source, n).is_none()).collect();
    // a table goes before the tables it refers to
    sort_by_keys(&mut dropped);
    for (name, _) in dropped.into_iter().rev() {
        let sql = format!("DROP TABLE {}", w.name(name));
        w.push(name, format!("Drop table {name}"), vec![sql], true);
    }
    let mut created: Vec<&(String, TableInfo)> = source.tables.iter().filter(|(n, _)| find(target, n).is_none()).collect();
    sort_by_keys(&mut created);
    for (name, info) in created {
        let sql = w.moved(&info.ddl);
        w.push(name, format!("Create table {name}"), vec![sql], false);
    }
    for (name, new) in source.tables {
        if let Some(i) = find(target, name) {
            let old = &target.tables[i].1;
            w.columns(name, new, old);
            w.indexes(name, new, old);
            w.add_keys(name, new, old);
        }
    }
    w.out
}

/// Tables that others refer to come first. Tables that refer to each other keep their order.
fn sort_by_keys(tables: &mut Vec<&(String, TableInfo)>) {
    let mut left = std::mem::take(tables);
    while !left.is_empty() {
        let free = left.iter().position(|(name, info)| {
            info.foreign_keys.iter().all(|k| k.ref_table == *name || !left.iter().any(|(other, _)| *other == k.ref_table))
        });
        tables.push(left.remove(free.unwrap_or(0)));
    }
}

fn same_type(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

fn is_mysql(engine: Engine) -> bool {
    matches!(engine, Engine::MySql | Engine::MariaDb)
}

/// The line of a CREATE TABLE statement that starts with `start`, without its comma.
fn ddl_line<'a>(ddl: &'a str, start: &str) -> Option<&'a str> {
    ddl.lines().map(str::trim).find(|l| l.starts_with(start) && l[start.len()..].starts_with(' ')).map(|l| l.trim_end_matches(','))
}

impl Writer<'_> {
    fn push(&mut self, table: &str, what: String, sql: Vec<String>, risky: bool) {
        let mut sql = sql;
        // PostgreSQL's serial columns take their numbers from a sequence that the target may not have
        if self.engine == Engine::Postgres {
            let names: Vec<String> =
                sql.iter().flat_map(|s| s.split("nextval('").skip(1)).filter_map(|s| s.split('\'').next()).map(String::from).collect();
            for n in names.into_iter().rev() {
                sql.insert(0, format!("CREATE SEQUENCE IF NOT EXISTS {n}"));
            }
        }
        let destroys = what.starts_with("Drop table") || what.starts_with("Drop column");
        self.out.push(Change { table: table.into(), what, sql, risky, destroys });
    }

    fn quote(&self, name: &str) -> String {
        self.engine.quote_ident(name)
    }

    fn list(&self, names: &[String]) -> String {
        names.iter().map(|n| self.quote(n)).collect::<Vec<_>>().join(", ")
    }

    /// The table's name in the target schema.
    fn name(&self, table: &str) -> String {
        match self.target.schema {
            Some(s) => format!("{}.{}", self.quote(s), self.quote(table)),
            None => self.quote(table),
        }
    }

    /// DDL of the source, pointed at the target schema.
    fn moved(&self, ddl: &str) -> String {
        let ddl = ddl.trim().trim_end_matches(';');
        match (self.source.schema, self.target.schema) {
            (Some(from), Some(to)) if from != to => {
                let bare = |s: &str| s.chars().all(|c| c.is_ascii_lowercase() || c == '_');
                let ddl = ddl.replace(&format!("{}.", self.quote(from)), &format!("{}.", self.quote(to)));
                // PostgreSQL leaves names unquoted in what it writes itself
                if self.engine == Engine::Postgres && bare(from) {
                    let to = self.quote(to);
                    ddl.replace(&format!(" {from}."), &format!(" {to}.")).replace(&format!("'{from}."), &format!("'{to}."))
                } else {
                    ddl
                }
            }
            _ => ddl.to_string(),
        }
    }

    fn definition(&self, c: &ColumnInfo, info: &TableInfo) -> String {
        // the server's own line also has AUTO_INCREMENT or IDENTITY, quoted defaults, collation and comment
        if (is_mysql(self.engine) || self.engine == Engine::SqlServer)
            && let Some(line) = ddl_line(&info.ddl, &self.quote(&c.name))
        {
            return line.to_string();
        }
        let mut s = format!("{} {}", self.quote(&c.name), c.type_name);
        if !c.default.is_empty() {
            s.push_str(&format!(" DEFAULT {}", self.moved(&c.default)));
        }
        if !c.nullable && self.engine != Engine::ClickHouse {
            s.push_str(" NOT NULL");
        }
        s.trim_end().to_string()
    }

    /// SQL Server keeps a column's default as a constraint, which has to go first.
    fn drop_default(&self, table: &str, column: &str, old: &TableInfo) -> Option<String> {
        if self.engine != Engine::SqlServer {
            return None;
        }
        let line = ddl_line(&old.ddl, &self.quote(column))?;
        let (_, name) = line.split_once(" CONSTRAINT ")?;
        let (name, _) = name.split_once(" DEFAULT ")?;
        Some(format!("ALTER TABLE {} DROP CONSTRAINT {name}", self.name(table)))
    }

    /// Said of changes the engine has no statement for.
    fn by_hand(&self) -> &'static str {
        match self.engine {
            Engine::Sqlite => " (SQLite can't do this: recreate the table)",
            Engine::DuckDb => " (DuckDB can't do this: recreate the table)",
            _ => " (change it by hand)",
        }
    }

    fn columns(&mut self, table: &str, new: &TableInfo, old: &TableInfo) {
        let at = self.name(table);
        for c in &new.columns {
            let Some(o) = old.columns.iter().find(|o| o.name == c.name) else {
                let add = if matches!(self.engine, Engine::Oracle | Engine::SqlServer) { "ADD" } else { "ADD COLUMN" };
                let mut sql = vec![format!("ALTER TABLE {at} {add} {}", self.definition(c, new))];
                if self.engine == Engine::DuckDb && !c.nullable {
                    // rules can't be part of ADD COLUMN there
                    sql[0] = sql[0].trim_end_matches(" NOT NULL").to_string();
                    sql.push(format!("ALTER TABLE {at} ALTER COLUMN {} SET NOT NULL", self.quote(&c.name)));
                }
                // existing rows would have no value
                let risky = !c.nullable && c.default.is_empty() && self.engine != Engine::ClickHouse;
                self.push(table, format!("Add column {} {}", c.name, c.type_name), sql, risky);
                continue;
            };
            let retyped = !same_type(&c.type_name, &o.type_name);
            let mut parts = Vec::new();
            if retyped {
                parts.push(format!("type {} → {}", o.type_name, c.type_name));
            }
            if c.nullable != o.nullable && !(retyped && self.engine == Engine::ClickHouse) {
                parts.push(if c.nullable { "allow NULL".into() } else { "NOT NULL".into() });
            }
            if self.moved(&c.default) != o.default {
                parts.push(if c.default.is_empty() { "no default".into() } else { format!("default {}", c.default) });
            }
            if parts.is_empty() {
                continue;
            }
            let what = format!("Change column {}: {}", c.name, parts.join(", "));
            let q = self.quote(&c.name);
            let sql = match self.engine {
                Engine::Postgres | Engine::DuckDb => {
                    let mut sql = Vec::new();
                    let mut alter = |s: String| sql.push(format!("ALTER TABLE {at} ALTER COLUMN {q} {s}"));
                    let new_default = self.moved(&c.default) != o.default;
                    // the old default may not fit the new type
                    if !o.default.is_empty() && (retyped || (new_default && c.default.is_empty())) {
                        alter("DROP DEFAULT".into());
                    }
                    if retyped {
                        alter(format!("TYPE {} USING {q}::{}", c.type_name, c.type_name));
                    }
                    if !c.default.is_empty() && (retyped || new_default) {
                        alter(format!("SET DEFAULT {}", self.moved(&c.default)));
                    }
                    if c.nullable != o.nullable {
                        alter(if c.nullable { "DROP NOT NULL" } else { "SET NOT NULL" }.into());
                    }
                    sql
                }
                Engine::Oracle => {
                    let mut s = q.clone();
                    if retyped {
                        s.push_str(&format!(" {}", c.type_name));
                    }
                    if c.default != o.default {
                        s.push_str(&format!(" DEFAULT {}", if c.default.is_empty() { "NULL" } else { &c.default }));
                    }
                    // Oracle refuses to repeat what a column already is
                    if c.nullable != o.nullable {
                        s.push_str(if c.nullable { " NULL" } else { " NOT NULL" });
                    }
                    vec![format!("ALTER TABLE {at} MODIFY ({s})")]
                }
                Engine::MySql | Engine::MariaDb | Engine::ClickHouse => {
                    vec![format!("ALTER TABLE {at} MODIFY COLUMN {}", self.definition(c, new))]
                }
                // a computed column can't become a plain one, nor the other way round
                Engine::SqlServer if !c.default.starts_with("AS (") && !o.default.starts_with("AS (") => {
                    let mut sql = Vec::new();
                    let altered = retyped || c.nullable != o.nullable;
                    let new_default = self.moved(&c.default) != o.default;
                    // a column with a default can't be altered
                    if !o.default.is_empty() && (altered || new_default) {
                        sql.extend(self.drop_default(table, &o.name, old));
                    }
                    if altered {
                        let null = if c.nullable { "NULL" } else { "NOT NULL" };
                        sql.push(format!("ALTER TABLE {at} ALTER COLUMN {q} {} {null}", c.type_name));
                    }
                    if !c.default.is_empty() && (altered || new_default) {
                        sql.push(format!("ALTER TABLE {at} ADD DEFAULT {} FOR {q}", self.moved(&c.default)));
                    }
                    sql
                }
                _ => Vec::new(),
            };
            let what = if sql.is_empty() { format!("{what}{}", self.by_hand()) } else { what };
            self.push(table, what, sql, retyped || (!c.nullable && o.nullable));
        }
        for o in old.columns.iter().filter(|o| !new.columns.iter().any(|c| c.name == o.name)) {
            let mut sql: Vec<String> = self.drop_default(table, &o.name, old).into_iter().collect();
            sql.push(format!("ALTER TABLE {at} DROP COLUMN {}", self.quote(&o.name)));
            self.push(table, format!("Drop column {}", o.name), sql, true);
        }
        let key = |i: &TableInfo| i.columns.iter().filter(|c| c.pk).map(|c| c.name.clone()).collect::<Vec<_>>();
        let (new_key, old_key) = (key(new), key(old));
        if new_key != old_key {
            let show = |k: &[String]| if k.is_empty() { "none".to_string() } else { k.join(", ") };
            self.push(table, format!("Primary key {} → {}: change it by hand", show(&old_key), show(&new_key)), Vec::new(), true);
        }
    }

    fn indexes(&mut self, table: &str, new: &TableInfo, old: &TableInfo) {
        if self.engine == Engine::ClickHouse {
            return;
        }
        // names often differ between databases; what counts is what an index covers
        let same = |a: &IndexInfo, b: &IndexInfo| a.columns == b.columns && a.unique == b.unique;
        let own = |i: &&IndexInfo, info: &TableInfo| {
            let serves_key = is_mysql(self.engine) && info.foreign_keys.iter().any(|k| i.columns.starts_with(&k.columns));
            // indexes on expressions have no plain column list to compare
            let plain = !i.columns.is_empty() && !i.columns.iter().any(|c| c.is_empty() || c == "<expr>");
            !i.primary && plain && !serves_key
        };
        let extra: Vec<IndexInfo> =
            old.indexes.iter().filter(|o| own(o, old) && !new.indexes.iter().any(|n| same(n, o))).cloned().collect();
        let missing: Vec<IndexInfo> =
            new.indexes.iter().filter(|n| own(n, new) && !old.indexes.iter().any(|o| same(n, o))).cloned().collect();
        let at = self.name(table);
        let of_constraint = |ddl: &str, name: &str, w: &Self| ddl_line(ddl, &format!("CONSTRAINT {}", w.quote(name))).is_some();
        for i in extra {
            // SQLite and DuckDB make these for UNIQUE columns
            let automatic = i.name.starts_with("sqlite_autoindex") || self.engine == Engine::DuckDb && !old.ddl.contains(" INDEX ");
            let sql = if automatic {
                Vec::new()
            } else if is_mysql(self.engine) {
                vec![format!("ALTER TABLE {at} DROP INDEX {}", self.quote(&i.name))]
            } else if of_constraint(&old.ddl, &i.name, self) {
                vec![format!("ALTER TABLE {at} DROP CONSTRAINT {}", self.quote(&i.name))]
            } else if self.engine == Engine::SqlServer {
                vec![format!("DROP INDEX {} ON {at}", self.quote(&i.name))]
            } else {
                vec![format!("DROP INDEX {}", self.name(&i.name))]
            };
            let hint = if automatic { self.by_hand() } else { "" };
            self.push(table, format!("Drop index {} ({}){hint}", i.name, i.columns.join(", ")), sql, false);
        }
        for i in missing {
            let taken = old.indexes.iter().any(|o| o.name == i.name);
            let name = if i.name.starts_with("sqlite_") || taken { format!("ix_{table}_{}", i.columns.join("_")) } else { i.name.clone() };
            let unique = if i.unique { "UNIQUE " } else { "" };
            let sql = format!("CREATE {unique}INDEX {} ON {at} ({})", self.quote(&name), self.list(&i.columns));
            // a unique index fails if there are duplicates
            self.push(table, format!("Create {}index {name} ({})", unique.to_lowercase(), i.columns.join(", ")), vec![sql], i.unique);
        }
    }

    fn same_key(a: &ForeignKey, b: &ForeignKey) -> bool {
        a.columns == b.columns && a.ref_table == b.ref_table && a.ref_columns == b.ref_columns
    }

    fn key_label(k: &ForeignKey) -> String {
        format!("foreign key {} → {}", k.columns.join(", "), k.ref_table)
    }

    fn drop_keys(&mut self, table: &str, new: &TableInfo, old: &TableInfo) {
        for k in old.foreign_keys.iter().filter(|o| !new.foreign_keys.iter().any(|n| Self::same_key(n, o))) {
            let word = if is_mysql(self.engine) { "FOREIGN KEY" } else { "CONSTRAINT" };
            let sql = format!("ALTER TABLE {} DROP {word} {}", self.name(table), self.quote(&k.name));
            let fixed = matches!(self.engine, Engine::Sqlite | Engine::DuckDb);
            let (sql, hint) = if fixed { (Vec::new(), self.by_hand()) } else { (vec![sql], "") };
            self.push(table, format!("Drop {}{hint}", Self::key_label(k)), sql, false);
        }
    }

    fn add_keys(&mut self, table: &str, new: &TableInfo, old: &TableInfo) {
        for k in new.foreign_keys.iter().filter(|n| !old.foreign_keys.iter().any(|o| Self::same_key(n, o))) {
            // the source's own line also has ON DELETE and ON UPDATE
            let line = ddl_line(&new.ddl, &format!("CONSTRAINT {}", self.quote(&k.name))).map(|l| self.moved(l));
            let line = line.unwrap_or_else(|| {
                let (from, to) = (self.list(&k.columns), self.list(&k.ref_columns));
                format!("CONSTRAINT {} FOREIGN KEY ({from}) REFERENCES {} ({to})", self.quote(&k.name), self.name(&k.ref_table))
            });
            let sql = format!("ALTER TABLE {} ADD {line}", self.name(table));
            let fixed = matches!(self.engine, Engine::Sqlite | Engine::DuckDb);
            let (sql, hint) = if fixed { (Vec::new(), self.by_hand()) } else { (vec![sql], "") };
            self.push(table, format!("Add {}{hint}", Self::key_label(k)), sql, true);
        }
    }
}

/// The script for the chosen changes. What has to be done by hand is listed as comments.
pub fn script<'a>(changes: impl Iterator<Item = &'a Change>, title: &str) -> String {
    // a name must not be able to end the comment and start a statement
    let line = |s: &str| s.replace(['\n', '\r'], " ");
    let mut out = format!("-- {}\n-- Review before running.\n", line(title));
    for c in changes {
        out.push_str(&format!("\n-- {}: {}{}\n", line(&c.table), line(&c.what), if c.risky { " (check existing data)" } else { "" }));
        for sql in &c.sql {
            out.push_str(&format!("{sql};\n"));
        }
    }
    out
}

/// Differences between the rows of two tables.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DataDiff {
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
    pub same: usize,
    /// Makes the target's rows like the source's: deletes, then updates, then inserts.
    pub sql: Vec<String>,
}

/// Text that is equal for equal values, also where one driver returns a number and the other its text.
fn comparable(v: &Value) -> String {
    match v {
        Value::Null => "\0null".into(),
        Value::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{f:.0}"),
        Value::Bytes(b) => format!("\0bytes{b:?}"),
        v => v.to_string(),
    }
}

/// Compares rows by the columns `key`. Only columns that both sides have are compared. `table` is the quoted target.
pub fn rows(source: &QueryResult, target: &QueryResult, key: &[String], table: &str, engine: Engine) -> Result<DataDiff, String> {
    if source.truncated || target.truncated {
        return Err("One of the tables has too many rows to compare here.".into());
    }
    let position = |r: &QueryResult, name: &str| r.columns.iter().position(|c| c.name.eq_ignore_ascii_case(name));
    let shared: Vec<(usize, usize)> =
        source.columns.iter().enumerate().filter_map(|(i, c)| position(target, &c.name).map(|j| (i, j))).collect();
    let keys: Option<Vec<(usize, usize)>> = key.iter().map(|k| position(source, k).zip(position(target, k))).collect();
    let keys = keys.filter(|k| !k.is_empty()).ok_or("Both tables need the same primary key to match their rows.")?;
    let name = |j: usize| engine.quote_ident(&target.columns[j].name);
    let literal = |v: &Value, j: usize| column_literal(v, engine, &target.columns[j].type_name);
    let id = |row: &[Value], side: fn(&(usize, usize)) -> usize| keys.iter().map(|k| comparable(&row[side(k)])).collect::<Vec<_>>();

    let mut old: HashMap<Vec<String>, &Vec<Value>> = HashMap::new();
    for row in &target.rows {
        if old.insert(id(row, |k| k.1), row).is_some() {
            return Err("Several rows of the target have the same key.".into());
        }
    }
    let condition = |row: &[Value], side: fn(&(usize, usize)) -> usize| {
        let parts = keys.iter().map(|k| match &row[side(k)] {
            Value::Null => format!("{} IS NULL", name(k.1)),
            v => format!("{} = {}", name(k.1), literal(v, k.1)),
        });
        parts.collect::<Vec<_>>().join(" AND ")
    };
    let mut diff = DataDiff::default();
    let (mut updates, mut inserts) = (Vec::new(), Vec::new());
    let mut met: HashMap<Vec<String>, ()> = HashMap::new();
    for row in &source.rows {
        let key = id(row, |k| k.0);
        if met.insert(key.clone(), ()).is_some() {
            return Err("Several rows of the source have the same key.".into());
        }
        match old.remove(&key) {
            None => {
                let columns = shared.iter().map(|s| name(s.1)).collect::<Vec<_>>().join(", ");
                let values = shared.iter().map(|s| literal(&row[s.0], s.1)).collect::<Vec<_>>().join(", ");
                inserts.push(format!("INSERT INTO {table} ({columns}) VALUES ({values})"));
                diff.added += 1;
            }
            Some(o) => {
                let differs = shared.iter().filter(|s| comparable(&row[s.0]) != comparable(&o[s.1]));
                let set: Vec<String> = differs.map(|s| format!("{} = {}", name(s.1), literal(&row[s.0], s.1))).collect();
                if set.is_empty() {
                    diff.same += 1;
                } else {
                    updates.push(format!("UPDATE {table} SET {} WHERE {}", set.join(", "), condition(row, |k| k.0)));
                    diff.changed += 1;
                }
            }
        }
    }
    // in the target's order, so that the same comparison always writes the same script
    for row in target.rows.iter().filter(|r| old.contains_key(&id(r, |k| k.1))) {
        diff.sql.push(format!("DELETE FROM {table} WHERE {}", condition(row, |k| k.1)));
        diff.removed += 1;
    }
    diff.sql.append(&mut updates);
    diff.sql.append(&mut inserts);
    Ok(diff)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::Column;

    fn col(name: &str, type_name: &str, nullable: bool, default: &str, pk: bool) -> ColumnInfo {
        ColumnInfo { name: name.into(), type_name: type_name.into(), nullable, default: default.into(), pk }
    }

    fn index(name: &str, column: &str, unique: bool) -> IndexInfo {
        IndexInfo { name: name.into(), columns: vec![column.into()], unique, primary: false }
    }

    fn key(name: &str, column: &str, to: &str) -> ForeignKey {
        ForeignKey {
            name: name.into(),
            columns: vec![column.into()],
            ref_table: to.into(),
            ref_columns: vec!["id".into()],
            ..Default::default()
        }
    }

    fn all(source: &[(String, TableInfo)], target: &[(String, TableInfo)], engine: Engine) -> Vec<String> {
        let (a, b) = (Side { schema: Some("dev"), tables: source }, Side { schema: Some("live"), tables: target });
        schemas(&a, &b, engine).into_iter().flat_map(|c| c.sql).collect()
    }

    #[test]
    fn sql_server_changes() {
        let new = TableInfo {
            columns: vec![col("a", "bigint", false, "((1))", false), col("n", "int", false, "", false)],
            ddl: "CREATE TABLE \"dev\".\"t\" (\n    \"n\" int IDENTITY(1,1) NOT NULL\n);".into(),
            ..Default::default()
        };
        let old = TableInfo {
            columns: vec![col("a", "int", false, "((1))", false), col("b", "bit", false, "((0))", false)],
            indexes: vec![index("ix", "a", false)],
            ddl: "CREATE TABLE \"live\".\"t\" (\n    \"a\" int CONSTRAINT \"DF_a\" DEFAULT ((1)) NOT NULL,\n    \"b\" bit CONSTRAINT \"DF_b\" DEFAULT ((0)) NOT NULL\n);".into(),
            ..Default::default()
        };
        assert_eq!(
            all(&[("t".into(), new)], &[("t".into(), old)], Engine::SqlServer),
            [
                "ALTER TABLE \"live\".\"t\" DROP CONSTRAINT \"DF_a\"",
                "ALTER TABLE \"live\".\"t\" ALTER COLUMN \"a\" bigint NOT NULL",
                "ALTER TABLE \"live\".\"t\" ADD DEFAULT ((1)) FOR \"a\"",
                "ALTER TABLE \"live\".\"t\" ADD \"n\" int IDENTITY(1,1) NOT NULL",
                "ALTER TABLE \"live\".\"t\" DROP CONSTRAINT \"DF_b\"",
                "ALTER TABLE \"live\".\"t\" DROP COLUMN \"b\"",
                "DROP INDEX \"ix\" ON \"live\".\"t\"",
            ]
        );
    }

    #[test]
    fn postgres_changes() {
        let new = TableInfo {
            columns: vec![
                col("id", "integer", false, "", true),
                col("total", "bigint", false, "0", false),
                col("note", "text", true, "", false),
            ],
            indexes: vec![index("a", "total", false)],
            foreign_keys: vec![key("fk", "id", "p")],
            ddl: "CREATE TABLE \"dev\".\"t\" (\n    CONSTRAINT \"fk\" FOREIGN KEY (id) REFERENCES dev.p(id) ON DELETE CASCADE\n);".into(),
        };
        let old = TableInfo {
            columns: vec![
                col("id", "integer", false, "", true),
                col("total", "integer", true, "1", false),
                col("gone", "text", true, "", false),
            ],
            indexes: vec![index("b", "gone", false), index("u", "gone", true)],
            ddl: "CREATE TABLE x (\n    CONSTRAINT \"u\" UNIQUE (gone)\n);".into(),
            ..Default::default()
        };
        let extra = ("z".to_string(), TableInfo { ddl: "CREATE TABLE \"dev\".\"z\" (id integer);".into(), ..Default::default() });
        assert_eq!(
            all(&[("t".into(), new.clone()), extra.clone()], &[("t".into(), old)], Engine::Postgres),
            [
                "CREATE TABLE \"live\".\"z\" (id integer)",
                "ALTER TABLE \"live\".\"t\" ALTER COLUMN \"total\" DROP DEFAULT",
                "ALTER TABLE \"live\".\"t\" ALTER COLUMN \"total\" TYPE bigint USING \"total\"::bigint",
                "ALTER TABLE \"live\".\"t\" ALTER COLUMN \"total\" SET DEFAULT 0",
                "ALTER TABLE \"live\".\"t\" ALTER COLUMN \"total\" SET NOT NULL",
                "ALTER TABLE \"live\".\"t\" ADD COLUMN \"note\" text",
                "ALTER TABLE \"live\".\"t\" DROP COLUMN \"gone\"",
                "DROP INDEX \"live\".\"b\"",
                "ALTER TABLE \"live\".\"t\" DROP CONSTRAINT \"u\"",
                "CREATE INDEX \"a\" ON \"live\".\"t\" (\"total\")",
                "ALTER TABLE \"live\".\"t\" ADD CONSTRAINT \"fk\" FOREIGN KEY (id) REFERENCES \"live\".p(id) ON DELETE CASCADE",
            ]
        );
        assert!(all(&[("t".into(), new.clone())], &[("t".into(), new)], Engine::Postgres).is_empty());
        assert_eq!(all(&[], &[extra], Engine::Postgres), ["DROP TABLE \"live\".\"z\""]);
    }

    #[test]
    fn postgres_sequences_come_first() {
        let c = col("id", "integer", false, "nextval('dev.t_id_seq'::regclass)", true);
        let new = [("t".to_string(), TableInfo { columns: vec![c], ..Default::default() })];
        assert_eq!(
            all(&new, &[("t".into(), TableInfo::default())], Engine::Postgres),
            [
                "CREATE SEQUENCE IF NOT EXISTS \"live\".t_id_seq",
                "ALTER TABLE \"live\".\"t\" ADD COLUMN \"id\" integer DEFAULT nextval('\"live\".t_id_seq'::regclass) NOT NULL",
            ]
        );
    }

    #[test]
    fn mysql_uses_the_servers_own_definition() {
        let table = |columns, ddl: &str| [("t".to_string(), TableInfo { columns, ddl: ddl.into(), ..Default::default() })];
        let new = table(
            vec![col("id", "int", false, "", true), col("s", "varchar(9)", false, "x", false)],
            "CREATE TABLE `t` (\n  `id` int NOT NULL AUTO_INCREMENT,\n  `s` varchar(9) NOT NULL DEFAULT 'x' COMMENT 'why',\n  PRIMARY KEY (`id`)\n)",
        );
        let old = table(vec![col("id", "int", false, "", true), col("s", "varchar(5)", false, "x", false)], "");
        let change = "`s` varchar(9) NOT NULL DEFAULT 'x' COMMENT 'why'";
        assert_eq!(all(&new, &old, Engine::MySql), [format!("ALTER TABLE `live`.`t` MODIFY COLUMN {change}")]);
        let old = table(vec![col("id", "int", false, "", true)], "");
        assert_eq!(all(&new, &old, Engine::MySql), [format!("ALTER TABLE `live`.`t` ADD COLUMN {change}")]);
    }

    #[test]
    fn creates_and_drops_in_key_order() {
        let t = |name: &str, to: Option<&str>| {
            let foreign_keys = to.map(|to| key("k", "x", to)).into_iter().collect();
            (name.to_string(), TableInfo { ddl: format!("CREATE TABLE {name} (x)"), foreign_keys, ..Default::default() })
        };
        let tables = [t("a", Some("b")), t("b", Some("c")), t("c", None)];
        assert_eq!(all(&tables, &[], Engine::Sqlite), ["CREATE TABLE c (x)", "CREATE TABLE b (x)", "CREATE TABLE a (x)"]);
        assert_eq!(
            all(&[], &tables, Engine::Sqlite),
            ["DROP TABLE \"live\".\"a\"", "DROP TABLE \"live\".\"b\"", "DROP TABLE \"live\".\"c\""]
        );
    }

    #[test]
    fn a_name_cannot_leave_its_comment() {
        let c =
            Change { table: "t\nDROP TABLE x;".into(), what: "Create".into(), sql: vec!["SELECT 1".into()], risky: false, destroys: false };
        assert!(script([&c].into_iter(), "a → b").lines().all(|l| l.is_empty() || l.starts_with("--") || l == "SELECT 1;"));
    }

    #[test]
    fn compares_rows_by_key() {
        let result = |columns: &[&str], rows: Vec<Vec<Value>>| QueryResult {
            columns: columns.iter().map(|c| Column { name: c.to_string(), type_name: String::new() }).collect(),
            rows,
            ..Default::default()
        };
        let t = |s: &str| Value::Text(s.into());
        let a =
            result(&["id", "name"], vec![vec![Value::Int(1), t("a")], vec![Value::Int(2), t("it's")], vec![Value::Int(3), Value::Null]]);
        // another order, a column more, and a number as text
        let b = result(
            &["name", "extra", "id"],
            vec![vec![t("a"), Value::Null, t("1")], vec![t("b"), Value::Null, t("2")], vec![t("x"), Value::Null, t("9")]],
        );
        let d = rows(&a, &b, &["id".into()], "\"t\"", Engine::Postgres).unwrap();
        assert_eq!((d.same, d.changed, d.added, d.removed), (1, 1, 1, 1));
        assert_eq!(
            d.sql,
            [
                "DELETE FROM \"t\" WHERE \"id\" = '9'",
                "UPDATE \"t\" SET \"name\" = 'it''s' WHERE \"id\" = 2",
                "INSERT INTO \"t\" (\"id\", \"name\") VALUES (3, NULL)",
            ]
        );
        assert!(rows(&a, &b, &[], "t", Engine::Postgres).is_err());
        let cut = QueryResult { truncated: true, ..a.clone() };
        assert!(rows(&cut, &b, &["id".into()], "t", Engine::Postgres).is_err());
    }
}
