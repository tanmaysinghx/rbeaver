//! DuckDB, built in. Besides its own database files it reads CSV, Parquet and JSON: a connection to such a file, or to a
//! folder of them, shows each file as a view.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use ::duckdb::arrow::array::{Array, AsArray};
use ::duckdb::arrow::datatypes::{self as types, DataType, TimeUnit};
use ::duckdb::arrow::util::display::{ArrayFormatter, FormatOptions};
use ::duckdb::{AccessMode, Config, Connection};
use rbeaver_core::driver::CancelHandle;
use rbeaver_core::sql::{TokenKind, leading_keyword, tokenize};
use rbeaver_core::{
    Column, ColumnInfo, ConnectionConfig, Driver, DriverError, ForeignKey, IndexInfo, ObjectKind, ObjectNode, QueryResult, TableInfo, Value,
};

use crate::sqlite::compact_count;

pub struct DuckDbDriver {
    conn: Connection,
    read_only: bool,
}

/// Separates names packed into one text.
const SEP: char = '\u{1f}';

fn err(e: ::duckdb::Error) -> DriverError {
    let text = e.to_string();
    if text.starts_with("INTERRUPT Error") { DriverError::Cancelled } else { DriverError::Query(text) }
}

fn lit(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// Whether DuckDB reads the file directly, and the name without its extensions.
fn data_file(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    let plain = [".gz", ".zst"].iter().find_map(|e| name.strip_suffix(e)).unwrap_or(name);
    let (stem, extension) = plain.rsplit_once('.')?;
    let known = ["csv", "tsv", "parquet", "json", "jsonl", "ndjson"].iter().any(|e| extension.eq_ignore_ascii_case(e));
    (known && !stem.is_empty()).then(|| stem.to_string())
}

/// The files a connection to `path` shows, each with the name of its view.
fn data_files(path: &Path) -> std::io::Result<Vec<(String, PathBuf)>> {
    let mut files = Vec::new();
    if path.is_dir() {
        for entry in std::fs::read_dir(path)? {
            files.push(entry?.path());
        }
        files.retain(|f| f.is_file());
        files.sort();
    } else {
        files.push(path.to_path_buf());
    }
    let mut out: Vec<(String, PathBuf)> = Vec::new();
    for f in files {
        let Some(mut name) = data_file(&f) else { continue };
        // names of views don't distinguish case
        if out.iter().any(|(n, _)| n.eq_ignore_ascii_case(&name)) {
            name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
        }
        out.push((name, f));
    }
    Ok(out)
}

/// `path` as DuckDB reads it: `*`, `?` and `[` would search for files.
fn exact(path: &Path) -> String {
    let mut out = String::new();
    for c in path.to_string_lossy().chars() {
        if matches!(c, '*' | '?' | '[') { out.extend(['[', c, ']']) } else { out.push(c) }
    }
    out
}

fn type_name(t: &DataType) -> String {
    match t {
        DataType::Boolean => "BOOLEAN".into(),
        DataType::Int8 => "TINYINT".into(),
        DataType::Int16 => "SMALLINT".into(),
        DataType::Int32 => "INTEGER".into(),
        DataType::Int64 => "BIGINT".into(),
        DataType::UInt8 => "UTINYINT".into(),
        DataType::UInt16 => "USMALLINT".into(),
        DataType::UInt32 => "UINTEGER".into(),
        DataType::UInt64 => "UBIGINT".into(),
        DataType::Float32 => "FLOAT".into(),
        DataType::Float64 => "DOUBLE".into(),
        DataType::Decimal128(38, 0) => "HUGEINT".into(),
        DataType::Decimal32(p, s) | DataType::Decimal64(p, s) | DataType::Decimal128(p, s) => format!("DECIMAL({p},{s})"),
        DataType::Utf8 | DataType::LargeUtf8 | DataType::Utf8View => "VARCHAR".into(),
        DataType::Binary | DataType::LargeBinary | DataType::BinaryView => "BLOB".into(),
        DataType::Date32 | DataType::Date64 => "DATE".into(),
        DataType::Time32(_) | DataType::Time64(_) => "TIME".into(),
        DataType::Timestamp(_, None) => "TIMESTAMP".into(),
        DataType::Timestamp(_, Some(_)) => "TIMESTAMP WITH TIME ZONE".into(),
        DataType::Interval(_) | DataType::Duration(_) => "INTERVAL".into(),
        DataType::Dictionary(..) => "ENUM".into(),
        DataType::List(f) | DataType::LargeList(f) => format!("{}[]", type_name(f.data_type())),
        DataType::FixedSizeList(f, n) => format!("{}[{n}]", type_name(f.data_type())),
        DataType::Struct(_) => "STRUCT".into(),
        DataType::Map(..) => "MAP".into(),
        DataType::Union(..) => "UNION".into(),
        DataType::Null => String::new(),
        other => other.to_string(),
    }
}

/// The values of one column of a chunk, `from` being the first row wanted.
fn column(array: &dyn Array, from: usize, to: usize) -> Vec<Value> {
    let rows = from..to;
    macro_rules! each {
        ($a:expr, $make:expr) => {{
            let a = $a;
            rows.map(|i| if a.is_null(i) { Value::Null } else { $make(a.value(i)) }).collect()
        }};
    }
    let int = |v: i64| Value::Int(v);
    let text = |v: &str| Value::Text(v.into());
    let bytes = |v: &[u8]| Value::Bytes(v.into());
    match array.data_type() {
        DataType::Boolean => each!(array.as_boolean(), Value::Bool),
        DataType::Int8 => each!(array.as_primitive::<types::Int8Type>(), |v| int(i64::from(v))),
        DataType::Int16 => each!(array.as_primitive::<types::Int16Type>(), |v| int(i64::from(v))),
        DataType::Int32 => each!(array.as_primitive::<types::Int32Type>(), |v| int(i64::from(v))),
        DataType::Int64 => each!(array.as_primitive::<types::Int64Type>(), int),
        DataType::UInt8 => each!(array.as_primitive::<types::UInt8Type>(), |v| int(i64::from(v))),
        DataType::UInt16 => each!(array.as_primitive::<types::UInt16Type>(), |v| int(i64::from(v))),
        DataType::UInt32 => each!(array.as_primitive::<types::UInt32Type>(), |v| int(i64::from(v))),
        DataType::UInt64 => each!(array.as_primitive::<types::UInt64Type>(), |v: u64| i64::try_from(v)
            .map_or_else(|_| Value::Text(v.to_string()), Value::Int)),
        // by way of its text, 0.1 stays 0.1
        DataType::Float32 => {
            each!(array.as_primitive::<types::Float32Type>(), |v: f32| Value::Float(v.to_string().parse().unwrap_or(v.into())))
        }
        DataType::Float64 => each!(array.as_primitive::<types::Float64Type>(), Value::Float),
        // whole numbers from sum() and count()
        DataType::Decimal128(38, 0) => each!(array.as_primitive::<types::Decimal128Type>(), |v: i128| i64::try_from(v)
            .map_or_else(|_| Value::Text(v.to_string()), Value::Int)),
        DataType::Utf8 => each!(array.as_string::<i32>(), text),
        DataType::LargeUtf8 => each!(array.as_string::<i64>(), text),
        DataType::Utf8View => each!(array.as_string_view(), text),
        DataType::Binary => each!(array.as_binary::<i32>(), bytes),
        DataType::LargeBinary => each!(array.as_binary::<i64>(), bytes),
        DataType::BinaryView => each!(array.as_binary_view(), bytes),
        // stored in UTC; which zone the session shows is only a setting
        DataType::Timestamp(TimeUnit::Microsecond, Some(_)) => {
            each!(array.as_primitive::<types::TimestampMicrosecondType>(), |v| Value::Text(
                match chrono::DateTime::from_timestamp_micros(v) {
                    Some(t) => format!("{}+00", t.format("%Y-%m-%d %H:%M:%S%.f")),
                    None => if v < 0 { "-infinity" } else { "infinity" }.into(),
                }
            ))
        }
        _ => {
            let options = FormatOptions::new().with_null("NULL").with_timestamp_format(Some("%Y-%m-%d %H:%M:%S%.f"));
            match ArrayFormatter::try_new(array, &options) {
                Ok(f) => rows
                    .map(|i| match f.value(i).try_to_string() {
                        _ if array.is_null(i) => Value::Null,
                        Ok(s) => Value::Text(s),
                        // dates beyond what can be written, such as infinity
                        Err(e) => Value::Text(format!("({e})")),
                    })
                    .collect(),
                Err(e) => rows.map(|_| Value::Text(format!("({e})"))).collect(),
            }
        }
    }
}

/// The type for column `c` of rows that come from another database: by its values, and for text also by its name there.
fn load_type(data: &QueryResult, c: usize) -> String {
    let (mut int, mut float, mut boolean, mut bytes, mut text) = (false, false, false, false, false);
    let (mut longest, mut decimals) = (0, 0);
    for row in &data.rows {
        match &row[c] {
            Value::Null => {}
            Value::Int(_) => int = true,
            Value::Float(_) => float = true,
            Value::Bool(_) => boolean = true,
            Value::Bytes(_) => bytes = true,
            Value::Text(s) => {
                text = true;
                longest = longest.max(s.len());
                decimals = decimals.max(s.rsplit_once('.').map_or(0, |(_, d)| d.len()));
            }
        }
    }
    let there = data.columns[c].type_name.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| there.contains(w));
    match (int, float, boolean, bytes, text) {
        (true, false, false, false, false) => "BIGINT".into(),
        (_, true, false, false, false) => "DOUBLE".into(),
        (false, false, true, false, false) => "BOOLEAN".into(),
        (false, false, false, true, false) => "BLOB".into(),
        (false, false, false, false, true) if has(&["timestamptz", "with time zone", "offset"]) => "TIMESTAMPTZ".into(),
        // Oracle's dates have a time
        (false, false, false, false, true) if has(&["timestamp", "datetime", "date"]) => {
            if longest > 10 { "TIMESTAMP" } else { "DATE" }.into()
        }
        (false, false, false, false, true) if has(&["numeric", "decimal", "number", "money", "hugeint"]) && decimals <= 18 => {
            format!("DECIMAL(38,{decimals})")
        }
        _ => "VARCHAR".into(),
    }
}

