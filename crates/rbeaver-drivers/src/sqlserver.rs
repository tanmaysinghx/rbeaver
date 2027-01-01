//! Microsoft SQL Server and Azure SQL over TDS.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use rbeaver_core::driver::CancelHandle;
use rbeaver_core::sql::{TokenKind, can_run_again, leading_keyword, lexable, tokenize, tsql_only_reads};
use rbeaver_core::{
    Column, ColumnInfo, ConnectionConfig, Driver, DriverError, Engine, ForeignKey, IndexInfo, ObjectKind, ObjectNode, QueryResult,
    RoutineInfo, RoutineParam, SslMode, TableInfo, Value,
};
use tiberius::{AuthMethod, Client, ColumnData, ColumnType, Config, EncryptionLevel, FromSql, QueryItem, SqlBrowser};
use tokio::net::TcpStream;
use tokio::runtime::Runtime;
use tokio::sync::Notify;
use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};

use crate::sqlite::compact_count;
use crate::ssh::Tunnel;

type Session = Client<Compat<TcpStream>>;

/// What SQL Server Management Studio sets too. `"x"` has to be a name, not a text.
const SESSION: &str = "SET QUOTED_IDENTIFIER ON; SET ANSI_NULLS ON; SET ANSI_PADDING ON; SET ANSI_WARNINGS ON; \
                       SET CONCAT_NULL_YIELDS_NULL ON; SET ARITHABORT ON; SET TEXTSIZE 2147483647";

pub struct SqlServerDriver {
    client: Session,
    database: String,
    read_only: bool,
    /// A transaction was begun by a statement of its own and not ended yet.
    in_tx: bool,
    cancel: Arc<Notify>,
    runtime: Runtime,
    /// Declared last: the connection ends before its tunnel closes.
    _tunnel: Option<Arc<Tunnel>>,
}

/// One result set of a batch.
struct Set {
    columns: Vec<Column>,
    rows: Vec<Vec<Value>>,
    truncated: bool,
}

fn message(e: &tiberius::error::Error) -> String {
    match e {
        tiberius::error::Error::Server(t) if t.line() > 1 => format!("{} (line {})", t.message(), t.line()),
        tiberius::error::Error::Server(t) => t.message().to_string(),
        e => e.to_string(),
    }
}

fn query_error(e: tiberius::error::Error) -> DriverError {
    DriverError::Query(message(&e))
}

fn connect_error(e: impl std::fmt::Display) -> DriverError {
    DriverError::Connect(crate::tls::explain(e.to_string()))
}

/// `host\INSTANCE` → the two parts.
fn split_instance(host: &str) -> (&str, Option<&str>) {
    match host.trim().split_once('\\') {
        Some((h, i)) if !i.trim().is_empty() => (h.trim(), Some(i.trim())),
        Some((h, _)) => (h.trim(), None),
        None => (host.trim(), None),
    }
}

fn configure(cfg: &ConnectionConfig) -> Result<Config, DriverError> {
    let mut c = Config::new();
    let (host, instance) = split_instance(&cfg.host);
    c.host(host);
    c.application_name(cfg.property("applicationName"));
    c.handshake_timeout(Some(Duration::from_secs(cfg.property_number("loginTimeout").into())));
    c.readonly(cfg.property("applicationIntent") == "ReadOnly");
    let port = cfg.port.unwrap_or(1433);
    match instance {
        // the server's browser service knows the port of a named instance; one other than the usual was typed on purpose
        Some(i) if port == 1433 => c.instance_name(i),
        _ => c.port(port),
    }
    if !cfg.database.trim().is_empty() {
        c.database(cfg.database.trim());
    }
    let ssl = &cfg.ssl;
    c.encryption(match ssl.effective_mode() {
        SslMode::Disable => EncryptionLevel::NotSupported,
        SslMode::Allow => EncryptionLevel::Off, // the server still gets the password encrypted
        SslMode::Default | SslMode::Prefer => EncryptionLevel::On,
        SslMode::Require | SslMode::VerifyCa | SslMode::VerifyFull => EncryptionLevel::Required,
    });
    let file = |p: &str| crate::tls::expand_home(p.trim());
    if ssl.cert_check() == rbeaver_core::connection::CertCheck::None {
        c.trust_cert();
    } else if !ssl.ca_cert.trim().is_empty() {
        c.trust_cert_ca(file(&ssl.ca_cert));
    }
    if !ssl.client_cert.trim().is_empty() {
        c.client_certificate(file(&ssl.client_cert), file(&ssl.client_key));
    }
    c.authentication(authentication(cfg)?);
    Ok(c)
}

/// `DOMAIN\user` signs in with that Windows account, no user at all with the one RBeaver runs as.
fn authentication(cfg: &ConnectionConfig) -> Result<AuthMethod, DriverError> {
    let user = cfg.user.trim();
    if !user.is_empty() && !user.contains('\\') {
        return Ok(AuthMethod::sql_server(user, &cfg.password));
    }
    #[cfg(windows)]
    return Ok(if user.is_empty() { AuthMethod::Integrated } else { AuthMethod::windows(user, &cfg.password) });
    #[cfg(not(windows))]
    Err(DriverError::Connect("Signing in with a Windows account only works on Windows. Enter a SQL Server user.".into()))
}

async fn dial(config: &Config, instance: bool, tunnel: Option<&Tunnel>) -> Result<TcpStream, DriverError> {
    if let Some(t) = tunnel {
        return TcpStream::connect(t.addr()).await.map_err(connect_error);
    }
    if !instance {
        return TcpStream::connect(config.get_addr()).await.map_err(connect_error);
    }
    TcpStream::connect_named(config).await.map_err(|e| {
        connect_error(format!("{}. The instance's port is asked from SQL Server Browser (UDP 1434); you can also enter it.", message(&e)))
    })
}

async fn sign_in(cfg: &ConnectionConfig, tunnel: Option<&Tunnel>) -> Result<Session, DriverError> {
    let mut config = configure(cfg)?;
    let named = split_instance(&cfg.host).1.is_some() && cfg.port.unwrap_or(1433) == 1433;
    if named && tunnel.is_some() {
        return Err(DriverError::Connect("Through an SSH tunnel, enter the port of the instance instead of its name.".into()));
    }
    let mut instance = named;
    let mut may_go_plain = matches!(cfg.ssl.effective_mode(), SslMode::Prefer);
    // a server may send its clients elsewhere, or have no encryption
    for _ in 0..4 {
        let tcp = dial(&config, instance, tunnel).await?;
        let _ = tcp.set_nodelay(true);
        match Client::connect(config.clone(), tcp.compat_write()).await {
            Ok(c) => return Ok(c),
            Err(tiberius::error::Error::Routing { host, port }) => {
                if tunnel.is_some() {
                    return Err(DriverError::Connect(format!(
                        "The server redirects to {host}:{port}, which the SSH tunnel doesn't lead to. Enter that address instead."
                    )));
                }
                config.host(host.split('\\').next().unwrap_or(&host));
                config.port(port);
                instance = false;
            }
            Err(tiberius::error::Error::Protocol(m)) if may_go_plain && m.contains("encryption level") => {
                may_go_plain = false;
                config.encryption(EncryptionLevel::NotSupported);
            }
            Err(e) => return Err(connect_error(message(&e))),
        }
    }
    Err(DriverError::Connect("The server keeps redirecting to other servers.".into()))
}

