use std::sync::Arc;
use std::time::Instant;

use rbeaver_core::driver::CancelHandle;
use rbeaver_core::{
    Column, ColumnInfo, ConnectionConfig, Driver, DriverError, ForeignKey, IndexInfo, ObjectKind, ObjectNode, QueryResult, RoutineInfo,
    TableInfo, Value,
};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};

/// Databases bigger than this get estimated row counts in the navigator: an exact `count(*)` is a full
/// scan of every table, which takes minutes on a multi-GB file.
const EXACT_COUNT_LIMIT: u64 = 64 * 1024 * 1024;

pub struct SqliteDriver {
    conn: Connection,
    exact_count_limit: u64,
}

impl SqliteDriver {
    pub fn open(config: &ConnectionConfig) -> Result<Self, DriverError> {
        let path = config.path.trim();
        if path.is_empty() {
            return Err(DriverError::Connect("SQLite connection has no database file".into()));
        }
        let mut flags = OpenFlags::SQLITE_OPEN_NO_MUTEX;
        if path.starts_with("file:") || path == ":memory:" {
            flags |= OpenFlags::SQLITE_OPEN_URI;
        }
        flags |= if config.read_only {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        } else {
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE
        };
        let conn = Connection::open_with_flags(expand_home(path), flags).map_err(|e| DriverError::Connect(e.to_string()))?;
        Ok(Self { conn, exact_count_limit: EXACT_COUNT_LIMIT })
    }

    pub fn from_connection(conn: Connection) -> Self {
        Self { conn, exact_count_limit: EXACT_COUNT_LIMIT }
    }

    fn db_bytes(&self) -> u64 {
        self.conn
            .query_row("SELECT page_count * page_size FROM pragma_page_count(), pragma_page_size()", [], |r| r.get::<_, i64>(0))
            .map(|n| n.max(0) as u64)
            .unwrap_or(u64::MAX)
    }

    /// Cheap row estimate: `ANALYZE` stats when present, else the largest rowid (an index seek, not a scan).
    fn estimate_rows(&self, name: &str) -> Option<i64> {
        let stat: Option<String> =
            self.conn.query_row("SELECT stat FROM sqlite_stat1 WHERE tbl = ?1 ORDER BY idx IS NOT NULL LIMIT 1", [name], |r| r.get(0)).ok();
        if let Some(n) = stat.as_deref().and_then(|s| s.split(' ').next()).and_then(|n| n.parse().ok()) {
            return Some(n);
        }
        self.conn
            .query_row(&format!("SELECT max(rowid) FROM {}", self.quote_ident(name)), [], |r| r.get::<_, Option<i64>>(0))
            .ok()
            .map(|n| n.unwrap_or(0))
    }

    fn names(&self, sql: &str) -> Result<Vec<(String, String)>, DriverError> {
        let mut st = self.conn.prepare(sql).map_err(q)?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default())));
        rows.map_err(q)?.collect::<Result<Vec<_>, _>>().map_err(q)
    }

    fn table_node(&self, kind: ObjectKind, name: &str, exact: bool) -> Result<ObjectNode, DriverError> {
        let cols = self.names(&format!(
            "SELECT name, type || CASE WHEN pk > 0 THEN ' · PK' ELSE '' END FROM pragma_table_info({})",
            quote_lit(name)
        ))?;
        let columns: Vec<ObjectNode> = cols.into_iter().map(|(n, t)| ObjectNode::leaf(ObjectKind::Column, n, t)).collect();
        let meta = if kind == ObjectKind::Table && !exact {
            self.estimate_rows(name).map(|n| format!("~{}", compact_count(n))).unwrap_or_default()
        } else if kind == ObjectKind::Table {
            let count: i64 =
                self.conn.query_row(&format!("SELECT count(*) FROM {}", self.quote_ident(name)), [], |r| r.get(0)).unwrap_or(-1);
            if count >= 0 { compact_count(count) } else { String::new() }
        } else {
            String::new()
        };
        Ok(ObjectNode { kind, name: name.into(), meta, children: Some(columns) })
    }
}

