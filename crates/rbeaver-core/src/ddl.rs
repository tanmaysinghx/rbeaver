//! Structure changes made by hand (in the ER diagram) → statements for each engine.

use crate::connection::Engine;
use crate::driver::ForeignKey;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct NewColumn {
    pub name: String,
    pub type_name: String,
    pub nullable: bool,
    pub pk: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    CreateTable { table: String, columns: Vec<NewColumn> },
    DropTable(String),
    AddColumn { table: String, column: NewColumn },
    DropColumn { table: String, column: String },
    AddKey(ForeignKey),
    DropKey { table: String, name: String },
}

impl Change {
    /// The table that is changed.
    pub fn table(&self) -> &str {
        match self {
            Change::CreateTable { table, .. } | Change::AddColumn { table, .. } => table,
            Change::DropColumn { table, .. } | Change::DropKey { table, .. } | Change::DropTable(table) => table,
            Change::AddKey(k) => &k.table,
        }
    }
}

/// Column types offered when creating a column; any other can be typed.
pub fn common_types(engine: Engine) -> &'static [&'static str] {
    match engine {
        Engine::Postgres => {
            &["integer", "bigint", "numeric(10,2)", "text", "varchar(100)", "boolean", "date", "timestamptz", "uuid", "jsonb", "bytea"]
        }
        Engine::MySql | Engine::MariaDb => {
            &["int", "bigint", "decimal(10,2)", "varchar(100)", "text", "boolean", "date", "datetime", "json", "blob"]
        }
        Engine::Sqlite => &["integer", "real", "text", "blob", "numeric"],
        Engine::DuckDb => &["INTEGER", "BIGINT", "DECIMAL(10,2)", "DOUBLE", "VARCHAR", "BOOLEAN", "DATE", "TIMESTAMP", "UUID", "BLOB"],
        Engine::Oracle => &["NUMBER(10)", "NUMBER(10,2)", "VARCHAR2(100)", "CLOB", "DATE", "TIMESTAMP", "BLOB"],
        Engine::SqlServer => {
            &["int", "bigint", "decimal(10,2)", "nvarchar(100)", "nvarchar(max)", "bit", "date", "datetime2", "uniqueidentifier"]
        }
        Engine::ClickHouse => &["Int32", "Int64", "UInt64", "Decimal(10,2)", "Float64", "String", "Date", "DateTime", "UUID"],
    }
}

/// Whether the engine has foreign keys at all.
pub fn has_foreign_keys(engine: Engine) -> bool {
    engine != Engine::ClickHouse
}

/// Add `change` to the pending ones. A table or column that isn't in the database yet is changed where it was made, so
/// nothing is created only to be altered or dropped.
pub fn add(pending: &mut Vec<Change>, change: Change) {
    let new_table = |pending: &mut Vec<Change>, name: &str| -> Option<usize> {
        pending.iter().position(|c| matches!(c, Change::CreateTable { table, .. } if table == name))
    };
    match &change {
        Change::DropTable(name) => {
            let was_new = new_table(pending, name).is_some();
            pending.retain(|c| c.table() != name && !matches!(c, Change::AddKey(k) if k.ref_table == *name));
            if was_new {
                return;
            }
        }
        Change::AddColumn { table, column } => {
            if let Some(i) = new_table(pending, table)
                && let Change::CreateTable { columns, .. } = &mut pending[i]
            {
                columns.push(column.clone());
                return;
            }
        }
        Change::DropColumn { table, column } => {
            pending.retain(|c| {
                !matches!(c, Change::AddKey(k) if (k.table == *table && k.columns.contains(column))
                    || (k.ref_table == *table && k.ref_columns.contains(column)))
            });
            if let Some(i) = new_table(pending, table)
                && let Change::CreateTable { columns, .. } = &mut pending[i]
            {
                columns.retain(|c| c.name != *column);
                return;
            }
            let before = pending.len();
            pending.retain(|c| !matches!(c, Change::AddColumn { table: t, column: c } if t == table && c.name == *column));
            if pending.len() < before {
                return;
            }
        }
        Change::DropKey { table, name } => {
            let before = pending.len();
            pending.retain(|c| !matches!(c, Change::AddKey(k) if k.table == *table && k.name == *name));
            if pending.len() < before {
                return;
            }
        }
        Change::CreateTable { .. } | Change::AddKey(_) => {}
    }
    pending.push(change);
}

