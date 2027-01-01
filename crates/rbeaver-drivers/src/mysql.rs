//! MySQL / MariaDB driver on the synchronous `mysql` crate (pure Rust, rustls for TLS).
//!
//! Queries use the text protocol; values are converted by column type so numbers
//! align and sort as numbers. Cancel opens a second connection and runs `KILL QUERY`.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use mysql::consts::ColumnType;
use mysql::prelude::Queryable;
use mysql::{ClientIdentity, Conn, Opts, OptsBuilder, SslOpts};
use rbeaver_core::driver::CancelHandle;
use rbeaver_core::{
    Column, ColumnInfo, ConnectionConfig, Driver, DriverError, Engine, ForeignKey, IndexInfo, ObjectKind, ObjectNode, QueryResult,
    RoutineInfo, RoutineParam, SslConfig, SslMode, TableInfo, Value,
};

use crate::sqlite::compact_count;
use crate::ssh::Tunnel;

pub struct MySqlDriver {
    conn: Conn,
    opts: Opts,
    /// Default database; empty when connected without one.
    database: String,
    /// Declared last: the connection says goodbye before its tunnel closes.
    tunnel: Option<Arc<Tunnel>>,
}

fn opts(cfg: &ConnectionConfig, ssl: Option<SslOpts>, tunnel: Option<SocketAddr>) -> Opts {
    let (host, port) = match tunnel {
        Some(a) => (a.ip().to_string(), a.port()),
        None => {
            let host = if cfg.host.trim().is_empty() { "localhost" } else { cfg.host.trim() };
            (host.to_string(), cfg.port.unwrap_or(3306))
        }
    };
    let mut b = OptsBuilder::new()
        .ip_or_hostname(Some(host))
        .tcp_port(port)
        .prefer_socket(false)
        .tcp_connect_timeout(Some(Duration::from_millis(cfg.property_number("connectTimeout").into())))
        .tcp_keepalive_time_ms((cfg.property("tcpKeepAlive") == "true").then_some(60_000))
        .user(Some(if cfg.user.trim().is_empty() { "root".to_string() } else { cfg.user.trim().to_string() }))
        .ssl_opts(ssl);
    if !cfg.password.is_empty() {
        b = b.pass(Some(cfg.password.clone()));
    }
    if !cfg.database.trim().is_empty() {
        b = b.db_name(Some(cfg.database.trim().to_string()));
    }
    let variables = cfg.property("sessionVariables");
    if !variables.is_empty() {
        b = b.init(vec![format!("SET SESSION {variables}")]);
    }
    b.into()
}

/// rustls options for the mysql crate from DBeaver's SSL settings (certificate check per libpq-style mode).
fn ssl_opts(ssl: &SslConfig) -> Result<SslOpts, String> {
    use rbeaver_core::CertCheck;
    let mut o = SslOpts::default();
    let ca = ssl.ca_cert.trim();
    if !ca.is_empty() {
        let path = crate::tls::expand_home(ca);
        if !std::path::Path::new(&path).is_file() {
            return Err(format!("can't read CA certificate {ca}"));
        }
        o = o.with_root_cert_path(Some(std::path::PathBuf::from(path)));
    }
    let (cert, key) = (ssl.client_cert.trim(), ssl.client_key.trim());
    match (cert.is_empty(), key.is_empty()) {
        (true, true) => {}
        (false, false) => {
            o = o.with_client_identity(Some(ClientIdentity::new(
                std::path::PathBuf::from(crate::tls::expand_home(cert)),
                std::path::PathBuf::from(crate::tls::expand_home(key)),
            )))
        }
        _ => return Err("a client certificate needs both the certificate and its private key".into()),
    }
    Ok(match ssl.cert_check() {
        CertCheck::None => o.with_danger_accept_invalid_certs(true).with_danger_skip_domain_validation(true),
        CertCheck::Chain => o.with_danger_skip_domain_validation(true),
        CertCheck::Full => o,
    })
}

