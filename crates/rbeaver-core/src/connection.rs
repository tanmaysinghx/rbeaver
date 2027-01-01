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
    Oracle,
}

impl Engine {
    pub const ALL: [Engine; 8] = [
        Engine::Postgres,
        Engine::MySql,
        Engine::MariaDb,
        Engine::Sqlite,
        Engine::Oracle,
        Engine::ClickHouse,
        Engine::SqlServer,
        Engine::DuckDb,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Engine::Postgres => "PostgreSQL",
            Engine::MySql => "MySQL",
            Engine::MariaDb => "MariaDB",
            Engine::Sqlite => "SQLite",
            Engine::ClickHouse => "ClickHouse",
            Engine::SqlServer => "SQL Server",
            Engine::DuckDb => "DuckDB",
            Engine::Oracle => "Oracle",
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
            Engine::Oracle => "Or",
        }
    }

    pub fn default_port(self) -> Option<u16> {
        match self {
            Engine::Postgres => Some(5432),
            Engine::MySql | Engine::MariaDb => Some(3306),
            Engine::ClickHouse => Some(8123),
            Engine::SqlServer => Some(1433),
            Engine::Oracle => Some(1521),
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

/// DBeaver's SSL modes (the libpq set). `Default` is the empty entry in DBeaver's list: the driver default, which
/// is `prefer` for both PostgreSQL (pgjdbc) and MySQL (Connector/J).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SslMode {
    #[default]
    Default,
    /// Never use TLS.
    Disable,
    /// Plain first; TLS only if the server insists.
    Allow,
    /// TLS if the server supports it, without verifying the certificate.
    Prefer,
    /// TLS required, certificate not verified (verified against the CA file when one is given, like libpq).
    Require,
    /// TLS required, certificate chain verified, hostname not checked.
    VerifyCa,
    /// TLS required, certificate chain and hostname verified.
    VerifyFull,
}

impl SslMode {
    pub const ALL: [SslMode; 7] =
        [SslMode::Default, SslMode::Disable, SslMode::Allow, SslMode::Prefer, SslMode::Require, SslMode::VerifyCa, SslMode::VerifyFull];

    /// The text DBeaver shows in its "SSL mode" list (the default is an empty entry).
    pub fn label(self) -> &'static str {
        match self {
            SslMode::Default => "",
            SslMode::Disable => "disable",
            SslMode::Allow => "allow",
            SslMode::Prefer => "prefer",
            SslMode::Require => "require",
            SslMode::VerifyCa => "verify-ca",
            SslMode::VerifyFull => "verify-full",
        }
    }
}

/// How the client checks the server certificate once TLS is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CertCheck {
    /// Encrypt only (no protection against an active attacker).
    None,
    /// Chain must lead to a trusted CA; hostname not checked.
    Chain,
    /// Chain and hostname.
    Full,
}

/// SSL settings of a connection (DBeaver's SSL tab). Certificate paths are PEM files.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SslConfig {
    pub mode: SslMode,
    /// CA certificate(s) to trust; empty = the operating system's trust store.
    pub ca_cert: String,
    pub client_cert: String,
    pub client_key: String,
}

impl SslConfig {
    /// The mode after resolving `Default` to the driver default (`prefer`).
    pub fn effective_mode(&self) -> SslMode {
        match self.mode {
            SslMode::Default => SslMode::Prefer,
            m => m,
        }
    }

    /// Certificate checking for the effective mode. As in libpq, `require` with a CA file behaves as `verify-ca`.
    pub fn cert_check(&self) -> CertCheck {
        match self.effective_mode() {
            SslMode::VerifyFull => CertCheck::Full,
            SslMode::VerifyCa => CertCheck::Chain,
            SslMode::Require if !self.ca_cert.trim().is_empty() => CertCheck::Chain,
            _ => CertCheck::None,
        }
    }

    /// Whether TLS is mandatory (no plain-text fallback).
    pub fn tls_required(&self) -> bool {
        matches!(self.effective_mode(), SslMode::Require | SslMode::VerifyCa | SslMode::VerifyFull)
    }
}

/// How to sign in to the SSH server (DBeaver's "Authentication Method").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SshAuth {
    #[default]
    Password,
    PublicKey,
    /// The keys of the running SSH agent.
    Agent,
}

