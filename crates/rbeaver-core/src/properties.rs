//! Driver properties (DBeaver's "Driver properties" tab) and connection URLs, both by the names the JDBC drivers use, so that
//! what is known from DBeaver works here. Only properties RBeaver's drivers act on are listed.

use crate::connection::{ConnectionConfig, Engine, SslMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    /// Seconds or milliseconds, as the description says.
    Number,
    Bool,
    Choice(&'static [&'static str]),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Property {
    pub name: &'static str,
    /// What applies when the property isn't set.
    pub default: &'static str,
    pub kind: Kind,
    pub help: &'static str,
}

const fn p(name: &'static str, default: &'static str, kind: Kind, help: &'static str) -> Property {
    Property { name, default, kind, help }
}

const POSTGRES: &[Property] = &[
    p("ApplicationName", "RBeaver", Kind::Text, "Name of this program in pg_stat_activity and the server's log"),
    p("connectTimeout", "10", Kind::Number, "Seconds to wait for the server when connecting"),
    p("options", "", Kind::Text, "Settings for the session, such as -c search_path=shop -c statement_timeout=5min"),
    p("tcpKeepAlive", "true", Kind::Bool, "Keep an idle connection open through firewalls"),
];
const MYSQL: &[Property] = &[
    p("connectTimeout", "10000", Kind::Number, "Milliseconds to wait for the server when connecting"),
    p("sessionVariables", "", Kind::Text, "Variables to set after connecting, such as sql_mode='ANSI',wait_timeout=600"),
    p("tcpKeepAlive", "false", Kind::Bool, "Keep an idle connection open through firewalls"),
];
const SQL_SERVER: &[Property] = &[
    p("applicationIntent", "ReadWrite", Kind::Choice(&["ReadWrite", "ReadOnly"]), "ReadOnly lets an availability group use a replica"),
    p("applicationName", "RBeaver", Kind::Text, "Name of this program in the server's list of sessions"),
    p("loginTimeout", "15", Kind::Number, "Seconds to wait for the server when signing in"),
];
const CLICKHOUSE: &[Property] = &[p("connection_timeout", "15000", Kind::Number, "Milliseconds to wait for the server when connecting")];

/// The properties of `engine`'s driver; empty when it has none.
pub fn of(engine: Engine) -> &'static [Property] {
    match engine {
        Engine::Postgres => POSTGRES,
        Engine::MySql | Engine::MariaDb => MYSQL,
        Engine::SqlServer => SQL_SERVER,
        Engine::ClickHouse => CLICKHOUSE,
        Engine::Oracle | Engine::Sqlite | Engine::DuckDb => &[],
    }
}

impl Property {
    /// What is wrong with `value`, if anything. Empty stands for the default.
    pub fn check(&self, value: &str) -> Result<(), String> {
        let v = value.trim();
        let wanted = match self.kind {
            _ if v.is_empty() => return Ok(()),
            Kind::Text => return Ok(()),
            Kind::Number if v.parse::<u32>().is_ok_and(|n| n > 0) => return Ok(()),
            Kind::Bool if matches!(v, "true" | "false") => return Ok(()),
            Kind::Choice(all) if all.contains(&v) => return Ok(()),
            Kind::Number => "a whole number above 0".to_string(),
            Kind::Bool => "true or false".to_string(),
            Kind::Choice(all) => all.join(" or "),
        };
        Err(format!("Driver property {}: “{v}” should be {wanted}", self.name))
    }
}

impl ConnectionConfig {
    /// The value of a driver property: the one set, or its default. Empty for a property the driver doesn't have.
    pub fn property(&self, name: &str) -> &str {
        let set = self.properties.get(name).map(|v| v.trim()).filter(|v| !v.is_empty());
        set.unwrap_or_else(|| of(self.engine).iter().find(|p| p.name == name).map_or("", |p| p.default))
    }

    /// A number property, which [`check_properties`](Self::check_properties) has accepted.
    pub fn property_number(&self, name: &str) -> u32 {
        let default = of(self.engine).iter().find(|p| p.name == name).and_then(|p| p.default.parse().ok());
        self.property(name).parse().ok().or(default).unwrap_or(0)
    }

    pub fn check_properties(&self) -> Result<(), String> {
        of(self.engine).iter().try_for_each(|p| p.check(self.properties.get(p.name).map_or("", |v| v)))
    }
}

