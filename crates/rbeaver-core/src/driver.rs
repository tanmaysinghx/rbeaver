use std::sync::Arc;

use crate::connection::Engine;
use crate::result::QueryResult;

#[derive(Debug, Clone, thiserror::Error)]
pub enum DriverError {
    #[error("{0}")]
    Connect(String),
    /// The SSH server isn't known yet; the user decides whether to trust its key.
    #[error("{0}")]
    HostKey(Box<HostKeyPrompt>),
    /// The SSH server asks something only the user knows, such as a one-time code.
    #[error("{0}")]
    SshQuestion(Box<SshQuestion>),
    #[error("{0}")]
    Query(String),
    #[error("query cancelled")]
    Cancelled,
    #[error("{0} is not supported yet")]
    Unsupported(String),
}

/// A question of an SSH server during sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshQuestion {
    pub user: String,
    pub host: String,
    pub port: u16,
    /// As the server words it, "Verification code:".
    pub prompt: String,
    /// The answer may be shown while it is typed.
    pub echo: bool,
    /// The server didn't take the previous answer.
    pub rejected: bool,
}

impl SshQuestion {
    /// Names the question in `SshConfig::answers`.
    pub fn key(&self) -> String {
        format!("{}@{}:{} {}", self.user, self.host, self.port, self.prompt)
    }
}

impl std::fmt::Display for SshQuestion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let why = if self.rejected { "didn't accept the answer to" } else { "asks" };
        write!(f, "SSH tunnel: {}:{} {why} \"{}\"", self.host, self.port, self.prompt)
    }
}

/// An SSH server key that isn't in `known_hosts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostKeyPrompt {
    pub host: String,
    pub port: u16,
    /// "ssh-ed25519", "ecdsa-sha2-nistp256", …
    pub algorithm: String,
    /// "SHA256:…", as `ssh-keygen -lf` prints it.
    pub fingerprint: String,
    /// The key itself in OpenSSH format.
    pub key: String,
}

impl std::fmt::Display for HostKeyPrompt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "The authenticity of SSH host '{}:{}' can't be established. Its {} key fingerprint is {}.",
            self.host, self.port, self.algorithm, self.fingerprint
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ObjectKind {
    Database,
    Schema,
    Folder,
    Table,
    View,
    Index,
    Trigger,
    Function,
    Sequence,
    Column,
}

/// A node of the Database Navigator tree. Children may be loaded lazily
/// (`children == None` means "not loaded yet", `Some(vec![])` means "empty").
#[derive(Debug, Clone, PartialEq)]
pub struct ObjectNode {
    pub kind: ObjectKind,
    pub name: String,
    /// Extra info shown dimmed on the right (row count, column type, …).
    pub meta: String,
    pub children: Option<Vec<ObjectNode>>,
}

impl ObjectNode {
    pub fn leaf(kind: ObjectKind, name: impl Into<String>, meta: impl Into<String>) -> Self {
        Self { kind, name: name.into(), meta: meta.into(), children: Some(Vec::new()) }
    }

    pub fn folder(name: impl Into<String>, children: Vec<ObjectNode>) -> Self {
        let meta = children.len().to_string();
        Self { kind: ObjectKind::Folder, name: name.into(), meta, children: Some(children) }
    }
}

/// One column of a table, for the table editor.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ColumnInfo {
    pub name: String,
    pub type_name: String,
    pub nullable: bool,
    pub default: String,
    pub pk: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct IndexInfo {
    pub name: String,
    pub columns: Vec<String>,
    pub unique: bool,
    pub primary: bool,
}

/// `table.columns` → `ref_table.ref_columns`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ForeignKey {
    pub name: String,
    pub table: String,
    pub columns: Vec<String>,
    pub ref_table: String,
    pub ref_columns: Vec<String>,
}

/// Everything the table editor shows about one table.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TableInfo {
    pub columns: Vec<ColumnInfo>,
    pub indexes: Vec<IndexInfo>,
    pub foreign_keys: Vec<ForeignKey>,
    pub ddl: String,
}

/// One parameter of a stored procedure or function.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RoutineParam {
    pub name: String,
    /// `"IN"`, `"OUT"`, `"INOUT"`, `"VARIADIC"`, or `""`.
    pub mode: String,
    pub type_name: String,
}

/// Definition and metadata of a stored procedure, function, or trigger.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RoutineInfo {
    pub name: String,
    pub schema: Option<String>,
    /// `"procedure"`, `"function"`, or `"trigger"`.
    pub kind: String,
    pub language: String,
    pub returns: String,
    pub definition: String,
    pub parameters: Vec<RoutineParam>,
}