/// Connect according to the SSL mode. `prefer` falls back to plain text only when the server has no TLS.
fn connect(cfg: &ConnectionConfig, tunnel: Option<SocketAddr>) -> Result<(Conn, Opts), DriverError> {
    let fail = |e: mysql::Error| DriverError::Connect(crate::tls::explain(e.to_string()));
    let plain = || {
        let o = opts(cfg, None, tunnel);
        Conn::new(o.clone()).map(|c| (c, o))
    };
    let mode = cfg.ssl.effective_mode();
    if mode == SslMode::Disable {
        return plain().map_err(fail);
    }
    if tunnel.is_some() && cfg.ssl.cert_check() == rbeaver_core::CertCheck::Full {
        // the mysql crate checks the certificate against the address it dials, which is the tunnel's
        return Err(DriverError::Connect(
            "SSL: verify-full can't check the server's name through an SSH tunnel for MySQL / MariaDB. Use verify-ca instead.".into(),
        ));
    }
    let tls_opts = ssl_opts(&cfg.ssl).map_err(|e| DriverError::Connect(format!("SSL: {e}")))?;
    let secure = || {
        let o = opts(cfg, Some(tls_opts.clone()), tunnel);
        Conn::new(o.clone()).map(|c| (c, o))
    };
    match mode {
        SslMode::Allow => plain().or_else(|first| secure().map_err(|_| first)).map_err(fail),
        SslMode::Prefer | SslMode::Default => match secure() {
            Err(mysql::Error::DriverError(mysql::DriverError::TlsNotSupported)) => plain().map_err(fail),
            other => other.map_err(fail),
        },
        _ => secure().map_err(fail),
    }
}

impl MySqlDriver {
    pub(crate) fn open(cfg: &ConnectionConfig, tunnel: Option<Arc<Tunnel>>) -> Result<Self, DriverError> {
        let (mut conn, opts) = connect(cfg, tunnel.as_ref().map(|t| t.addr()))?;
        if cfg.read_only {
            conn.query_drop("SET SESSION TRANSACTION READ ONLY").map_err(|e| DriverError::Connect(e.to_string()))?;
        }
        Ok(Self { conn, opts, database: cfg.database.trim().to_string(), tunnel })
    }

    /// "TLSv1.3" / "not encrypted" for this session.
    fn tls_state(&mut self) -> Option<String> {
        let rows = self.rows("SHOW SESSION STATUS LIKE 'Ssl_version'").ok()?;
        let v = rows.into_iter().next()?.get(1).cloned().unwrap_or_default();
        Some(if v.is_empty() { "not encrypted".into() } else { v })
    }

    /// Run a catalog query; every value as text, NULL as "".
    fn rows(&mut self, sql: &str) -> Result<Vec<Vec<String>>, DriverError> {
        let rows: Vec<mysql::Row> = self.conn.query(sql).map_err(err)?;
        Ok(rows.into_iter().map(|r| r.unwrap().into_iter().map(|v| text_of(&v).unwrap_or_default()).collect()).collect())
    }

    /// `= 'db'` for the default database, or "every non-system schema".
    fn schema_filter(&self, column: &str) -> String {
        if self.database.is_empty() {
            format!("{column} NOT IN ('mysql', 'information_schema', 'performance_schema', 'sys')")
        } else {
            format!("{column} = {}", lit(&self.database))
        }
    }
}

fn lit(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "''"))
}

fn err(e: mysql::Error) -> DriverError {
    match &e {
        // ER_QUERY_INTERRUPTED
        mysql::Error::MySqlError(m) if m.code == 1317 => DriverError::Cancelled,
        mysql::Error::MySqlError(m) => DriverError::Query(format!("ERROR {} ({}): {}", m.code, m.state, m.message)),
        _ => DriverError::Query(e.to_string()),
    }
}

fn text_of(v: &mysql::Value) -> Option<String> {
    Some(match v {
        mysql::Value::NULL => return None,
        mysql::Value::Bytes(b) => String::from_utf8_lossy(b).into_owned(),
        mysql::Value::Int(i) => i.to_string(),
        mysql::Value::UInt(u) => u.to_string(),
        mysql::Value::Float(f) => f.to_string(),
        mysql::Value::Double(f) => f.to_string(),
        mysql::Value::Date(y, mo, d, h, mi, s, us) => {
            if *us > 0 {
                format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}.{us:06}")
            } else {
                format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}")
            }
        }
        mysql::Value::Time(neg, d, h, mi, s, _) => format!("{}{:02}:{mi:02}:{s:02}", if *neg { "-" } else { "" }, u32::from(*h) + d * 24),
    })
}