/// Whether keys can only be given when a table is created.
pub fn keys_with_table(engine: Engine) -> bool {
    matches!(engine, Engine::Sqlite | Engine::DuckDb)
}

/// The script for `changes`, in an order that works whatever order they were made in. `Err` is a change the engine has no
/// statement for, described for a comment.
pub fn statements(changes: &[Change], engine: Engine, schema: Option<&str>) -> Vec<Result<String, String>> {
    let quote = |n: &str| engine.quote_ident(n);
    let name = |t: &str| match schema {
        Some(s) => format!("{}.{}", quote(s), quote(t)),
        None => quote(t),
    };
    let list = |names: &[String]| names.iter().map(|n| quote(n)).collect::<Vec<_>>().join(", ");
    let column = |c: &NewColumn| match engine {
        Engine::ClickHouse if c.nullable && !c.pk => format!("{} Nullable({})", quote(&c.name), c.type_name),
        Engine::ClickHouse => format!("{} {}", quote(&c.name), c.type_name),
        _ => format!("{} {}{}", quote(&c.name), c.type_name, if c.nullable && !c.pk { "" } else { " NOT NULL" }),
    };
    // SQLite and DuckDB want the other table without its schema
    let key = |k: &ForeignKey| {
        let to = if keys_with_table(engine) { quote(&k.ref_table) } else { name(&k.ref_table) };
        let rule = format!("FOREIGN KEY ({}) REFERENCES {to} ({})", list(&k.columns), list(&k.ref_columns));
        if k.name.is_empty() { rule } else { format!("CONSTRAINT {} {rule}", quote(&k.name)) }
    };
    let is_new = |t: &str| changes.iter().any(|c| matches!(c, Change::CreateTable { table, .. } if table == t));
    let dropped = |t: &str| changes.iter().any(|c| matches!(c, Change::DropTable(table) if table == t));
    let mut out = Vec::new();

    for c in changes {
        if let Change::DropKey { table, name: k } = c
            && !dropped(table)
        {
            out.push(match engine {
                Engine::Sqlite | Engine::DuckDb => {
                    Err(format!("{table}: {} can't drop foreign key {k}; recreate the table without it", engine.label()))
                }
                Engine::MySql | Engine::MariaDb => Ok(format!("ALTER TABLE {} DROP FOREIGN KEY {}", name(table), quote(k))),
                _ => Ok(format!("ALTER TABLE {} DROP CONSTRAINT {}", name(table), quote(k))),
            });
        }
    }
    // tables that others point to first, where the keys are part of the tables
    let mut waiting: Vec<(&String, &Vec<NewColumn>)> =
        changes.iter().filter_map(|c| if let Change::CreateTable { table, columns } = c { Some((table, columns)) } else { None }).collect();
    let needs = |t: &str, others: &[(&String, &Vec<NewColumn>)]| {
        keys_with_table(engine)
            && changes.iter().any(
                |c| matches!(c, Change::AddKey(k) if k.table == t && k.ref_table != t && others.iter().any(|(o, _)| **o == k.ref_table)),
            )
    };
    while !waiting.is_empty() {
        // tables in a circle come in the order they were made
        let next = (0..waiting.len()).find(|&i| !needs(waiting[i].0, &waiting)).unwrap_or(0);
        let (table, columns) = waiting.remove(next);
        let mut lines: Vec<String> = columns.iter().map(column).collect();
        let pk: Vec<String> = columns.iter().filter(|c| c.pk).map(|c| c.name.clone()).collect();
        if !pk.is_empty() && engine != Engine::ClickHouse {
            lines.push(format!("PRIMARY KEY ({})", list(&pk)));
        }
        if keys_with_table(engine) {
            lines.extend(
                changes
                    .iter()
                    .filter_map(|c| if let Change::AddKey(k) = c { Some(k) } else { None })
                    .filter(|k| k.table == *table)
                    .map(key),
            );
        }
        let mut sql = format!("CREATE TABLE {} (\n    {}\n)", name(table), lines.join(",\n    "));
        if engine == Engine::ClickHouse {
            sql.push_str(&format!(
                "\nENGINE = MergeTree ORDER BY {}",
                if pk.is_empty() { "tuple()".into() } else { format!("({})", list(&pk)) }
            ));
        }
        out.push(Ok(sql));
    }
    for c in changes {
        if let Change::AddColumn { table, column: col } = c
            && !dropped(table)
        {
            let at = name(table);
            match engine {
                Engine::Oracle => out.push(Ok(format!("ALTER TABLE {at} ADD ({})", column(col)))),
                Engine::SqlServer => out.push(Ok(format!("ALTER TABLE {at} ADD {}", column(col)))),
                Engine::DuckDb => {
                    out.push(Ok(format!("ALTER TABLE {at} ADD COLUMN {} {}", quote(&col.name), col.type_name)));
                    if !col.nullable {
                        out.push(Ok(format!("ALTER TABLE {at} ALTER COLUMN {} SET NOT NULL", quote(&col.name))));
                    }
                }
                _ => out.push(Ok(format!("ALTER TABLE {at} ADD COLUMN {}", column(col)))),
            }
        }
    }
    for c in changes {
        match c {
            Change::AddKey(k) if !dropped(&k.table) && !(keys_with_table(engine) && is_new(&k.table)) => {
                let what = format!("foreign key {} → {}", k.columns.join(", "), k.ref_table);
                out.push(match engine {
                    Engine::Sqlite | Engine::DuckDb => {
                        Err(format!("{}: {} can't add a {what} to an existing table; recreate the table with it", k.table, engine.label()))
                    }
                    Engine::ClickHouse => Err(format!("{}: ClickHouse has no foreign keys ({what})", k.table)),
                    _ => Ok(format!("ALTER TABLE {} ADD {}", name(&k.table), key(k))),
                });
            }
            Change::DropColumn { table, column } if !dropped(table) => {
                out.push(Ok(format!("ALTER TABLE {} DROP COLUMN {}", name(table), quote(column))));
            }
            _ => {}
        }
    }
    out.extend(
        changes.iter().filter_map(|c| if let Change::DropTable(t) = c { Some(Ok(format!("DROP TABLE {}", name(t)))) } else { None }),
    );
    out
}