/// Upper-cased words of `sql` outside quotes and comments.
fn words(sql: &str) -> Vec<String> {
    tokenize(sql)
        .into_iter()
        .filter(|t| matches!(t.kind, TokenKind::Keyword | TokenKind::Ident | TokenKind::Function))
        .map(|t| sql[t.range].to_ascii_uppercase())
        .collect()
}

/// Whether `sql` returns rows rather than a number of changes.
fn returns_rows(sql: &str) -> bool {
    match leading_keyword(sql).as_str() {
        "INSERT" | "UPDATE" | "DELETE" | "MERGE" => words(sql).iter().any(|w| w == "RETURNING"),
        "WITH" => {
            let w = words(sql);
            w.iter().any(|w| w == "RETURNING") || !w.iter().any(|w| matches!(w.as_str(), "INSERT" | "UPDATE" | "DELETE"))
        }
        "SELECT" | "FROM" | "VALUES" | "TABLE" | "SHOW" | "DESCRIBE" | "DESC" | "SUMMARIZE" | "EXPLAIN" | "PRAGMA" | "CALL" | "PIVOT"
        | "UNPIVOT" | "EXECUTE" | "" => true,
        _ => false,
    }
}

/// Whether `sql` leaves everything as it is. A database opened for reading still lets `COPY` write files.
fn only_reads(sql: &str) -> bool {
    matches!(
        leading_keyword(sql).as_str(),
        "SELECT"
            | "FROM"
            | "WITH"
            | "VALUES"
            | "TABLE"
            | "SHOW"
            | "DESCRIBE"
            | "DESC"
            | "SUMMARIZE"
            | "EXPLAIN"
            | "PRAGMA"
            | "PIVOT"
            | "UNPIVOT"
            | "SET"
            | "RESET"
            | "USE"
            | "BEGIN"
            | "START"
            | "COMMIT"
            | "ROLLBACK"
    ) && !words(sql).iter().any(|w| matches!(w.as_str(), "INSERT" | "UPDATE" | "DELETE" | "MERGE" | "COPY" | "NEXTVAL"))
}

