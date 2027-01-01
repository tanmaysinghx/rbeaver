//! PostgreSQL driver on the synchronous `postgres` crate (pure Rust wire protocol).
//!
//! Why not sqlx: the worker thread model wants a blocking client, and `postgres`
//! exposes the protocol-level cancel request (`CancelToken`) that the Stop button needs.
//!
//! Values are fetched in the text format, so the grid shows exactly what `psql`
//! shows (timestamps, numerics, arrays, json …); a few types are converted to typed
//! [`Value`]s so they align and sort as numbers. Row-returning `SELECT`s run through a
//! server-side cursor so a 10M-row table only sends `fetch_size` rows over the wire.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use postgres::config::SslMode as PgSslMode;
use postgres::error::SqlState;
use postgres::{Client, Config, NoTls, SimpleQueryMessage};
use rbeaver_core::driver::CancelHandle;
use rbeaver_core::sql::{TokenKind, leading_keyword, tokenize};
use rbeaver_core::{
    Column, ColumnInfo, ConnectionConfig, Driver, DriverError, ForeignKey, IndexInfo, ObjectKind, ObjectNode, QueryResult, RoutineInfo,
    RoutineParam, SslMode, TableInfo, Value,
};
use tokio_postgres_rustls::MakeRustlsConnect;

use crate::sqlite::compact_count;
use crate::ssh::Tunnel;

const CURSOR: &str = "rbeaver_fetch";

pub struct PostgresDriver {
    client: Client,
    database: String,
    /// Whether the user opened a transaction (BEGIN … COMMIT/ROLLBACK). Tracked from the
    /// statements we run; the cursor fetch path only wraps its own BEGIN/COMMIT outside one.
    in_tx: bool,
    /// The TLS connector, when one is configured (the cancel request must use it too).
    tls: Option<MakeRustlsConnect>,
    /// Declared last: the connection says goodbye before its tunnel closes.
    tunnel: Option<Arc<Tunnel>>,
}

impl PostgresDriver {
    pub(crate) fn open(cfg: &ConnectionConfig, tunnel: Option<Arc<Tunnel>>) -> Result<Self, DriverError> {
        let user = if cfg.user.trim().is_empty() { default_user() } else { cfg.user.trim().to_string() };
        let database = if cfg.database.trim().is_empty() { user.clone() } else { cfg.database.trim().to_string() };
        let mut pg = Config::new();
        pg.host(if cfg.host.trim().is_empty() { "localhost" } else { cfg.host.trim() })
            .port(tunnel.as_ref().map_or(cfg.port.unwrap_or(5432), |t| t.addr().port()))
            .user(&user)
            .dbname(&database)
            .application_name(cfg.property("ApplicationName"))
            .connect_timeout(Duration::from_secs(cfg.property_number("connectTimeout").into()))
            .keepalives(cfg.property("tcpKeepAlive") == "true");
        if !cfg.property("options").is_empty() {
            pg.options(cfg.property("options"));
        }
        if !cfg.password.is_empty() {
            pg.password(&cfg.password);
        }
        if let Some(t) = &tunnel {
            // dial the tunnel, but keep the real host name for the TLS certificate check
            pg.hostaddr(t.addr().ip());
        }
        let (mut client, tls) = connect(&mut pg, cfg)?;
        if cfg.read_only {
            client.batch_execute("SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY").map_err(|e| DriverError::Connect(describe(&e)))?;
        }
        Ok(Self { client, database, in_tx: false, tls, tunnel })
    }

    /// "TLSv1.3" / "not encrypted" for this session (pg_stat_ssl, PostgreSQL 9.5+).
    fn tls_state(&mut self) -> Option<String> {
        let rows = self.rows("SELECT ssl, version FROM pg_stat_ssl WHERE pid = pg_backend_pid()").ok()?;
        let r = rows.into_iter().next()?;
        Some(if r.first().map(String::as_str) == Some("t") {
            r.get(1).cloned().unwrap_or_else(|| "TLS".into())
        } else {
            "not encrypted".into()
        })
    }

    /// Run a catalog query; NULLs become empty strings.
    fn rows(&mut self, sql: &str) -> Result<Vec<Vec<String>>, DriverError> {
        let msgs = self.client.simple_query(sql).map_err(err)?;
        Ok(msgs
            .into_iter()
            .filter_map(|m| match m {
                SimpleQueryMessage::Row(r) => Some((0..r.len()).map(|i| r.get(i).unwrap_or("").to_string()).collect()),
                _ => None,
            })
            .collect())
    }