/// [`statements`] as a script to review and run.
pub fn script(changes: &[Change], engine: Engine, schema: Option<&str>, title: &str) -> String {
    let line = |s: &str| s.replace(['\n', '\r'], " ");
    let mut out = format!("-- {}\n-- Review before running.\n", line(title));
    for s in statements(changes, engine, schema) {
        out.push_str(&match s {
            Ok(sql) => format!("\n{sql};\n"),
            Err(why) => format!("\n-- {}\n", line(&why)),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(name: &str, type_name: &str, nullable: bool, pk: bool) -> NewColumn {
        NewColumn { name: name.into(), type_name: type_name.into(), nullable, pk }
    }

    fn key(table: &str, column: &str, to: &str) -> Change {
        Change::AddKey(ForeignKey {
            name: format!("fk_{table}_{to}"),
            table: table.into(),
            columns: vec![column.into()],
            ref_table: to.into(),
            ref_columns: vec!["id".into()],
        })
    }

    fn edits() -> Vec<Change> {
        vec![
            Change::DropTable("old".into()),
            Change::CreateTable { table: "item".into(), columns: vec![col("id", "int", false, true), col("tag_id", "int", true, false)] },
            key("item", "tag_id", "tag"),
            Change::CreateTable { table: "tag".into(), columns: vec![col("id", "int", false, true)] },
            Change::AddColumn { table: "users".into(), column: col("age", "int", false, false) },
            Change::DropColumn { table: "old".into(), column: "x".into() },
            key("users", "age", "tag"),
        ]
    }

    #[test]
    fn changes_to_new_things_change_how_they_are_made() {
        let mut p = Vec::new();
        add(&mut p, Change::CreateTable { table: "tag".into(), columns: vec![col("id", "int", false, true)] });
        add(&mut p, Change::AddColumn { table: "tag".into(), column: col("name", "text", true, false) });
        add(&mut p, Change::AddColumn { table: "users".into(), column: col("tag_id", "int", true, false) });
        add(&mut p, key("users", "tag_id", "tag"));
        assert_eq!(p.len(), 3);
        assert!(matches!(&p[0], Change::CreateTable { columns, .. } if columns.len() == 2));
        let mut q = p.clone();
        add(&mut q, Change::DropTable("tag".into()));
        assert_eq!(q.len(), 1, "the key to it goes with it: {q:?}");
        add(&mut p, Change::DropColumn { table: "users".into(), column: "tag_id".into() });
        assert_eq!(p.len(), 1);
        add(&mut p, Change::DropColumn { table: "users".into(), column: "email".into() });
        add(&mut p, Change::DropTable("users".into()));
        assert_eq!(p[1..], [Change::DropTable("users".into())]);
    }

    #[test]
    fn writes_what_each_engine_takes() {
        let run = |e: Engine, schema: Option<&str>| statements(&edits(), e, schema);
        let pg: Vec<String> = run(Engine::Postgres, Some("public")).into_iter().map(Result::unwrap).collect();
        assert_eq!(
            pg,
            [
                "CREATE TABLE \"public\".\"item\" (\n    \"id\" int NOT NULL,\n    \"tag_id\" int,\n    PRIMARY KEY (\"id\")\n)",
                "CREATE TABLE \"public\".\"tag\" (\n    \"id\" int NOT NULL,\n    PRIMARY KEY (\"id\")\n)",
                "ALTER TABLE \"public\".\"users\" ADD COLUMN \"age\" int NOT NULL",
                "ALTER TABLE \"public\".\"item\" ADD CONSTRAINT \"fk_item_tag\" FOREIGN KEY (\"tag_id\") REFERENCES \"public\".\"tag\" (\"id\")",
                "ALTER TABLE \"public\".\"users\" ADD CONSTRAINT \"fk_users_tag\" FOREIGN KEY (\"age\") REFERENCES \"public\".\"tag\" (\"id\")",
                "DROP TABLE \"public\".\"old\"",
            ]
        );
        let lite = run(Engine::Sqlite, None);
        assert!(lite[0].as_ref().unwrap().starts_with("CREATE TABLE \"tag\""), "the table others point to comes first");
        assert!(lite[1].as_ref().unwrap().contains("CONSTRAINT \"fk_item_tag\" FOREIGN KEY (\"tag_id\") REFERENCES \"tag\" (\"id\")\n)"));
        assert!(lite[3].as_ref().unwrap_err().contains("SQLite can't add"));
        assert_eq!(run(Engine::Oracle, None)[2], Ok("ALTER TABLE \"users\" ADD (\"age\" int NOT NULL)".into()));
        let ch = run(Engine::ClickHouse, None);
        assert_eq!(
            ch[0],
            Ok("CREATE TABLE \"item\" (\n    \"id\" int,\n    \"tag_id\" Nullable(int)\n)\nENGINE = MergeTree ORDER BY (\"id\")".into())
        );
        let sql = script(&edits(), Engine::Sqlite, None, "a\nDROP TABLE b");
        assert!(sql.starts_with("-- a DROP TABLE b\n"));
        assert_eq!(crate::sql::split_statements(&sql).len(), 4);
    }
}