/// The JDBC URL of a connection, without user and password. None when the engine isn't reached by one here.
pub fn url(cfg: &ConnectionConfig) -> Option<String> {
    let scheme = scheme(cfg.engine)?;
    let host = match cfg.host.trim() {
        "" => "localhost".to_string(),
        h if h.contains(':') && !h.starts_with('[') => format!("[{h}]"),
        h => h.to_string(),
    };
    let port = cfg.port.map(|p| format!(":{p}")).unwrap_or_default();
    let db = cfg.database.trim();
    Some(if cfg.engine == Engine::SqlServer {
        let db = if db.is_empty() { String::new() } else { format!(";databaseName={db}") };
        format!("jdbc:{scheme}://{host}{port}{db}")
    } else {
        format!("jdbc:{scheme}://{host}{port}/{}", encode(db))
    })
}

fn scheme(engine: Engine) -> Option<&'static str> {
    Some(match engine {
        Engine::Postgres => "postgresql",
        Engine::MySql => "mysql",
        Engine::MariaDb => "mariadb",
        Engine::SqlServer => "sqlserver",
        Engine::ClickHouse => "clickhouse",
        Engine::Oracle | Engine::Sqlite | Engine::DuckDb => return None,
    })
}

/// Take host, port, database, user, password, SSL mode and driver properties over from a JDBC URL (or one without "jdbc:").
/// Returns the parameters RBeaver has no use for; on an error `cfg` is as before.
pub fn apply_url(cfg: &mut ConnectionConfig, url: &str) -> Result<Vec<String>, String> {
    let scheme = scheme(cfg.engine).ok_or("This database isn't reached by a URL")?;
    let text = url.trim();
    let text = text.strip_prefix("jdbc:").unwrap_or(text);
    let known = |s: &str| s == scheme || s == "postgres" && cfg.engine == Engine::Postgres;
    let rest = text.split_once("://").filter(|(s, _)| known(s)).map(|(_, rest)| rest);
    let rest = rest.ok_or_else(|| format!("The URL should start with jdbc:{scheme}://"))?;
    let server = cfg.engine == Engine::SqlServer;
    let mut new = ConnectionConfig { database: String::new(), ..cfg.clone() };

    let (address, params): (&str, Vec<&str>) = if server {
        let mut parts = rest.split(';');
        (parts.next().unwrap_or(""), parts.collect())
    } else {
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let (address, db) = path.split_once('/').unwrap_or((path, ""));
        new.database = decode(db)?;
        (address, query.split('&').collect())
    };
    let address = match address.rsplit_once('@') {
        Some((login, address)) => {
            let (user, password) = login.split_once(':').map_or((login, None), |(u, p)| (u, Some(p)));
            new.user = decode(user)?;
            if let Some(p) = password {
                new.password = decode(p)?;
            }
            address
        }
        None => address,
    };
    if address.contains(',') {
        return Err("Several servers in one URL aren't supported".into());
    }
    let (host, port) = match address.strip_prefix('[').and_then(|a| a.split_once(']')) {
        Some((ip6, port)) => (ip6, port.strip_prefix(':')),
        None => address.split_once(':').map_or((address, None), |(h, p)| (h, Some(p))),
    };
    if host.is_empty() {
        return Err("The URL has no host".into());
    }
    new.host = host.to_string();
    new.port = match port {
        Some(p) => Some(p.parse::<u16>().ok().filter(|p| *p > 0).ok_or("Port must be a number between 1 and 65535.")?),
        None => cfg.engine.default_port(),
    };

    let mut unused = Vec::new();
    for param in params.into_iter().filter(|p| !p.trim().is_empty()) {
        let (key, value) = param.split_once('=').unwrap_or((param, ""));
        let (key, value) = (key.trim(), if server { value.trim().to_string() } else { decode(value)? });
        let ssl = SslMode::ALL.into_iter().find(|m| *m != SslMode::Default && m.label() == value);
        match (key.to_lowercase().as_str(), ssl) {
            ("user" | "username", _) => new.user = value,
            ("password", _) => new.password = value,
            ("databasename" | "database", _) if server => new.database = value,
            ("sslmode", Some(mode)) if cfg.engine == Engine::Postgres => new.ssl.mode = mode,
            _ => match of(cfg.engine).iter().find(|p| p.name.eq_ignore_ascii_case(key)) {
                Some(p) => {
                    p.check(&value)?;
                    new.properties.insert(p.name.into(), value);
                }
                None => unused.push(key.to_string()),
            },
        }
    }
    *cfg = new;
    Ok(unused)
}

fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'%' | b'?' | b'&' | b'#' | b'/' | b' ' => out.push_str(&format!("%{b:02X}")),
            _ if b.is_ascii() => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn decode(s: &str) -> Result<String, String> {
    let mut out = Vec::new();
    let mut bytes = s.bytes();
    while let Some(b) = bytes.next() {
        if b != b'%' {
            out.push(b);
            continue;
        }
        let mut digit = || bytes.next().and_then(|d| (d as char).to_digit(16));
        match (digit(), digit()) {
            (Some(a), Some(b)) => out.push((a * 16 + b) as u8),
            _ => return Err("The URL has a % that isn't followed by two hex digits; write %25 for a % sign".into()),
        }
    }
    String::from_utf8(out).map_err(|_| "The URL has characters that aren't UTF-8".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(engine: Engine) -> ConnectionConfig {
        ConnectionConfig::new("t", engine)
    }

    #[test]
    fn urls_round_trip() {
        for (engine, host) in [
            (Engine::Postgres, "db.example.com"),
            (Engine::MySql, "::1"),
            (Engine::MariaDb, "h"),
            (Engine::ClickHouse, "h"),
            (Engine::SqlServer, r"h\SQLEXPRESS"),
        ] {
            let a = ConnectionConfig { host: host.into(), port: Some(6543), database: "my shop/ü".into(), ..cfg(engine) };
            let mut b = ConnectionConfig { id: a.id.clone(), ..cfg(engine) };
            assert_eq!(apply_url(&mut b, &url(&a).unwrap()), Ok(vec![]), "{engine:?}");
            assert_eq!(a, b);
        }
        assert_eq!(url(&cfg(Engine::Postgres)).unwrap(), "jdbc:postgresql://localhost:5432/");
        assert_eq!(url(&cfg(Engine::Sqlite)), None);
    }

    #[test]
    fn urls_bring_login_ssl_and_properties() {
        let mut c = cfg(Engine::Postgres);
        let text = "postgres://app:p%40ss@db/shop?sslmode=verify-full&connectTimeout=3&applicationname=me&gssEncMode=disable";
        assert_eq!(apply_url(&mut c, text), Ok(vec!["gssEncMode".to_string()]));
        assert_eq!((c.host.as_str(), c.port, c.database.as_str()), ("db", Some(5432), "shop"));
        assert_eq!((c.user.as_str(), c.password.as_str(), c.ssl.mode), ("app", "p@ss", SslMode::VerifyFull));
        assert_eq!((c.property_number("connectTimeout"), c.property("ApplicationName")), (3, "me"));
        let mut c = cfg(Engine::SqlServer);
        assert_eq!(apply_url(&mut c, "jdbc:sqlserver://h:1444;databaseName=shop;user=sa;encrypt=true;"), Ok(vec!["encrypt".into()]));
        assert_eq!((c.port, c.database.as_str(), c.user.as_str()), (Some(1444), "shop", "sa"));
    }

    #[test]
    fn a_bad_url_changes_nothing() {
        let before = cfg(Engine::Postgres);
        for bad in [
            "",
            "localhost",
            "jdbc:mysql://h/db",
            "jdbc:postgresql://",
            "jdbc:postgresql://h:x/db",
            "jdbc:postgresql://h:0/db",
            "jdbc:postgresql://a,b/db",
            "jdbc:postgresql://h/%zz",
            "jdbc:postgresql://h/db?connectTimeout=soon",
        ] {
            let mut c = before.clone();
            assert!(apply_url(&mut c, bad).is_err(), "{bad}");
            assert_eq!(c, before, "{bad}");
        }
    }

    #[test]
    fn properties_fall_back_to_their_default() {
        let mut c = cfg(Engine::MySql);
        assert_eq!(c.property_number("connectTimeout"), 10000);
        c.properties.insert("connectTimeout".into(), " ".into());
        assert_eq!((c.property_number("connectTimeout"), c.check_properties()), (10000, Ok(())));
        c.properties.insert("connectTimeout".into(), "0".into());
        assert!(c.check_properties().unwrap_err().contains("connectTimeout"));
        for e in Engine::ALL {
            assert!(of(e).iter().all(|p| p.check(p.default).is_ok()));
        }
    }
}