impl DuckDbDriver {
    pub fn open(cfg: &ConnectionConfig) -> Result<Self, DriverError> {
        let failed = |e: String| DriverError::Connect(e);
        let given = cfg.path.trim();
        if given.is_empty() {
            return Err(failed("Enter a DuckDB database, a CSV, Parquet or JSON file, or a folder of them".into()));
        }
        let path = PathBuf::from(crate::tls::expand_home(given));
        let files = if path.is_dir() || data_file(&path).is_some() {
            if !path.exists() {
                return Err(failed(format!("{} does not exist", path.display())));
            }
            Some(data_files(&path).map_err(|e| failed(format!("{}: {e}", path.display())))?)
        } else {
            None
        };
        let conn = if files.is_some() || given == ":memory:" {
            Connection::open_in_memory()
        } else {
            let mode = if cfg.read_only { AccessMode::ReadOnly } else { AccessMode::Automatic };
            Config::default().access_mode(mode).and_then(|c| Connection::open_with_flags(&path, c))
        }
        .map_err(|e| failed(e.to_string()))?;
        // so that a query can say FROM 'orders.csv'
        let folder = if path.is_dir() { Some(path.as_path()) } else { path.parent().filter(|p| !p.as_os_str().is_empty()) };
        if let Some(f) = folder.filter(|_| given != ":memory:") {
            conn.execute_batch(&format!("SET file_search_path = {}", lit(&f.to_string_lossy()))).map_err(|e| failed(e.to_string()))?;
        }
        let single = files.as_ref().is_some_and(|f| f.len() == 1) && !path.is_dir();
        for (name, file) in files.unwrap_or_default() {
            let made = conn.execute_batch(&format!("CREATE VIEW {} AS SELECT * FROM {}", quote(&name), lit(&exact(&file))));
            match made {
                Err(e) if single => return Err(failed(e.to_string())),
                // the others can still be read
                Err(e) => log::warn!("{}: {e}", file.display()),
                Ok(()) => {}
            }
        }
        Ok(Self { conn, read_only: cfg.read_only })
    }