fn q(e: rusqlite::Error) -> DriverError {
    match e {
        rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::OperationInterrupted => DriverError::Cancelled,
        other => DriverError::Query(other.to_string()),
    }
}

fn quote_lit(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn expand_home(path: &str) -> String {
    match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => format!("{}/{rest}", home.to_string_lossy()),
        _ => path.to_string(),
    }
}

/// 612048 → "612K", like the navigator in the design.
pub fn compact_count(n: i64) -> String {
    match n {
        n if n >= 1_000_000 => format!("{:.1}M", n as f64 / 1e6),
        n if n >= 10_000 => format!("{}K", n / 1000),
        n if n >= 1_000 => format!("{:.1}K", n as f64 / 1e3),
        n => n.to_string(),
    }
}

impl Driver for SqliteDriver {
    fn server_version(&mut self) -> Result<String, DriverError> {
        Ok(format!("SQLite {}", rusqlite::version()))
    }

    fn list_objects(&mut self) -> Result<Vec<ObjectNode>, DriverError> {
        let objects = self.names(
            "SELECT name, type FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%' AND type IN ('table','view','index','trigger') ORDER BY name",
        )?;
        let mut tables = Vec::new();
        let mut views = Vec::new();
        let mut indexes = Vec::new();
        let mut triggers = Vec::new();
        let exact = self.db_bytes() <= self.exact_count_limit;
        for (name, ty) in objects {
            match ty.as_str() {
                "table" => tables.push(self.table_node(ObjectKind::Table, &name, exact)?),
                "view" => views.push(self.table_node(ObjectKind::View, &name, exact)?),
                "index" => indexes.push(ObjectNode::leaf(ObjectKind::Index, name, "")),
                _ => triggers.push(ObjectNode::leaf(ObjectKind::Trigger, name, "")),
            }
        }
        Ok(vec![
            ObjectNode::folder("Tables", tables),
            ObjectNode::folder("Views", views),
            ObjectNode::folder("Indexes", indexes),
            ObjectNode::folder("Table Triggers", triggers),
        ])
    }

    fn fetch_page(&mut self, sql: &str, skip: usize, fetch_size: usize) -> Result<QueryResult, DriverError> {
        let started = Instant::now();
        let mut st = self.conn.prepare(sql).map_err(q)?;
        let columns: Vec<Column> = st
            .columns()
            .iter()
            .map(|c| Column { name: c.name().to_string(), type_name: c.decl_type().unwrap_or("").to_lowercase() })
            .collect();
        let mut result = QueryResult { sql: sql.to_string(), columns, ..Default::default() };
        if result.columns.is_empty() {
            let n = st.raw_execute().map_err(q)?;
            result.affected = Some(n as u64);
        } else {
            let ncols = result.columns.len();
            let mut rows = st.raw_query();
            for _ in 0..skip {
                if rows.next().map_err(q)?.is_none() {
                    break;
                }
            }
            while let Some(row) = rows.next().map_err(q)? {
                if result.rows.len() >= fetch_size {
                    result.truncated = true;
                    break;
                }
                let mut out = Vec::with_capacity(ncols);
                for i in 0..ncols {
                    out.push(match row.get_ref(i).map_err(q)? {
                        ValueRef::Null => Value::Null,
                        ValueRef::Integer(i) => Value::Int(i),
                        ValueRef::Real(f) => Value::Float(f),
                        ValueRef::Text(t) => Value::Text(String::from_utf8_lossy(t).into_owned()),
                        ValueRef::Blob(b) => Value::Bytes(b.to_vec()),
                    });
                }
                result.rows.push(out);
            }
        }
        result.elapsed = started.elapsed();
        Ok(result)
    }

    fn cancel_handle(&self) -> CancelHandle {
        let h = self.conn.get_interrupt_handle();
        Arc::new(move || h.interrupt())
    }

