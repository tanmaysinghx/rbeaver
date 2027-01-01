//! Database drivers. Each engine implements [`rbeaver_core::Driver`].
//!
//! Status: SQLite (bundled libsqlite3), DuckDB (bundled), PostgreSQL, MySQL/MariaDB, Oracle, ClickHouse and SQL Server (pure-Rust wire protocols).

use std::sync::Arc;

use rbeaver_core::{ConnectionConfig, Driver, DriverError, Engine, HostKeyPrompt};

pub mod clickhouse;
pub mod demo;
pub mod duckdb;
pub mod mysql;
pub mod oracle;
pub mod postgres;
pub mod sqlite;
pub mod sqlserver;
mod ssh;
mod tls;

/// Open a connection for `config`, through its SSH tunnel if it has one.
pub fn connect(config: &ConnectionConfig) -> Result<Box<dyn Driver>, DriverError> {
    if !is_supported(config.engine) {
        return Err(DriverError::Unsupported(format!("The {} driver", config.engine.label())));
    }
    config.check_properties().map_err(DriverError::Connect)?;
    if !uses_tunnel(config) {
        return open(config, None);
    }
    connect_via(config, &ssh::known_hosts_file()?)
}

/// Make aws-lc-rs the process-wide TLS provider. The `mysql` crate relies on rustls' default, and rustls panics there
/// if a dependency ever builds a second provider in.
fn install_tls_provider() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    });
}

fn connect_via(config: &ConnectionConfig, known_hosts: &std::path::Path) -> Result<Box<dyn Driver>, DriverError> {
    let tunnel = Arc::new(ssh::Tunnel::open(config, known_hosts)?);
    open(config, Some(tunnel.clone())).map_err(|e| tunnel.explain(e))
}

fn open(config: &ConnectionConfig, tunnel: Option<Arc<ssh::Tunnel>>) -> Result<Box<dyn Driver>, DriverError> {
    install_tls_provider();
    match config.engine {
        Engine::Sqlite => Ok(Box::new(sqlite::SqliteDriver::open(config)?)),
        Engine::Postgres => Ok(Box::new(postgres::PostgresDriver::open(config, tunnel)?)),
        Engine::MySql | Engine::MariaDb => Ok(Box::new(mysql::MySqlDriver::open(config, tunnel)?)),
        Engine::Oracle => Ok(Box::new(oracle::OracleDriver::open(config, tunnel)?)),
        Engine::ClickHouse => Ok(Box::new(clickhouse::ClickHouseDriver::open(config, tunnel)?)),
        Engine::SqlServer => Ok(Box::new(sqlserver::SqlServerDriver::open(config, tunnel)?)),
        Engine::DuckDb => Ok(Box::new(duckdb::DuckDbDriver::open(config)?)),
    }
}

fn uses_tunnel(config: &ConnectionConfig) -> bool {
    config.ssh.enabled && config.has_host()
}

/// Sign in to the SSH server without touching the database ("Test tunnel configuration"). Returns the server's version.
pub fn test_tunnel(config: &ConnectionConfig) -> Result<String, DriverError> {
    ssh::Tunnel::open(config, &ssh::known_hosts_file()?).map(|t| t.server().to_string())
}

/// Remember an SSH server's key in the user's `known_hosts`, after they confirmed it.
pub fn trust_host_key(key: &HostKeyPrompt) -> Result<(), String> {
    ssh::trust(key, &ssh::known_hosts_file().map_err(|e| e.to_string())?)
}

/// Engines that `connect` can open today.
pub fn is_supported(_engine: Engine) -> bool {
    true
}
