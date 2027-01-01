//! Import connections from DBeaver's `data-sources.json`.
//! Passwords are not imported (DBeaver encrypts them in a separate file).

use std::path::PathBuf;

use crate::connection::{ConnectionConfig, ConnectionType, Engine};

fn engine_for(provider: &str, driver: &str) -> Option<Engine> {
    let key = format!("{provider} {driver}").to_lowercase();
    let has = |s: &str| key.contains(s);
    Some(if has("postgres") {
        Engine::Postgres
    } else if has("mariadb") {
        Engine::MariaDb
    } else if has("mysql") {
        Engine::MySql
    } else if has("sqlite") {
        Engine::Sqlite
    } else if has("clickhouse") {
        Engine::ClickHouse
    } else if has("sqlserver") || has("mssql") {
        Engine::SqlServer
    } else if has("duckdb") {
        Engine::DuckDb
    } else if has("oracle") {
        Engine::Oracle
    } else {
        return None;
    })
}

/// Where DBeaver keeps `data-sources.json` on this platform (existing files only).
pub fn default_files() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
    let mut roots = Vec::new();
    if let Some(x) = std::env::var_os("XDG_DATA_HOME") {
        roots.push(PathBuf::from(x).join("DBeaverData"));
    }
    if let Some(h) = &home {
        roots.push(h.join(".local/share/DBeaverData"));
        roots.push(h.join("Library/DBeaverData"));
        roots.push(h.join("AppData/Roaming/DBeaverData"));
        roots.push(h.join("snap/dbeaver-ce/current/.local/share/DBeaverData"));
        roots.push(h.join(".var/app/io.dbeaver.DBeaverCommunity/data/DBeaverData"));
    }
    let mut out: Vec<PathBuf> =
        roots.into_iter().map(|r| r.join("workspace6/General/.dbeaver/data-sources.json")).filter(|p| p.is_file()).collect();
    out.dedup();
    out
}

/// Parse `data-sources.json`. Returns the connections plus the names that were skipped
/// because their engine isn't known to RBeaver.
pub fn import(json: &str) -> Result<(Vec<ConnectionConfig>, Vec<String>), String> {
    let root: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("Not a DBeaver data-sources.json: {e}"))?;
    let conns = root.get("connections").and_then(|c| c.as_object()).ok_or("No \"connections\" section found")?;
    let mut out = Vec::new();
    let mut skipped = Vec::new();
    for (i, (id, c)) in conns.iter().enumerate() {
        let s = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
        let name = s(c, "name");
        let Some(engine) = engine_for(&s(c, "provider"), &s(c, "driver")) else {
            skipped.push(name);
            continue;
        };
        let conf = c.get("configuration").cloned().unwrap_or_default();
        let mut cfg = ConnectionConfig::new(if name.is_empty() { id.clone() } else { name }, engine);
        cfg.id = format!("{}{i:x}", cfg.id);
        if engine.is_file_based() {
            cfg.path = s(&conf, "database");
            if cfg.path.is_empty() {
                cfg.path = s(&conf, "url").rsplit(':').next().unwrap_or("").to_string();
            }
        } else {
            let host = s(&conf, "host");
            if !host.is_empty() {
                cfg.host = host;
            }
            let port = conf.get("port").and_then(|p| p.as_str().and_then(|x| x.parse().ok()).or_else(|| p.as_u64().map(|n| n as u16)));
            cfg.port = port.or(cfg.port);
            cfg.database = s(&conf, "database");
            cfg.user = s(&conf, "user");
            // the driver properties RBeaver has, as far as they make sense to it
            for p in crate::properties::of(engine) {
                if let Some(v) = conf.get("properties").and_then(|m| m.get(p.name)).and_then(|v| v.as_str())
                    && !v.trim().is_empty()
                    && p.check(v).is_ok()
                {
                    cfg.properties.insert(p.name.into(), v.trim().into());
                }
            }
        }
        cfg.read_only = c.get("read-only").and_then(|b| b.as_bool()).unwrap_or(false);
        cfg.conn_type = match s(&conf, "type").as_str() {
            "prod" => ConnectionType::Prod,
            "test" => ConnectionType::Test,
            _ => ConnectionType::Dev, // including types the user made in DBeaver
        };
        out.push(cfg);
    }
    Ok((out, skipped))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_known_engines() {
        let json = r#"{
          "folders": {},
          "connections": {
            "postgres-jdbc-1": {"provider": "postgresql", "driver": "postgres-jdbc", "name": "prod", "read-only": true,
              "configuration": {"host": "db.example.com", "port": "6432", "database": "shop", "url": "jdbc:postgresql://db.example.com:6432/shop", "user": "app", "type": "prod"}},
            "sqlite_jdbc-2": {"provider": "generic", "driver": "sqlite_jdbc", "name": "local",
              "configuration": {"database": "/tmp/x.db", "url": "jdbc:sqlite:/tmp/x.db"}},
            "mysql8-3": {"provider": "mysql", "driver": "mysql8", "name": "my", "configuration": {"host": "h", "port": "3306",
              "properties": {"connectTimeout": "20000", "tcpKeepAlive": "maybe", "useSSL": "false"}}},
            "oracle-4": {"provider": "oracle", "driver": "oracle_thin", "name": "ora", "configuration": {}},
            "db2-5": {"provider": "db2", "driver": "db2", "name": "mainframe", "configuration": {}}
          }
        }"#;
        let (conns, skipped) = import(json).unwrap();
        assert_eq!(skipped, ["mainframe"]);
        assert_eq!(conns.iter().find(|c| c.name == "ora").unwrap().engine, Engine::Oracle);
        let pg = conns.iter().find(|c| c.name == "prod").unwrap();
        assert_eq!(
            (pg.engine, pg.host.as_str(), pg.port, pg.database.as_str(), pg.user.as_str(), pg.read_only),
            (Engine::Postgres, "db.example.com", Some(6432), "shop", "app", true)
        );
        assert_eq!(pg.conn_type, ConnectionType::Prod);
        assert_eq!(conns.iter().find(|c| c.name == "local").unwrap().path, "/tmp/x.db");
        let my = conns.iter().find(|c| c.name == "my").unwrap();
        assert_eq!(my.engine, Engine::MySql);
        assert_eq!(my.properties.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect::<Vec<_>>(), [("connectTimeout", "20000")]);
        let ids: std::collections::HashSet<_> = conns.iter().map(|c| &c.id).collect();
        assert_eq!(ids.len(), conns.len());
        assert!(import("{}").is_err());
    }
}