    /// `DECLARE` a cursor for `sql`, move over `skip` rows and fetch `fetch_size + 1` rows from it.
    fn fetch_with_cursor(&mut self, sql: &str, skip: usize, fetch_size: usize, result: &mut QueryResult) -> Result<(), postgres::Error> {
        self.client.batch_execute("BEGIN")?;
        let run = |c: &mut Client| -> Result<Vec<SimpleQueryMessage>, postgres::Error> {
            c.batch_execute(&format!("DECLARE {CURSOR} NO SCROLL CURSOR FOR {sql}"))?;
            if skip > 0 {
                c.batch_execute(&format!("MOVE FORWARD {skip} FROM {CURSOR}"))?;
            }
            let count = if fetch_size == usize::MAX { "ALL".to_string() } else { (fetch_size + 1).to_string() };
            let msgs = c.simple_query(&format!("FETCH FORWARD {count} FROM {CURSOR}"))?;
            c.batch_execute(&format!("CLOSE {CURSOR}; COMMIT"))?;
            Ok(msgs)
        };
        match run(&mut self.client) {
            Ok(msgs) => {
                collect(msgs, 0, fetch_size, result);
                Ok(())
            }
            Err(e) => {
                let _ = self.client.batch_execute("ROLLBACK");
                Err(e)
            }
        }
    }

    fn track_transaction(&mut self, sql: &str) {
        if let Some(open) = tx_effect(sql) {
            self.in_tx = open;
        }
    }
}

/// `Some(true)` if `sql` opens a transaction block, `Some(false)` if it ends one.
fn tx_effect(sql: &str) -> Option<bool> {
    let mut words = tokenize(sql)
        .into_iter()
        .filter(|t| !matches!(t.kind, TokenKind::Whitespace | TokenKind::Comment))
        .map(|t| sql[t.range].to_ascii_uppercase());
    let first = words.next().unwrap_or_default();
    let second = words.next().unwrap_or_default();
    match first.as_str() {
        "BEGIN" | "START" => Some(true),
        "COMMIT" | "END" | "ABORT" => Some(false),
        "ROLLBACK" if second != "TO" => Some(false),
        "PREPARE" if second == "TRANSACTION" => Some(false),
        _ => None,
    }
}

/// Connect according to the SSL mode (DBeaver's SSL tab; libpq semantics).
fn connect(pg: &mut Config, cfg: &ConnectionConfig) -> Result<(Client, Option<MakeRustlsConnect>), DriverError> {
    let mode = cfg.ssl.effective_mode();
    let fail = |e: postgres::Error| DriverError::Connect(crate::tls::explain(describe(&e)));
    if mode == SslMode::Disable {
        pg.ssl_mode(PgSslMode::Disable);
        return pg.connect(NoTls).map(|c| (c, None)).map_err(fail);
    }
    let tls = MakeRustlsConnect::new(crate::tls::client_config(&cfg.ssl).map_err(|e| DriverError::Connect(format!("SSL: {e}")))?);
    match mode {
        SslMode::Allow => {
            // plain first; TLS only when the server refuses a plain connection
            pg.ssl_mode(PgSslMode::Disable);
            match pg.connect(NoTls) {
                Ok(c) => Ok((c, None)),
                Err(plain) => {
                    pg.ssl_mode(PgSslMode::Require);
                    pg.connect(tls.clone()).map(|c| (c, Some(tls))).map_err(|_| fail(plain))
                }
            }
        }
        SslMode::Prefer | SslMode::Default => {
            pg.ssl_mode(PgSslMode::Prefer);
            pg.connect(tls.clone()).map(|c| (c, Some(tls))).map_err(fail)
        }
        SslMode::Require | SslMode::VerifyCa | SslMode::VerifyFull => {
            pg.ssl_mode(PgSslMode::Require);
            pg.connect(tls.clone()).map(|c| (c, Some(tls))).map_err(fail)
        }
        SslMode::Disable => {
            pg.ssl_mode(PgSslMode::Disable);
            pg.connect(NoTls).map(|c| (c, None)).map_err(fail)
        }
    }
}

fn default_user() -> String {
    std::env::var("PGUSER").or_else(|_| std::env::var("USER")).or_else(|_| std::env::var("USERNAME")).unwrap_or_else(|_| "postgres".into())
}

/// Message + detail/hint/position, as DBeaver shows them.
fn describe(e: &postgres::Error) -> String {
    let Some(db) = e.as_db_error() else {
        let mut s = e.to_string();
        if let Some(src) = std::error::Error::source(e) {
            s = format!("{s}: {src}");
        }
        return s;
    };
    let mut s = format!("{}: {}", db.severity(), db.message());
    if let Some(d) = db.detail() {
        s.push_str(&format!("\n  Detail: {d}"));
    }
    if let Some(h) = db.hint() {
        s.push_str(&format!("\n  Hint: {h}"));
    }
    if let Some(postgres::error::ErrorPosition::Original(p)) = db.position() {
        s.push_str(&format!("\n  Position: {p}"));
    }
    s.push_str(&format!("\n  SQL state: {}", db.code().code()));
    s
}

fn err(e: postgres::Error) -> DriverError {
    if e.code() == Some(&SqlState::QUERY_CANCELED) { DriverError::Cancelled } else { DriverError::Query(describe(&e)) }
}