    fn run(&self, sql: &str, skip: usize, fetch_size: usize) -> Result<QueryResult, DriverError> {
        let mut result = QueryResult { sql: sql.to_string(), ..Default::default() };
        let mut st = self.conn.prepare(sql).map_err(err)?;
        if !returns_rows(sql) {
            result.affected = Some(st.execute([]).map_err(err)? as u64);
            return Ok(result);
        }
        let mut stream = st.stream_arrow([]).map_err(err)?;
        result.columns =
            stream.get_schema().fields().iter().map(|f| Column { name: f.name().clone(), type_name: type_name(f.data_type()) }).collect();
        let mut skip = skip;
        for chunk in &mut stream {
            let chunk = chunk.map_err(err)?;
            let from = skip.min(chunk.num_rows());
            skip -= from;
            let to = chunk.num_rows().min(from.saturating_add(fetch_size - result.rows.len()));
            let mut columns: Vec<_> = chunk.columns().iter().map(|c| column(c, from, to).into_iter()).collect();
            result.rows.extend((from..to).map(|_| columns.iter_mut().map(|c| c.next().unwrap_or(Value::Null)).collect::<Vec<_>>()));
            if to < chunk.num_rows() {
                result.truncated = true;
                break;
            }
        }
        Ok(result)
    }

    fn rows<const N: usize>(&self, sql: &str) -> Result<Vec<[String; N]>, DriverError> {
        let text = |v: Value| if v.is_null() { String::new() } else { v.to_string() };
        let rows = self.run(sql, 0, usize::MAX)?.rows;
        Ok(rows.into_iter().filter_map(|r| <[String; N]>::try_from(r.into_iter().map(text).collect::<Vec<_>>()).ok()).collect())
    }

    fn fill(&self, place: &str, catalog: &str, schema: &str, table: &str, data: &QueryResult, types: &[String]) -> Result<(), DriverError> {
        let columns: Vec<String> = data.columns.iter().zip(types).map(|(c, t)| format!("{} {t}", quote(&c.name))).collect();
        self.conn.execute_batch(&format!("CREATE OR REPLACE TABLE {place}.{} ({})", quote(table), columns.join(", "))).map_err(err)?;
        let mut appender = self.conn.appender_to_catalog_and_db(table, catalog, schema).map_err(err)?;
        for row in &data.rows {
            let cells = row.iter().zip(types).map(|(v, t)| match v {
                Value::Null => ::duckdb::types::Value::Null,
                // a column with values of several kinds
                v if t == "VARCHAR" => ::duckdb::types::Value::Text(v.to_string()),
                Value::Bool(b) => ::duckdb::types::Value::Boolean(*b),
                Value::Int(i) => ::duckdb::types::Value::BigInt(*i),
                Value::Float(f) => ::duckdb::types::Value::Double(*f),
                Value::Text(s) => ::duckdb::types::Value::Text(s.clone()),
                Value::Bytes(b) => ::duckdb::types::Value::Blob(b.clone()),
            });
            appender.append_row(::duckdb::appender_params_from_iter(cells)).map_err(err)?;
        }
        appender.flush().map_err(err)
    }

    /// `table` is empty for every table of the schema.
    fn fks(&self, schema: &str, table: &str) -> Result<Vec<ForeignKey>, DriverError> {
        let of = if table.is_empty() { String::new() } else { format!("AND table_name = {}", lit(table)) };
        let split = |s: &str| s.split(SEP).filter(|c| !c.is_empty()).map(String::from).collect::<Vec<_>>();
        let rows = self.rows::<5>(&format!(
            "SELECT constraint_name, table_name, array_to_string(constraint_column_names, chr(31)), referenced_table, \
               array_to_string(referenced_column_names, chr(31)) \
             FROM duckdb_constraints() WHERE constraint_type = 'FOREIGN KEY' AND database_name = current_database() \
               AND schema_name = {} {of} ORDER BY table_name, constraint_index",
            lit(schema)
        ))?;
        Ok(rows
            .into_iter()
            .map(|[name, table, columns, ref_table, ref_columns]| ForeignKey {
                name,
                table,
                columns: split(&columns),
                ref_table,
                ref_columns: split(&ref_columns),
            })
            .collect())
    }
}

