//! Queries over several connections at once: on a DuckDB connection, `FROM "Shop"."public"."orders"` reads the table from
//! the saved connection "Shop". The table is copied into DuckDB's memory first, so any engine (and SSH tunnel) works.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use rbeaver_core::driver::CancelHandle;
use rbeaver_core::sql::{Reference, other_connections};
use rbeaver_core::{ConnectionConfig, Driver, DriverError};

/// Larger tables aren't copied: they would fill the memory.
const MAX_ROWS: usize = 1_000_000;

/// The other connections a DuckDB session has read from.
#[derive(Default)]
pub struct Remotes {
    /// Every saved connection that may be named, with its passwords.
    pub sources: Vec<ConnectionConfig>,
    open: HashMap<String, Box<dyn Driver>>,
    loaded: HashSet<(String, Reference)>,
    /// Stops the copy now running.
    current: Arc<Mutex<Option<CancelHandle>>>,
}

/// The connections among `all` that `sql` reads from or writes to.
pub fn named_in<'a>(sql: &str, all: &'a [ConnectionConfig]) -> Vec<&'a ConnectionConfig> {
    let names: Vec<&str> = all.iter().map(|c| c.name.as_str()).collect();
    let mut used: Vec<usize> = other_connections(sql, &names).into_iter().map(|r| r.connection).collect();
    used.sort_unstable();
    used.dedup();
    used.into_iter().map(|i| &all[i]).collect()
}

impl Remotes {
    /// Cancels what `own` does and any copy from another connection.
    pub fn cancel_handle(&self, own: CancelHandle) -> CancelHandle {
        let current = self.current.clone();
        Arc::new(move || {
            let copy = current.lock().unwrap().clone();
            if let Some(cancel) = copy {
                cancel();
            }
            own();
        })
    }

    /// Copy the tables that `sql` names from other connections into `duck`. `again` also copies those already there.
    pub fn prepare(&mut self, duck: &mut dyn Driver, sql: &str, again: bool) -> Result<(), DriverError> {
        let names: Vec<&str> = self.sources.iter().map(|c| c.name.as_str()).collect();
        let references = other_connections(sql, &names);
        if let Some(r) = references.iter().find(|r| r.written) {
            // it would only change the copy
            let name = names[r.connection];
            return Err(DriverError::Query(format!(
                "Tables of \"{name}\" can only be read here. Change them in a script of that connection."
            )));
        }
        let mut done: Vec<Reference> = Vec::new();
        for r in references {
            let cfg = self.sources[r.connection].clone();
            let key = (cfg.id.clone(), r.clone());
            if done.contains(&r) || (!again && self.loaded.contains(&key)) {
                continue;
            }
            let failed = |e: DriverError| match e {
                DriverError::Cancelled => DriverError::Cancelled,
                e => DriverError::Query(format!("{}: {e}", cfg.name)),
            };
            if !self.open.contains_key(&cfg.id) {
                let driver = rbeaver_drivers::connect(&cfg).map_err(failed)?;
                self.open.insert(cfg.id.clone(), driver);
            }
            let driver = self.open.get_mut(&cfg.id).expect("opened above");
            let table = match &r.schema {
                Some(s) => format!("{}.{}", driver.quote_ident(s), driver.quote_ident(&r.table)),
                None => driver.quote_ident(&r.table),
            };
            *self.current.lock().unwrap() = Some(driver.cancel_handle());
            let copy = driver.execute(&format!("SELECT * FROM {table}"), MAX_ROWS);
            *self.current.lock().unwrap() = None;
            let copy = match copy {
                Ok(c) => c,
                Err(e) => {
                    // it may have lost its connection: sign in again next time
                    self.open.remove(&cfg.id);
                    return Err(failed(e));
                }
            };
            if copy.truncated {
                return Err(DriverError::Query(format!(
                    "{}: {table} has more than {MAX_ROWS} rows, too many to copy. Make a smaller table or a view of it first.",
                    cfg.name
                )));
            }
            duck.load(&cfg.name, r.schema.as_deref(), &r.table, &copy)?;
            self.loaded.insert(key);
            done.push(r);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use rbeaver_core::{Engine, Value};

    use super::*;

    #[test]
    fn joins_two_databases_and_a_file() {
        let dir = std::env::temp_dir().join(format!("rbeaver-federate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("rates.csv"), "country,rate\nPL,2\n").unwrap();
        let config = |name: &str, engine, path: String| {
            let mut c = ConnectionConfig::new(name, engine);
            c.path = path;
            c
        };
        let shop = config("My Shop", Engine::Sqlite, dir.join("shop.db").to_string_lossy().into());
        let crm = config("crm", Engine::DuckDb, dir.join("crm.duckdb").to_string_lossy().into());
        {
            let mut d = rbeaver_drivers::connect(&shop).unwrap();
            d.execute("CREATE TABLE orders (id integer, user_id integer, total real, at datetime)", 1).unwrap();
            d.execute("INSERT INTO orders VALUES (1, 7, 10.5, '2026-03-04 10:00:00'), (2, 8, NULL, NULL)", 1).unwrap();
            let mut d = rbeaver_drivers::connect(&crm).unwrap();
            d.execute("CREATE TABLE users (id INTEGER, country VARCHAR, credit DECIMAL(9,2))", 1).unwrap();
            d.execute("INSERT INTO users VALUES (7, 'PL', 1.25)", 1).unwrap();
        }
        let mut duck = rbeaver_drivers::connect(&config("files", Engine::DuckDb, dir.to_string_lossy().into())).unwrap();
        let mut remotes = Remotes { sources: vec![shop.clone(), crm], ..Default::default() };
        let sql = "SELECT o.total * r.rate + u.credit AS total, year(o.at) AS y FROM \"My Shop\".orders o \
                   JOIN crm.main.users u ON u.id = o.user_id JOIN rates r USING (country)";
        remotes.prepare(duck.as_mut(), sql, true).unwrap();
        assert_eq!(duck.execute(sql, 9).unwrap().rows, [[Value::Float(22.25), Value::Int(2026)]]);
        // the next run sees new data, a later page doesn't copy again
        rbeaver_drivers::connect(&shop).unwrap().execute("INSERT INTO orders VALUES (3, 7, 1, NULL)", 1).unwrap();
        remotes.prepare(duck.as_mut(), sql, false).unwrap();
        assert_eq!(duck.execute(sql, 9).unwrap().rows.len(), 1);
        remotes.prepare(duck.as_mut(), sql, true).unwrap();
        assert_eq!(duck.execute(sql, 9).unwrap().rows.len(), 2);
        let e = remotes.prepare(duck.as_mut(), "DELETE FROM \"My Shop\".orders", true).unwrap_err().to_string();
        assert!(e.contains("only be read"), "{e}");
        let e = remotes.prepare(duck.as_mut(), "SELECT * FROM crm.nope", true).unwrap_err().to_string();
        assert!(e.starts_with("crm: "), "{e}");
        drop((duck, remotes));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