    fn table_info(&mut self, _schema: Option<&str>, table: &str) -> Result<TableInfo, DriverError> {
        let lit = quote_lit(table);
        let mut info = TableInfo::default();
        {
            let mut st =
                self.conn.prepare(&format!("SELECT name, type, \"notnull\", dflt_value, pk FROM pragma_table_info({lit})")).map_err(q)?;
            let rows = st.query_map([], |r| {
                Ok(ColumnInfo {
                    name: r.get(0)?,
                    type_name: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    nullable: r.get::<_, i64>(2)? == 0,
                    default: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    pk: r.get::<_, i64>(4)? > 0,
                })
            });
            info.columns = rows.map_err(q)?.collect::<Result<_, _>>().map_err(q)?;
        }
        let indexes = self.names(&format!("SELECT name, \"unique\" || origin FROM pragma_index_list({lit})"))?;
        for (name, flags) in indexes {
            let cols = self.names(&format!("SELECT coalesce(name, '<expr>'), '' FROM pragma_index_info({})", quote_lit(&name)))?;
            info.indexes.push(IndexInfo {
                name,
                columns: cols.into_iter().map(|c| c.0).collect(),
                unique: flags.starts_with('1'),
                primary: flags.ends_with("pk"),
            });
        }
        info.foreign_keys = self.fks_of(table)?;
        let mut ddl = self.names(&format!(
            "SELECT sql, '' FROM sqlite_schema WHERE sql IS NOT NULL AND (name = {lit} OR tbl_name = {lit}) ORDER BY type = 'table' DESC, name"
        ))?;
        info.ddl = ddl.drain(..).map(|(sql, _)| format!("{sql};")).collect::<Vec<_>>().join("\n\n");
        Ok(info)
    }

    fn routine_info(&mut self, _schema: Option<&str>, name: &str) -> Result<RoutineInfo, DriverError> {
        let lit = quote_lit(name);
        let sql: String = self
            .conn
            .query_row(&format!("SELECT sql FROM sqlite_schema WHERE type = 'trigger' AND name = {lit}"), [], |r| r.get(0))
            .map_err(|_| DriverError::Query(format!("Trigger \"{name}\" was not found.")))?;
        let definition = if sql.trim_end().ends_with(';') { format!("{}\n", sql.trim_end()) } else { format!("{};\n", sql.trim_end()) };
        Ok(RoutineInfo {
            name: name.to_string(),
            schema: None,
            kind: "trigger".into(),
            language: "SQL".into(),
            returns: String::new(),
            definition,
            parameters: Vec::new(),
        })
    }

    fn foreign_keys(&mut self, _schema: Option<&str>) -> Result<Vec<ForeignKey>, DriverError> {
        let tables = self.names("SELECT name, '' FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")?;
        let mut out = Vec::new();
        for (t, _) in tables {
            out.extend(self.fks_of(&t)?);
        }
        Ok(out)
    }
}