impl Driver for DuckDbDriver {
    fn server_version(&mut self) -> Result<String, DriverError> {
        Ok(format!("DuckDB {}", self.conn.version().map_err(err)?.trim_start_matches('v')))
    }

    fn list_objects(&mut self) -> Result<Vec<ObjectNode>, DriverError> {
        let here = "database_name = current_database() AND NOT internal";
        let mut columns: BTreeMap<(String, String), Vec<ObjectNode>> = BTreeMap::new();
        for [schema, table, name, ty, nullable, pk] in self.rows::<6>(&format!(
            "SELECT c.schema_name, c.table_name, c.column_name, c.data_type, c.is_nullable, \
               coalesce(list_contains(k.constraint_column_names, c.column_name), false) \
             FROM (SELECT * FROM duckdb_columns() WHERE {here}) c LEFT JOIN duckdb_constraints() k \
               ON k.table_oid = c.table_oid AND k.database_name = c.database_name AND k.constraint_type = 'PRIMARY KEY' \
             ORDER BY c.schema_name, c.table_name, c.column_index"
        ))? {
            let note = if pk == "true" {
                " · PK"
            } else if nullable == "false" {
                " · not null"
            } else {
                ""
            };
            columns.entry((schema, table)).or_default().push(ObjectNode::leaf(ObjectKind::Column, name, format!("{ty}{note}")));
        }
        // schema → tables, views, indexes, sequences, macros
        let mut schemas: BTreeMap<String, [Vec<ObjectNode>; 5]> = BTreeMap::new();
        for [schema, name, kind, meta] in self.rows::<4>(&format!(
            "SELECT schema_name, table_name, '0', estimated_size::VARCHAR FROM duckdb_tables() WHERE {here} \
             UNION ALL SELECT schema_name, view_name, '1', '' FROM duckdb_views() WHERE {here} \
             UNION ALL SELECT schema_name, index_name, '2', table_name FROM duckdb_indexes() WHERE database_name = current_database() \
             UNION ALL SELECT schema_name, sequence_name, '3', '' FROM duckdb_sequences() WHERE database_name = current_database() \
             UNION ALL SELECT DISTINCT schema_name, function_name, '4', 'macro' FROM duckdb_functions() \
               WHERE {here} AND function_type IN ('macro', 'table_macro') \
             UNION ALL SELECT schema_name, '', '', '' FROM duckdb_schemas() WHERE {here} \
             ORDER BY 1, 2"
        ))? {
            let lists = schemas.entry(schema.clone()).or_default();
            let children = Some(columns.remove(&(schema, name.clone())).unwrap_or_default());
            match kind.as_str() {
                "0" => {
                    let meta = meta.parse().map(compact_count).unwrap_or_default();
                    lists[0].push(ObjectNode { kind: ObjectKind::Table, name, meta, children });
                }
                "1" => lists[1].push(ObjectNode { kind: ObjectKind::View, name, meta: String::new(), children }),
                "2" => lists[2].push(ObjectNode::leaf(ObjectKind::Index, name, meta)),
                "3" => lists[3].push(ObjectNode::leaf(ObjectKind::Sequence, name, "")),
                "4" => lists[4].push(ObjectNode::leaf(ObjectKind::Function, name, meta)),
                _ => {}
            }
        }
        let folders = |[tables, views, indexes, sequences, macros]: [Vec<ObjectNode>; 5]| {
            vec![
                ObjectNode::folder("Tables", tables),
                ObjectNode::folder("Views", views),
                ObjectNode::folder("Indexes", indexes),
                ObjectNode::folder("Sequences", sequences),
                ObjectNode::folder("Macros", macros),
            ]
        };
        // most databases only have the one schema that needs no name
        if schemas.keys().all(|s| s == "main") {
            return Ok(folders(schemas.remove("main").unwrap_or_default()));
        }
        Ok(schemas
            .into_iter()
            .map(|(name, lists)| ObjectNode { kind: ObjectKind::Schema, name, meta: String::new(), children: Some(folders(lists)) })
            .collect())
    }

    fn fetch_page(&mut self, sql: &str, skip: usize, fetch_size: usize) -> Result<QueryResult, DriverError> {
        let started = Instant::now();
        if self.read_only && !only_reads(sql) {
            return Err(DriverError::Query("This connection is read-only: only queries can be run.".into()));
        }
        if words(sql).iter().take(3).any(|w| w == "SAVEPOINT") {
            return Err(DriverError::Query("DuckDB has no savepoints: commit or roll back the open transaction first.".into()));
        }
        let mut result = self.run(sql, skip, fetch_size)?;
        result.elapsed = started.elapsed();
        Ok(result)
    }

