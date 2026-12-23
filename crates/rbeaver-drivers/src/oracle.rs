//! Oracle Database driver on Oracle's own `oracledb` crate (thin mode: no Oracle client needed; Oracle 12.1 and later).
//!
//! The crate never commits by itself, so auto-commit lives here: outside a transaction every change is committed right
//! away. `BEGIN` on its own isn't Oracle SQL; the app sends it to start a manual transaction, and it is handled here
//! without a round trip.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use oracledb::{Config, Connection, Cursor, JsonValue, Metadata, OracleNumber, OracleTimestamp, Row, Vector, VectorData};
use rbeaver_core::driver::CancelHandle;
use rbeaver_core::sql::{TokenKind, begins_transaction, is_plsql, leading_keyword, tokenize};
use rbeaver_core::{
    Column, ColumnInfo, ConnectionConfig, Driver, DriverError, ForeignKey, IndexInfo, ObjectKind, ObjectNode, OracleConnect, OracleRole,
    QueryResult, RoutineInfo, RoutineParam, TableInfo, Value,
};

use crate::sqlite::compact_count;
use crate::ssh::Tunnel;

/// Rows per network round trip for catalog queries and long fetches.
const BATCH: usize = 1000;

/// Users that didn't come with the database, plus the one signed in. `SYS` itself is left out even when signed in as
/// SYSDBA: its dictionary has tens of thousands of objects.
const OWNERS: &str = "(SELECT USERNAME FROM ALL_USERS WHERE ORACLE_MAINTAINED = 'N' OR (USERNAME = USER AND USER <> 'SYS'))";

pub struct OracleDriver {
    conn: Connection,
    config: Config,
    /// The schema objects are looked up in when none is given: the signed-in user's.
    schema: String,
    read_only: bool,
    /// Inside a transaction started with `BEGIN`: nothing is committed until `COMMIT`.
    in_tx: bool,
    cancelled: Arc<AtomicBool>,
    /// Declared last: the connection says goodbye before its tunnel closes.
    tunnel: Option<Arc<Tunnel>>,
}

/// The connect descriptor for host, port and service name or SID.
fn descriptor(host: &str, port: u16, database: &str, sid: bool) -> Result<String, String> {
    if database.is_empty() {
        return Err(if sid { "Enter the SID." } else { "Enter the service name (for example FREEPDB1)." }.into());
    }
    if [host, database].iter().any(|s| s.contains(['(', ')', '=', '"', '\'']) || s.contains(char::is_whitespace)) {
        return Err("The host, service name or SID contains characters that aren't allowed.".into());
    }
    let key = if sid { "SID" } else { "SERVICE_NAME" };
    Ok(format!("(DESCRIPTION=(ADDRESS=(PROTOCOL=tcp)(HOST={host})(PORT={port}))(CONNECT_DATA=({key}={database})))"))
}

/// A connect string as the user typed it: `jdbc:oracle:thin:@` URLs are turned into what the driver understands.
fn custom_string(text: &str) -> Result<String, String> {
    let text = text.trim();
    let lower = text.to_ascii_lowercase();
    let s = match lower.strip_prefix("jdbc:oracle:") {
        Some(_) => text.split_once('@').map(|(_, s)| s).ok_or("The JDBC URL has no @host part.")?,
        None => text,
    };
    let s = s.strip_prefix("//").unwrap_or(s);
    if s.is_empty() {
        return Err("Enter a connect string.".into());
    }
    // the old JDBC form host:port:SID
    let parts: Vec<&str> = s.split(':').collect();
    if let [host, port, sid] = parts[..]
        && !s.contains(['/', '('])
        && let Ok(port) = port.parse()
    {
        return descriptor(host, port, sid, true);
    }
    Ok(s.to_string())
}

fn config(cfg: &ConnectionConfig, tunnel: Option<&Tunnel>) -> Result<Config, String> {
    let user = cfg.user.trim();
    if user.is_empty() {
        return Err("Enter a user name.".into());
    }
    let database = cfg.database.trim();
    let mut c = Config::default().set_credentials(user, &cfg.password).set_transport_connect_timeout(Some(Duration::from_secs(10)));
    c = c.set_program("RBeaver").map_err(|e| e.to_string())?;
    match cfg.oracle.role {
        OracleRole::Normal => {}
        OracleRole::Sysdba => c = c.set_auth_mode(oracledb::AUTH_MODE_SYSDBA),
        OracleRole::Sysoper => c = c.set_auth_mode(oracledb::AUTH_MODE_SYSOPER),
    }
    // the folder of tnsnames.ora is also where Oracle Cloud wallets are unpacked
    let dir = match cfg.oracle.tns_path.trim() {
        "" => std::env::var("TNS_ADMIN").unwrap_or_default(),
        p => crate::tls::expand_home(p),
    };
    if !dir.is_empty() && cfg.oracle.connect != OracleConnect::Basic {
        c = c.set_config_dir(&dir);
        if std::path::Path::new(&dir).join("ewallet.pem").is_file() {
            c = c.set_wallet_location(dir.as_str());
        }
    }
    let target = match cfg.oracle.connect {
        OracleConnect::Basic => {
            let (host, port) = match tunnel {
                Some(t) => (t.addr().ip().to_string(), t.addr().port()),
                None => {
                    let host = if cfg.host.trim().is_empty() { "localhost" } else { cfg.host.trim() };
                    (host.to_string(), cfg.port.unwrap_or(1521))
                }
            };
            descriptor(&host, port, database, cfg.oracle.sid)?
        }
        OracleConnect::Tns if database.is_empty() => return Err("Enter the network alias.".into()),
        OracleConnect::Tns if dir.is_empty() => return Err("Set the TNS path (the folder with tnsnames.ora) or TNS_ADMIN.".into()),
        OracleConnect::Tns => database.to_string(),
        OracleConnect::Custom => custom_string(database)?,
    };
    c.set_connect_string(&target).map_err(|e| e.to_string())
}