impl SshAuth {
    pub const ALL: [SshAuth; 3] = [SshAuth::Password, SshAuth::PublicKey, SshAuth::Agent];

    pub fn label(self) -> &'static str {
        match self {
            SshAuth::Password => "Password",
            SshAuth::PublicKey => "Public Key",
            SshAuth::Agent => "Agent",
        }
    }
}

/// SSH tunnel of a connection (DBeaver's SSH tab). The database host and port are resolved by the SSH server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SshConfig {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: SshAuth,
    /// Private key file (OpenSSH or PEM) for `SshAuth::PublicKey`.
    pub key_file: String,
    /// Keep the password / passphrase in the OS keychain.
    pub save_credentials: bool,
    /// The SSH password, or the private key's passphrase. In memory only, like the database password.
    #[serde(skip)]
    pub password: String,
    /// What the user answered to the server's questions, such as a one-time code: (`SshQuestion::key`, answer). Good for
    /// one attempt to connect.
    #[serde(skip)]
    pub answers: Vec<(String, String)>,
    /// Servers to go through to reach this one, the first is reached directly (DBeaver's "Jump servers"). Their own
    /// `jumps`, `enabled` and `answers` aren't used.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub jumps: Vec<SshConfig>,
}

impl Default for SshConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            host: String::new(),
            port: 22,
            user: String::new(),
            auth: SshAuth::Password,
            key_file: String::new(),
            save_credentials: true,
            password: String::new(),
            answers: Vec::new(),
            jumps: Vec::new(),
        }
    }
}

/// How an Oracle connection names its database (DBeaver's "Connection Type").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OracleConnect {
    /// Host, port and a service name or SID.
    #[default]
    Basic,
    /// An alias from `tnsnames.ora`.
    Tns,
    /// An Easy Connect string, a connect descriptor or a `jdbc:oracle:thin:@…` URL.
    Custom,
}

impl OracleConnect {
    pub const ALL: [OracleConnect; 3] = [OracleConnect::Basic, OracleConnect::Tns, OracleConnect::Custom];

    pub fn label(self) -> &'static str {
        match self {
            OracleConnect::Basic => "Basic",
            OracleConnect::Tns => "TNS",
            OracleConnect::Custom => "Custom",
        }
    }
}

/// The role to sign in to Oracle with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OracleRole {
    #[default]
    Normal,
    Sysdba,
    Sysoper,
}

impl OracleRole {
    pub const ALL: [OracleRole; 3] = [OracleRole::Normal, OracleRole::Sysdba, OracleRole::Sysoper];

    pub fn label(self) -> &'static str {
        match self {
            OracleRole::Normal => "Normal",
            OracleRole::Sysdba => "SYSDBA",
            OracleRole::Sysoper => "SYSOPER",
        }
    }
}

/// Oracle's own settings. The service name, SID, TNS alias or connect string itself is `ConnectionConfig::database`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OracleConfig {
    pub connect: OracleConnect,
    /// `database` is a SID instead of a service name (Basic only).
    pub sid: bool,
    pub role: OracleRole,
    /// Folder with `tnsnames.ora` (and `ewallet.pem`); empty = the `TNS_ADMIN` environment variable.
    pub tns_path: String,
}

impl OracleConfig {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// DBeaver's connection types. Production connections are coloured, always confirm dangerous statements and only fetch
/// what is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConnectionType {
    #[default]
    Dev,
    Test,
    Prod,
}

impl ConnectionType {
    pub const ALL: [ConnectionType; 3] = [ConnectionType::Dev, ConnectionType::Test, ConnectionType::Prod];