    fn cancel_handle(&self) -> CancelHandle {
        let h = self.conn.interrupt_handle();
        Arc::new(move || h.interrupt())
    }

    fn table_info(&mut self, schema: Option<&str>, table: &str) -> Result<TableInfo, DriverError> {
        let schema = schema.unwrap_or("main");
        let of = format!("database_name = current_database() AND schema_name = {} AND table_name = {}", lit(schema), lit(table));
        let split = |s: &str| s.split(SEP).filter(|c| !c.is_empty()).map(String::from).collect::<Vec<_>>();
        let mut info = TableInfo::default();
        for [kind, name, columns] in self.rows::<3>(&format!(
            "SELECT constraint_type, coalesce(constraint_name, ''), array_to_string(constraint_column_names, chr(31)) FROM duckdb_constraints() \
             WHERE {of} AND constraint_type IN ('PRIMARY KEY', 'UNIQUE') ORDER BY constraint_index"
        ))? {
            info.indexes.push(IndexInfo { name, columns: split(&columns), unique: true, primary: kind == "PRIMARY KEY" });
        }
        let key = info.indexes.iter().find(|i| i.primary).map(|i| i.columns.clone()).unwrap_or_default();
        for [name, type_name, nullable, default] in self.rows::<4>(&format!(
            "SELECT column_name, data_type, is_nullable, column_default FROM duckdb_columns() WHERE {of} ORDER BY column_index"
        ))? {
            info.columns.push(ColumnInfo { pk: key.contains(&name), name, type_name, nullable: nullable == "true", default });
        }
        let mut ddl: Vec<String> = Vec::new();
        for [sql] in self.rows::<1>(&format!(
            "SELECT sql FROM duckdb_tables() WHERE {of} UNION ALL SELECT sql FROM duckdb_views() WHERE {}",
            of.replace("table_name", "view_name")
        ))? {
            ddl.push(laid_out(&sql));
        }
        for [name, unique, expressions, sql] in
            self.rows::<4>(&format!("SELECT index_name, is_unique, expressions, sql FROM duckdb_indexes() WHERE {of} ORDER BY index_name"))?
        {
            // written as ['"a"', b]
            let columns = expressions.trim_matches(['[', ']']).split(", ").map(|c| c.trim_matches(['\'', '"']).to_string());
            info.indexes.push(IndexInfo {
                name,
                columns: columns.filter(|c| !c.is_empty()).collect(),
                unique: unique == "true",
                primary: false,
            });
            ddl.push(sql);
        }
        info.ddl = ddl.iter().map(|d| format!("{};", d.trim().trim_end_matches(';'))).collect::<Vec<_>>().join("\n\n");
        info.foreign_keys = self.fks(schema, table)?;
        Ok(info)
    }

    fn load(&mut self, catalog: &str, schema: Option<&str>, table: &str, data: &QueryResult) -> Result<(), DriverError> {
        let schema = schema.unwrap_or("main");
        let place = format!("{}.{}", quote(catalog), quote(schema));
        self.conn
            .execute_batch(&format!("ATTACH IF NOT EXISTS ':memory:' AS {}; CREATE SCHEMA IF NOT EXISTS {place}", quote(catalog)))
            .map_err(err)?;
        let mut types: Vec<String> = (0..data.columns.len()).map(|c| load_type(data, c)).collect();
        // a date some row of which DuckDB can't read stays text
        if self.fill(&place, catalog, schema, table, data, &types).is_err() {
            for (t, c) in types.iter_mut().zip(0..) {
                if data.rows.iter().any(|r| matches!(r[c], Value::Text(_))) {
                    *t = "VARCHAR".into();
                }
            }
            self.fill(&place, catalog, schema, table, data, &types)?;
        }
        Ok(())
    }

    fn foreign_keys(&mut self, schema: Option<&str>) -> Result<Vec<ForeignKey>, DriverError> {
        self.fks(schema.unwrap_or("main"), "")
    }
}

