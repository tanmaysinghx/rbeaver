//! ClickHouse over its HTTP interface (port 8123, or 8443 with TLS).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rbeaver_core::driver::CancelHandle;
use rbeaver_core::sql::{can_run_again, leading_keyword};
use rbeaver_core::{
    Column, ColumnInfo, ConnectionConfig, Driver, DriverError, IndexInfo, ObjectKind, ObjectNode, QueryResult, SslMode, TableInfo, Value,
};
use reqwest::{Client, Response};
use tokio::runtime::Runtime;
use tokio::sync::Notify;

use crate::sqlite::compact_count;
use crate::ssh::Tunnel;

/// One JSON array per line: the column names, their types, then the rows.
const FORMAT: &str = "JSONCompactEachRowWithNamesAndTypes";
const SYSTEM: &str = "('system', 'INFORMATION_SCHEMA', 'information_schema')";

/// Error codes of ClickHouse itself.
const READONLY: &str = "164";
const CANCELLED: &str = "394";
const SESSION_LOCKED: &str = "(SESSION_IS_LOCKED)";

#[derive(Clone)]
struct Http {
    client: Client,
    url: String,
    user: String,
    password: String,
}

pub struct ClickHouseDriver {
    http: Http,
    database: String,
    read_only: bool,
    /// Keeps `SET` and temporary tables from one statement to the next.
    session: String,
    /// The user may not change settings: no session, no server-side row limit.
    bare: bool,
    /// Query id of the statement now running, for the cancel button.
    running: Arc<Mutex<Option<String>>>,
    cancel: Arc<Notify>,
    runtime: Runtime,
    /// Declared last: requests end before their tunnel closes.
    _tunnel: Option<Arc<Tunnel>>,
}

/// Unique enough to tell this program's sessions and queries from any other's.
fn new_id() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("rbeaver-{:x}-{nanos:x}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))
}

fn connect_error(e: reqwest::Error) -> DriverError {
    // reqwest's own text stops at "error sending request"; the reason is further down
    let mut text = e.to_string();
    let mut source = std::error::Error::source(&e);
    while let Some(s) = source {
        text = s.to_string();
        source = s.source();
    }
    DriverError::Connect(crate::tls::explain(text))
}

impl Http {
    async fn send(&self, sql: &str, params: &[(&str, &str)]) -> Result<Response, DriverError> {
        let mut req = self.client.post(&self.url).query(params).body(sql.to_string());
        if !self.user.is_empty() {
            req = req.header("X-ClickHouse-User", &self.user).header("X-ClickHouse-Key", &self.password);
        }
        let resp = req.send().await.map_err(connect_error)?;
        if resp.status().is_success() {
            return Ok(resp);
        }
        let code = resp.headers().get("X-ClickHouse-Exception-Code").and_then(|c| c.to_str().ok()).unwrap_or("").to_string();
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        Err(if code == CANCELLED {
            DriverError::Cancelled
        } else if text.trim().is_empty() {
            DriverError::Query(format!("the server answered {status}"))
        } else {
            DriverError::Query(readable(&text))
        })
    }
}

/// `Code: 60. DB::Exception: Table x doesn't exist. (UNKNOWN_TABLE) (version 26.1 (official build))` without the frame.
fn readable(text: &str) -> String {
    let text = &text[text.find("Code: ").unwrap_or(0)..];
    let text = text.split("\n__exception__").next().unwrap_or(text).trim();
    let text = text.rfind(" (version ").map_or(text, |i| &text[..i]);
    match text.split_once("DB::Exception: ") {
        Some((_, message)) => message.trim().to_string(),
        None => text.to_string(),
    }
}