    pub fn label(self) -> &'static str {
        match self {
            ConnectionType::Dev => "Development",
            ConnectionType::Test => "Test",
            ConnectionType::Prod => "Production",
        }
    }

    fn is_default(&self) -> bool {
        *self == Self::default()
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
    #[serde(default, rename = "type", skip_serializing_if = "ConnectionType::is_default")]
    pub conn_type: ConnectionType,
    /// TLS settings (DBeaver's SSL tab). Absent in older files: the driver default (`prefer`).
    #[serde(default)]
    pub ssl: SslConfig,
    /// SSH tunnel (DBeaver's SSH tab). Absent in older files: no tunnel.
    #[serde(default)]
    pub ssh: SshConfig,
    #[serde(default, skip_serializing_if = "OracleConfig::is_default")]
    pub oracle: OracleConfig,
    /// Driver properties that were set, by their JDBC names (see [`crate::properties`]).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub properties: std::collections::BTreeMap<String, String>,
    /// Kept in memory only for this session; never written to the TOML file.
    #[serde(skip)]
    pub password: String,
    /// Comes from the team's file (see [`crate::config::load_team`]) and isn't saved with the user's own.
    #[serde(skip)]
    pub team: bool,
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
            conn_type: ConnectionType::default(),
            ssl: SslConfig::default(),
            ssh: SshConfig::default(),
            oracle: OracleConfig::default(),
            properties: Default::default(),
            password: String::new(),
            team: false,
        }
    }

    /// Whether the server is given as host and port (all network engines except Oracle's TNS and Custom types).
    pub fn has_host(&self) -> bool {
        !self.engine.is_file_based() && (self.engine != Engine::Oracle || self.oracle.connect == OracleConnect::Basic)
    }

    /// Short description shown next to the connection in the navigator.
    pub fn summary(&self) -> String {
        if self.engine.is_file_based() {
            self.path.clone()
        } else if !self.has_host() {
            self.database.clone()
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
    fn ssl_modes_follow_libpq_semantics() {
        let mut s = SslConfig::default();
        assert_eq!(s.effective_mode(), SslMode::Prefer);
        assert_eq!(s.cert_check(), CertCheck::None);
        assert!(!s.tls_required());
        s.mode = SslMode::Require;
        assert!(s.tls_required());
        assert_eq!(s.cert_check(), CertCheck::None);
        s.ca_cert = "/etc/ssl/ca.pem".into();
        assert_eq!(s.cert_check(), CertCheck::Chain, "require + CA file verifies the chain, like libpq");
        s.mode = SslMode::VerifyFull;
        assert_eq!(s.cert_check(), CertCheck::Full);
        assert_eq!(SslMode::VerifyCa.label(), "verify-ca");
        assert_eq!(SslMode::Default.label(), "");
    }

    #[test]
    fn older_config_files_without_ssl_still_load() {
        let c: ConnectionConfig = toml::from_str("id = \"c1\"\nname = \"x\"\nengine = \"postgres\"\n").unwrap();
        assert_eq!(c.ssl, SslConfig::default());
        let mut c2 = c.clone();
        c2.ssl.mode = SslMode::VerifyCa;
        let back: ConnectionConfig = toml::from_str(&toml::to_string(&c2).unwrap()).unwrap();
        assert_eq!(back.ssl.mode, SslMode::VerifyCa);
        assert!(toml::to_string(&c2).unwrap().contains("mode = \"verify-ca\""));
    }

    #[test]
    fn ssh_settings_round_trip_without_the_password() {
        let mut c: ConnectionConfig = toml::from_str("id = \"c1\"\nname = \"x\"\nengine = \"postgres\"\n").unwrap();
        assert_eq!(c.ssh, SshConfig::default(), "older files have no tunnel");
        c.ssh =
            SshConfig { enabled: true, host: "bastion".into(), auth: SshAuth::PublicKey, password: "s3cret".into(), ..Default::default() };
        let text = toml::to_string(&c).unwrap();
        assert!(!text.contains("s3cret"));
        let back: ConnectionConfig = toml::from_str(&text).unwrap();
        assert_eq!(back.ssh, SshConfig { password: String::new(), ..c.ssh });
    }

    #[test]
    fn connection_type_round_trips_and_defaults_to_development() {
        let mut c: ConnectionConfig = toml::from_str("id = \"c1\"\nname = \"x\"\nengine = \"postgres\"\n").unwrap();
        assert_eq!(c.conn_type, ConnectionType::Dev);
        assert!(!toml::to_string(&c).unwrap().contains("type ="));
        c.conn_type = ConnectionType::Prod;
        let text = toml::to_string(&c).unwrap();
        assert!(text.contains("type = \"prod\""), "{text}");
        assert_eq!(toml::from_str::<ConnectionConfig>(&text).unwrap(), c);
    }

    #[test]
    fn ids_are_unique_in_a_tight_loop() {
        let ids: std::collections::HashSet<String> = (0..10_000).map(|_| new_id()).collect();
        assert_eq!(ids.len(), 10_000);
    }
}
