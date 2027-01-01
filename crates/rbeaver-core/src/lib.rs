//! RBeaver core: the parts of the client that know nothing about the UI.
//!
//! * [`connection`] — connection definitions and the engines RBeaver knows about.
//! * [`config`] — persisted connections and settings (TOML in the platform config dir).
//! * [`properties`] — driver properties and connection URLs.
//! * [`driver`] — the [`Driver`](driver::Driver) trait every database engine implements.
//! * [`result`] — values, columns and result sets returned by drivers.
//! * [`sql`] — SQL tokenizer (for highlighting) and statement splitting (Ctrl+Enter / Alt+X).

pub mod compare;
pub mod complete;
pub mod config;
pub mod connection;
pub mod dbeaver;
pub mod ddl;
pub mod driver;
pub mod edit;
pub mod export;
pub mod format;
pub mod guard;
pub mod history;
pub mod mask;
pub mod plan;
pub mod properties;
pub mod result;
pub mod scripts;
pub mod sql;
pub mod testdata;

pub use connection::{
    CertCheck, ConnectionConfig, ConnectionType, Engine, OracleConfig, OracleConnect, OracleRole, SshAuth, SshConfig, SslConfig, SslMode,
};
pub use driver::{
    ColumnInfo, Driver, DriverError, ForeignKey, HostKeyPrompt, IndexInfo, ObjectKind, ObjectNode, RoutineInfo, RoutineParam, SshQuestion,
    TableInfo,
};
pub use result::{Column, QueryResult, Value};