fn type_name(t: ColumnType) -> &'static str {
    use ColumnType::*;
    match t {
        Null => "",
        Bit | Bitn => "bit",
        Int1 => "tinyint",
        Int2 => "smallint",
        Int4 | Intn => "int",
        Int8 => "bigint",
        Datetime4 => "smalldatetime",
        Float4 => "real",
        Float8 | Floatn => "float",
        Money => "money",
        Money4 => "smallmoney",
        Datetime | Datetimen => "datetime",
        Guid => "uniqueidentifier",
        Decimaln | Numericn => "decimal",
        Daten => "date",
        Timen => "time",
        Datetime2 => "datetime2",
        DatetimeOffsetn => "datetimeoffset",
        BigVarBin => "varbinary",
        BigVarChar => "varchar",
        BigBinary => "binary",
        BigChar => "char",
        NVarchar => "nvarchar",
        NChar => "nchar",
        Xml => "xml",
        Udt => "udt",
        Text => "text",
        Image => "image",
        NText => "ntext",
        SSVariant => "sql_variant",
    }
}

/// The time of day with as many decimals as it needs; SQL Server reads at most seven.
fn clock(t: chrono::NaiveTime) -> String {
    use chrono::Timelike;
    let whole = format!("{:02}:{:02}:{:02}", t.hour(), t.minute(), t.second());
    let ticks = format!("{:07}", t.nanosecond() % 1_000_000_000 / 100);
    match ticks.trim_end_matches('0') {
        "" => whole,
        fraction => format!("{whole}.{fraction}"),
    }
}

fn value(data: &ColumnData<'static>, ty: ColumnType) -> Value {
    let text = |s: Option<String>| s.map_or(Value::Null, Value::Text);
    // a date the server can't mean is shown as missing rather than ending the whole result
    let date_time = |d: &ColumnData<'static>| {
        text(chrono::NaiveDateTime::from_sql(d).ok().flatten().map(|t| format!("{} {}", t.date(), clock(t.time()))))
    };
    match data {
        ColumnData::U8(v) => v.map_or(Value::Null, |v| Value::Int(v.into())),
        ColumnData::I16(v) => v.map_or(Value::Null, |v| Value::Int(v.into())),
        ColumnData::I32(v) => v.map_or(Value::Null, |v| Value::Int(v.into())),
        ColumnData::I64(v) => v.map_or(Value::Null, Value::Int),
        // by way of its text, 0.1 stays 0.1
        ColumnData::F32(v) => v.map_or(Value::Null, |v| Value::Float(v.to_string().parse().unwrap_or(v.into()))),
        ColumnData::F64(Some(v)) if matches!(ty, ColumnType::Money | ColumnType::Money4) => Value::Text(format!("{v:.4}")),
        ColumnData::F64(v) => v.map_or(Value::Null, Value::Float),
        ColumnData::Bit(v) => v.map_or(Value::Null, Value::Bool),
        ColumnData::String(v) => text(v.as_ref().map(|s| s.to_string())),
        ColumnData::Guid(v) => text(v.map(|g| g.to_string().to_uppercase())),
        ColumnData::Binary(v) => v.as_ref().map_or(Value::Null, |b| Value::Bytes(b.to_vec())),
        ColumnData::Numeric(v) => text(v.map(|n| if n.scale() == 0 { n.value().to_string() } else { n.to_string() })),
        ColumnData::Xml(v) => text(v.as_ref().map(|x| x.to_string())),
        ColumnData::DateTime(_) | ColumnData::SmallDateTime(_) | ColumnData::DateTime2(_) => date_time(data),
        ColumnData::Date(_) => text(chrono::NaiveDate::from_sql(data).ok().flatten().map(|d| d.to_string())),
        ColumnData::Time(_) => text(chrono::NaiveTime::from_sql(data).ok().flatten().map(clock)),
        ColumnData::DateTimeOffset(_) => {
            let t = chrono::DateTime::<chrono::FixedOffset>::from_sql(data).ok().flatten();
            text(t.map(|t| {
                let local = t.naive_local();
                format!("{} {} {}", local.date(), clock(local.time()), t.offset())
            }))
        }
    }
}

/// Run a batch. `skip` and `keep` apply to the rows of each result set. With `stop_early` the rest isn't waited for once
/// `keep` is reached: only for batches that do nothing but read.
async fn run(client: &mut Session, sql: &str, skip: usize, keep: usize, stop_early: bool) -> Result<Vec<Set>, DriverError> {
    let mut sets: Vec<Set> = Vec::new();
    let mut types: Vec<ColumnType> = Vec::new();
    let mut passed = 0;
    let mut stopped = false;
    {
        let mut stream = client.simple_query(sql).await.map_err(query_error)?;
        while let Some(item) = stream.next().await {
            match item.map_err(query_error)? {
                QueryItem::Metadata(m) => {
                    types = m.columns().iter().map(|c| c.column_type()).collect();
                    let columns = m
                        .columns()
                        .iter()
                        .map(|c| Column { name: c.name().into(), type_name: type_name(c.column_type()).into() })
                        .collect();
                    sets.push(Set { columns, rows: Vec::new(), truncated: false });
                    passed = 0;
                }
                QueryItem::Row(row) => {
                    let Some(set) = sets.last_mut() else { continue };
                    if passed < skip {
                        passed += 1;
                    } else if set.rows.len() < keep {
                        set.rows.push(row.cells().zip(&types).map(|((_, d), t)| value(d, *t)).collect());
                    } else {
                        set.truncated = true;
                        if stop_early {
                            stopped = true;
                            break;
                        }
                    }
                }
            }
        }
    }
    if stopped {
        client.cancel_query().await.map_err(query_error)?;
    }
    Ok(sets)
}

/// The app's transaction statements in T-SQL.
fn translate(sql: &str) -> Option<String> {
    let words: Vec<String> = sql.trim().trim_end_matches(';').split_whitespace().map(str::to_ascii_uppercase).collect();
    let name = sql.trim().trim_end_matches(';').split_whitespace().last().unwrap_or("");
    match words.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["BEGIN"] | ["BEGIN", "WORK"] | ["START", "TRANSACTION"] => Some("BEGIN TRANSACTION".into()),
        ["SAVEPOINT", _] => Some(format!("SAVE TRANSACTION {name}")),
        ["ROLLBACK", "TO", _] | ["ROLLBACK", "TO", "SAVEPOINT", _] => Some(format!("ROLLBACK TRANSACTION {name}")),
        // savepoints end with their transaction
        ["RELEASE", _] | ["RELEASE", "SAVEPOINT", _] => Some(String::new()),
        _ => None,
    }
}