/// Lower-case type name shown in the grid header.
pub fn type_name(t: ColumnType) -> &'static str {
    use ColumnType::*;
    match t {
        MYSQL_TYPE_TINY => "tinyint",
        MYSQL_TYPE_SHORT => "smallint",
        MYSQL_TYPE_INT24 => "mediumint",
        MYSQL_TYPE_LONG => "int",
        MYSQL_TYPE_LONGLONG => "bigint",
        MYSQL_TYPE_FLOAT => "float",
        MYSQL_TYPE_DOUBLE => "double",
        MYSQL_TYPE_DECIMAL | MYSQL_TYPE_NEWDECIMAL => "decimal",
        MYSQL_TYPE_DATE | MYSQL_TYPE_NEWDATE => "date",
        MYSQL_TYPE_DATETIME | MYSQL_TYPE_DATETIME2 => "datetime",
        MYSQL_TYPE_TIMESTAMP | MYSQL_TYPE_TIMESTAMP2 => "timestamp",
        MYSQL_TYPE_TIME | MYSQL_TYPE_TIME2 => "time",
        MYSQL_TYPE_YEAR => "year",
        MYSQL_TYPE_JSON => "json",
        MYSQL_TYPE_BIT => "bit",
        MYSQL_TYPE_ENUM => "enum",
        MYSQL_TYPE_SET => "set",
        MYSQL_TYPE_TINY_BLOB | MYSQL_TYPE_MEDIUM_BLOB | MYSQL_TYPE_LONG_BLOB | MYSQL_TYPE_BLOB => "blob",
        MYSQL_TYPE_VARCHAR | MYSQL_TYPE_VAR_STRING => "varchar",
        MYSQL_TYPE_STRING => "char",
        MYSQL_TYPE_GEOMETRY => "geometry",
        MYSQL_TYPE_NULL => "null",
        _ => "",
    }
}

/// Convert a wire value. `binary` is true for BLOB/BINARY columns (charset 63).
pub fn convert(v: mysql::Value, ty: &str, binary: bool) -> Value {
    match v {
        mysql::Value::NULL => Value::Null,
        mysql::Value::Int(i) => Value::Int(i),
        mysql::Value::UInt(u) => i64::try_from(u).map(Value::Int).unwrap_or_else(|_| Value::Text(u.to_string())),
        mysql::Value::Float(f) => Value::Float(f64::from(f)),
        mysql::Value::Double(f) => Value::Float(f),
        mysql::Value::Bytes(b) => {
            if binary && matches!(ty, "blob" | "bit" | "geometry" | "char" | "varchar") {
                return Value::Bytes(b);
            }
            let s = String::from_utf8_lossy(&b).into_owned();
            match ty {
                "tinyint" | "smallint" | "mediumint" | "int" | "bigint" | "year" => s.parse().map(Value::Int).unwrap_or(Value::Text(s)),
                "float" | "double" => s.parse().map(Value::Float).unwrap_or(Value::Text(s)),
                _ => Value::Text(s),
            }
        }
        other => Value::Text(text_of(&other).unwrap_or_default()),
    }
}