/// Convert one text-format value using the column's type name.
pub fn parse_value(type_name: &str, text: Option<&str>) -> Value {
    let Some(s) = text else { return Value::Null };
    let typed = match type_name {
        "bool" => match s {
            "t" => Some(Value::Bool(true)),
            "f" => Some(Value::Bool(false)),
            _ => None,
        },
        "int2" | "int4" | "int8" | "oid" | "xid" => s.parse().ok().map(Value::Int),
        "float4" | "float8" => s.parse().ok().map(Value::Float),
        "bytea" => s.strip_prefix("\\x").and_then(decode_hex).map(Value::Bytes),
        _ => None,
    };
    typed.unwrap_or_else(|| Value::Text(s.to_string()))
}

fn decode_hex(h: &str) -> Option<Vec<u8>> {
    if !h.len().is_multiple_of(2) {
        return None;
    }
    (0..h.len()).step_by(2).map(|i| u8::from_str_radix(&h[i..i + 2], 16).ok()).collect()
}

/// Fill `result` from simple-query messages (rows, row description, command tag).
fn collect(msgs: Vec<SimpleQueryMessage>, mut skip: usize, fetch_size: usize, result: &mut QueryResult) {
    for m in msgs {
        match m {
            SimpleQueryMessage::RowDescription(cols) if result.columns.is_empty() => {
                result.columns = cols.iter().map(|c| Column { name: c.name().to_string(), type_name: String::new() }).collect();
            }
            SimpleQueryMessage::Row(_) if skip > 0 => skip -= 1,
            SimpleQueryMessage::Row(r) => {
                if result.rows.len() >= fetch_size {
                    result.truncated = true;
                    continue;
                }
                let row = (0..r.len()).map(|i| parse_value(result.columns.get(i).map_or("", |c| c.type_name.as_str()), r.get(i))).collect();
                result.rows.push(row);
            }
            SimpleQueryMessage::CommandComplete(n) => result.affected = Some(n),
            _ => {}
        }
    }
    if result.is_query() {
        result.affected = None;
    }
}

/// Statements a cursor can be declared for.
fn cursorable(sql: &str) -> bool {
    matches!(leading_keyword(sql).as_str(), "SELECT" | "WITH" | "VALUES" | "TABLE")
}

#[derive(Default)]
struct SchemaObjects {
    tables: Vec<ObjectNode>,
    views: Vec<ObjectNode>,
    matviews: Vec<ObjectNode>,
    foreign: Vec<ObjectNode>,
    indexes: Vec<ObjectNode>,
    functions: Vec<ObjectNode>,
    sequences: Vec<ObjectNode>,
}

const SCHEMAS_SQL: &str = "SELECT nspname FROM pg_catalog.pg_namespace \
     WHERE nspname !~ '^pg_' AND nspname <> 'information_schema' ORDER BY nspname";

const RELATIONS_SQL: &str = "SELECT n.nspname, c.relname, c.relkind, greatest(c.reltuples, -1)::int8 \
     FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
     WHERE c.relkind IN ('r','p','v','m','f','S') AND n.nspname !~ '^pg_' AND n.nspname <> 'information_schema' \
       AND NOT c.relispartition \
     ORDER BY 1, 2";

const COLUMNS_SQL: &str = "SELECT n.nspname, c.relname, a.attname, pg_catalog.format_type(a.atttypid, a.atttypmod), \
       EXISTS (SELECT 1 FROM pg_catalog.pg_index i WHERE i.indrelid = c.oid AND i.indisprimary AND a.attnum = ANY(i.indkey)), \
       a.attnotnull \
     FROM pg_catalog.pg_attribute a \
     JOIN pg_catalog.pg_class c ON c.oid = a.attrelid JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
     WHERE a.attnum > 0 AND NOT a.attisdropped AND c.relkind IN ('r','p','v','m','f') \
       AND n.nspname !~ '^pg_' AND n.nspname <> 'information_schema' AND NOT c.relispartition \
     ORDER BY 1, 2, a.attnum";

const INDEXES_SQL: &str = "SELECT n.nspname, ic.relname, t.relname, i.indisprimary, i.indisunique \
     FROM pg_catalog.pg_index i \
     JOIN pg_catalog.pg_class ic ON ic.oid = i.indexrelid JOIN pg_catalog.pg_class t ON t.oid = i.indrelid \
     JOIN pg_catalog.pg_namespace n ON n.oid = ic.relnamespace \
     WHERE n.nspname !~ '^pg_' AND n.nspname <> 'information_schema' ORDER BY 1, 2";

const FUNCTIONS_SQL: &str = "SELECT n.nspname, p.proname || '(' || pg_catalog.pg_get_function_identity_arguments(p.oid) || ')', \
       CASE p.prokind WHEN 'p' THEN 'procedure' ELSE coalesce(pg_catalog.format_type(p.prorettype, NULL), '') END \
     FROM pg_catalog.pg_proc p JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace \
     WHERE p.prokind IN ('f','p') AND n.nspname !~ '^pg_' AND n.nspname <> 'information_schema' \
       AND NOT EXISTS (SELECT 1 FROM pg_catalog.pg_depend d WHERE d.objid = p.oid AND d.deptype = 'e') \
     ORDER BY 1, 2";