/// Whether `sql` changes rows and so has a count to report.
fn changes_rows(sql: &str) -> bool {
    match leading_keyword(sql).as_str() {
        "INSERT" | "UPDATE" | "DELETE" | "MERGE" => true,
        "WITH" => !can_run_again(&lexable(sql, Engine::SqlServer)),
        _ => false,
    }
}

impl SqlServerDriver {
    pub(crate) fn open(cfg: &ConnectionConfig, tunnel: Option<Arc<Tunnel>>) -> Result<Self, DriverError> {
        crate::install_tls_provider();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(connect_error)?;
        let client = runtime.block_on(async {
            let signed_in = async {
                let mut c = sign_in(cfg, tunnel.as_deref()).await?;
                run(&mut c, SESSION, 0, 0, false).await?;
                Ok(c)
            };
            // looking for an instance, connecting and signing in
            let limit = Duration::from_secs(u64::from(cfg.property_number("loginTimeout")) * 2);
            tokio::time::timeout(limit, signed_in).await.unwrap_or_else(|_| Err(DriverError::Connect("The server doesn't answer.".into())))
        })?;
        let mut d = Self {
            client,
            database: String::new(),
            read_only: cfg.read_only,
            in_tx: false,
            cancel: Arc::default(),
            runtime,
            _tunnel: tunnel,
        };
        d.database = d.rows("SELECT DB_NAME()")?.pop().and_then(|mut r| r.pop()).unwrap_or_default();
        Ok(d)
    }

    fn batch(&mut self, sql: &str, skip: usize, keep: usize, stop_early: bool) -> Result<Vec<Set>, DriverError> {
        let Self { client, cancel, runtime, .. } = self;
        runtime.block_on(async {
            let done = tokio::select! {
                r = run(client, sql, skip, keep, stop_early) => Some(r),
                _ = cancel.notified() => None,
            };
            match done {
                Some(r) => r,
                None => {
                    // the server confirms, then the connection is free again
                    match tokio::time::timeout(Duration::from_secs(10), client.cancel_query()).await {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => log::warn!("cancel: {}", message(&e)),
                        Err(_) => log::warn!("cancel: no answer from the server"),
                    }
                    Err(DriverError::Cancelled)
                }
            }
        })
    }

    fn rows(&mut self, sql: &str) -> Result<Vec<Vec<String>>, DriverError> {
        let text = |v: Value| match v {
            Value::Null => String::new(),
            Value::Bool(b) => if b { "1" } else { "0" }.into(),
            v => v.to_string(),
        };
        let first = self.batch(sql, 0, usize::MAX, false)?.into_iter().next();
        Ok(first.map(|s| s.rows).unwrap_or_default().into_iter().map(|r| r.into_iter().map(text).collect()).collect())
    }

    /// Some errors make the server roll the whole transaction back. What runs next would then be committed at once,
    /// although the app shows an open transaction, so begin a new one.
    fn keep_transaction(&mut self, e: DriverError) -> DriverError {
        let open = self.rows("SELECT @@TRANCOUNT").ok().and_then(|r| r.first()?.first()?.parse::<i64>().ok());
        if open != Some(0) {
            return e;
        }
        let begun = self.batch("BEGIN TRANSACTION", 0, 0, false).is_ok();
        self.in_tx = begun;
        let note = "The server rolled back the whole transaction, including earlier changes.";
        match e {
            DriverError::Query(m) => DriverError::Query(format!("{m}\n{note}")),
            DriverError::Cancelled => DriverError::Query(format!("query cancelled\n{note}")),
            e => e,
        }
    }

    fn explain(&mut self, sql: &str) -> Result<Vec<Set>, DriverError> {
        // while this is on, statements are planned but not run
        self.batch("SET SHOWPLAN_ALL ON", 0, 0, false)?;
        let plan = self.batch(sql, 0, usize::MAX, false);
        self.batch("SET SHOWPLAN_ALL OFF", 0, 0, false)?;
        // one table for all steps, also when the batch has several statements
        plan.map(|sets| {
            let mut sets = sets.into_iter();
            let mut first = sets.next();
            if let Some(f) = &mut first {
                sets.filter(|s| s.columns == f.columns).for_each(|s| f.rows.extend(s.rows));
            }
            first.into_iter().collect()
        })
    }
}

fn lit(s: &str) -> String {
    format!("N'{}'", s.replace('\'', "''"))
}

/// The type of a row `c` of sys.columns or sys.parameters, `t` being its sys.types row.
const TYPE: &str = "CASE WHEN t.is_user_defined = 1 THEN SCHEMA_NAME(t.schema_id) + N'.' + t.name \
    WHEN t.name IN (N'varchar', N'char', N'varbinary', N'binary') \
      THEN t.name + N'(' + CASE c.max_length WHEN -1 THEN N'max' ELSE CAST(c.max_length AS nvarchar(10)) END + N')' \
    WHEN t.name IN (N'nvarchar', N'nchar') \
      THEN t.name + N'(' + CASE c.max_length WHEN -1 THEN N'max' ELSE CAST(c.max_length / 2 AS nvarchar(10)) END + N')' \
    WHEN t.name IN (N'decimal', N'numeric') \
      THEN t.name + N'(' + CAST(c.precision AS nvarchar(3)) + N',' + CAST(c.scale AS nvarchar(3)) + N')' \
    WHEN t.name IN (N'datetime2', N'datetimeoffset', N'time') THEN t.name + N'(' + CAST(c.scale AS nvarchar(3)) + N')' \
    ELSE t.name END";

/// 1 for a column `c` of the primary key.
const IS_PK: &str = "CASE WHEN EXISTS (SELECT 1 FROM sys.index_columns ic JOIN sys.indexes i \
      ON i.object_id = ic.object_id AND i.index_id = ic.index_id AND i.is_primary_key = 1 \
      WHERE ic.object_id = c.object_id AND ic.column_id = c.column_id) THEN 1 ELSE 0 END";

const SCHEMAS_SQL: &str = "SELECT s.name FROM sys.schemas s WHERE s.name NOT IN (N'sys', N'INFORMATION_SCHEMA') \
     AND (s.name = N'dbo' OR (s.schema_id < 16384 AND s.name <> N'guest') OR EXISTS (SELECT 1 FROM sys.objects o WHERE o.schema_id = s.schema_id)) \
     ORDER BY s.name";
const OBJECTS_SQL: &str = "SELECT SCHEMA_NAME(o.schema_id), o.name, RTRIM(o.type), \
       CASE WHEN o.type = 'U' THEN (SELECT SUM(p.rows) FROM sys.partitions p WHERE p.object_id = o.object_id AND p.index_id IN (0, 1)) END, \
       OBJECT_NAME(o.parent_object_id) \
     FROM sys.objects o WHERE o.is_ms_shipped = 0 \
       AND o.type IN ('U', 'V', 'SO', 'P', 'PC', 'FN', 'IF', 'TF', 'FS', 'FT', 'AF', 'TR') ORDER BY 1, 2";
const INDEXES_SQL: &str = "SELECT SCHEMA_NAME(o.schema_id), i.name, o.name, i.is_primary_key, i.is_unique \
     FROM sys.indexes i JOIN sys.objects o ON o.object_id = i.object_id \
     WHERE o.is_ms_shipped = 0 AND o.type IN ('U', 'V') AND i.name IS NOT NULL ORDER BY 1, 2";