fn build_tree(
    tables: Vec<Vec<String>>,
    columns: Vec<Vec<String>>,
    indexes: Vec<Vec<String>>,
    routines: Vec<Vec<String>>,
) -> Vec<ObjectNode> {
    #[derive(Default)]
    struct Db {
        tables: Vec<ObjectNode>,
        views: Vec<ObjectNode>,
        indexes: Vec<ObjectNode>,
        functions: Vec<ObjectNode>,
    }
    let mut cols: BTreeMap<(String, String), Vec<ObjectNode>> = BTreeMap::new();
    for r in columns {
        let [db, table, name, ty, key, nullable] = <[String; 6]>::try_from(r).unwrap_or_default();
        let mut meta = ty;
        if key == "PRI" {
            meta.push_str(" · PK");
        } else if nullable == "NO" {
            meta.push_str(" · not null");
        }
        cols.entry((db, table)).or_default().push(ObjectNode::leaf(ObjectKind::Column, name, meta));
    }
    let mut dbs: BTreeMap<String, Db> = BTreeMap::new();
    for r in tables {
        let [db, name, kind, rows] = <[String; 4]>::try_from(r).unwrap_or_default();
        let children = Some(cols.remove(&(db.clone(), name.clone())).unwrap_or_default());
        let d = dbs.entry(db).or_default();
        if kind.contains("VIEW") {
            d.views.push(ObjectNode { kind: ObjectKind::View, name, meta: String::new(), children });
        } else {
            let meta = rows.parse::<i64>().map(|n| format!("~{}", compact_count(n))).unwrap_or_default();
            d.tables.push(ObjectNode { kind: ObjectKind::Table, name, meta, children });
        }
    }
    for r in indexes {
        let [db, name, table, non_unique] = <[String; 4]>::try_from(r).unwrap_or_default();
        let tag = if name == "PRIMARY" {
            " · PK"
        } else if non_unique == "0" {
            " · unique"
        } else {
            ""
        };
        dbs.entry(db).or_default().indexes.push(ObjectNode::leaf(ObjectKind::Index, format!("{table}.{name}"), format!("{table}{tag}")));
    }
    for r in routines {
        let [db, name, kind] = <[String; 3]>::try_from(r).unwrap_or_default();
        dbs.entry(db).or_default().functions.push(ObjectNode::leaf(ObjectKind::Function, name, kind.to_lowercase()));
    }
    dbs.into_iter()
        .map(|(name, d)| ObjectNode {
            kind: ObjectKind::Schema,
            name,
            meta: String::new(),
            children: Some(vec![
                ObjectNode::folder("Tables", d.tables),
                ObjectNode::folder("Views", d.views),
                ObjectNode::folder("Indexes", d.indexes),
                ObjectNode::folder("Routines", d.functions),
            ]),
        })
        .collect()
}

impl Driver for MySqlDriver {
    fn server_version(&mut self) -> Result<String, DriverError> {
        let v = self.rows("SELECT VERSION()")?.into_iter().next().and_then(|r| r.into_iter().next()).unwrap_or_default();
        let number = v.split('-').next().unwrap_or("").to_string();
        let name = if v.to_lowercase().contains("mariadb") { format!("MariaDB {number}") } else { format!("MySQL {number}") };
        Ok(match self.tls_state() {
            Some(tls) => format!("{name} · {tls}"),
            None => name,
        })
    }

    fn list_objects(&mut self) -> Result<Vec<ObjectNode>, DriverError> {
        let tables = self.rows(&format!(
            "SELECT TABLE_SCHEMA, TABLE_NAME, TABLE_TYPE, TABLE_ROWS FROM information_schema.TABLES WHERE {} ORDER BY 1, 2",
            self.schema_filter("TABLE_SCHEMA")
        ))?;
        let columns = self.rows(&format!(
            "SELECT TABLE_SCHEMA, TABLE_NAME, COLUMN_NAME, COLUMN_TYPE, COLUMN_KEY, IS_NULLABLE FROM information_schema.COLUMNS \
             WHERE {} ORDER BY 1, 2, ORDINAL_POSITION",
            self.schema_filter("TABLE_SCHEMA")
        ))?;
        let indexes = self.rows(&format!(
            "SELECT DISTINCT TABLE_SCHEMA, INDEX_NAME, TABLE_NAME, NON_UNIQUE FROM information_schema.STATISTICS WHERE {} ORDER BY 1, 3, 2",
            self.schema_filter("TABLE_SCHEMA")
        ))?;
        let routines = self.rows(&format!(
            "SELECT ROUTINE_SCHEMA, ROUTINE_NAME, ROUTINE_TYPE FROM information_schema.ROUTINES WHERE {} ORDER BY 1, 2",
            self.schema_filter("ROUTINE_SCHEMA")
        ))?;
        Ok(build_tree(tables, columns, indexes, routines))
    }