/// Build Database → schema → folders → objects → columns from catalog rows.
fn build_tree(
    database: &str,
    schemas: Vec<Vec<String>>,
    relations: Vec<Vec<String>>,
    columns: Vec<Vec<String>>,
    indexes: Vec<Vec<String>>,
    functions: Vec<Vec<String>>,
) -> Vec<ObjectNode> {
    let mut cols: BTreeMap<(String, String), Vec<ObjectNode>> = BTreeMap::new();
    for r in columns {
        let [schema, table, name, ty, pk, notnull] = <[String; 6]>::try_from(r).unwrap_or_default();
        let mut meta = ty;
        if pk == "t" {
            meta.push_str(" · PK");
        } else if notnull == "t" {
            meta.push_str(" · not null");
        }
        cols.entry((schema, table)).or_default().push(ObjectNode::leaf(ObjectKind::Column, name, meta));
    }
    let mut by_schema: BTreeMap<String, SchemaObjects> =
        schemas.into_iter().filter_map(|r| r.into_iter().next()).map(|s| (s, SchemaObjects::default())).collect();
    for r in relations {
        let [schema, name, kind, rows] = <[String; 4]>::try_from(r).unwrap_or_default();
        let Some(o) = by_schema.get_mut(&schema) else { continue };
        let children = Some(cols.remove(&(schema.clone(), name.clone())).unwrap_or_default());
        let count = rows.parse::<i64>().unwrap_or(-1);
        let meta = if count >= 0 { format!("~{}", compact_count(count)) } else { String::new() };
        match kind.as_str() {
            "r" | "p" => o.tables.push(ObjectNode { kind: ObjectKind::Table, name, meta, children }),
            "f" => o.foreign.push(ObjectNode { kind: ObjectKind::Table, name, meta: String::new(), children }),
            "v" => o.views.push(ObjectNode { kind: ObjectKind::View, name, meta: String::new(), children }),
            "m" => o.matviews.push(ObjectNode { kind: ObjectKind::View, name, meta, children }),
            "S" => o.sequences.push(ObjectNode::leaf(ObjectKind::Sequence, name, "")),
            _ => {}
        }
    }
    for r in indexes {
        let [schema, name, table, primary, unique] = <[String; 5]>::try_from(r).unwrap_or_default();
        let Some(o) = by_schema.get_mut(&schema) else { continue };
        let tag = if primary == "t" {
            "PK"
        } else if unique == "t" {
            "unique"
        } else {
            ""
        };
        let meta = if tag.is_empty() { table } else { format!("{table} · {tag}") };
        o.indexes.push(ObjectNode::leaf(ObjectKind::Index, name, meta));
    }
    for r in functions {
        let [schema, name, returns] = <[String; 3]>::try_from(r).unwrap_or_default();
        if let Some(o) = by_schema.get_mut(&schema) {
            o.functions.push(ObjectNode::leaf(ObjectKind::Function, name, returns));
        }
    }
    let schemas: Vec<ObjectNode> = by_schema
        .into_iter()
        .map(|(name, o)| {
            let mut folders = vec![ObjectNode::folder("Tables", o.tables), ObjectNode::folder("Views", o.views)];
            if !o.matviews.is_empty() {
                folders.push(ObjectNode::folder("Materialized Views", o.matviews));
            }
            if !o.foreign.is_empty() {
                folders.push(ObjectNode::folder("Foreign Tables", o.foreign));
            }
            folders.push(ObjectNode::folder("Indexes", o.indexes));
            folders.push(ObjectNode::folder("Functions", o.functions));
            folders.push(ObjectNode::folder("Sequences", o.sequences));
            ObjectNode { kind: ObjectKind::Schema, name, meta: String::new(), children: Some(folders) }
        })
        .collect();
    let meta = schemas.len().to_string();
    vec![ObjectNode { kind: ObjectKind::Database, name: database.to_string(), meta, children: Some(schemas) }]
}

impl Driver for PostgresDriver {
    fn server_version(&mut self) -> Result<String, DriverError> {
        let v = self.rows("SHOW server_version")?;
        let v = v.first().and_then(|r| r.first()).map(|s| s.split_whitespace().next().unwrap_or("").to_string()).unwrap_or_default();
        Ok(match self.tls_state() {
            Some(tls) => format!("PostgreSQL {v} · {tls}"),
            None => format!("PostgreSQL {v}"),
        })
    }

    fn list_objects(&mut self) -> Result<Vec<ObjectNode>, DriverError> {
        let schemas = self.rows(SCHEMAS_SQL)?;
        let relations = self.rows(RELATIONS_SQL)?;
        let columns = self.rows(COLUMNS_SQL)?;
        let indexes = self.rows(INDEXES_SQL)?;
        let functions = self.rows(FUNCTIONS_SQL)?;
        Ok(build_tree(&self.database, schemas, relations, columns, indexes, functions))
    }