impl OracleDriver {
    pub(crate) fn open(cfg: &ConnectionConfig, tunnel: Option<Arc<Tunnel>>) -> Result<Self, DriverError> {
        let config = config(cfg, tunnel.as_deref()).map_err(DriverError::Connect)?;
        let conn = oracledb::connect(config.clone()).map_err(|e| DriverError::Connect(crate::tls::explain(message(&e))))?;
        let mut driver = Self {
            conn,
            config,
            schema: String::new(),
            read_only: cfg.read_only,
            in_tx: false,
            cancelled: Arc::new(AtomicBool::new(false)),
            tunnel,
        };
        let failed = |e: DriverError| DriverError::Connect(e.to_string());
        // dates and numbers are shown in this form, and edited cells are sent back as text
        driver
            .run(
                "ALTER SESSION SET NLS_DATE_FORMAT = 'YYYY-MM-DD HH24:MI:SS' NLS_TIMESTAMP_FORMAT = 'YYYY-MM-DD HH24:MI:SS.FF' \
                 NLS_TIMESTAMP_TZ_FORMAT = 'YYYY-MM-DD HH24:MI:SS.FF TZH:TZM' NLS_NUMERIC_CHARACTERS = '.,'",
            )
            .map_err(failed)?;
        let user = driver.rows("SELECT USER FROM DUAL").map_err(failed)?;
        driver.schema = user.into_iter().flatten().next().unwrap_or_default();
        Ok(driver)
    }

    /// Execute something that isn't a query; the number of changed rows.
    fn run(&self, sql: &str) -> Result<u64, DriverError> {
        self.conn.execute(sql, &[]).map(|r| r.rows_affected()).map_err(err)
    }

    fn query(&self, sql: &str, batch: usize) -> Result<Cursor, DriverError> {
        let batch = batch.clamp(1, BATCH) as u32;
        let statement = self.conn.statement(sql).map_err(err)?.fetch_array_size(batch).prefetch_rows(batch).build().map_err(err)?;
        statement.query(&[]).map_err(err)
    }

    /// Run a catalog query; every value as text, NULL as "".
    fn rows(&self, sql: &str) -> Result<Vec<Vec<String>>, DriverError> {
        let mut out = Vec::new();
        for row in self.query(sql, BATCH)? {
            let row = row.map_err(err)?;
            let cells = (0..row.columns().len()).map(|i| row.get::<Option<String>>(i).map(Option::unwrap_or_default));
            out.push(cells.collect::<Result<Vec<_>, _>>().map_err(err)?);
        }
        Ok(out)
    }

    fn fks(&self, condition: &str) -> Result<Vec<ForeignKey>, DriverError> {
        let rows = self.rows(&format!(
            "SELECT c.OWNER, c.TABLE_NAME, c.CONSTRAINT_NAME, r.TABLE_NAME, k.COLUMN_NAME, rk.COLUMN_NAME \
             FROM ALL_CONSTRAINTS c \
             JOIN ALL_CONS_COLUMNS k ON k.OWNER = c.OWNER AND k.CONSTRAINT_NAME = c.CONSTRAINT_NAME \
             JOIN ALL_CONSTRAINTS r ON r.OWNER = c.R_OWNER AND r.CONSTRAINT_NAME = c.R_CONSTRAINT_NAME \
             JOIN ALL_CONS_COLUMNS rk ON rk.OWNER = r.OWNER AND rk.CONSTRAINT_NAME = r.CONSTRAINT_NAME AND rk.POSITION = k.POSITION \
             WHERE c.CONSTRAINT_TYPE = 'R' AND {condition} ORDER BY c.OWNER, c.TABLE_NAME, c.CONSTRAINT_NAME, k.POSITION"
        ))?;
        let mut keys: Vec<((String, String), ForeignKey)> = Vec::new();
        for r in rows {
            let [owner, table, name, ref_table, column, ref_column] = <[String; 6]>::try_from(r).unwrap_or_default();
            let id = (owner, name.clone());
            if keys.last().is_none_or(|(last, _)| *last != id) {
                keys.push((id, ForeignKey { name, table, ref_table, ..Default::default() }));
            }
            if let Some((_, key)) = keys.last_mut() {
                key.columns.push(column);
                key.ref_columns.push(ref_column);
            }
        }
        Ok(keys.into_iter().map(|(_, k)| k).collect())
    }