fn columns_sql() -> String {
    format!(
        "SELECT SCHEMA_NAME(o.schema_id), o.name, c.name, {TYPE}, {IS_PK}, c.is_nullable \
         FROM sys.columns c JOIN sys.objects o ON o.object_id = c.object_id JOIN sys.types t ON t.user_type_id = c.user_type_id \
         WHERE o.is_ms_shipped = 0 AND o.type IN ('U', 'V') ORDER BY o.object_id, c.column_id"
    )
}

#[derive(Default)]
struct SchemaObjects {
    tables: Vec<ObjectNode>,
    views: Vec<ObjectNode>,
    indexes: Vec<ObjectNode>,
    procedures: Vec<ObjectNode>,
    functions: Vec<ObjectNode>,
    triggers: Vec<ObjectNode>,
    sequences: Vec<ObjectNode>,
}

fn build_tree(
    database: &str,
    schemas: Vec<Vec<String>>,
    objects: Vec<Vec<String>>,
    columns: Vec<Vec<String>>,
    indexes: Vec<Vec<String>>,
) -> Vec<ObjectNode> {
    let mut cols: HashMap<(String, String), Vec<ObjectNode>> = HashMap::new();
    for r in columns {
        let [schema, table, name, mut meta, pk, nullable] = <[String; 6]>::try_from(r).unwrap_or_default();
        if pk == "1" {
            meta.push_str(" · PK");
        } else if nullable == "0" {
            meta.push_str(" · not null");
        }
        cols.entry((schema, table)).or_default().push(ObjectNode::leaf(ObjectKind::Column, name, meta));
    }
    let mut by_schema: BTreeMap<String, SchemaObjects> =
        schemas.into_iter().filter_map(|r| r.into_iter().next()).map(|s| (s, SchemaObjects::default())).collect();
    for r in objects {
        let [schema, name, kind, rows, parent] = <[String; 5]>::try_from(r).unwrap_or_default();
        let Some(o) = by_schema.get_mut(&schema) else { continue };
        let mut relation = |kind, meta| {
            let children = Some(cols.remove(&(schema.clone(), name.clone())).unwrap_or_default());
            ObjectNode { kind, name: name.clone(), meta, children }
        };
        match kind.as_str() {
            "U" => o.tables.push(relation(ObjectKind::Table, rows.parse().map(compact_count).unwrap_or_default())),
            "V" => o.views.push(relation(ObjectKind::View, String::new())),
            "SO" => o.sequences.push(ObjectNode::leaf(ObjectKind::Sequence, name, "")),
            "P" | "PC" => o.procedures.push(ObjectNode::leaf(ObjectKind::Function, name, "")),
            "TR" => o.triggers.push(ObjectNode::leaf(ObjectKind::Trigger, name, parent)),
            "IF" | "TF" | "FT" => o.functions.push(ObjectNode::leaf(ObjectKind::Function, name, "table")),
            _ => o.functions.push(ObjectNode::leaf(ObjectKind::Function, name, "")),
        }
    }
    for r in indexes {
        let [schema, name, table, primary, unique] = <[String; 5]>::try_from(r).unwrap_or_default();
        let Some(o) = by_schema.get_mut(&schema) else { continue };
        let meta = match (primary.as_str(), unique.as_str()) {
            ("1", _) => format!("{table} · PK"),
            (_, "1") => format!("{table} · unique"),
            _ => table,
        };
        o.indexes.push(ObjectNode::leaf(ObjectKind::Index, name, meta));
    }
    let schemas: Vec<ObjectNode> = by_schema
        .into_iter()
        .map(|(name, o)| ObjectNode {
            kind: ObjectKind::Schema,
            name,
            meta: String::new(),
            children: Some(vec![
                ObjectNode::folder("Tables", o.tables),
                ObjectNode::folder("Views", o.views),
                ObjectNode::folder("Indexes", o.indexes),
                ObjectNode::folder("Procedures", o.procedures),
                ObjectNode::folder("Functions", o.functions),
                ObjectNode::folder("Triggers", o.triggers),
                ObjectNode::folder("Sequences", o.sequences),
            ]),
        })
        .collect();
    let meta = schemas.len().to_string();
    vec![ObjectNode { kind: ObjectKind::Database, name: database.to_string(), meta, children: Some(schemas) }]
}

/// `CREATE …` as stored → `ALTER …`, which can be run again. Leaves `CREATE OR ALTER` alone.
fn as_alter(definition: &str) -> String {
    let lexed = lexable(definition, Engine::SqlServer);
    let mut words = tokenize(&lexed).into_iter().filter(|t| !matches!(t.kind, TokenKind::Whitespace | TokenKind::Comment));
    let (Some(first), Some(second)) = (words.next(), words.next()) else { return definition.to_string() };
    if lexed[first.range.clone()].eq_ignore_ascii_case("CREATE") && !lexed[second.range].eq_ignore_ascii_case("OR") {
        format!("{}ALTER{}", &definition[..first.range.start], &definition[first.range.end..])
    } else {
        definition.to_string()
    }
}

/// One index or key, read from a row for each of its columns.
#[derive(Default)]
struct Key {
    name: String,
    primary: bool,
    unique: bool,
    constraint: bool,
    kind: String,
    filter: String,
    columns: Vec<(String, bool)>,
    included: Vec<String>,
}

impl SqlServerDriver {
    fn keys(&mut self, object: &str) -> Result<Vec<Key>, DriverError> {
        let mut keys: Vec<Key> = Vec::new();
        for r in self.rows(&format!(
            "SELECT i.name, i.is_primary_key, i.is_unique, i.is_unique_constraint, i.type_desc, i.filter_definition, \
               COL_NAME(ic.object_id, ic.column_id), ic.is_descending_key, ic.is_included_column \
             FROM sys.indexes i JOIN sys.index_columns ic ON ic.object_id = i.object_id AND ic.index_id = i.index_id \
             WHERE i.object_id = {object} AND i.name IS NOT NULL ORDER BY i.index_id, ic.key_ordinal, ic.index_column_id"
        ))? {
            let [name, primary, unique, constraint, kind, filter, column, desc, included] = <[String; 9]>::try_from(r).unwrap_or_default();
            if keys.last().is_none_or(|k| k.name != name) {
                let (primary, unique, constraint) = (primary == "1", unique == "1", constraint == "1");
                keys.push(Key { name, primary, unique, constraint, kind, filter, ..Default::default() });
            }
            let k = keys.last_mut().unwrap();
            if included == "1" { k.included.push(column) } else { k.columns.push((column, desc == "1")) }
        }
        Ok(keys)
    }