    fn fetch_page(&mut self, sql: &str, skip: usize, fetch_size: usize) -> Result<QueryResult, DriverError> {
        let started = Instant::now();
        let sql = sql.trim().trim_end_matches(';').trim_end();
        let mut result = QueryResult { sql: sql.to_string(), ..Default::default() };

        // Describe first (Parse/Describe, no execution) to learn the column types.
        // Skipped inside a user transaction: a failed Parse there would abort it.
        let described = if self.in_tx { None } else { self.client.prepare(sql).ok() };
        if let Some(st) = &described {
            result.columns =
                st.columns().iter().map(|c| Column { name: c.name().to_string(), type_name: c.type_().name().to_string() }).collect();
        }

        let use_cursor = !self.in_tx && described.as_ref().is_some_and(|s| !s.columns().is_empty()) && cursorable(sql);
        drop(described);
        if use_cursor {
            match self.fetch_with_cursor(sql, skip, fetch_size, &mut result) {
                Ok(()) => {
                    result.elapsed = started.elapsed();
                    return Ok(result);
                }
                // e.g. data-modifying CTEs can't be in a cursor; fall back to a plain run
                Err(e) if e.code() == Some(&SqlState::FEATURE_NOT_SUPPORTED) => {}
                Err(e) => return Err(err(e)),
            }
        }
        let msgs = self.client.simple_query(sql).map_err(err)?;
        collect(msgs, skip, fetch_size, &mut result);
        self.track_transaction(sql);
        result.elapsed = started.elapsed();
        Ok(result)
    }

    fn cancel_handle(&self) -> CancelHandle {
        let token = self.client.cancel_token();
        let tls = self.tls.clone();
        let tunnel = self.tunnel.clone();
        Arc::new(move || {
            // the cancel request opens its own socket (over TLS when the session uses it); keep it off the UI thread
            let token = token.clone();
            let tls = tls.clone();
            let tunnel = tunnel.clone();
            std::thread::spawn(move || {
                let _open_until_sent = tunnel;
                let res = match tls {
                    Some(t) => token.cancel_query(t),
                    None => token.cancel_query(NoTls),
                };
                if let Err(e) = res {
                    log::warn!("cancel request failed: {e}");
                }
            });
        })
    }

    fn table_info(&mut self, schema: Option<&str>, table: &str) -> Result<TableInfo, DriverError> {
        let schema = schema.unwrap_or("public");
        let rel = format!("{}.{}", self.quote_ident(schema), self.quote_ident(table));
        let reg = format!("{}::regclass", lit(&rel));
        let mut info = TableInfo::default();
        for r in self.rows(&format!(
            "SELECT a.attname, pg_catalog.format_type(a.atttypid, a.atttypmod), NOT a.attnotnull, \
               coalesce(pg_catalog.pg_get_expr(d.adbin, d.adrelid), ''), \
               EXISTS (SELECT 1 FROM pg_catalog.pg_index i WHERE i.indrelid = a.attrelid AND i.indisprimary AND a.attnum = ANY(i.indkey)) \
             FROM pg_catalog.pg_attribute a LEFT JOIN pg_catalog.pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
             WHERE a.attrelid = {reg} AND a.attnum > 0 AND NOT a.attisdropped ORDER BY a.attnum"
        ))? {
            let [name, type_name, nullable, default, pk] = <[String; 5]>::try_from(r).unwrap_or_default();
            info.columns.push(ColumnInfo { name, type_name, nullable: nullable == "t", default, pk: pk == "t" });
        }
        let mut index_ddl = Vec::new();
        for r in self.rows(&format!(
            "SELECT ic.relname, i.indisunique, i.indisprimary, pg_catalog.pg_get_indexdef(i.indexrelid), \
               (SELECT string_agg(a.attname, ',' ORDER BY k.ord) FROM unnest(i.indkey) WITH ORDINALITY k(attnum, ord) \
                  JOIN pg_catalog.pg_attribute a ON a.attrelid = i.indrelid AND a.attnum = k.attnum) \
             FROM pg_catalog.pg_index i JOIN pg_catalog.pg_class ic ON ic.oid = i.indexrelid WHERE i.indrelid = {reg} ORDER BY 1"
        ))? {
            let [name, unique, primary, def, cols] = <[String; 5]>::try_from(r).unwrap_or_default();
            if primary != "t" {
                index_ddl.push(format!("{def};"));
            }
            info.indexes.push(IndexInfo {
                name,
                columns: cols.split(',').filter(|c| !c.is_empty()).map(str::to_string).collect(),
                unique: unique == "t",
                primary: primary == "t",
            });
        }
        info.foreign_keys = self.fks(&format!("c.conrelid = {reg}"))?;
        let constraints = self.rows(&format!(
            "SELECT conname, pg_catalog.pg_get_constraintdef(oid) FROM pg_catalog.pg_constraint WHERE conrelid = {reg} ORDER BY contype DESC, conname"
        ))?;
        let mut lines: Vec<String> = info
            .columns
            .iter()
            .map(|c| {
                let mut l = format!("    {} {}", self.quote_ident(&c.name), c.type_name);
                if !c.default.is_empty() {
                    l.push_str(&format!(" DEFAULT {}", c.default));
                }
                if !c.nullable {
                    l.push_str(" NOT NULL");
                }
                l
            })
            .collect();
        lines.extend(constraints.iter().map(|r| format!("    CONSTRAINT {} {}", self.quote_ident(&r[0]), r[1])));
        info.ddl = format!("CREATE TABLE {rel} (\n{}\n);", lines.join(",\n"));
        if !index_ddl.is_empty() {
            info.ddl.push_str(&format!("\n\n{}", index_ddl.join("\n")));
        }
        Ok(info)
    }