    fn fetch_page(&mut self, sql: &str, skip: usize, fetch_size: usize) -> Result<QueryResult, DriverError> {
        let started = Instant::now();
        let sql = sql.trim().trim_end_matches(';').trim_end();
        let mut result = QueryResult { sql: sql.to_string(), ..Default::default() };
        let mut res = self.conn.query_iter(sql).map_err(err)?;
        let meta: Vec<(&'static str, bool)> =
            res.columns().as_ref().iter().map(|c| (type_name(c.column_type()), c.character_set() == 63)).collect();
        result.columns = res
            .columns()
            .as_ref()
            .iter()
            .zip(&meta)
            .map(|(c, (ty, _))| Column { name: c.name_str().into_owned(), type_name: ty.to_string() })
            .collect();
        if result.columns.is_empty() {
            result.affected = Some(res.affected_rows());
        } else if let Some(set) = res.iter() {
            for row in set.skip(skip) {
                let row = row.map_err(err)?;
                if result.rows.len() >= fetch_size {
                    result.truncated = true;
                    break;
                }
                result.rows.push(row.unwrap().into_iter().zip(&meta).map(|(v, (ty, bin))| convert(v, ty, *bin)).collect());
            }
        }
        drop(res);
        result.elapsed = started.elapsed();
        Ok(result)
    }

    fn cancel_handle(&self) -> CancelHandle {
        let id = self.conn.connection_id();
        let opts = self.opts.clone();
        let tunnel = self.tunnel.clone();
        Arc::new(move || {
            let opts = opts.clone();
            let tunnel = tunnel.clone();
            std::thread::spawn(move || {
                let _open_until_sent = tunnel;
                match Conn::new(opts) {
                    Ok(mut c) => {
                        if let Err(e) = c.query_drop(format!("KILL QUERY {id}")) {
                            log::warn!("KILL QUERY failed: {e}");
                        }
                    }
                    Err(e) => log::warn!("cancel connection failed: {e}"),
                }
            });
        })
    }

    fn quote_ident(&self, ident: &str) -> String {
        Engine::MySql.quote_ident(ident)
    }

    fn table_info(&mut self, schema: Option<&str>, table: &str) -> Result<TableInfo, DriverError> {
        let db = schema.map(str::to_string).unwrap_or_else(|| self.database.clone());
        if db.is_empty() {
            return Err(DriverError::Query("No database selected for this connection.".into()));
        }
        let at = format!("TABLE_SCHEMA = {} AND TABLE_NAME = {}", lit(&db), lit(table));
        let mut info = TableInfo::default();
        for r in self.rows(&format!(
            "SELECT COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COLUMN_DEFAULT, COLUMN_KEY FROM information_schema.COLUMNS WHERE {at} ORDER BY ORDINAL_POSITION"
        ))? {
            let [name, type_name, nullable, default, key] = <[String; 5]>::try_from(r).unwrap_or_default();
            info.columns.push(ColumnInfo { name, type_name, nullable: nullable == "YES", default, pk: key == "PRI" });
        }
        let idx_rows = self.rows(&format!(
            "SELECT INDEX_NAME, NON_UNIQUE, COLUMN_NAME FROM information_schema.STATISTICS WHERE {at} ORDER BY INDEX_NAME, SEQ_IN_INDEX"
        ))?;
        let mut idx_map: BTreeMap<String, IndexInfo> = BTreeMap::new();
        for r in idx_rows {
            let [name, non_unique, col] = <[String; 3]>::try_from(r).unwrap_or_default();
            let entry = idx_map.entry(name.clone()).or_insert_with(|| IndexInfo {
                primary: name == "PRIMARY",
                name,
                columns: Vec::new(),
                unique: non_unique == "0",
            });
            if !col.is_empty() {
                entry.columns.push(col);
            }
        }
        info.indexes = idx_map.into_values().collect();
        info.foreign_keys = self.fks(&format!("TABLE_SCHEMA = {} AND TABLE_NAME = {}", lit(&db), lit(table)))?;
        let qualified = format!("{}.{}", self.quote_ident(&db), self.quote_ident(table));
        if let Some(r) = self.rows(&format!("SHOW CREATE TABLE {qualified}"))?.into_iter().next() {
            info.ddl = format!("{};", r.get(1).cloned().unwrap_or_default());
        }
        Ok(info)
    }

    fn routine_info(&mut self, schema: Option<&str>, name: &str) -> Result<RoutineInfo, DriverError> {
        let db = schema.map(str::to_string).unwrap_or_else(|| self.database.clone());
        if db.is_empty() {
            return Err(DriverError::Query("No database selected for this connection.".into()));
        }
        let rows = self.rows(&format!(
            "SELECT ROUTINE_TYPE, coalesce(DTD_IDENTIFIER, ''), coalesce(ROUTINE_BODY, 'SQL') \
             FROM information_schema.ROUTINES \
             WHERE ROUTINE_SCHEMA = {} AND ROUTINE_NAME = {} LIMIT 1",
            lit(&db),
            lit(name)
        ))?;
        let Some(r) = rows.into_iter().next() else {
            return Err(DriverError::Query(format!("Routine \"{db}.{name}\" was not found.")));
        };
        let [rtype, returns, language] = <[String; 3]>::try_from(r).unwrap_or_default();
        let is_proc = rtype.eq_ignore_ascii_case("PROCEDURE");
        let kind = if is_proc { "procedure" } else { "function" }.to_string();
        let kw = if is_proc { "PROCEDURE" } else { "FUNCTION" };
        let param_rows = self.rows(&format!(
            "SELECT coalesce(PARAMETER_NAME, ''), coalesce(PARAMETER_MODE, 'IN'), coalesce(DTD_IDENTIFIER, '') \
             FROM information_schema.PARAMETERS \
             WHERE SPECIFIC_SCHEMA = {} AND SPECIFIC_NAME = {} AND ORDINAL_POSITION > 0 \
             ORDER BY ORDINAL_POSITION",
            lit(&db),
            lit(name)
        ))?;
        let parameters = param_rows
            .into_iter()
            .map(|r| {
                let [pname, mode, type_name] = <[String; 3]>::try_from(r).unwrap_or_default();
                RoutineParam { name: pname, mode, type_name }
            })
            .collect();
        let qualified = format!("{}.{}", self.quote_ident(&db), self.quote_ident(name));
        let definition = match self.rows(&format!("SHOW CREATE {kw} {qualified}"))?.into_iter().next() {
            Some(r) => {
                let ddl = r.get(2).cloned().unwrap_or_default();
                if ddl.is_empty() {
                    String::new()
                } else if ddl.trim_end().ends_with(';') {
                    format!("{}\n", ddl.trim_end())
                } else {
                    format!("{};\n", ddl.trim_end())
                }
            }
            None => String::new(),
        };
        Ok(RoutineInfo { name: name.to_string(), schema: Some(db), kind, language, returns, definition, parameters })
    }

    fn foreign_keys(&mut self, schema: Option<&str>) -> Result<Vec<ForeignKey>, DriverError> {
        let db = schema.map(str::to_string).unwrap_or_else(|| self.database.clone());
        if db.is_empty() {
            return Err(DriverError::Query("No database selected for this connection.".into()));
        }
        self.fks(&format!("TABLE_SCHEMA = {}", lit(&db)))
    }
}

impl MySqlDriver {
    fn fks(&mut self, condition: &str) -> Result<Vec<ForeignKey>, DriverError> {
        let rows = self.rows(&format!(
            "SELECT TABLE_SCHEMA, CONSTRAINT_NAME, TABLE_NAME, REFERENCED_TABLE_NAME, COLUMN_NAME, REFERENCED_COLUMN_NAME \
             FROM information_schema.KEY_COLUMN_USAGE \
             WHERE REFERENCED_TABLE_NAME IS NOT NULL AND {condition} \
             ORDER BY TABLE_SCHEMA, TABLE_NAME, CONSTRAINT_NAME, ORDINAL_POSITION"
        ))?;
        Ok(group_foreign_keys(rows))
    }
}

fn group_foreign_keys(rows: Vec<Vec<String>>) -> Vec<ForeignKey> {
    let mut map: BTreeMap<(String, String, String, String), ForeignKey> = BTreeMap::new();
    for r in rows {
        let [schema, name, table, ref_table, col, ref_col] = <[String; 6]>::try_from(r).unwrap_or_default();
        let entry = map.entry((schema, table.clone(), name.clone(), ref_table.clone())).or_insert_with(|| ForeignKey {
            name,
            table,
            columns: Vec::new(),
            ref_table,
            ref_columns: Vec::new(),
        });
        entry.columns.push(col);
        entry.ref_columns.push(ref_col);
    }
    map.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(cells: &[&str]) -> Vec<String> {
        cells.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn driver_properties_reach_the_options() {
        let mut cfg = ConnectionConfig::new("t", Engine::MySql);
        let plain = opts(&cfg, None, None);
        assert_eq!((plain.get_tcp_connect_timeout(), plain.get_init().len()), (Some(Duration::from_secs(10)), 0));
        cfg.properties.insert("connectTimeout".into(), "2500".into());
        cfg.properties.insert("sessionVariables".into(), "sql_mode='ANSI',wait_timeout=600".into());
        let set = opts(&cfg, None, None);
        assert_eq!(set.get_tcp_connect_timeout(), Some(Duration::from_millis(2500)));
        assert_eq!(set.get_init(), ["SET SESSION sql_mode='ANSI',wait_timeout=600"]);
    }

    #[test]
    fn converts_values_by_type() {
        let b = |s: &str| mysql::Value::Bytes(s.as_bytes().to_vec());
        assert_eq!(convert(b("42"), "bigint", false), Value::Int(42));
        assert_eq!(convert(b("1.5"), "double", false), Value::Float(1.5));
        assert_eq!(convert(b("12.30"), "decimal", false), Value::Text("12.30".into()));
        assert_eq!(convert(b("2026-11-14 10:00:00"), "datetime", false), Value::Text("2026-11-14 10:00:00".into()));
        assert_eq!(convert(mysql::Value::Bytes(vec![0, 255]), "blob", true), Value::Bytes(vec![0, 255]));
        assert_eq!(convert(b("txt"), "blob", false), Value::Text("txt".into())); // TEXT columns report a blob type
        assert_eq!(convert(mysql::Value::NULL, "int", false), Value::Null);
        assert_eq!(convert(mysql::Value::UInt(u64::MAX), "bigint", false), Value::Text(u64::MAX.to_string()));
        assert_eq!(text_of(&mysql::Value::Date(2026, 1, 2, 3, 4, 5, 0)).unwrap(), "2026-01-02 03:04:05");
    }

    #[test]
    fn builds_navigator_tree() {
        let tree = build_tree(
            vec![row(&["shop", "orders", "BASE TABLE", "1200"]), row(&["shop", "v", "VIEW", ""])],
            vec![row(&["shop", "orders", "id", "bigint", "PRI", "NO"]), row(&["shop", "orders", "note", "text", "", "YES"])],
            vec![row(&["shop", "PRIMARY", "orders", "0"])],
            vec![row(&["shop", "total", "FUNCTION"])],
        );
        assert_eq!((tree[0].kind, tree[0].name.as_str()), (ObjectKind::Schema, "shop"));
        let folders = tree[0].children.as_ref().unwrap();
        let orders = &folders[0].children.as_ref().unwrap()[0];
        assert_eq!(orders.meta, "~1.2K");
        assert_eq!(orders.children.as_ref().unwrap()[0].meta, "bigint · PK");
        assert_eq!(folders[1].children.as_ref().unwrap()[0].name, "v");
        assert_eq!(folders[2].children.as_ref().unwrap()[0].meta, "orders · PK");
    }

    #[test]
    fn groups_foreign_keys_by_schema() {
        let fks = group_foreign_keys(vec![
            row(&["db1", "fk_a", "orders", "customers", "tenant_id", "tenant_id"]),
            row(&["db1", "fk_a", "orders", "customers", "cust_id", "id"]),
            row(&["db2", "fk_a", "orders", "customers", "cust_id", "id"]),
        ]);
        assert_eq!(fks.len(), 2);
        assert_eq!(fks[0].columns, ["tenant_id", "cust_id"]);
        assert_eq!(fks[1].columns, ["cust_id"]);
    }

    /// Opens connections with `crate::open`, as the app does: it also picks the TLS provider.
    /// Runs against a real server when `RBEAVER_MYSQL_TEST` is set, e.g.
    /// `RBEAVER_MYSQL_TEST=mysql://root:secret@localhost:3306/test cargo test -p rbeaver-drivers -- --ignored`.
    fn live_cfg(var: &str) -> Option<ConnectionConfig> {
        let url = std::env::var(var).ok()?;
        let o = Opts::from_url(&url).unwrap_or_else(|e| panic!("{var} must be a mysql:// URL: {e}"));
        let mut cfg = ConnectionConfig::new("test", Engine::MySql);
        cfg.host = o.get_ip_or_hostname().into_owned();
        cfg.port = Some(o.get_tcp_port());
        cfg.user = o.get_user().unwrap_or("root").into();
        cfg.password = o.get_pass().unwrap_or("").into();
        cfg.database = o.get_db_name().unwrap_or("").into();
        Some(cfg)
    }

    /// TLS against a server that has it (MySQL 8 generates certificates itself; MariaDB 11.4+ too):
    /// `RBEAVER_MYSQL_TLS_TEST=mysql://root:secret@localhost:3306/test cargo test -p rbeaver-drivers -- --ignored`.
    #[test]
    #[ignore = "requires RBEAVER_MYSQL_TLS_TEST"]
    fn live_server_tls_modes() {
        let Some(mut cfg) = live_cfg("RBEAVER_MYSQL_TLS_TEST") else { return };
        cfg.ssl.mode = SslMode::Require;
        let v = crate::open(&cfg, None).unwrap().server_version().unwrap();
        assert!(v.contains("TLSv1."), "require must encrypt: {v}");
        cfg.ssl.mode = SslMode::Default;
        let v = crate::open(&cfg, None).unwrap().server_version().unwrap();
        assert!(v.contains("TLSv1."), "the default (prefer) encrypts when the server can: {v}");
        cfg.ssl.mode = SslMode::Disable;
        let v = crate::open(&cfg, None).unwrap().server_version().unwrap();
        assert!(v.ends_with("not encrypted"), "disable must stay plain: {v}");
        // the server's self-generated certificate is not trusted by the system store
        cfg.ssl.mode = SslMode::VerifyFull;
        assert!(crate::open(&cfg, None).is_err(), "verify-full must reject an untrusted certificate");
    }

    #[test]
    #[ignore = "requires RBEAVER_MYSQL_TEST"]
    fn live_server_roundtrip() {
        let Some(cfg) = live_cfg("RBEAVER_MYSQL_TEST") else { return };
        let mut d = crate::open(&cfg, None).unwrap();
        assert!(!d.server_version().unwrap().is_empty());
        d.execute("drop table if exists rc_child, rc_parent", 10).unwrap();
        d.execute("create table rc_parent (id bigint primary key, name varchar(20) not null)", 10).unwrap();
        d.execute("create table rc_child (id bigint primary key, p bigint, foreign key (p) references rc_parent(id))", 10).unwrap();
        let r = d.execute("insert into rc_parent values (1, 'a'), (2, 'b'), (3, 'c')", 10).unwrap();
        assert_eq!(r.affected, Some(3));
        let r = d.execute("select * from rc_parent order by id", 2).unwrap();
        assert!(r.truncated);
        assert_eq!(r.rows[0], vec![Value::Int(1), Value::Text("a".into())]);
        assert!(matches!(d.execute("select * from rc_nope", 1), Err(DriverError::Query(_))));
        assert_eq!(d.table_info(None, "rc_child").unwrap().foreign_keys.len(), 1);
        assert!(!d.list_objects().unwrap().is_empty());
        d.execute("drop table rc_child, rc_parent", 10).unwrap();
    }
}