    /// The foreign keys that meet `condition` (`k` is sys.foreign_keys), each with its DDL.
    fn fks(&mut self, condition: &str) -> Result<Vec<(ForeignKey, String)>, DriverError> {
        let mut out: Vec<(ForeignKey, String, String)> = Vec::new();
        for r in self.rows(&format!(
            "SELECT k.name, OBJECT_NAME(k.parent_object_id), OBJECT_SCHEMA_NAME(k.referenced_object_id), OBJECT_NAME(k.referenced_object_id), \
               COL_NAME(kc.parent_object_id, kc.parent_column_id), COL_NAME(kc.referenced_object_id, kc.referenced_column_id), \
               k.delete_referential_action_desc, k.update_referential_action_desc \
             FROM sys.foreign_keys k JOIN sys.foreign_key_columns kc ON kc.constraint_object_id = k.object_id \
             WHERE {condition} ORDER BY 2, 1, kc.constraint_column_id"
        ))? {
            let [name, table, ref_schema, ref_table, column, ref_column, on_delete, on_update] = <[String; 8]>::try_from(r).unwrap_or_default();
            if out.last().is_none_or(|(k, ..)| k.name != name || k.table != table) {
                let mut rules = String::new();
                for (event, action) in [("DELETE", on_delete), ("UPDATE", on_update)] {
                    if !matches!(action.as_str(), "" | "NO_ACTION") {
                        rules.push_str(&format!(" ON {event} {}", action.replace('_', " ")));
                    }
                }
                let target = format!("{}.{}", self.quote_ident(&ref_schema), self.quote_ident(&ref_table));
                out.push((ForeignKey { name, table, ref_table, ..Default::default() }, target, rules));
            }
            let k = &mut out.last_mut().unwrap().0;
            k.columns.push(column);
            k.ref_columns.push(ref_column);
        }
        Ok(out
            .into_iter()
            .map(|(k, target, rules)| {
                let (from, to) = (self.quoted(&k.columns), self.quoted(&k.ref_columns));
                let ddl = format!("CONSTRAINT {} FOREIGN KEY ({from}) REFERENCES {target} ({to}){rules}", self.quote_ident(&k.name));
                (k, ddl)
            })
            .collect())
    }

    fn quoted(&self, names: &[String]) -> String {
        names.iter().map(|n| self.quote_ident(n)).collect::<Vec<_>>().join(", ")
    }

    /// An expression for the object's id.
    fn object(&self, schema: Option<&str>, name: &str) -> String {
        format!("OBJECT_ID({})", lit(&format!("{}.{}", self.quote_ident(schema.unwrap_or("dbo")), self.quote_ident(name))))
    }
}

impl Driver for SqlServerDriver {
    fn server_version(&mut self) -> Result<String, DriverError> {
        let sql = "SELECT CAST(SERVERPROPERTY('ProductVersion') AS nvarchar(50)), CAST(SERVERPROPERTY('Edition') AS nvarchar(100))";
        let row = self.rows(sql)?.pop().unwrap_or_default();
        Ok(format!("SQL Server {}", row.join(" · ")).trim_end().to_string())
    }

    fn list_objects(&mut self) -> Result<Vec<ObjectNode>, DriverError> {
        let schemas = self.rows(SCHEMAS_SQL)?;
        let objects = self.rows(OBJECTS_SQL)?;
        let columns = self.rows(&columns_sql())?;
        let indexes = self.rows(INDEXES_SQL)?;
        // USE may have changed it
        if let Some(name) = self.rows("SELECT DB_NAME()")?.pop().and_then(|mut r| r.pop()) {
            self.database = name;
        }
        Ok(build_tree(&self.database, schemas, objects, columns, indexes))
    }

    fn fetch_page(&mut self, sql: &str, skip: usize, fetch_size: usize) -> Result<QueryResult, DriverError> {
        let started = Instant::now();
        let shown = sql.trim();
        let mut result = QueryResult { sql: shown.to_string(), ..Default::default() };
        if self.read_only && !tsql_only_reads(shown) {
            return Err(DriverError::Query("This connection is read-only: only queries can be run.".into()));
        }
        let plain = can_run_again(&lexable(shown, Engine::SqlServer));
        let counts = changes_rows(shown);
        let translated = translate(shown);
        let first = leading_keyword(shown);
        let sets = if first == "EXPLAIN" {
            let word = tokenize(shown).into_iter().find(|t| !matches!(t.kind, TokenKind::Whitespace | TokenKind::Comment));
            self.explain(&shown[word.map_or(0, |t| t.range.end)..])
        } else if translated.as_deref() == Some("") {
            Ok(Vec::new())
        } else if counts {
            // on a line of its own: the statement may end in a comment
            let counted = format!("{shown}\n;SELECT CAST(@@ROWCOUNT AS bigint)");
            self.batch(&counted, 0, fetch_size.max(1), false)
        } else {
            // only a plain query can be run again for later rows, so only there `skip` means anything
            self.batch(translated.as_deref().unwrap_or(shown), if plain { skip } else { 0 }, fetch_size, plain)
        };
        let mut sets = match sets {
            Ok(s) => s,
            Err(e) if self.in_tx => return Err(self.keep_transaction(e)),
            Err(e) => return Err(e),
        };
        if counts && let Some(count) = sets.pop() {
            result.affected = match count.rows.first().and_then(|r| r.first()) {
                Some(Value::Int(n)) => u64::try_from(*n).ok(),
                _ => None,
            };
        }
        if matches!(first.as_str(), "BEGIN" | "START" | "COMMIT" | "ROLLBACK") {
            let open = self.rows("SELECT @@TRANCOUNT")?;
            self.in_tx = open.first().and_then(|r| r.first()).is_some_and(|n| n != "0");
        }
        // a procedure may return several results; the first one is shown
        match sets.into_iter().next() {
            Some(s) => (result.columns, result.rows, result.truncated) = (s.columns, s.rows, s.truncated),
            None => result.affected = result.affected.or(Some(0)),
        }
        // the grid finds columns by name
        for (i, c) in result.columns.iter_mut().enumerate().filter(|(_, c)| c.name.is_empty()) {
            c.name = format!("Column{}", i + 1);
        }
        result.elapsed = started.elapsed();
        Ok(result)
    }

    fn cancel_handle(&self) -> CancelHandle {
        let cancel = self.cancel.clone();
        // nobody waits when no statement is running, and then nothing happens
        Arc::new(move || cancel.notify_waiters())
    }