/// DuckDB writes `CREATE TABLE t(a INTEGER, b VARCHAR);` on one line: give each column its own.
fn laid_out(sql: &str) -> String {
    if leading_keyword(sql) != "CREATE" || !words(sql).iter().take(3).any(|w| w == "TABLE") {
        return sql.to_string();
    }
    let (mut depth, mut out, mut after_break) = (0usize, String::new(), false);
    for t in tokenize(sql) {
        let text = &sql[t.range];
        if std::mem::take(&mut after_break) && t.kind == TokenKind::Whitespace {
            continue;
        }
        match text {
            "(" => {
                depth += 1;
                out.push_str(if depth == 1 { " (\n    " } else { "(" });
                after_break = depth == 1;
            }
            ")" => {
                out.push_str(if depth == 1 { "\n)" } else { ")" });
                depth = depth.saturating_sub(1);
            }
            "," if depth == 1 => {
                out.push_str(",\n    ");
                after_break = true;
            }
            _ => out.push_str(text),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use rbeaver_core::Engine;

    use super::*;

    fn open(path: &str) -> DuckDbDriver {
        let mut cfg = ConnectionConfig::new("d", Engine::DuckDb);
        cfg.path = path.into();
        DuckDbDriver::open(&cfg).unwrap()
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rbeaver-duckdb-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn reads_every_kind_of_value() {
        let mut d = open(":memory:");
        let version = d.server_version().unwrap();
        assert!(version.strip_prefix("DuckDB ").is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit())), "{version}");
        let r = d
            .execute(
                "SELECT 1::TINYINT a, 18446744073709551615::UBIGINT b, 0.1::FLOAT c, 1.50::DECIMAL(9,2) d, 'żółw' e, '\\x01'::BLOB f, \
                 DATE '2026-03-04' g, TIMESTAMP '2026-03-04 05:06:07.5' h, TIMESTAMPTZ '2026-03-04 05:06:07+00' i, [1, NULL] j, \
                 {'x': 1} k, 'a'::ENUM('a', 'b') l, NULL m, sum(5) n, TIME '01:02:03' o, true p, \
                 '6a3c2f0e-0000-0000-0000-000000000001'::UUID q, INTERVAL 3 DAY r",
                9,
            )
            .unwrap();
        let shown: Vec<String> = r.rows[0].iter().map(|v| v.to_string()).collect();
        assert_eq!(
            shown[..17],
            [
                "1",
                "18446744073709551615",
                "0.1",
                "1.50",
                "żółw",
                "0x01",
                "2026-03-04",
                "2026-03-04 05:06:07.500",
                "2026-03-04 05:06:07+00",
                "[1, NULL]",
                "{x: 1}",
                "a",
                "NULL",
                "5",
                "01:02:03",
                "true",
                "6a3c2f0e-0000-0000-0000-000000000001"
            ]
        );
        assert_eq!(r.rows[0][13], Value::Int(5), "sums are numbers");
        assert!(shown[17].contains('3'), "{}", shown[17]);
        assert_eq!([3, 9, 11].map(|i| r.columns[i].type_name.as_str()), ["DECIMAL(9,2)", "INTEGER[]", "ENUM"]);
    }

    #[test]
    fn pages_through_a_large_result() {
        let mut d = open(":memory:");
        let sql = "SELECT i FROM range(1000000) t(i) ORDER BY i";
        let r = d.execute(sql, 10).unwrap();
        assert_eq!((r.rows.len(), r.truncated), (10, true));
        let r = d.fetch_page(sql, 999_995, 10).unwrap();
        assert_eq!((r.rows.len(), r.truncated, &r.rows[0][0]), (5, false, &Value::Int(999_995)));
        assert!(!d.fetch_page(sql, 999_990, 10).unwrap().truncated);
    }

    #[test]
    fn browses_and_edits_a_database() {
        let dir = folder("db");
        let file = dir.join("shop.duckdb");
        let mut d = open(&file.to_string_lossy());
        d.execute("CREATE TABLE users (id INTEGER PRIMARY KEY, name VARCHAR NOT NULL DEFAULT 'x', CHECK (id > 0))", 1).unwrap();
        d.execute("CREATE TABLE orders (id INTEGER, user_id INTEGER REFERENCES users (id), total DECIMAL(9,2))", 1).unwrap();
        d.execute("CREATE INDEX by_user ON orders (user_id)", 1).unwrap();
        d.execute("CREATE VIEW v AS SELECT * FROM users", 1).unwrap();
        assert_eq!(d.execute("INSERT INTO users VALUES (1, 'a'), (2, 'b')", 1).unwrap().affected, Some(2));
        let r = d.execute("DELETE FROM users WHERE id = 2 RETURNING name", 9).unwrap();
        assert_eq!(r.rows, [[Value::Text("b".into())]]);
        let tree = d.list_objects().unwrap();
        let names: Vec<_> = tree.iter().map(|f| (f.name.as_str(), f.meta.as_str())).collect();
        assert_eq!(names, [("Tables", "2"), ("Views", "1"), ("Indexes", "1"), ("Sequences", "0"), ("Macros", "0")]);
        let users = &tree[0].children.as_ref().unwrap()[1];
        assert_eq!(users.children.as_ref().unwrap()[0].meta, "INTEGER · PK");
        let info = d.table_info(None, "orders").unwrap();
        assert_eq!((info.foreign_keys[0].ref_table.as_str(), info.foreign_keys[0].ref_columns[0].as_str()), ("users", "id"));
        assert!(info.indexes.iter().any(|i| i.name == "by_user" && i.columns == ["user_id"]), "{:?}", info.indexes);
        let users = d.table_info(None, "users").unwrap();
        assert!(
            users.ddl.starts_with("CREATE TABLE users (\n    id INTEGER") && users.columns[0].pk && !users.columns[1].nullable,
            "{}",
            users.ddl
        );
        assert_eq!(d.foreign_keys(None).unwrap().len(), 1);
        d.execute("CREATE SCHEMA other", 1).unwrap();
        assert_eq!(d.list_objects().unwrap().iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["main", "other"]);
        // a transaction, and a plan
        d.execute("BEGIN", 1).unwrap();
        d.execute("DELETE FROM users", 1).unwrap();
        assert!(d.execute("SAVEPOINT a", 1).unwrap_err().to_string().contains("no savepoints"));
        d.execute("ROLLBACK", 1).unwrap();
        assert_eq!(d.execute("SELECT count(*) FROM users", 1).unwrap().rows[0][0], Value::Int(1));
        let plan = d.execute("EXPLAIN (FORMAT JSON) SELECT * FROM users WHERE name = 'a'", 9).unwrap();
        let plan = rbeaver_core::plan::parse(&plan).expect("a plan");
        assert!(plan.walk().iter().any(|(_, n)| n.full_scan() == Some("users")), "{plan:#?}");
        drop(d);
        let mut cfg = ConnectionConfig::new("d", Engine::DuckDb);
        cfg.path = file.to_string_lossy().into_owned();
        cfg.read_only = true;
        let mut d = DuckDbDriver::open(&cfg).unwrap();
        assert!(d.execute("DELETE FROM users", 1).is_err() && d.execute("COPY users TO 'x.csv'", 1).is_err());
        assert_eq!(d.execute("FROM users", 9).unwrap().rows.len(), 1);
        drop(d);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_folder_of_files_becomes_views() {
        let dir = folder("files");
        std::fs::write(dir.join("orders [1].csv"), "id,total\n1,2.5\n2,4\n").unwrap();
        std::fs::write(dir.join("users.json"), "[{\"id\": 1, \"name\": \"ann\"}]").unwrap();
        std::fs::write(dir.join("broken.parquet"), "not parquet").unwrap();
        std::fs::write(dir.join("readme.txt"), "no").unwrap();
        open(":memory:").execute(&format!("COPY (SELECT 7 AS n) TO {}", lit(&dir.join("users.parquet").to_string_lossy())), 1).unwrap();
        let mut d = open(&dir.to_string_lossy());
        let tree = d.list_objects().unwrap();
        let views: Vec<_> = tree[1].children.as_ref().unwrap().iter().map(|v| v.name.as_str()).collect();
        assert_eq!(views, ["orders [1]", "users", "users.parquet"]);
        let r = d.execute("SELECT u.name, o.total FROM \"orders [1]\" o JOIN users u USING (id)", 9).unwrap();
        assert_eq!(r.rows, [[Value::Text("ann".into()), Value::Float(2.5)]]);
        assert_eq!(d.execute("SELECT n FROM 'users.parquet'", 9).unwrap().rows, [[Value::Int(7)]]);
        // one file alone
        let mut d = open(&dir.join("users.json").to_string_lossy());
        assert_eq!(d.execute("SELECT count(*) FROM users", 9).unwrap().rows, [[Value::Int(1)]]);
        let mut cfg = ConnectionConfig::new("d", Engine::DuckDb);
        cfg.path = dir.join("broken.parquet").to_string_lossy().into_owned();
        assert!(DuckDbDriver::open(&cfg).is_err());
        cfg.path = dir.join("missing.csv").to_string_lossy().into_owned();
        assert!(DuckDbDriver::open(&cfg).err().unwrap().to_string().contains("does not exist"));
        drop(d);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_long_query_can_be_stopped() {
        let mut d = open(":memory:");
        let cancel = d.cancel_handle();
        std::thread::spawn(move || {
            // it takes effect only while a statement runs
            for _ in 0..50 {
                std::thread::sleep(std::time::Duration::from_millis(100));
                cancel();
            }
        });
        let started = Instant::now();
        let r = d.execute("SELECT count(*) FROM range(100000000) a, range(100000) b WHERE hash(a.range + b.range) = 1", 1);
        assert!(matches!(r, Err(DriverError::Cancelled)), "{r:?}");
        assert!(started.elapsed().as_secs() < 4);
    }
}
