//! Database drivers. Each engine implements [`rbeaver_core::Driver`].
//!
//! Status: SQLite (bundled libsqlite3), PostgreSQL and MySQL/MariaDB (pure-Rust wire protocols).

use rbeaver_core::{ConnectionConfig, Driver, DriverError, Engine};

pub mod demo;
pub mod mysql;
pub mod postgres;
pub mod sqlite;
mod tls;

/// Open a connection for `config`.
pub fn connect(config: &ConnectionConfig) -> Result<Box<dyn Driver>, DriverError> {
    match config.engine {
        Engine::Sqlite => Ok(Box::new(sqlite::SqliteDriver::open(config)?)),
        Engine::Postgres => Ok(Box::new(postgres::PostgresDriver::open(config)?)),
        Engine::MySql | Engine::MariaDb => Ok(Box::new(mysql::MySqlDriver::open(config)?)),
        other => Err(DriverError::Unsupported(format!("The {} driver", other.label()))),
    }
}

/// Engines that `connect` can open today.
pub fn is_supported(engine: Engine) -> bool {
    matches!(engine, Engine::Sqlite | Engine::Postgres | Engine::MySql | Engine::MariaDb)
}