impl ClickHouseDriver {
    pub(crate) fn open(cfg: &ConnectionConfig, tunnel: Option<Arc<Tunnel>>) -> Result<Self, DriverError> {
        crate::install_tls_provider();
        let port = cfg.port.unwrap_or(8123);
        let mut ssl = cfg.ssl.clone();
        // HTTP can't switch to TLS on the way: without a choice the well-known TLS ports decide
        let tls = match ssl.mode {
            SslMode::Default | SslMode::Prefer | SslMode::Allow if matches!(port, 443 | 8443 | 9440) => {
                ssl.mode = SslMode::VerifyFull;
                true
            }
            _ => ssl.tls_required(),
        };
        let host = cfg.host.trim();
        let mut client = Client::builder().connect_timeout(Duration::from_millis(cfg.property_number("connection_timeout").into()));
        if tls {
            let config = crate::tls::client_config(&ssl).map_err(|e| DriverError::Connect(format!("SSL: {e}")))?;
            client = client.tls_backend_preconfigured(config);
        }
        let mut port = port;
        if let Some(t) = &tunnel {
            // the certificate is still checked against the server's own name
            port = t.addr().port();
            client = client.resolve(host, t.addr());
        }
        let host = if tunnel.is_some() && host.parse::<std::net::IpAddr>().is_ok() {
            "127.0.0.1".to_string() // an address isn't looked up, so it can't be redirected
        } else if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]")
        } else {
            host.to_string()
        };
        let http = Http {
            client: client.build().map_err(connect_error)?,
            url: format!("{}://{host}:{port}/", if tls { "https" } else { "http" }),
            user: cfg.user.trim().to_string(),
            password: cfg.password.clone(),
        };
        let mut d = Self {
            http,
            database: cfg.database.trim().to_string(),
            read_only: cfg.read_only,
            session: new_id(),
            bare: false,
            running: Arc::default(),
            cancel: Arc::default(),
            runtime: tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| DriverError::Connect(e.to_string()))?,
            _tunnel: tunnel,
        };
        let as_connect = |e| match e {
            DriverError::Query(m) => DriverError::Connect(m),
            e => e,
        };
        if let Err(e) = d.query("SELECT 1", 0, 1) {
            if !d.refused_settings(&e) {
                return Err(as_connect(e));
            }
            d.bare = true;
            d.query("SELECT 1", 0, 1).map_err(as_connect)?;
        }
        Ok(d)
    }

    fn refused_settings(&self, e: &DriverError) -> bool {
        matches!(e, DriverError::Query(m) if m.contains("(READONLY)") || m.contains(&format!("Code: {READONLY}")) || m.contains("in readonly mode"))
    }

    fn query(&mut self, sql: &str, skip: usize, fetch_size: usize) -> Result<QueryResult, DriverError> {
        match self.query_once(sql, skip, fetch_size) {
            // the statement cancelled last is still winding down: leave its session behind
            Err(DriverError::Query(m)) if m.contains(SESSION_LOCKED) => {
                self.session = new_id();
                self.query_once(sql, skip, fetch_size)
            }
            r => r,
        }
    }

    fn query_once(&self, sql: &str, skip: usize, fetch_size: usize) -> Result<QueryResult, DriverError> {
        let started = Instant::now();
        let id = new_id();
        let limit = skip.saturating_add(fetch_size).saturating_add(1);
        let limit_text = limit.to_string();
        let mut params = vec![("default_format", FORMAT), ("query_id", &id)];
        if !self.database.is_empty() {
            params.push(("database", &self.database));
        }
        if !self.bare {
            params.extend([
                ("session_id", self.session.as_str()),
                ("session_timeout", "3600"),
                // numbers JSON can't hold exactly come as text
                ("output_format_json_quote_64bit_integers", "1"),
                ("output_format_json_quote_decimals", "1"),
                ("output_format_json_quote_denormals", "1"),
                // a query nobody waits for any more stops by itself
                ("cancel_http_readonly_queries_on_client_close", "1"),
            ]);
            if self.read_only {
                params.push(("readonly", "2")); // 2: settings may still change
            }
            // only for plain queries: the limit could also cut short what an INSERT … SELECT copies
            if limit < usize::MAX && can_run_again(sql) {
                params.extend([("max_result_rows", limit_text.as_str()), ("result_overflow_mode", "break")]);
            }
        }
        *self.running.lock().unwrap() = Some(id.clone());
        let result = self.runtime.block_on(async {
            tokio::select! {
                r = async { read(self.http.send(sql, &params).await?, sql, skip, fetch_size).await } => r,
                _ = self.cancel.notified() => Err(DriverError::Cancelled),
            }
        });
        *self.running.lock().unwrap() = None;
        result.map(|mut r| {
            r.elapsed = started.elapsed();
            r
        })
    }

    fn rows(&mut self, sql: &str) -> Result<Vec<Vec<String>>, DriverError> {
        let text = |v: Value| if v.is_null() { String::new() } else { v.to_string() };
        Ok(self.query(sql, 0, usize::MAX)?.rows.into_iter().map(|r| r.into_iter().map(text).collect()).collect())
    }
}