    fn routine_info(&mut self, schema: Option<&str>, name: &str) -> Result<RoutineInfo, DriverError> {
        let schema = schema.unwrap_or("public");
        let (base_name, ident_args) = match name.split_once('(') {
            Some((b, rest)) => (b.trim(), Some(rest.trim_end_matches(')').trim())),
            None => (name.trim(), None),
        };
        let arg_clause = match ident_args {
            Some(args) => format!("AND pg_catalog.pg_get_function_identity_arguments(p.oid) = {}", lit(args)),
            None => String::new(),
        };
        let rows = self.rows(&format!(
            "SELECT p.oid::text, p.prokind::text, l.lanname, \
               coalesce(pg_catalog.pg_get_function_result(p.oid), ''), \
               pg_catalog.pg_get_functiondef(p.oid), \
               pg_catalog.pg_get_function_arguments(p.oid) \
             FROM pg_catalog.pg_proc p \
             JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace \
             JOIN pg_catalog.pg_language l ON l.oid = p.prolang \
             WHERE n.nspname = {} AND p.proname = {} {arg_clause} \
             ORDER BY p.oid LIMIT 1",
            lit(schema),
            lit(base_name)
        ))?;
        let Some(r) = rows.into_iter().next() else {
            return Err(DriverError::Query(format!("Routine \"{schema}.{name}\" was not found.")));
        };
        let [_oid, prokind, language, returns, def, args_text] = <[String; 6]>::try_from(r).unwrap_or_default();
        let kind = if prokind == "p" { "procedure" } else { "function" }.to_string();
        let definition = if def.trim_end().ends_with(';') { format!("{}\n", def.trim_end()) } else { format!("{};\n", def.trim_end()) };
        let parameters = parse_pg_args(&args_text);
        Ok(RoutineInfo { name: name.to_string(), schema: Some(schema.to_string()), kind, language, returns, definition, parameters })
    }

    fn foreign_keys(&mut self, schema: Option<&str>) -> Result<Vec<ForeignKey>, DriverError> {
        self.fks(&format!("n.nspname = {}", lit(schema.unwrap_or("public"))))
    }
}