    fn table_info(&mut self, schema: Option<&str>, table: &str) -> Result<TableInfo, DriverError> {
        let object = self.object(schema, table);
        let mut info = TableInfo::default();
        let mut lines = Vec::new();
        for r in self.rows(&format!(
            "SELECT c.name, {TYPE}, c.is_nullable, d.name, d.definition, {IS_PK}, cc.definition, cc.is_persisted, \
               CASE WHEN ic.object_id IS NULL THEN N'' ELSE CONCAT(N'IDENTITY(', CAST(ic.seed_value AS nvarchar(40)), N',', \
                 CAST(ic.increment_value AS nvarchar(40)), N')') END \
             FROM sys.columns c JOIN sys.types t ON t.user_type_id = c.user_type_id \
             LEFT JOIN sys.default_constraints d ON d.object_id = c.default_object_id \
             LEFT JOIN sys.computed_columns cc ON cc.object_id = c.object_id AND cc.column_id = c.column_id \
             LEFT JOIN sys.identity_columns ic ON ic.object_id = c.object_id AND ic.column_id = c.column_id \
             WHERE c.object_id = {object} ORDER BY c.column_id"
        ))? {
            let [name, type_name, nullable, default_name, default, pk, computed, persisted, identity] =
                <[String; 9]>::try_from(r).unwrap_or_default();
            let nullable = nullable == "1";
            let quoted = self.quote_ident(&name);
            let default = if !computed.is_empty() {
                let formula = format!("AS {computed}{}", if persisted == "1" { " PERSISTED" } else { "" });
                lines.push(format!("{quoted} {formula}"));
                formula
            } else {
                let mut l = format!("{quoted} {type_name}");
                if !identity.is_empty() {
                    l.push_str(&format!(" {identity}"));
                }
                if !default.is_empty() {
                    l.push_str(&format!(" CONSTRAINT {} DEFAULT {default}", self.quote_ident(&default_name)));
                }
                l.push_str(if nullable { " NULL" } else { " NOT NULL" });
                lines.push(l);
                default
            };
            info.columns.push(ColumnInfo { name, type_name, nullable, default, pk: pk == "1" });
        }
        let name = format!("{}.{}", self.quote_ident(schema.unwrap_or("dbo")), self.quote_ident(table));
        let mut after = Vec::new();
        for k in self.keys(&object)? {
            let columns = k.columns.iter().map(|(c, desc)| format!("{}{}", self.quote_ident(c), if *desc { " DESC" } else { "" }));
            let columns = columns.collect::<Vec<_>>().join(", ");
            let quoted = self.quote_ident(&k.name);
            if k.primary || k.constraint {
                let what = if k.primary { "PRIMARY KEY" } else { "UNIQUE" };
                lines.push(format!("CONSTRAINT {quoted} {what} {} ({columns})", k.kind));
            } else if matches!(k.kind.as_str(), "CLUSTERED" | "NONCLUSTERED") {
                let mut sql = format!("CREATE {}{} INDEX {quoted} ON {name} ({columns})", if k.unique { "UNIQUE " } else { "" }, k.kind);
                if !k.included.is_empty() {
                    sql.push_str(&format!(" INCLUDE ({})", self.quoted(&k.included)));
                }
                if !k.filter.is_empty() {
                    sql.push_str(&format!(" WHERE {}", k.filter));
                }
                after.push(format!("{sql};"));
            } else {
                // columnstore, XML and spatial indexes have options that aren't read here
                after.push(format!("-- {} index {quoted}", k.kind));
            }
            info.indexes.push(IndexInfo {
                name: k.name,
                columns: k.columns.into_iter().map(|(c, _)| c).collect(),
                unique: k.unique,
                primary: k.primary,
            });
        }
        for r in
            self.rows(&format!("SELECT name, definition FROM sys.check_constraints WHERE parent_object_id = {object} ORDER BY name"))?
        {
            if let [check, definition] = r.as_slice() {
                lines.push(format!("CONSTRAINT {} CHECK {definition}", self.quote_ident(check)));
            }
        }
        for (k, ddl) in self.fks(&format!("k.parent_object_id = {object}"))? {
            lines.push(ddl);
            info.foreign_keys.push(k);
        }
        let view =
            self.rows(&format!("SELECT definition FROM sys.sql_modules WHERE object_id = {object}"))?.pop().and_then(|mut r| r.pop());
        info.ddl = match view.filter(|d| !d.is_empty()) {
            Some(definition) => definition.trim().to_string(),
            None => format!("CREATE TABLE {name} (\n    {}\n);", lines.join(",\n    ")),
        };
        if !after.is_empty() {
            info.ddl.push_str(&format!("\n\n{}", after.join("\n")));
        }
        Ok(info)
    }

    fn routine_info(&mut self, schema: Option<&str>, name: &str) -> Result<RoutineInfo, DriverError> {
        let object = self.object(schema, name);
        let row = self.rows(&format!(
            "SELECT RTRIM(o.type), m.definition FROM sys.objects o LEFT JOIN sys.sql_modules m ON m.object_id = o.object_id \
             WHERE o.object_id = {object}"
        ))?;
        let Some([kind, definition]) = row.into_iter().next().and_then(|r| <[String; 2]>::try_from(r).ok()) else {
            return Err(DriverError::Query(format!("\"{name}\" was not found.")));
        };
        let mut info = RoutineInfo {
            name: name.into(),
            schema: schema.map(String::from),
            kind: match kind.as_str() {
                "P" | "PC" => "procedure",
                "TR" => "trigger",
                _ => "function",
            }
            .into(),
            language: if matches!(kind.as_str(), "PC" | "FS" | "FT" | "AF") { "CLR" } else { "T-SQL" }.into(),
            returns: if matches!(kind.as_str(), "IF" | "TF" | "FT") { "table" } else { "" }.into(),
            definition: if definition.is_empty() {
                "-- The definition is encrypted, or you may not see it.".into()
            } else {
                as_alter(&definition)
            },
            ..Default::default()
        };
        for r in self.rows(&format!(
            "SELECT c.name, {TYPE}, c.is_output, c.parameter_id FROM sys.parameters c JOIN sys.types t ON t.user_type_id = c.user_type_id \
             WHERE c.object_id = {object} ORDER BY c.parameter_id"
        ))? {
            let [name, type_name, output, id] = <[String; 4]>::try_from(r).unwrap_or_default();
            if id == "0" {
                info.returns = type_name;
            } else {
                // an OUTPUT parameter also takes a value
                info.parameters.push(RoutineParam { name, mode: if output == "1" { "INOUT" } else { "IN" }.into(), type_name });
            }
        }
        Ok(info)
    }