    /// `CREATE PROCEDURE …` succeeds even when the code doesn't compile; the errors are in the catalog.
    fn compile_errors(&self, sql: &str) -> Result<(), DriverError> {
        let Some((kind, owner, name)) = created_unit(sql) else { return Ok(()) };
        let owner = owner.unwrap_or_else(|| self.schema.clone());
        let errors = self.rows(&format!(
            "SELECT TO_CHAR(LINE), TO_CHAR(POSITION), TEXT FROM ALL_ERRORS \
             WHERE OWNER = {} AND NAME = {} AND TYPE = {} AND ATTRIBUTE = 'ERROR' ORDER BY SEQUENCE",
            lit(&owner),
            lit(&name),
            lit(&kind)
        ))?;
        if errors.is_empty() {
            return Ok(());
        }
        let list = errors.iter().map(|r| format!("\n  line {}, column {}: {}", r[0], r[1], r[2].trim())).collect::<String>();
        Err(DriverError::Query(format!("{kind} {name} was created, but it has compilation errors:{list}")))
    }

    /// Statements that only steer the transaction. `None` = an ordinary statement.
    fn transaction_control(&mut self, sql: &str) -> Option<Result<(), DriverError>> {
        let words = words(sql);
        let second = words.get(1).map(String::as_str);
        Some(match words.first().map(String::as_str)? {
            _ if begins_transaction(sql) => {
                self.in_tx = true;
                Ok(())
            }
            "COMMIT" => self.end(|c| c.commit()),
            "ROLLBACK" if second != Some("TO") => self.end(|c| c.rollback()),
            // Oracle has no RELEASE: savepoints go away with the transaction
            "RELEASE" if second == Some("SAVEPOINT") => Ok(()),
            _ => return None,
        })
    }

    fn end(&mut self, f: impl Fn(&Connection) -> Result<(), oracledb::Error>) -> Result<(), DriverError> {
        f(&self.conn).map_err(err)?;
        self.in_tx = false;
        Ok(())
    }

    fn select(&self, sql: &str, skip: usize, fetch_size: usize, result: &mut QueryResult) -> Result<(), DriverError> {
        let wanted = skip.saturating_add(fetch_size).saturating_add(1);
        let cursor = self.query(sql, wanted)?;
        let columns = cursor.columns().to_vec();
        result.columns = columns.iter().map(|c| Column { name: c.name().to_string(), type_name: c.data_type().to_lowercase() }).collect();
        for (n, row) in cursor.enumerate() {
            let row = row.map_err(err)?;
            if n % 256 == 0 && self.cancelled.load(Ordering::Relaxed) {
                return Err(DriverError::Cancelled);
            }
            if n < skip {
                continue;
            }
            if result.rows.len() >= fetch_size {
                result.truncated = true;
                break;
            }
            result.rows.push(columns.iter().enumerate().map(|(i, c)| value(&row, i, c)).collect());
        }
        Ok(())
    }
}