fn lit(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Parse `pg_get_function_arguments(oid)` output like
/// `"IN p_id bigint, OUT p_total numeric DEFAULT 0, text"`.
fn parse_pg_args(args: &str) -> Vec<RoutineParam> {
    let trimmed = args.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (i, ch) in trimmed.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(trimmed[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(trimmed[start..].trim());
    parts
        .into_iter()
        .filter(|p| !p.is_empty())
        .map(|raw| {
            let mut toks = raw.split_whitespace();
            let first = toks.next().unwrap_or("");
            let (mode, rest) = if matches!(first, "IN" | "OUT" | "INOUT" | "VARIADIC") {
                (first.to_string(), raw[first.len()..].trim())
            } else {
                ("IN".to_string(), raw)
            };
            let rest = rest.split(" DEFAULT ").next().unwrap_or(rest).trim();
            match rest.split_once(char::is_whitespace) {
                Some((name, ty)) => RoutineParam { name: name.trim_matches('"').to_string(), mode, type_name: ty.trim().to_string() },
                None => RoutineParam { name: String::new(), mode, type_name: rest.to_string() },
            }
        })
        .collect()
}

impl PostgresDriver {
    fn fks(&mut self, condition: &str) -> Result<Vec<ForeignKey>, DriverError> {
        let rows = self.rows(&format!(
            "SELECT c.conname, t.relname, rt.relname, \
               (SELECT string_agg(a.attname, ',' ORDER BY k.ord) FROM unnest(c.conkey) WITH ORDINALITY k(attnum, ord) \
                  JOIN pg_catalog.pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = k.attnum), \
               (SELECT string_agg(a.attname, ',' ORDER BY k.ord) FROM unnest(c.confkey) WITH ORDINALITY k(attnum, ord) \
                  JOIN pg_catalog.pg_attribute a ON a.attrelid = c.confrelid AND a.attnum = k.attnum) \
             FROM pg_catalog.pg_constraint c \
             JOIN pg_catalog.pg_class t ON t.oid = c.conrelid JOIN pg_catalog.pg_class rt ON rt.oid = c.confrelid \
             JOIN pg_catalog.pg_namespace n ON n.oid = t.relnamespace \
             WHERE c.contype = 'f' AND {condition} ORDER BY 2, 1"
        ))?;
        let split = |s: &str| s.split(',').filter(|c| !c.is_empty()).map(str::to_string).collect::<Vec<_>>();
        Ok(rows
            .into_iter()
            .map(|r| {
                let [name, table, ref_table, cols, ref_cols] = <[String; 5]>::try_from(r).unwrap_or_default();
                ForeignKey { name, table, columns: split(&cols), ref_table, ref_columns: split(&ref_cols) }
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(cells: &[&str]) -> Vec<String> {
        cells.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_text_values() {
        assert_eq!(parse_value("int8", Some("42")), Value::Int(42));
        assert_eq!(parse_value("float8", Some("1.5")), Value::Float(1.5));
        assert_eq!(parse_value("bool", Some("t")), Value::Bool(true));
        assert_eq!(parse_value("bytea", Some("\\x00ff")), Value::Bytes(vec![0, 255]));
        assert_eq!(parse_value("numeric", Some("12.30")), Value::Text("12.30".into()));
        assert_eq!(parse_value("timestamptz", None), Value::Null);
        assert_eq!(parse_value("", Some("x")), Value::Text("x".into()));
    }

    #[test]
    fn only_selects_use_cursors() {
        assert!(cursorable("select 1"));
        assert!(cursorable("WITH x AS (SELECT 1) SELECT * FROM x"));
        assert!(!cursorable("insert into t values (1) returning id"));
        assert!(!cursorable("explain select 1"));
        assert!(!cursorable("show search_path"));
    }

    #[test]
    fn builds_navigator_tree() {
        let tree = build_tree(
            "shop",
            vec![row(&["public"]), row(&["audit"])],
            vec![
                row(&["public", "orders", "r", "612048"]),
                row(&["public", "v_orders", "v", "-1"]),
                row(&["public", "orders_id_seq", "S", "1"]),
            ],
            vec![row(&["public", "orders", "id", "bigint", "t", "t"]), row(&["public", "orders", "note", "text", "f", "f"])],
            vec![row(&["public", "orders_pkey", "orders", "t", "t"])],
            vec![row(&["public", "total(integer)", "numeric"])],
        );
        let db = &tree[0];
        assert_eq!((db.kind, db.name.as_str(), db.meta.as_str()), (ObjectKind::Database, "shop", "2"));
        let schemas = db.children.as_ref().unwrap();
        assert_eq!(schemas.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["audit", "public"]);
        let public = schemas[1].children.as_ref().unwrap();
        let names: Vec<&str> = public.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["Tables", "Views", "Indexes", "Functions", "Sequences"]);
        let orders = &public[0].children.as_ref().unwrap()[0];
        assert_eq!(orders.meta, "~612K");
        let cols = orders.children.as_ref().unwrap();
        assert_eq!(cols[0].meta, "bigint · PK");
        assert_eq!(cols[1].meta, "text");
        assert_eq!(public[2].children.as_ref().unwrap()[0].meta, "orders · PK");
        assert_eq!(public[3].children.as_ref().unwrap()[0].kind, ObjectKind::Function);
        assert_eq!(public[4].children.as_ref().unwrap()[0].kind, ObjectKind::Sequence);
    }

    #[test]
    fn parses_pg_routine_arguments() {
        let params = parse_pg_args("IN p_id bigint, OUT p_total numeric(10, 2) DEFAULT 0, text");
        assert_eq!(
            params,
            vec![
                RoutineParam { name: "p_id".into(), mode: "IN".into(), type_name: "bigint".into() },
                RoutineParam { name: "p_total".into(), mode: "OUT".into(), type_name: "numeric(10, 2)".into() },
                RoutineParam { name: String::new(), mode: "IN".into(), type_name: "text".into() },
            ]
        );
        assert!(parse_pg_args("   ").is_empty());
    }

    #[test]
    fn tracks_user_transactions() {
        assert_eq!(tx_effect("begin"), Some(true));
        assert_eq!(tx_effect("START TRANSACTION ISOLATION LEVEL SERIALIZABLE"), Some(true));
        assert_eq!(tx_effect("rollback to savepoint s"), None);
        assert_eq!(tx_effect("rollback /* keep */ to savepoint s"), None);
        assert_eq!(tx_effect("rollback"), Some(false));
        assert_eq!(tx_effect("commit"), Some(false));
        assert_eq!(tx_effect("update t set a = 1"), None);
    }

    /// Runs against a real server when `RBEAVER_PG_TEST` is set, e.g.
    /// `RBEAVER_PG_TEST=postgres://postgres:secret@localhost/postgres cargo test -p rbeaver-drivers -- --ignored`.
    fn live_cfg(var: &str) -> Option<ConnectionConfig> {
        let url = std::env::var(var).ok()?;
        let pg: Config = url.parse().unwrap_or_else(|e| panic!("{var} must be a postgres:// URL: {e}"));
        let mut cfg = ConnectionConfig::new("test", rbeaver_core::Engine::Postgres);
        if let Some(postgres::config::Host::Tcp(h)) = pg.get_hosts().first() {
            cfg.host = h.clone();
        }
        cfg.port = pg.get_ports().first().copied();
        cfg.user = pg.get_user().unwrap_or("postgres").into();
        cfg.database = pg.get_dbname().unwrap_or("postgres").into();
        cfg.password = pg.get_password().map(|p| String::from_utf8_lossy(p).into_owned()).unwrap_or_default();
        Some(cfg)
    }

    /// TLS against a server started with `ssl=on` and a self-signed certificate:
    /// `RBEAVER_PG_TLS_TEST=postgres://postgres:secret@localhost/postgres cargo test -p rbeaver-drivers -- --ignored`.
    #[test]
    #[ignore = "requires RBEAVER_PG_TLS_TEST"]
    fn live_server_tls_modes() {
        let Some(mut cfg) = live_cfg("RBEAVER_PG_TLS_TEST") else { return };
        cfg.ssl.mode = SslMode::Require;
        let mut d = crate::open(&cfg, None).unwrap();
        let v = d.server_version().unwrap();
        assert!(v.contains("TLSv1."), "require must encrypt: {v}");
        // a query and a cancel request over the TLS session
        assert_eq!(d.execute("select 1", 1).unwrap().rows.len(), 1);
        (d.cancel_handle())();
        cfg.ssl.mode = SslMode::Default;
        let v = crate::open(&cfg, None).unwrap().server_version().unwrap();
        assert!(v.contains("TLSv1."), "the default (prefer) encrypts when the server can: {v}");
        cfg.ssl.mode = SslMode::Disable;
        let v = crate::open(&cfg, None).unwrap().server_version().unwrap();
        assert!(v.ends_with("not encrypted"), "disable must stay plain: {v}");
        cfg.ssl.mode = SslMode::VerifyFull;
        let err = crate::open(&cfg, None).err().expect("verify-full must reject a self-signed certificate").to_string();
        assert!(err.to_lowercase().contains("certificate") || err.to_lowercase().contains("tls"), "{err}");
    }

    #[test]
    #[ignore = "requires RBEAVER_PG_TEST"]
    fn live_server_roundtrip() {
        let Some(cfg) = live_cfg("RBEAVER_PG_TEST") else { return };
        let mut d = crate::open(&cfg, None).unwrap();
        assert!(d.server_version().unwrap().starts_with("PostgreSQL "));
        d.execute("create temp table rc_t (id int8 primary key, name text, ok bool)", 10).unwrap();
        let r = d.execute("insert into rc_t select g, 'n' || g, g % 2 = 0 from generate_series(1, 50) g", 10).unwrap();
        assert_eq!(r.affected, Some(50));
        let r = d.execute("select * from rc_t order by id;", 10).unwrap();
        assert_eq!(r.rows.len(), 10);
        assert!(r.truncated);
        assert_eq!(r.columns[0].type_name, "int8");
        assert_eq!(r.rows[1], vec![Value::Int(2), Value::Text("n2".into()), Value::Bool(true)]);
        let r = d.execute("select * from rc_t where false", 10).unwrap();
        assert!(r.is_query() && r.rows.is_empty());
        assert!(matches!(d.execute("select * from nope", 10), Err(DriverError::Query(_))));
        d.execute("begin", 10).unwrap();
        d.execute("delete from rc_t", 10).unwrap();
        d.execute("rollback", 10).unwrap();
        assert_eq!(d.execute("select count(*) from rc_t", 10).unwrap().rows[0][0], Value::Int(50));
        assert!(!d.list_objects().unwrap().is_empty());
        d.execute("create schema if not exists rc_test", 10).unwrap();
        d.execute("drop table if exists rc_test.child, rc_test.parent", 10).unwrap();
        d.execute("create table rc_test.parent (id int8 primary key, name text not null default 'x')", 10).unwrap();
        d.execute("create table rc_test.child (id int8 primary key, parent_id int8 references rc_test.parent(id))", 10).unwrap();
        let info = d.table_info(Some("rc_test"), "child").unwrap();
        assert_eq!(info.columns.len(), 2);
        assert_eq!(info.foreign_keys[0].ref_table, "parent");
        assert!(info.ddl.contains("CREATE TABLE"));
        assert_eq!(d.foreign_keys(Some("rc_test")).unwrap().len(), 1);
        d.execute("drop schema rc_test cascade", 10).unwrap();
    }
}