    fn foreign_keys(&mut self, schema: Option<&str>) -> Result<Vec<ForeignKey>, DriverError> {
        let condition = format!("k.schema_id = SCHEMA_ID({})", lit(schema.unwrap_or("dbo")));
        Ok(self.fks(&condition)?.into_iter().map(|(k, _)| k).collect())
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Mutex;

    use super::*;

    fn utf16(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    /// A text with its length in characters in one byte.
    fn short(s: &str) -> Vec<u8> {
        [vec![s.encode_utf16().count() as u8], utf16(s)].concat()
    }

    fn done(status: u16) -> Vec<u8> {
        [vec![0xFD], status.to_le_bytes().to_vec(), vec![0; 10]].concat()
    }

    /// A result set of one bigint column (its name empty as for an expression) and one nvarchar column.
    fn set(rows: &[(i64, Option<&str>)]) -> Vec<u8> {
        let mut out = vec![0x81, 2, 0];
        out.extend([0, 0, 0, 0, 1, 0, 0x26, 8, 0]);
        out.extend([0, 0, 0, 0, 1, 0, 0xE7, 200, 0, 9, 4, 0xD0, 0, 0x34]);
        out.extend(short("note"));
        for (n, s) in rows {
            out.extend([0xD1, 8]);
            out.extend(n.to_le_bytes());
            match s {
                Some(s) => {
                    out.extend((utf16(s).len() as u16).to_le_bytes());
                    out.extend(utf16(s));
                }
                None => out.extend([0xFF, 0xFF]),
            }
        }
        [out, done(0)].concat()
    }

    fn error(text: &str) -> Vec<u8> {
        let mut body = 208u32.to_le_bytes().to_vec();
        body.extend([1, 16]);
        body.extend((text.encode_utf16().count() as u16).to_le_bytes());
        body.extend(utf16(text));
        body.extend([short("srv"), short(""), 3u32.to_le_bytes().to_vec()].concat());
        [vec![0xAA], (body.len() as u16).to_le_bytes().to_vec(), body, done(2)].concat()
    }

    fn read_message(s: &mut TcpStream) -> Option<(u8, Vec<u8>)> {
        let mut body = Vec::new();
        loop {
            let mut head = [0; 8];
            s.read_exact(&mut head).ok()?;
            let mut part = vec![0; u16::from_be_bytes([head[2], head[3]]) as usize - 8];
            s.read_exact(&mut part).ok()?;
            body.extend(part);
            if head[1] & 1 == 1 {
                return Some((head[0], body));
            }
        }
    }

    fn reply(s: &mut TcpStream, tokens: &[u8]) {
        let parts: Vec<&[u8]> = tokens.chunks(4000).collect();
        for (i, p) in parts.iter().enumerate() {
            let len = (p.len() as u16 + 8).to_be_bytes();
            let head = [4, u8::from(i + 1 == parts.len()), len[0], len[1], 0, 0, i as u8 + 1, 0];
            s.write_all(&[&head, *p].concat()).unwrap();
        }
    }

    type Log = Arc<Mutex<Vec<String>>>;

    /// A server without encryption that answers each batch with `answer`; `None`: not at all, until it is cancelled.
    fn server(answer: fn(&str) -> Option<Vec<u8>>) -> (ConnectionConfig, Log) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut cfg = ConnectionConfig::new("ms", Engine::SqlServer);
        cfg.host = "127.0.0.1".into();
        cfg.port = Some(listener.local_addr().unwrap().port());
        cfg.user = "sa".into();
        cfg.password = "pw".into();
        let log = Log::default();
        let seen = log.clone();
        std::thread::spawn(move || {
            while let Ok((mut s, _)) = listener.accept() {
                while let Some((kind, body)) = read_message(&mut s) {
                    match kind {
                        // version and encryption (2: none)
                        0x12 => reply(&mut s, &[0, 0, 11, 0, 6, 1, 0, 17, 0, 1, 0xFF, 16, 0, 0, 0, 0, 0, 2]),
                        0x10 => {
                            let ack = [vec![1, 0x74, 0, 0, 4], short("fake"), vec![16, 0, 0, 0]].concat();
                            reply(&mut s, &[vec![0xAD], (ack.len() as u16).to_le_bytes().to_vec(), ack, done(0)].concat());
                        }
                        0x01 => {
                            let skip = u32::from_le_bytes(body[..4].try_into().unwrap()) as usize;
                            let units: Vec<u16> = body[skip..].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                            let sql = String::from_utf16(&units).unwrap();
                            seen.lock().unwrap().push(sql.clone());
                            if let Some(tokens) = answer(&sql) {
                                reply(&mut s, &tokens);
                            }
                        }
                        0x06 => {
                            seen.lock().unwrap().push("cancel".into());
                            reply(&mut s, &done(0x20));
                        }
                        _ => {}
                    }
                }
            }
        });
        (cfg, log)
    }

    #[test]
    fn reads_rows_and_counts_changes() {
        // the default mode prefers encryption, so this also covers falling back to a plain connection
        let (cfg, log) = server(|sql| {
            Some(match sql {
                "SELECT * FROM t" => set(&[(1, Some("żółw")), (2, None), (3, Some("c"))]),
                s if s.starts_with("UPDATE") => set(&[(7, None)]),
                s if s.starts_with("DELETE") => [set(&[(5, Some("gone"))]), set(&[(1, None)])].concat(),
                "SELECT * FROM nope" => error("Invalid object name 'nope'."),
                _ => done(0),
            })
        });
        let mut d = SqlServerDriver::open(&cfg, None).unwrap();
        let r = d.execute("SELECT * FROM t", 2).unwrap();
        assert_eq!(r.rows, [vec![Value::Int(1), Value::Text("żółw".into())], vec![Value::Int(2), Value::Null]]);
        assert!(r.truncated);
        let names: Vec<_> = r.columns.iter().map(|c| (c.name.as_str(), c.type_name.as_str())).collect();
        assert_eq!(names, [("Column1", "bigint"), ("note", "nvarchar")]);
        assert_eq!(log.lock().unwrap().last().unwrap(), "cancel", "the server needn't send the rest");
        let page = d.fetch_page("SELECT * FROM t", 2, 2).unwrap();
        assert_eq!((page.rows.len(), page.truncated), (1, false));
        let r = d.execute("UPDATE t SET a = 1 -- all", 1).unwrap();
        assert_eq!((r.affected, r.is_query()), (Some(7), false));
        let r = d.execute("DELETE FROM t OUTPUT deleted.*", 9).unwrap();
        assert_eq!((r.affected, r.rows.len()), (Some(1), 1));
        assert_eq!(d.execute("SELECT * FROM nope", 9).unwrap_err().to_string(), "Invalid object name 'nope'. (line 3)");
        assert_eq!(d.execute("CREATE TABLE x (a int)", 9).unwrap().affected, Some(0), "still usable after an error");
    }

    #[test]
    fn transactions_the_server_ended_are_noticed() {
        let (cfg, log) = server(|sql| {
            Some(match sql {
                "BAD" => error("Conversion failed."),
                "SELECT @@TRANCOUNT" => return Some(set(&[(LEFT.fetch_sub(1, std::sync::atomic::Ordering::SeqCst).max(0), None)])),
                _ => done(0),
            })
        });
        // open after BEGIN, gone after the error
        static LEFT: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(1);
        let mut d = SqlServerDriver::open(&cfg, None).unwrap();
        d.execute("BEGIN", 1).unwrap();
        let e = d.execute("BAD", 1).unwrap_err().to_string();
        assert!(e.contains("Conversion failed.") && e.contains("rolled back"), "{e}");
        d.execute("SAVEPOINT rbeaver_apply", 1).unwrap();
        d.execute("ROLLBACK TO SAVEPOINT rbeaver_apply", 1).ok();
        d.execute("RELEASE SAVEPOINT rbeaver_apply", 1).unwrap();
        let log = log.lock().unwrap();
        assert_eq!(log.iter().filter(|s| *s == "BEGIN TRANSACTION").count(), 2, "{log:?}");
        assert!(log.contains(&"SAVE TRANSACTION rbeaver_apply".into()) && log.contains(&"ROLLBACK TRANSACTION rbeaver_apply".into()));
        assert!(!log.iter().any(|s| s.contains("RELEASE")));
    }

    #[test]
    fn cancels_and_goes_on() {
        let (cfg, log) = server(|sql| match sql {
            "WAITFOR DELAY '1:00'" => None,
            "SELECT 5" => Some(set(&[(5, None)])),
            _ => Some(done(0)),
        });
        let mut d = SqlServerDriver::open(&cfg, None).unwrap();
        let cancel = d.cancel_handle();
        let sent = log.clone();
        std::thread::spawn(move || {
            while !sent.lock().unwrap().iter().any(|s| s.starts_with("WAITFOR")) {
                std::thread::sleep(Duration::from_millis(10));
            }
            cancel();
        });
        assert!(matches!(d.execute("WAITFOR DELAY '1:00'", 1), Err(DriverError::Cancelled)));
        assert_eq!(d.execute("SELECT 5", 1).unwrap().rows[0][0], Value::Int(5));
    }

    #[test]
    fn plans_without_running_and_refuses_changes_when_read_only() {
        let (mut cfg, log) = server(|_| Some(done(0)));
        cfg.read_only = true;
        let mut d = SqlServerDriver::open(&cfg, None).unwrap();
        d.execute("EXPLAIN SELECT 1", 9).unwrap();
        assert_eq!(log.lock().unwrap()[2..], ["SET SHOWPLAN_ALL ON", " SELECT 1", "SET SHOWPLAN_ALL OFF"]);
        assert!(d.execute("SELECT 1 DROP TABLE t", 9).unwrap_err().to_string().contains("read-only"));
        assert_eq!(log.lock().unwrap().len(), 5, "nothing was sent");
    }

    #[test]
    fn small_conversions() {
        assert_eq!(split_instance("db\\SQLEXPRESS"), ("db", Some("SQLEXPRESS")));
        assert_eq!(split_instance(" db "), ("db", None));
        assert_eq!(as_alter("-- CREATE\ncreate PROC p AS SELECT 1"), "-- CREATE\nALTER PROC p AS SELECT 1");
        assert_eq!(as_alter("CREATE OR ALTER VIEW v AS SELECT 1"), "CREATE OR ALTER VIEW v AS SELECT 1");
        assert_eq!(translate("begin;").as_deref(), Some("BEGIN TRANSACTION"));
        assert_eq!(translate("BEGIN TRY"), None);
        let number = |v, s| value(&ColumnData::Numeric(Some(tiberius::numeric::Numeric::new_with_scale(v, s))), ColumnType::Numericn);
        assert_eq!((number(-5, 2), number(12, 0)), (Value::Text("-0.05".into()), Value::Text("12".into())));
        let t = chrono::NaiveTime::from_hms_nano_opt(1, 2, 3, 120_000_000).unwrap();
        assert_eq!(clock(t), "01:02:03.12");
        assert_eq!(value(&ColumnData::F32(Some(0.1)), ColumnType::Float4), Value::Float(0.1));
    }

    #[test]
    fn builds_the_tree() {
        let r = |cells: &[&str]| cells.iter().map(|c| c.to_string()).collect::<Vec<_>>();
        let tree = build_tree(
            "shop",
            vec![r(&["dbo"])],
            vec![r(&["dbo", "orders", "U", "1200", ""]), r(&["dbo", "p", "P", "", ""]), r(&["dbo", "tr", "TR", "", "orders"])],
            vec![r(&["dbo", "orders", "id", "int", "1", "0"]), r(&["dbo", "orders", "note", "nvarchar(20)", "0", "0"])],
            vec![r(&["dbo", "PK_orders", "orders", "1", "1"])],
        );
        let folders = tree[0].children.as_ref().unwrap()[0].children.as_ref().unwrap();
        let first = |i: usize| &folders[i].children.as_ref().unwrap()[0];
        assert_eq!(first(0).children.as_ref().unwrap()[0].meta, "int · PK");
        assert_eq!(first(0).children.as_ref().unwrap()[1].meta, "nvarchar(20) · not null");
        assert_eq!((first(2).meta.as_str(), first(3).name.as_str(), first(5).meta.as_str()), ("orders · PK", "p", "orders"));
    }

    /// Runs against a real server when `RBEAVER_MSSQL_TEST` is `host port user password`. Works in tempdb.
    #[test]
    #[ignore = "requires RBEAVER_MSSQL_TEST"]
    fn live_round_trip() {
        let Ok(spec) = std::env::var("RBEAVER_MSSQL_TEST") else { return };
        let parts: Vec<&str> = spec.split_whitespace().collect();
        let mut cfg = ConnectionConfig::new("live", Engine::SqlServer);
        (cfg.host, cfg.port, cfg.user, cfg.password) = (parts[0].into(), parts[1].parse().ok(), parts[2].into(), parts[3].into());
        cfg.database = "tempdb".into();
        let mut d = crate::connect(&cfg).unwrap();
        println!("{}", d.server_version().unwrap());
        d.execute("DROP TABLE IF EXISTS dbo.rb_line, dbo.rb_order", 1).unwrap();
        d.execute("CREATE TABLE dbo.rb_order (id int IDENTITY PRIMARY KEY, note nvarchar(20) DEFAULT N'x', at datetime2, total decimal(9,2), twice AS total * 2)", 1).unwrap();
        d.execute("CREATE TABLE dbo.rb_line (order_id int NOT NULL REFERENCES dbo.rb_order (id) ON DELETE CASCADE)", 1).unwrap();
        let r = d
            .execute("INSERT INTO rb_order (note, at, total) VALUES (N'żółw', '2026-03-04T10:00:00.5', 1.50), (NULL, NULL, 2)", 1)
            .unwrap();
        assert_eq!(r.affected, Some(2));
        let r = d.execute("SELECT note, at, total FROM rb_order ORDER BY id", 1).unwrap();
        assert!(r.truncated);
        assert_eq!(r.rows[0], ["żółw", "2026-03-04 10:00:00.5", "1.50"].map(|s| Value::Text(s.into())));
        let info = d.table_info(Some("dbo"), "rb_order").unwrap();
        println!("{}", info.ddl);
        assert!(info.columns[0].pk && info.ddl.contains("IDENTITY(1,1)") && info.columns[4].default.starts_with("AS ("));
        assert_eq!(d.table_info(Some("dbo"), "rb_line").unwrap().foreign_keys[0].ref_table, "rb_order");
        assert!(d.list_objects().unwrap()[0].name == "tempdb");
        let plan = d.execute("EXPLAIN SELECT * FROM rb_order", 99).unwrap();
        println!("{:#?}", rbeaver_core::plan::parse(&plan).expect("a plan"));
        d.execute("BEGIN", 1).unwrap();
        d.execute("DELETE FROM rb_order", 1).unwrap();
        assert!(d.execute("SELECT CAST('a' AS int)", 1).unwrap_err().to_string().contains("rolled back"));
        d.execute("ROLLBACK", 1).unwrap();
        assert_eq!(d.execute("SELECT 1 FROM rb_order", 9).unwrap().rows.len(), 2);
        let cancel = d.cancel_handle();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            cancel();
        });
        assert!(matches!(d.execute("WAITFOR DELAY '0:00:20'", 1), Err(DriverError::Cancelled)));
        d.execute("DROP TABLE dbo.rb_line, dbo.rb_order", 1).unwrap();
    }
}