impl SqliteDriver {
    fn fks_of(&self, table: &str) -> Result<Vec<ForeignKey>, DriverError> {
        let mut st = self
            .conn
            .prepare(&format!(
                "SELECT id, \"table\", \"from\", coalesce(\"to\", '') FROM pragma_foreign_key_list({}) ORDER BY id, seq",
                quote_lit(table)
            ))
            .map_err(q)?;
        let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)));
        let mut out: Vec<(i64, ForeignKey)> = Vec::new();
        for row in rows.map_err(q)? {
            let (id, ref_table, from, to) = row.map_err(q)?;
            match out.iter_mut().find(|(i, _)| *i == id) {
                Some((_, fk)) => {
                    fk.columns.push(from);
                    fk.ref_columns.push(to);
                }
                None => out.push((
                    id,
                    ForeignKey {
                        name: format!("fk_{table}_{id}"),
                        table: table.to_string(),
                        columns: vec![from],
                        ref_table,
                        ref_columns: vec![to],
                    },
                )),
            }
        }
        Ok(out.into_iter().map(|(_, fk)| fk).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> SqliteDriver {
        SqliteDriver::from_connection(Connection::open_in_memory().unwrap())
    }

    #[test]
    fn executes_ddl_dml_and_queries() {
        let mut d = mem();
        d.execute("create table t (id integer primary key, name text, score real)", 10).unwrap();
        let r = d.execute("insert into t (name, score) values ('a', 1.5), ('b', null)", 10).unwrap();
        assert_eq!(r.affected, Some(2));
        let r = d.execute("select id, name, score from t order by id", 1).unwrap();
        assert_eq!(r.columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["id", "name", "score"]);
        assert_eq!(r.columns[0].type_name, "integer");
        assert_eq!(r.rows, vec![vec![Value::Int(1), Value::Text("a".into()), Value::Float(1.5)]]);
        assert!(r.truncated);
    }

    #[test]
    fn lists_objects() {
        let mut d = mem();
        d.execute("create table t (id integer primary key)", 1).unwrap();
        d.execute("create view v as select * from t", 1).unwrap();
        let tree = d.list_objects().unwrap();
        assert_eq!(tree[0].name, "Tables");
        let t = &tree[0].children.as_ref().unwrap()[0];
        assert_eq!((t.name.as_str(), t.meta.as_str()), ("t", "0"));
        assert_eq!(t.children.as_ref().unwrap()[0].meta, "INTEGER · PK");
        assert_eq!(tree[1].children.as_ref().unwrap()[0].name, "v");
    }

    #[test]
    fn describes_tables() {
        let mut d = mem();
        d.execute("create table p (id integer primary key, name text not null default 'x')", 1).unwrap();
        d.execute("create table c (id integer primary key, p_id integer references p(id), u text unique)", 1).unwrap();
        d.execute("create index c_p on c(p_id)", 1).unwrap();
        let info = d.table_info(None, "c").unwrap();
        assert_eq!(info.columns.len(), 3);
        assert!(info.columns[0].pk && info.columns[1].nullable);
        assert!(info.indexes.iter().any(|i| i.name == "c_p" && i.columns == ["p_id"] && !i.unique));
        assert!(info.indexes.iter().any(|i| i.unique));
        assert_eq!(info.foreign_keys[0].ref_table, "p");
        assert!(info.ddl.contains("CREATE TABLE c") || info.ddl.contains("create table c"));
        assert!(info.ddl.contains("c_p"));
        let p = d.table_info(None, "p").unwrap();
        assert_eq!(p.columns[1].default, "'x'");
        assert!(!p.columns[1].nullable);
        let fks = d.foreign_keys(None).unwrap();
        assert_eq!(fks.len(), 1);
        assert_eq!((fks[0].table.as_str(), fks[0].columns[0].as_str(), fks[0].ref_columns[0].as_str()), ("c", "p_id", "id"));
    }

    #[test]
    fn loads_trigger_definition() {
        let mut d = mem();
        d.execute("create table t (id integer primary key, n integer)", 1).unwrap();
        d.execute("create trigger tr_t after insert on t begin update t set n = 1 where id = new.id; end", 1).unwrap();
        let info = d.routine_info(None, "tr_t").unwrap();
        assert_eq!(info.kind, "trigger");
        assert_eq!(info.language, "SQL");
        assert!(info.definition.to_lowercase().contains("create trigger tr_t"));
        assert!(d.routine_info(None, "missing").is_err());
    }

    #[test]
    fn large_databases_get_estimated_counts() {
        let mut d = mem();
        d.execute("create table t (id integer primary key)", 1).unwrap();
        d.execute("insert into t values (1), (2), (40)", 1).unwrap();
        assert_eq!(d.list_objects().unwrap()[0].children.as_ref().unwrap()[0].meta, "3");
        d.exact_count_limit = 0;
        assert_eq!(d.list_objects().unwrap()[0].children.as_ref().unwrap()[0].meta, "~40");
        d.execute("analyze", 1).unwrap();
        assert_eq!(d.list_objects().unwrap()[0].children.as_ref().unwrap()[0].meta, "~3");
    }

    #[test]
    fn reports_errors() {
        let mut d = mem();
        assert!(matches!(d.execute("select * from nope", 1), Err(DriverError::Query(_))));
    }

    #[test]
    fn compact_counts() {
        assert_eq!(compact_count(64), "64");
        assert_eq!(compact_count(1200), "1.2K");
        assert_eq!(compact_count(612_048), "612K");
        assert_eq!(compact_count(2_400_000), "2.4M");
    }
}
