use serde::{Deserialize, Serialize};

/// Database engines. Only some have drivers yet; see `rbeaver-drivers`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    Postgres,
    MySql,
    MariaDb,
    Sqlite,
    ClickHouse,
    SqlServer,
    DuckDb,
}

impl Engine {
    pub const ALL: [Engine; 7] =
        [Engine::Postgres, Engine::MySql, Engine::MariaDb, Engine::Sqlite, Engine::ClickHouse, Engine::SqlServer, Engine::DuckDb];

    pub fn label(self) -> &'static str {
        match self {
            Engine::Postgres => "PostgreSQL",
            Engine::MySql => "MySQL",
            Engine::MariaDb => "MariaDB",
            Engine::Sqlite => "SQLite",
            Engine::ClickHouse => "ClickHouse",
            Engine::SqlServer => "SQL Server",
            Engine::DuckDb => "DuckDB",
        }
    }

    /// Two-letter badge shown in the navigator (matches the design canvas).
    pub fn badge(self) -> &'static str {
        match self {
            Engine::Postgres => "Pg",
            Engine::MySql => "My",
            Engine::MariaDb => "Ma",
            Engine::Sqlite => "Sl",
            Engine::ClickHouse => "Ch",
            Engine::SqlServer => "Ms",
            Engine::DuckDb => "Dk",
        }
    }

    pub fn default_port(self) -> Option<u16> {
        match self {
            Engine::Postgres => Some(5432),
            Engine::MySql | Engine::MariaDb => Some(3306),
            Engine::ClickHouse => Some(8123),
            Engine::SqlServer => Some(1433),
            Engine::Sqlite | Engine::DuckDb => None,
        }
    }

    /// Quote an identifier the way this engine expects.
    pub fn quote_ident(self, ident: &str) -> String {
        match self {
            Engine::MySql | Engine::MariaDb => format!("`{}`", ident.replace('`', "``")),
            _ => format!("\"{}\"", ident.replace('"', "\"\"")),
        }
    }

    /// File-based engines take a path instead of host/port.
    pub fn is_file_based(self) -> bool {
        matches!(self, Engine::Sqlite | Engine::DuckDb)
    }
}

/// A saved connection. Secrets are never stored here (they go to the OS keychain).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConnectionConfig {
    pub id: String,
    pub name: String,
    pub engine: Engine,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub database: String,
    #[serde(default)]
    pub user: String,
    /// Path for file-based engines.
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub read_only: bool,
    /// Kept in memory only for this session; never written to the TOML file.
    #[serde(skip)]
    pub password: String,
}

impl ConnectionConfig {
    pub fn new(name: impl Into<String>, engine: Engine) -> Self {
        Self {
            id: new_id(),
            name: name.into(),
            engine,
            host: if engine.is_file_based() { String::new() } else { "localhost".into() },
            port: engine.default_port(),
            database: String::new(),
            user: String::new(),
            path: String::new(),
            read_only: false,
            password: String::new(),
        }
    }

    /// Short description shown next to the connection in the navigator.
    pub fn summary(&self) -> String {
        if self.engine.is_file_based() {
            self.path.clone()
        } else {
            match self.port {
                Some(p) => format!("{}:{p}", self.host),
                None => self.host.clone(),
            }
        }
    }
}

/// Unique per connection: the keychain entry is keyed by it, so two connections sharing an id would
/// share (and overwrite) a password. The counter keeps ids distinct when the clock is coarse (e.g. a
/// DBeaver import creating many connections in the same tick).
fn new_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    format!("c{n:x}{seq:x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_in_a_tight_loop() {
        let ids: std::collections::HashSet<String> = (0..10_000).map(|_| new_id()).collect();
        assert_eq!(ids.len(), 10_000);
    }
}