fn lit(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// The error text without the "Help: https://…" line the crate appends.
fn message(e: &oracledb::Error) -> String {
    let text = e.to_string();
    text.split("\nHelp: ").next().unwrap_or(&text).trim_end().to_string()
}

fn err(e: oracledb::Error) -> DriverError {
    // ORA-01013: user requested cancel of current operation
    if e.db_error_code() == Some(1013) { DriverError::Cancelled } else { DriverError::Query(message(&e)) }
}

/// Unquoted words are upper-cased, quoted names keep their quotes; no whitespace or comments.
fn words(sql: &str) -> Vec<String> {
    tokenize(sql)
        .into_iter()
        .filter(|t| !matches!(t.kind, TokenKind::Whitespace | TokenKind::Comment))
        .take(16)
        .map(|t| if t.kind == TokenKind::QuotedIdent { sql[t.range].to_string() } else { sql[t.range].to_uppercase() })
        .collect()
}

/// Type, owner and name of the PL/SQL unit a `CREATE` statement makes, as the catalog spells them.
fn created_unit(sql: &str) -> Option<(String, Option<String>, String)> {
    if leading_keyword(sql) != "CREATE" || !is_plsql(sql) {
        return None;
    }
    let words = words(sql);
    let mut rest =
        words.iter().skip(1).skip_while(|w| matches!(w.as_str(), "OR" | "REPLACE" | "EDITIONABLE" | "NONEDITIONABLE")).peekable();
    let mut kind = rest.next()?.clone();
    if rest.peek().is_some_and(|w| *w == "BODY") {
        kind.push_str(" BODY");
        rest.next();
    }
    if rest.peek().is_some_and(|w| *w == "IF") {
        rest.by_ref().take(3).for_each(drop); // IF NOT EXISTS
    }
    let unquote = |s: &String| s.trim_matches('"').to_string();
    let first = unquote(rest.next()?);
    if rest.next().is_some_and(|w| w == ".") { Some((kind, Some(first), unquote(rest.next()?))) } else { Some((kind, None, first)) }
}

/// What is sent: without the trailing `;`, except for PL/SQL, which needs its last one.
fn normalize(sql: &str) -> String {
    // a selection may include the "/" line SQL*Plus runs a block with
    let trimmed = sql.trim();
    let trimmed = trimmed.strip_suffix("\n/").map_or(trimmed, str::trim_end);
    let bare = trimmed.trim_end_matches(';').trim_end();
    if is_plsql(trimmed) { format!("{bare};") } else { bare.to_string() }
}

fn number(n: &OracleNumber) -> Value {
    let s = n.to_string();
    if let Ok(i) = s.parse::<i64>() {
        return Value::Int(i);
    }
    // up to 15 digits survive the trip through a double unchanged; longer ones stay text, with every digit
    if s.contains('.') && s.bytes().filter(u8::is_ascii_digit).count() <= 15 {
        return s.parse().map(Value::Float).unwrap_or(Value::Text(s));
    }
    Value::Text(s)
}

/// "2026-01-02 03:04:05.5"; zoned timestamps arrive converted to UTC and are marked "+00:00".
fn timestamp(t: &OracleTimestamp) -> String {
    let s = t.to_string().replacen('T', " ", 1);
    let (s, zone) = match s.strip_suffix('Z') {
        Some(s) => (s, " +00:00"),
        None => (s.as_str(), ""),
    };
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { s };
    format!("{s}{zone}")
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect()
}

fn vector(v: &Vector) -> String {
    fn list<T: ToString>(v: &[T]) -> String {
        format!("[{}]", v.iter().map(T::to_string).collect::<Vec<_>>().join(","))
    }
    let data = |d: &VectorData| match d {
        VectorData::Float32(v) => list(v),
        VectorData::Float64(v) => list(v),
        VectorData::Int8(v) => list(v),
        VectorData::Binary(v) => list(v),
    };
    match v {
        Vector::Dense(d) => data(d),
        Vector::Sparse(s) => format!("[{},{},{}]", s.num_dimensions(), list(s.indices()), data(s.values())),
    }
}

/// JSON text of a native JSON value. Object keys come sorted: Oracle's binary format doesn't keep their order.
fn json(v: &JsonValue) -> String {
    let quoted = |s: &str| serde_json::Value::from(s).to_string();
    match v {
        JsonValue::Null => "null".into(),
        JsonValue::Boolean(b) => b.to_string(),
        JsonValue::Number(n) => n.to_string(),
        JsonValue::BinaryDouble(f) => f.to_string(),
        JsonValue::BinaryFloat(f) => f.to_string(),
        JsonValue::String(s) => quoted(s),
        JsonValue::Timestamp(t) => quoted(&t.to_string()),
        JsonValue::IntervalDS(i) => quoted(&i.to_string()),
        JsonValue::IntervalYM(i) => quoted(&i.to_string()),
        JsonValue::Raw(b) | JsonValue::JsonId(b) => quoted(&hex(b)),
        JsonValue::Vector(v) => vector(v),
        JsonValue::JsonArray(a) => format!("[{}]", a.iter().map(json).collect::<Vec<_>>().join(",")),
        JsonValue::JsonObject(o) => {
            let sorted: BTreeMap<_, _> = o.iter().collect();
            format!("{{{}}}", sorted.into_iter().map(|(k, v)| format!("{}:{}", quoted(k), json(v))).collect::<Vec<_>>().join(","))
        }
    }
}

fn value(row: &Row, i: usize, column: &Metadata) -> Value {
    use oracledb::*;
    let ty = column.db_type();
    let is = |types: &[&DbType]| types.contains(&ty);
    let read = || -> Result<Option<Value>, Error> {
        Ok(if is(&[DB_TYPE_NUMBER, DB_TYPE_BINARY_INTEGER]) {
            row.get::<Option<OracleNumber>>(i)?.map(|n| number(&n))
        } else if is(&[DB_TYPE_DATE, DB_TYPE_TIMESTAMP, DB_TYPE_TIMESTAMP_LTZ, DB_TYPE_TIMESTAMP_TZ]) {
            row.get::<Option<OracleTimestamp>>(i)?.map(|t| Value::Text(timestamp(&t)))
        } else if is(&[DB_TYPE_BINARY_DOUBLE]) {
            row.get::<Option<f64>>(i)?.map(Value::Float)
        } else if is(&[DB_TYPE_BINARY_FLOAT]) {
            // through text, so 0.1 doesn't turn into 0.10000000149011612
            row.get::<Option<f32>>(i)?.map(|f| Value::Float(f.to_string().parse().unwrap_or(f64::from(f))))
        } else if is(&[DB_TYPE_BOOLEAN]) {
            row.get::<Option<bool>>(i)?.map(Value::Bool)
        } else if is(&[DB_TYPE_RAW, DB_TYPE_LONG_RAW, DB_TYPE_BLOB]) {
            row.get::<Option<Vec<u8>>>(i)?.map(Value::Bytes)
        } else if is(&[DB_TYPE_INTERVAL_DS]) {
            row.get::<Option<OracleIntervalDS>>(i)?.map(|v| Value::Text(v.to_string()))
        } else if is(&[DB_TYPE_INTERVAL_YM]) {
            row.get::<Option<OracleIntervalYM>>(i)?.map(|v| Value::Text(v.to_string()))
        } else if is(&[DB_TYPE_JSON]) {
            row.get::<Option<JsonValue>>(i)?.map(|v| Value::Text(json(&v)))
        } else if is(&[DB_TYPE_VECTOR]) {
            row.get::<Option<Vector>>(i)?.map(|v| Value::Text(vector(&v)))
        } else {
            row.get::<Option<String>>(i)?.map(Value::Text)
        })
    };
    // objects, cursors, BFILEs: say what is there instead of failing the whole query
    read().unwrap_or_else(|_| Some(Value::Text(format!("[{}]", column.data_type())))).unwrap_or(Value::Null)
}

/// `NUMBER(10,2)`, `VARCHAR2(20 CHAR)`, … from ALL_TAB_COLS (alias `c`).
const TYPE_SQL: &str = "CASE \
     WHEN c.DATA_TYPE IN ('VARCHAR2', 'CHAR', 'NVARCHAR2', 'NCHAR') \
       THEN c.DATA_TYPE || '(' || c.CHAR_LENGTH || CASE WHEN c.CHAR_USED = 'C' AND c.DATA_TYPE IN ('VARCHAR2', 'CHAR') THEN ' CHAR' END || ')' \
     WHEN c.DATA_TYPE = 'RAW' THEN 'RAW(' || c.DATA_LENGTH || ')' \
     WHEN c.DATA_TYPE = 'FLOAT' THEN 'FLOAT(' || c.DATA_PRECISION || ')' \
     WHEN c.DATA_TYPE = 'NUMBER' AND c.DATA_PRECISION IS NULL AND c.DATA_SCALE = 0 THEN 'INTEGER' \
     WHEN c.DATA_TYPE = 'NUMBER' AND c.DATA_PRECISION IS NOT NULL \
       THEN 'NUMBER(' || c.DATA_PRECISION || CASE WHEN c.DATA_SCALE <> 0 THEN ',' || c.DATA_SCALE END || ')' \
     ELSE c.DATA_TYPE END";

#[derive(Default)]
struct Schema {
    tables: Vec<ObjectNode>,
    views: Vec<ObjectNode>,
    mviews: Vec<ObjectNode>,
    indexes: Vec<ObjectNode>,
    sequences: Vec<ObjectNode>,
    types: Vec<ObjectNode>,
    packages: Vec<ObjectNode>,
    procedures: Vec<ObjectNode>,
    functions: Vec<ObjectNode>,
    triggers: Vec<ObjectNode>,
}

/// `relations`: owner, name, kind (T / V / M), row count. `keys`: owner, table, column, index of the primary keys.
fn build_tree(
    current: &str,
    relations: Vec<Vec<String>>,
    columns: Vec<Vec<String>>,
    keys: Vec<Vec<String>>,
    indexes: Vec<Vec<String>>,
    objects: Vec<Vec<String>>,
) -> Vec<ObjectNode> {
    let mut pk_columns = HashSet::new();
    let mut pk_indexes = HashSet::new();
    for r in keys {
        let [owner, table, column, index] = <[String; 4]>::try_from(r).unwrap_or_default();
        pk_indexes.insert((owner.clone(), index));
        pk_columns.insert((owner, table, column));
    }
    let mut cols: BTreeMap<(String, String), Vec<ObjectNode>> = BTreeMap::new();
    for r in columns {
        let [owner, table, name, mut meta, nullable] = <[String; 5]>::try_from(r).unwrap_or_default();
        if pk_columns.contains(&(owner.clone(), table.clone(), name.clone())) {
            meta.push_str(" · PK");
        } else if nullable == "N" {
            meta.push_str(" · not null");
        }
        cols.entry((owner, table)).or_default().push(ObjectNode::leaf(ObjectKind::Column, name, meta));
    }
    let mut schemas: BTreeMap<String, Schema> = BTreeMap::new();
    schemas.entry(current.to_string()).or_default();
    for r in relations {
        let [owner, name, kind, count] = <[String; 4]>::try_from(r).unwrap_or_default();
        let children = Some(cols.remove(&(owner.clone(), name.clone())).unwrap_or_default());
        let meta = count.parse::<i64>().map(|n| format!("~{}", compact_count(n))).unwrap_or_default();
        let s = schemas.entry(owner).or_default();
        match kind.as_str() {
            "T" => s.tables.push(ObjectNode { kind: ObjectKind::Table, name, meta, children }),
            "M" => s.mviews.push(ObjectNode { kind: ObjectKind::View, name, meta, children }),
            _ => s.views.push(ObjectNode { kind: ObjectKind::View, name, meta: String::new(), children }),
        }
    }
    for r in indexes {
        let [owner, name, table, uniqueness] = <[String; 4]>::try_from(r).unwrap_or_default();
        let tag = if pk_indexes.contains(&(owner.clone(), name.clone())) {
            " · PK"
        } else if uniqueness == "UNIQUE" {
            " · unique"
        } else {
            ""
        };
        schemas.entry(owner).or_default().indexes.push(ObjectNode::leaf(ObjectKind::Index, name, format!("{table}{tag}")));
    }
    for r in objects {
        let [owner, name, kind, status] = <[String; 4]>::try_from(r).unwrap_or_default();
        let s = schemas.entry(owner).or_default();
        let meta = if status == "INVALID" { "invalid" } else { "" };
        let (node, list) = match kind.as_str() {
            "SEQUENCE" => (ObjectKind::Sequence, &mut s.sequences),
            "TRIGGER" => (ObjectKind::Trigger, &mut s.triggers),
            "TYPE" => (ObjectKind::Function, &mut s.types),
            "PACKAGE" => (ObjectKind::Function, &mut s.packages),
            "PROCEDURE" => (ObjectKind::Function, &mut s.procedures),
            _ => (ObjectKind::Function, &mut s.functions),
        };
        list.push(ObjectNode::leaf(node, name, meta));
    }
    schemas
        .into_iter()
        .map(|(name, s)| ObjectNode {
            kind: ObjectKind::Schema,
            name,
            meta: String::new(),
            children: Some(vec![
                ObjectNode::folder("Tables", s.tables),
                ObjectNode::folder("Views", s.views),
                ObjectNode::folder("Materialized Views", s.mviews),
                ObjectNode::folder("Indexes", s.indexes),
                ObjectNode::folder("Sequences", s.sequences),
                ObjectNode::folder("Types", s.types),
                ObjectNode::folder("Packages", s.packages),
                ObjectNode::folder("Procedures", s.procedures),
                ObjectNode::folder("Functions", s.functions),
                ObjectNode::folder("Triggers", s.triggers),
            ]),
        })
        .collect()
}

/// `CREATE OR REPLACE …` from the text in ALL_SOURCE, which starts at the type word and may lack the owner.
fn source_ddl(kind: &str, owner: &str, foreign: bool, source: &str) -> String {
    let source = source.trim();
    let mut out = "CREATE OR REPLACE ".to_string();
    let skip = kind.split(' ').count();
    let solid: Vec<_> = tokenize(source).into_iter().filter(|t| !matches!(t.kind, TokenKind::Whitespace | TokenKind::Comment)).collect();
    match solid.get(skip) {
        // someone else's object: without the owner, saving would create a copy in the user's own schema
        Some(name) if foreign && solid.get(skip + 1).is_none_or(|t| &source[t.range.clone()] != ".") => {
            out.push_str(&source[..name.range.start]);
            out.push_str(&format!("\"{owner}\"."));
            out.push_str(&source[name.range.start..]);
        }
        _ => out.push_str(source),
    }
    if !out.ends_with(';') {
        out.push(';');
    }
    out
}

impl Driver for OracleDriver {
    fn server_version(&mut self) -> Result<String, DriverError> {
        Ok(format!("Oracle {}", self.conn.version().map_err(err)?))
    }

    fn list_objects(&mut self) -> Result<Vec<ObjectNode>, DriverError> {
        let relations = self.rows(&format!(
            "SELECT t.OWNER, t.TABLE_NAME, 'T', TO_CHAR(t.NUM_ROWS) FROM ALL_TABLES t \
             WHERE t.OWNER IN {OWNERS} AND t.NESTED = 'NO' AND t.SECONDARY = 'N' AND t.DROPPED = 'NO' \
               AND NOT EXISTS (SELECT 1 FROM ALL_MVIEWS m WHERE m.OWNER = t.OWNER AND m.CONTAINER_NAME = t.TABLE_NAME) \
             UNION ALL SELECT OWNER, VIEW_NAME, 'V', NULL FROM ALL_VIEWS WHERE OWNER IN {OWNERS} \
             UNION ALL SELECT OWNER, MVIEW_NAME, 'M', NULL FROM ALL_MVIEWS WHERE OWNER IN {OWNERS} ORDER BY 1, 2"
        ))?;
        let columns = self.rows(&format!(
            "SELECT c.OWNER, c.TABLE_NAME, c.COLUMN_NAME, {TYPE_SQL}, c.NULLABLE FROM ALL_TAB_COLS c \
             WHERE c.OWNER IN {OWNERS} AND c.HIDDEN_COLUMN = 'NO' ORDER BY c.OWNER, c.TABLE_NAME, c.COLUMN_ID"
        ))?;
        let keys = self.rows(&format!(
            "SELECT c.OWNER, c.TABLE_NAME, k.COLUMN_NAME, c.INDEX_NAME FROM ALL_CONSTRAINTS c \
             JOIN ALL_CONS_COLUMNS k ON k.OWNER = c.OWNER AND k.CONSTRAINT_NAME = c.CONSTRAINT_NAME \
             WHERE c.CONSTRAINT_TYPE = 'P' AND c.OWNER IN {OWNERS}"
        ))?;
        let indexes = self.rows(&format!(
            "SELECT OWNER, INDEX_NAME, TABLE_NAME, UNIQUENESS FROM ALL_INDEXES \
             WHERE OWNER IN {OWNERS} AND INDEX_TYPE <> 'LOB' AND DROPPED = 'NO' ORDER BY 1, 2"
        ))?;
        let objects = self.rows(&format!(
            "SELECT OWNER, OBJECT_NAME, OBJECT_TYPE, STATUS FROM ALL_OBJECTS \
             WHERE OWNER IN {OWNERS} AND OBJECT_TYPE IN ('SEQUENCE', 'TYPE', 'PACKAGE', 'PROCEDURE', 'FUNCTION', 'TRIGGER') \
               AND GENERATED = 'N' AND OBJECT_NAME NOT LIKE 'ISEQ$$%' AND OBJECT_NAME NOT LIKE 'BIN$%' ORDER BY 1, 2"
        ))?;
        Ok(build_tree(&self.schema, relations, columns, keys, indexes, objects))
    }

    fn fetch_page(&mut self, sql: &str, skip: usize, fetch_size: usize) -> Result<QueryResult, DriverError> {
        let started = Instant::now();
        self.cancelled.store(false, Ordering::Relaxed);
        let sql = normalize(sql);
        let mut result = QueryResult { sql: sql.clone(), ..Default::default() };
        if let Some(done) = self.transaction_control(&sql) {
            done?;
            result.affected = Some(0);
            result.elapsed = started.elapsed();
            return Ok(result);
        }
        let first = leading_keyword(&sql);
        let is_query = matches!(first.as_str(), "SELECT" | "WITH");
        if self.read_only {
            if !is_query && first != "EXPLAIN" {
                return Err(DriverError::Query("This connection is read-only: only queries can be run.".into()));
            }
            if is_query {
                // Oracle has no read-only sessions, only transactions, and this has to be their first statement
                self.conn.rollback().map_err(err)?;
                self.run("SET TRANSACTION READ ONLY")?;
            }
        }
        let done =
            if is_query { self.select(&sql, skip, fetch_size, &mut result) } else { self.run(&sql).map(|n| result.affected = Some(n)) };
        if let Err(e) = done {
            if !self.in_tx {
                let _ = self.conn.rollback();
            }
            return Err(e);
        }
        // a query can hold locks too (FOR UPDATE); auto-commit mode lets go of them
        if !self.in_tx && (!is_query || self.read_only || !rbeaver_core::sql::can_run_again(&sql)) {
            self.conn.commit().map_err(err)?;
        }
        self.compile_errors(&sql)?;
        result.elapsed = started.elapsed();
        Ok(result)
    }

    /// The crate can't interrupt a running call, so a second connection asks the server to (Oracle 18c or later, and
    /// the user needs the ALTER SYSTEM privilege). Fetching rows stops at the next batch either way.
    fn cancel_handle(&self) -> CancelHandle {
        let cancelled = self.cancelled.clone();
        let config = self.config.clone();
        let tunnel = self.tunnel.clone();
        let session = match (self.conn.session_id(), self.conn.serial_num(), self.conn.instance_id()) {
            (Ok(sid), Ok(serial), Ok(instance)) if instance > 0 => Some(format!("{sid}, {serial}, @{instance}")),
            (Ok(sid), Ok(serial), _) => Some(format!("{sid}, {serial}")),
            _ => None,
        };
        Arc::new(move || {
            cancelled.store(true, Ordering::Relaxed);
            let Some(session) = session.clone() else { return };
            let config = config.clone();
            let tunnel = tunnel.clone();
            std::thread::spawn(move || {
                let _open_until_sent = tunnel;
                match oracledb::connect(config) {
                    Ok(c) => {
                        if let Err(e) = c.execute(&format!("ALTER SYSTEM CANCEL SQL '{session}'"), &[]) {
                            log::warn!("ALTER SYSTEM CANCEL SQL failed: {}", message(&e));
                        }
                    }
                    Err(e) => log::warn!("cancel connection failed: {}", message(&e)),
                }
            });
        })
    }

    fn table_info(&mut self, schema: Option<&str>, table: &str) -> Result<TableInfo, DriverError> {
        let owner = schema.unwrap_or(&self.schema).to_string();
        let at = |alias: &str| format!("{alias}.OWNER = {} AND {alias}.TABLE_NAME = {}", lit(&owner), lit(table));
        let key_columns = self.rows(&format!(
            "SELECT k.COLUMN_NAME, c.INDEX_NAME FROM ALL_CONSTRAINTS c \
             JOIN ALL_CONS_COLUMNS k ON k.OWNER = c.OWNER AND k.CONSTRAINT_NAME = c.CONSTRAINT_NAME \
             WHERE c.CONSTRAINT_TYPE = 'P' AND {}",
            at("c")
        ))?;
        let mut info = TableInfo::default();
        for r in self.rows(&format!(
            "SELECT c.COLUMN_NAME, {TYPE_SQL}, c.NULLABLE, c.DATA_DEFAULT FROM ALL_TAB_COLS c \
             WHERE {} AND c.HIDDEN_COLUMN = 'NO' ORDER BY c.COLUMN_ID",
            at("c")
        ))? {
            let [name, type_name, nullable, default] = <[String; 4]>::try_from(r).unwrap_or_default();
            let pk = key_columns.iter().any(|k| k[0] == name);
            info.columns.push(ColumnInfo { name, type_name, nullable: nullable == "Y", default: default.trim().to_string(), pk });
        }
        // function-based columns are listed under their hidden name (SYS_NC00004$)
        for r in self.rows(&format!(
            "SELECT i.OWNER, i.INDEX_NAME, i.UNIQUENESS, k.COLUMN_NAME FROM ALL_INDEXES i \
             JOIN ALL_IND_COLUMNS k ON k.INDEX_OWNER = i.OWNER AND k.INDEX_NAME = i.INDEX_NAME \
             WHERE i.TABLE_OWNER = {} AND i.TABLE_NAME = {} ORDER BY i.INDEX_NAME, i.OWNER, k.COLUMN_POSITION",
            lit(&owner),
            lit(table)
        ))? {
            let [_, name, uniqueness, column] = <[String; 4]>::try_from(r).unwrap_or_default();
            match info.indexes.last_mut() {
                Some(last) if last.name == name => last.columns.push(column),
                _ => info.indexes.push(IndexInfo {
                    primary: key_columns.iter().any(|k| k[1] == name),
                    unique: uniqueness == "UNIQUE",
                    columns: vec![column],
                    name,
                }),
            }
        }
        info.foreign_keys = self.fks(&at("c"))?;
        let kinds = self.rows(&format!(
            "SELECT OBJECT_TYPE FROM ALL_OBJECTS WHERE OWNER = {} AND OBJECT_NAME = {} \
               AND OBJECT_TYPE IN ('TABLE', 'VIEW', 'MATERIALIZED VIEW') ORDER BY 1",
            lit(&owner),
            lit(table)
        ))?;
        let kind = kinds.into_iter().flatten().next().unwrap_or_else(|| "TABLE".into()).replace(' ', "_");
        let ddl = self.rows(&format!("SELECT DBMS_METADATA.GET_DDL({}, {}, {}) FROM DUAL", lit(&kind), lit(table), lit(&owner)));
        info.ddl = match ddl {
            Ok(rows) => format!("{};", rows.into_iter().flatten().next().unwrap_or_default().trim()),
            // other users' objects need the SELECT_CATALOG_ROLE role
            Err(e) => format!("-- The server didn't return the DDL: {}", e.to_string().lines().next().unwrap_or_default()),
        };
        Ok(info)
    }

    fn routine_info(&mut self, schema: Option<&str>, name: &str) -> Result<RoutineInfo, DriverError> {
        let owner = schema.unwrap_or(&self.schema).to_string();
        let lines = self.rows(&format!(
            "SELECT TYPE, TEXT FROM ALL_SOURCE WHERE OWNER = {} AND NAME = {} ORDER BY TYPE, LINE",
            lit(&owner),
            lit(name)
        ))?;
        let mut sources: Vec<(String, String)> = Vec::new();
        for r in lines {
            let [kind, text] = <[String; 2]>::try_from(r).unwrap_or_default();
            match sources.last_mut() {
                Some((last, source)) if *last == kind => source.push_str(&text),
                _ => sources.push((kind, text)),
            }
        }
        // a trigger may share its name with another object; the other one wins
        if sources.len() > 1 {
            sources.retain(|(k, _)| k != "TRIGGER");
        }
        let Some((kind, _)) = sources.first() else {
            return Err(DriverError::Query(format!("The source of {owner}.{name} was not found, or you aren't allowed to see it.")));
        };
        let kind = kind.split(' ').next().unwrap_or_default().to_lowercase();
        let foreign = owner != self.schema;
        let parts: Vec<String> = sources.iter().map(|(k, source)| source_ddl(k, &owner, foreign, source)).collect();
        // SQL*Plus style: a line with "/" after each unit when there are several (package and body)
        let definition = if parts.len() == 1 { format!("{}\n", parts[0]) } else { parts.iter().map(|p| format!("{p}\n/\n")).collect() };
        let mut returns = String::new();
        let mut parameters = Vec::new();
        if matches!(kind.as_str(), "procedure" | "function") {
            for r in self.rows(&format!(
                "SELECT ARGUMENT_NAME, IN_OUT, DATA_TYPE, TO_CHAR(POSITION) FROM ALL_ARGUMENTS \
                 WHERE OWNER = {} AND OBJECT_NAME = {} AND PACKAGE_NAME IS NULL AND DATA_LEVEL = 0 AND DATA_TYPE IS NOT NULL ORDER BY POSITION",
                lit(&owner),
                lit(name)
            ))? {
                let [arg, mode, type_name, position] = <[String; 4]>::try_from(r).unwrap_or_default();
                if position == "0" {
                    returns = type_name;
                } else {
                    parameters.push(RoutineParam { name: arg, mode: mode.replace('/', ""), type_name });
                }
            }
        }
        Ok(RoutineInfo { name: name.to_string(), schema: Some(owner), kind, language: "PL/SQL".into(), returns, definition, parameters })
    }

    fn foreign_keys(&mut self, schema: Option<&str>) -> Result<Vec<ForeignKey>, DriverError> {
        self.fks(&format!("c.OWNER = {}", lit(schema.unwrap_or(&self.schema))))
    }
}