impl RoutineInfo {
    /// Generate a ready-to-run `CALL` / `SELECT` stub for this procedure or function.
    pub fn call_snippet(&self, engine: Engine) -> Option<String> {
        let base_name = self.name.split('(').next().unwrap_or(&self.name).trim();
        let qualified = match &self.schema {
            Some(s) => format!("{}.{}", engine.quote_ident(s), engine.quote_ident(base_name)),
            None => engine.quote_ident(base_name),
        };
        let args = self
            .parameters
            .iter()
            .filter(|p| !p.mode.eq_ignore_ascii_case("OUT"))
            .enumerate()
            .map(|(i, p)| {
                let label = if p.name.is_empty() { format!("arg{}", i + 1) } else { p.name.clone() };
                if p.type_name.is_empty() { format!("/* {label} */ NULL") } else { format!("/* {label}: {} */ NULL", p.type_name) }
            })
            .collect::<Vec<_>>()
            .join(", ");
        match self.kind.to_ascii_lowercase().as_str() {
            "procedure" if engine == Engine::Oracle => Some(format!("BEGIN\n  {qualified}({args});\nEND;\n")),
            "function" if engine == Engine::Oracle => Some(format!("SELECT {qualified}({args}) FROM DUAL;\n")),
            "procedure" if engine == Engine::SqlServer => Some(format!("EXEC {qualified} {args};\n").replace(" ;", ";")),
            "function" if engine == Engine::SqlServer && self.returns.starts_with("table") => {
                Some(format!("SELECT * FROM {qualified}({args});\n"))
            }
            "procedure" => Some(format!("CALL {qualified}({args});\n")),
            "function" => Some(format!("SELECT {qualified}({args});\n")),
            _ => None,
        }
    }
}

/// Cancels the statement currently running on a driver. Safe to call from any thread.
pub type CancelHandle = Arc<dyn Fn() + Send + Sync>;

/// One open connection to a database. Drivers are used from a single worker thread,
/// so they only need to be `Send`; cancellation goes through [`CancelHandle`].
pub trait Driver: Send {
    /// "SQLite 3.50.2", "PostgreSQL 17.2", …
    fn server_version(&mut self) -> Result<String, DriverError>;

    /// The navigator tree under the connection node.
    fn list_objects(&mut self) -> Result<Vec<ObjectNode>, DriverError>;

    /// Run one statement and fetch at most `fetch_size` rows.
    fn execute(&mut self, sql: &str, fetch_size: usize) -> Result<QueryResult, DriverError> {
        self.fetch_page(sql, 0, fetch_size)
    }

    /// Run one statement, pass over the first `skip` rows and fetch at most `fetch_size` of the following ones. Later
    /// pages run the query again, as DBeaver does, so no cursor (or transaction) stays open between pages. Only ask for
    /// them when [`crate::sql::can_run_again`] allows it.
    fn fetch_page(&mut self, sql: &str, skip: usize, fetch_size: usize) -> Result<QueryResult, DriverError>;

    fn cancel_handle(&self) -> CancelHandle;

    /// Columns, indexes, foreign keys and DDL of one table (table editor).
    fn table_info(&mut self, _schema: Option<&str>, _table: &str) -> Result<TableInfo, DriverError> {
        Err(DriverError::Unsupported("Table details for this engine".into()))
    }

    /// Definition and parameters of a stored procedure, function, or trigger.
    fn routine_info(&mut self, _schema: Option<&str>, _name: &str) -> Result<RoutineInfo, DriverError> {
        Err(DriverError::Unsupported("Stored procedure / routine viewer for this engine".into()))
    }

    /// Make `data`, read from another connection, available to queries as `catalog.schema.table`. DuckDB only.
    fn load(&mut self, _catalog: &str, _schema: Option<&str>, _table: &str, _data: &QueryResult) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("Reading from another connection".into()))
    }

    /// Every foreign key in `schema` (ER diagram).
    fn foreign_keys(&mut self, _schema: Option<&str>) -> Result<Vec<ForeignKey>, DriverError> {
        Ok(Vec::new())
    }

    /// Quote an identifier for this engine.
    fn quote_ident(&self, ident: &str) -> String {
        format!("\"{}\"", ident.replace('"', "\"\""))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection::Engine;

    #[test]
    fn builds_call_and_select_snippets() {
        let proc = RoutineInfo {
            name: "archive_orders(integer, text)".into(),
            schema: Some("public".into()),
            kind: "procedure".into(),
            parameters: vec![
                RoutineParam { name: "days".into(), mode: "IN".into(), type_name: "integer".into() },
                RoutineParam { name: "deleted_count".into(), mode: "OUT".into(), type_name: "integer".into() },
            ],
            ..Default::default()
        };
        assert_eq!(proc.call_snippet(Engine::Postgres).unwrap(), "CALL \"public\".\"archive_orders\"(/* days: integer */ NULL);\n");
        let func = RoutineInfo { name: "calc_tax".into(), kind: "function".into(), ..Default::default() };
        assert_eq!(func.call_snippet(Engine::MySql).unwrap(), "SELECT `calc_tax`();\n");
        let trig = RoutineInfo { name: "tr_orders".into(), kind: "trigger".into(), ..Default::default() };
        assert!(trig.call_snippet(Engine::Sqlite).is_none());
    }
}