/// The body of an answer, line by line as it arrives.
struct Lines {
    resp: Response,
    buffer: Vec<u8>,
    /// Start of the part of `buffer` not handed out yet.
    at: usize,
}

impl Lines {
    async fn more(&mut self) -> Result<bool, DriverError> {
        let chunk = self.resp.chunk().await.map_err(|e| DriverError::Query(format!("connection lost: {e}")))?;
        if let Some(c) = &chunk {
            self.buffer.drain(..self.at);
            self.at = 0;
            self.buffer.extend_from_slice(c);
        }
        Ok(chunk.is_some())
    }

    async fn next(&mut self) -> Result<Option<Vec<serde_json::Value>>, DriverError> {
        let mut searched = 0;
        let end = loop {
            if let Some(i) = self.buffer[self.at + searched..].iter().position(|b| *b == b'\n') {
                break self.at + searched + i + 1;
            }
            searched = self.buffer.len() - self.at;
            if !self.more().await? {
                break self.buffer.len();
            }
        };
        if end == self.at {
            return Ok(None);
        }
        if let Ok(row) = serde_json::from_slice(&self.buffer[self.at..end]) {
            self.at = end;
            return Ok(Some(row));
        }
        // an error after the first rows went out is written into the answer
        let text = self.rest().await?;
        let cancelled = text.contains(&format!("Code: {CANCELLED}."));
        Err(if cancelled { DriverError::Cancelled } else { DriverError::Query(readable(&text)) })
    }

    async fn rest(&mut self) -> Result<String, DriverError> {
        while self.more().await? {}
        Ok(String::from_utf8_lossy(&self.buffer[self.at..]).into_owned())
    }
}

async fn read(resp: Response, sql: &str, skip: usize, fetch_size: usize) -> Result<QueryResult, DriverError> {
    let header = |name: &str| resp.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let mut result = QueryResult { sql: sql.to_string(), ..Default::default() };
    let written = serde_json::from_str::<serde_json::Value>(&header("X-ClickHouse-Summary"))
        .ok()
        .and_then(|s| s["written_rows"].as_str().and_then(|n| n.parse().ok()));
    let format = header("X-ClickHouse-Format");
    let mut lines = Lines { resp, buffer: Vec::new(), at: 0 };
    if !format.is_empty() && format != FORMAT {
        // the statement has a FORMAT clause of its own: show what it produced
        let text = lines.rest().await?;
        result.columns = vec![Column { name: format, type_name: "String".into() }];
        result.rows = text.lines().skip(skip).take(fetch_size).map(|l| vec![Value::Text(l.into())]).collect();
        result.truncated = text.lines().count() > skip.saturating_add(fetch_size);
        return Ok(result);
    }
    let Some(names) = lines.next().await? else {
        result.affected = Some(written.unwrap_or(0));
        return Ok(result);
    };
    let types = lines.next().await?.unwrap_or_default();
    let text = |v: &serde_json::Value| v.as_str().unwrap_or("").to_string();
    result.columns = names.iter().zip(&types).map(|(n, t)| Column { name: text(n), type_name: text(t) }).collect();
    let mut passed = 0;
    while let Some(row) = lines.next().await? {
        if passed < skip {
            passed += 1;
            continue;
        }
        if result.rows.len() >= fetch_size {
            result.truncated = true;
            break;
        }
        result.rows.push(row.into_iter().zip(&result.columns).map(|(v, c)| value(v, &c.type_name)).collect());
    }
    Ok(result)
}

/// `LowCardinality(Nullable(Int64))` → `Int64`
fn bare_type(mut t: &str) -> &str {
    while let Some(inner) = ["Nullable(", "LowCardinality("].iter().find_map(|p| t.strip_prefix(p)).and_then(|r| r.strip_suffix(')')) {
        t = inner;
    }
    t
}

fn value(v: serde_json::Value, type_name: &str) -> Value {
    let t = bare_type(type_name);
    match v {
        serde_json::Value::Null => Value::Null,
        serde_json::Value::Bool(b) => Value::Bool(b),
        serde_json::Value::Number(n) => match (n.as_i64(), n.as_f64()) {
            (Some(i), _) if !t.starts_with("Float") => Value::Int(i),
            (None, _) if n.is_u64() => Value::Text(n.to_string()),
            (_, Some(f)) => Value::Float(f),
            _ => Value::Text(n.to_string()),
        },
        serde_json::Value::String(s) => match t {
            _ if t.starts_with("Int") || t.starts_with("UInt") => s.parse().map(Value::Int).unwrap_or(Value::Text(s)),
            _ if t.starts_with("Float") => s.parse().map(Value::Float).unwrap_or(Value::Text(s)),
            _ => Value::Text(s),
        },
        // arrays, tuples, maps
        v => Value::Text(v.to_string()),
    }
}

fn lit(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

impl Driver for ClickHouseDriver {
    fn server_version(&mut self) -> Result<String, DriverError> {
        let v = self.rows("SELECT version()")?;
        Ok(format!("ClickHouse {}", v.first().and_then(|r| r.first()).map(String::as_str).unwrap_or("")))
    }

    fn list_objects(&mut self) -> Result<Vec<ObjectNode>, DriverError> {
        let mut columns: HashMap<(String, String), Vec<ObjectNode>> = HashMap::new();
        let sql = format!(
            "SELECT database, table, name, type FROM system.columns WHERE database NOT IN {SYSTEM} ORDER BY database, table, position"
        );
        for r in self.rows(&sql)? {
            if let [db, table, name, ty] = r.as_slice() {
                columns.entry((db.clone(), table.clone())).or_default().push(ObjectNode::leaf(ObjectKind::Column, name, ty));
            }
        }
        let mut databases: Vec<(String, Vec<ObjectNode>, Vec<ObjectNode>)> = self
            .rows(&format!("SELECT name FROM system.databases WHERE name NOT IN {SYSTEM} ORDER BY name"))?
            .into_iter()
            .filter_map(|mut r| Some((r.pop()?, Vec::new(), Vec::new())))
            .collect();
        // ".inner…" tables hold the data of materialized views
        let sql = format!(
            "SELECT database, name, engine, total_rows FROM system.tables \
             WHERE database NOT IN {SYSTEM} AND NOT is_temporary AND NOT startsWith(name, '.inner') ORDER BY database, name"
        );
        for r in self.rows(&sql)? {
            let [db, name, engine, rows] = r.as_slice() else { continue };
            let Some((_, tables, views)) = databases.iter_mut().find(|d| d.0 == *db) else { continue };
            let view = engine.ends_with("View");
            let node = ObjectNode {
                kind: if view { ObjectKind::View } else { ObjectKind::Table },
                name: name.clone(),
                meta: rows.parse().map(compact_count).unwrap_or_default(),
                children: Some(columns.remove(&(db.clone(), name.clone())).unwrap_or_default()),
            };
            if view { views.push(node) } else { tables.push(node) }
        }
        Ok(databases
            .into_iter()
            .map(|(name, tables, views)| ObjectNode {
                kind: ObjectKind::Schema,
                name,
                meta: String::new(),
                children: Some(vec![ObjectNode::folder("Tables", tables), ObjectNode::folder("Views", views)]),
            })
            .collect())
    }

    fn fetch_page(&mut self, sql: &str, skip: usize, fetch_size: usize) -> Result<QueryResult, DriverError> {
        if matches!(leading_keyword(sql).as_str(), "BEGIN" | "START" | "COMMIT" | "ROLLBACK") {
            return Err(DriverError::Query("ClickHouse has no transactions: every statement takes effect at once.".into()));
        }
        self.query(sql, skip, fetch_size)
    }

    fn cancel_handle(&self) -> CancelHandle {
        let (http, running, cancel) = (self.http.clone(), self.running.clone(), self.cancel.clone());
        Arc::new(move || {
            let Some(id) = running.lock().unwrap().clone() else { return };
            cancel.notify_waiters();
            let http = http.clone();
            // The answer is no longer waited for. Also ask the server to stop, which not every user may do; not on the
            // caller's thread, which draws the window.
            std::thread::spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
                let sql = format!("KILL QUERY WHERE query_id = {} ASYNC", lit(&id));
                if let Err(e) = rt.block_on(http.send(&sql, &[])) {
                    log::info!("cancel: {e}");
                }
            });
        })
    }

    fn table_info(&mut self, schema: Option<&str>, table: &str) -> Result<TableInfo, DriverError> {
        let db = match schema {
            Some(s) => lit(s),
            None => "currentDatabase()".into(),
        };
        let of = format!("database = {db} AND table = {}", lit(table));
        let mut info = TableInfo::default();
        for r in self.rows(&format!(
            "SELECT name, type, trim(concat(default_kind, ' ', default_expression)), is_in_primary_key FROM system.columns WHERE {of} ORDER BY position"
        ))? {
            if let [name, ty, default, pk] = r.as_slice() {
                info.columns.push(ColumnInfo {
                    name: name.clone(),
                    type_name: ty.clone(),
                    nullable: ty.contains("Nullable("),
                    default: default.strip_prefix("DEFAULT ").unwrap_or(default).to_string(),
                    pk: pk == "1",
                });
            }
        }
        let name = lit(table);
        for r in self.rows(&format!("SELECT create_table_query, primary_key FROM system.tables WHERE database = {db} AND name = {name}"))? {
            if let [ddl, key] = r.as_slice() {
                info.ddl = format!("{ddl};");
                if !key.is_empty() {
                    // ClickHouse's primary key orders the data; it doesn't make rows unique
                    info.indexes.push(IndexInfo { name: "PRIMARY KEY".into(), columns: vec![key.clone()], unique: false, primary: true });
                }
            }
        }
        // hidden from some users, and not worth failing for
        for r in self.rows(&format!("SELECT name, expr FROM system.data_skipping_indices WHERE {of} ORDER BY name")).unwrap_or_default() {
            if let [name, expr] = r.as_slice() {
                info.indexes.push(IndexInfo { name: name.clone(), columns: vec![expr.clone()], unique: false, primary: false });
            }
        }
        Ok(info)
    }

    fn quote_ident(&self, ident: &str) -> String {
        format!("\"{}\"", ident.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    use rbeaver_core::Engine;

    use super::*;

    /// Answers each request with the next of `replies` (status line and headers, body); returns the requests seen.
    fn server(replies: Vec<(&'static str, String)>) -> (ConnectionConfig, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut cfg = ConnectionConfig::new("ch", Engine::ClickHouse);
        cfg.host = "127.0.0.1".into();
        cfg.port = Some(listener.local_addr().unwrap().port());
        cfg.user = "me".into();
        cfg.password = "pw".into();
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let log = seen.clone();
        std::thread::spawn(move || {
            for (head, body) in replies {
                let (mut s, _) = listener.accept().unwrap();
                let mut r = BufReader::new(s.try_clone().unwrap());
                let (mut request, mut len) = (String::new(), 0);
                loop {
                    let mut l = String::new();
                    r.read_line(&mut l).unwrap();
                    if let Some(n) = l.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = n.trim().parse().unwrap();
                    }
                    if l == "\r\n" {
                        break;
                    }
                    request.push_str(&l);
                }
                let mut sql = vec![0; len];
                r.read_exact(&mut sql).unwrap();
                request.push_str(&String::from_utf8(sql).unwrap());
                log.lock().unwrap().push(request);
                write!(s, "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        (cfg, seen)
    }

    const ONE: &str = "[\"1\"]\n[\"UInt8\"]\n[1]\n";

    #[test]
    fn reads_rows_and_types() {
        let body = "[\"id\",\"big\",\"f\",\"tags\",\"note\"]\n[\"UInt64\",\"UInt64\",\"Float64\",\"Array(String)\",\"LowCardinality(Nullable(String))\"]\n\
                    [\"7\",\"18446744073709551615\",2,[\"a\"],null]\n[\"8\",\"1\",\"inf\",[],\"12\"]\n[\"9\",\"1\",0,[],\"\"]\n";
        let (cfg, seen) = server(vec![("200 OK", ONE.into()), ("200 OK", body.into())]);
        let mut d = ClickHouseDriver::open(&cfg, None).unwrap();
        let r = d.execute("SELECT * FROM t", 2).unwrap();
        assert!(r.truncated);
        assert_eq!(
            r.rows[0],
            [Value::Int(7), Value::Text("18446744073709551615".into()), Value::Float(2.0), Value::Text("[\"a\"]".into()), Value::Null]
        );
        assert_eq!(r.rows[1][2], Value::Float(f64::INFINITY));
        assert_eq!(r.rows[1][4], Value::Text("12".into()), "text stays text");
        let seen = seen.lock().unwrap();
        let last = seen[1].to_lowercase();
        assert!(last.contains("max_result_rows=3") && last.contains("x-clickhouse-user: me"), "{last}");
    }

    #[test]
    fn errors_are_readable() {
        let not_found = "Code: 60. DB::Exception: Table default.x does not exist. (UNKNOWN_TABLE) (version 26.1.1.1 (official build))\n";
        let late = "[\"n\"]\n[\"UInt8\"]\n[1]\nCode: 395. DB::Exception: Value passed to 'throwIf' is non-zero. (X) (version 26.1)\n";
        let (cfg, _) = server(vec![
            ("200 OK", ONE.into()),
            ("404 Not Found\r\nX-ClickHouse-Exception-Code: 60", not_found.into()),
            ("200 OK", late.into()),
            ("200 OK\r\nX-ClickHouse-Summary: {\"written_rows\":\"3\"}", String::new()),
        ]);
        let mut d = ClickHouseDriver::open(&cfg, None).unwrap();
        assert_eq!(d.execute("SELECT * FROM x", 9).unwrap_err().to_string(), "Table default.x does not exist. (UNKNOWN_TABLE)");
        assert_eq!(d.execute("SELECT 1", 9).unwrap_err().to_string(), "Value passed to 'throwIf' is non-zero. (X)");
        assert_eq!(d.execute("INSERT INTO t VALUES (1), (2), (3)", 9).unwrap().affected, Some(3));
        assert!(d.execute("BEGIN", 1).unwrap_err().to_string().contains("no transactions"));
    }

    #[test]
    fn users_without_settings_can_connect() {
        let refused = "Code: 164. DB::Exception: Cannot modify 'readonly' setting in readonly mode. (READONLY) (version 26.1)";
        let (cfg, seen) = server(vec![("500 Internal Server Error", refused.into()), ("200 OK", ONE.into())]);
        assert!(ClickHouseDriver::open(&cfg, None).unwrap().bare);
        assert!(!seen.lock().unwrap()[1].contains("session_id"));
    }

    /// Runs against a real server when `RBEAVER_CLICKHOUSE_TEST` is `host port user password`, e.g. ClickHouse's public
    /// demo: `sql-clickhouse.clickhouse.com 443 demo -` (`-`: no password).
    #[test]
    #[ignore = "requires RBEAVER_CLICKHOUSE_TEST"]
    fn live_round_trip() {
        let Ok(spec) = std::env::var("RBEAVER_CLICKHOUSE_TEST") else { return };
        let parts: Vec<&str> = spec.split_whitespace().collect();
        let mut cfg = ConnectionConfig::new("live", Engine::ClickHouse);
        (cfg.host, cfg.port, cfg.user) = (parts[0].into(), parts[1].parse().ok(), parts[2].into());
        cfg.password = parts[3].trim_start_matches('-').into();
        let mut d = crate::connect(&cfg).unwrap();
        println!("{}", d.server_version().unwrap());
        let r = d.execute("SELECT number, toString(number) AS s, number / 4 AS q FROM numbers(1000)", 10).unwrap();
        assert_eq!((r.rows.len(), r.truncated), (10, true));
        assert_eq!(r.rows[6], [Value::Int(6), Value::Text("6".into()), Value::Float(1.5)]);
        let page = d.fetch_page("SELECT number FROM numbers(1000) ORDER BY number", 995, 10).unwrap();
        assert_eq!((page.rows.len(), page.truncated), (5, false));
        assert_eq!(page.rows[0], [Value::Int(995)]);
        assert!(d.execute("SELECT nope", 1).unwrap_err().to_string().contains("nope"));
        let tree = d.list_objects().unwrap();
        let (db, table) = tree
            .iter()
            .find_map(|db| Some((db.name.clone(), db.children.as_ref()?[0].children.as_ref()?.first()?.name.clone())))
            .expect("a table");
        let info = d.table_info(Some(&db), &table).unwrap();
        println!("{} databases; {db}.{table}: {} columns, indexes {:?}", tree.len(), info.columns.len(), info.indexes);
        assert!(!info.columns.is_empty() && info.ddl.starts_with("CREATE"));
        // cancelled from another thread, like the button does
        let cancel = d.cancel_handle();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(800));
            cancel();
        });
        let started = Instant::now();
        let r = d.execute("SELECT count() FROM numbers(100000000000) WHERE sipHash64(number) = 1", 1);
        assert!(
            matches!(r, Err(DriverError::Cancelled)) && started.elapsed() < Duration::from_secs(3),
            "{r:?} after {:?}",
            started.elapsed()
        );
        assert_eq!(d.execute("SELECT 5", 1).unwrap().rows[0], [Value::Int(5)], "the connection still works");
    }
}
