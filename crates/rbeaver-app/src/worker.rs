//! One worker thread per open connection. The UI never blocks on the database:
//! it sends [`Request`]s and drains [`Event`]s every frame.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use rbeaver_core::driver::CancelHandle;
use rbeaver_core::sql::{TokenKind, begins_transaction, leading_keyword, tokenize, with_row_limit};
use rbeaver_core::{
    ConnectionConfig, ConnectionType, Driver, DriverError, Engine, ForeignKey, ObjectNode, QueryResult, RoutineInfo, TableInfo, Value,
};

pub enum Request {
    /// Run statements in order; stops at the first error.
    Execute {
        editor: u64,
        statements: Vec<String>,
        fetch_size: usize,
        /// Other connections the statements read from (DuckDB, see [`crate::federate`]).
        others: Vec<ConnectionConfig>,
    },
    /// The rows of result `idx` after the first `skip` (next page, or all of them).
    FetchMore {
        editor: u64,
        idx: usize,
        sql: String,
        skip: usize,
        fetch_size: usize,
    },
    /// Apply grid edits atomically (all statements or none).
    Apply {
        editor: u64,
        idx: usize,
        statements: Vec<String>,
    },
    /// Run a query from [`rbeaver_core::guard::row_estimate_query`] for question `id`.
    EstimateRows {
        id: u64,
        danger: usize,
        sql: String,
    },
    RefreshTree,
    TableInfo {
        tab: u64,
        schema: Option<String>,
        table: String,
    },
    RoutineInfo {
        tab: u64,
        schema: Option<String>,
        name: String,
    },
    ApplyRoutine {
        tab: u64,
        statements: Vec<String>,
        transactional: bool,
    },
    ForeignKeys {
        tab: u64,
        schema: Option<String>,
    },
    /// Read one side of a comparison.
    Compare {
        id: u64,
        side: usize,
        what: What,
    },
    /// Add made-up rows to a table.
    MockData {
        schema: Option<String>,
        table: String,
        rows: usize,
        seed: u64,
    },
    /// Switch between auto-commit and manual transactions.
    SetManual(bool),
    Commit,
    Rollback,
}

pub enum Event {
    Connected {
        conn: String,
        version: String,
        tree: Vec<ObjectNode>,
        cancel: CancelHandle,
    },
    ConnectFailed {
        conn: String,
        error: DriverError,
    },
    Tree {
        conn: String,
        tree: Result<Vec<ObjectNode>, String>,
    },
    Statement {
        editor: u64,
        result: Result<QueryResult, (String, DriverError)>,
    },
    Finished {
        editor: u64,
    },
    Applied {
        editor: u64,
        idx: usize,
        result: Result<usize, String>,
    },
    TableInfo {
        tab: u64,
        result: Result<TableInfo, String>,
    },
    RoutineInfo {
        tab: u64,
        result: Result<RoutineInfo, String>,
    },
    RoutineApplied {
        tab: u64,
        conn: String,
        result: Result<(), String>,
    },
    /// Answer to [`Request::Compare`].
    Compared {
        id: u64,
        side: usize,
        result: Result<Got, String>,
    },
    /// Answer to [`Request::MockData`]: how many rows were added.
    MockData {
        conn: String,
        table: String,
        result: Result<usize, String>,
    },
    /// Answer to [`Request::FetchMore`].
    Fetched {
        editor: u64,
        idx: usize,
        sql: String,
        skip: usize,
        result: Result<QueryResult, DriverError>,
    },
    /// Answer to [`Request::EstimateRows`]; `None` when the engine doesn't know.
    RowEstimate {
        id: u64,
        danger: usize,
        rows: Option<u64>,
    },
    ForeignKeys {
        tab: u64,
        result: Result<Vec<ForeignKey>, String>,
    },
    /// Transaction state of a connection changed.
    Tx {
        conn: String,
        manual: bool,
        pending: usize,
    },
    TxDone {
        committed: bool,
        result: Result<(), String>,
    },
    Disconnected {
        conn: String,
    },
    /// The worker thread panicked; the session is gone.
    Crashed {
        conn: String,
        error: String,
    },
    /// News from the AI assistant for one conversation.
    Ai {
        chat: u64,
        update: crate::ai::Update,
    },
    /// The newest release, if there is one ("Check for Updates" when `manual`).
    UpdateChecked {
        manual: bool,
        result: Result<Option<crate::update::Release>, String>,
    },
    UpdateProgress(u64, u64),
    /// The new version (or its installer) was started; true when this one should close.
    UpdateReady(Result<bool, String>),
    /// A message from a background job (export, import).
    Toast {
        message: String,
        ok: bool,
    },
}

pub struct Session {
    tx: Sender<Request>,
    pub cancel: Option<CancelHandle>,
}

impl Session {
    pub fn send(&self, req: Request) {
        let _ = self.tx.send(req);
    }

    pub fn cancel(&self) {
        if let Some(c) = &self.cancel {
            c();
        }
    }
}

use crate::compare::{Got, What};
use crate::federate::Remotes;

/// Transaction bookkeeping for one connection.
#[derive(Default)]
struct Tx {
    manual: bool,
    open: bool,
    /// Statements run inside the open transaction.
    pending: usize,
}

/// Statements that only read; they never open a transaction in manual mode.
fn is_read_only(sql: &str) -> bool {
    matches!(leading_keyword(sql).as_str(), "SELECT" | "WITH" | "VALUES" | "TABLE" | "EXPLAIN" | "SHOW" | "PRAGMA" | "DESCRIBE" | "DESC")
}

/// True for `COMMIT`, `ROLLBACK` (excluding `ROLLBACK TO <savepoint>`), `END`, `ABORT`.
fn ends_transaction(sql: &str) -> bool {
    let mut words = tokenize(sql)
        .into_iter()
        .filter(|t| !matches!(t.kind, TokenKind::Whitespace | TokenKind::Comment))
        .map(|t| sql[t.range].to_ascii_uppercase());
    let first = words.next().unwrap_or_default();
    let second = words.next().unwrap_or_default();
    matches!(first.as_str(), "COMMIT" | "END" | "ABORT") || (first == "ROLLBACK" && second != "TO")
}

fn execute(driver: &mut dyn Driver, tx: &mut Tx, sql: &str, fetch_size: usize) -> Result<QueryResult, DriverError> {
    let ends = ends_transaction(sql);
    let begins = begins_transaction(sql);
    if tx.manual && !tx.open && !begins && !ends && !is_read_only(sql) {
        driver.execute("BEGIN", 1)?;
        tx.open = true;
    }
    let r = driver.execute(sql, fetch_size)?;
    if begins {
        tx.open = true;
    } else if ends {
        tx.open = false;
        tx.pending = 0;
    } else if tx.open && !is_read_only(sql) {
        tx.pending += 1;
    }
    Ok(r)
}

/// Run `run` with `sql`, limited to the rows that will be shown when `limit` names an engine (production connections).
/// The result keeps the user's own statement.
fn limited(
    sql: &str,
    limit: Option<Engine>,
    rows: usize,
    run: impl FnOnce(&str) -> Result<QueryResult, DriverError>,
) -> Result<QueryResult, DriverError> {
    // one row more than shown, so that the driver still notices there are others
    let Some(short) = limit.filter(|_| rows < usize::MAX).and_then(|e| with_row_limit(sql, e, rows.saturating_add(1))) else {
        return run(sql);
    };
    let mut r = run(&short)?;
    r.sql = sql.trim().trim_end_matches(';').trim_end().to_string();
    Ok(r)
}

/// The single number a row-estimate query returned, if the engine knows it.
fn estimate(r: Result<QueryResult, DriverError>) -> Option<u64> {
    match r.ok()?.rows.first()?.first()? {
        Value::Int(n) => u64::try_from(*n).ok(),
        Value::Float(n) if *n >= 0.0 => Some(*n as u64),
        Value::Text(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn finish(driver: &mut dyn Driver, tx: &mut Tx, commit: bool) -> Result<(), String> {
    if !tx.open {
        return Ok(());
    }
    let r = driver.execute(if commit { "COMMIT" } else { "ROLLBACK" }, 1).map(|_| ()).map_err(|e| e.to_string());
    if r.is_ok() || !commit {
        tx.open = false;
        tx.pending = 0;
    }
    r
}

/// Run `statements` all or not at all: in a transaction of their own, or behind a savepoint of the open one. With
/// `one_row` each must change exactly one row, as grid edits do.
fn apply(driver: &mut dyn Driver, tx: &mut Tx, statements: &[String], one_row: bool) -> Result<usize, String> {
    const SP: &str = "rbeaver_apply";
    let own = !tx.open;
    if own {
        driver.execute("BEGIN", 1).map_err(|e| e.to_string())?;
    } else {
        driver.execute(&format!("SAVEPOINT {SP}"), 1).map_err(|e| e.to_string())?;
    }
    let abort = |driver: &mut dyn Driver| {
        if own {
            let _ = driver.execute("ROLLBACK", 1);
        } else {
            let _ = driver.execute(&format!("ROLLBACK TO SAVEPOINT {SP}"), 1);
            let _ = driver.execute(&format!("RELEASE SAVEPOINT {SP}"), 1);
        }
    };
    let mut affected = 0usize;
    for sql in statements {
        match driver.execute(sql, 1) {
            Ok(r) => {
                let n = r.affected.unwrap_or(0);
                if one_row && n != 1 {
                    abort(driver);
                    return Err(format!("Expected to change exactly 1 row but changed {n}; nothing was saved.\n{sql}"));
                }
                affected += n as usize;
            }
            Err(e) => {
                abort(driver);
                return Err(format!("{e}\n{sql}"));
            }
        }
    }
    if own {
        driver.execute("COMMIT", 1).map_err(|e| e.to_string())?;
    } else {
        driver.execute(&format!("RELEASE SAVEPOINT {SP}"), 1).map_err(|e| e.to_string())?;
        tx.pending += statements.len();
    }
    Ok(affected)
}

fn apply_routine(driver: &mut dyn Driver, tx: &mut Tx, statements: &[String], transactional: bool) -> Result<(), String> {
    let own = transactional && !tx.open;
    if own {
        driver.execute("BEGIN", 1).map_err(|e| e.to_string())?;
    }
    for sql in statements {
        if let Err(e) = driver.execute(sql, 1) {
            if own {
                let _ = driver.execute("ROLLBACK", 1);
            }
            return Err(format!("{e}\n{sql}"));
        }
    }
    if own {
        driver.execute("COMMIT", 1).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Connect in the background and serve requests until the session is dropped.
pub fn spawn(config: ConnectionConfig, manual: bool, events: Sender<Event>, repaint: egui::Context) -> Session {
    let (tx, rx): (Sender<Request>, Receiver<Request>) = channel();
    let conn_id = config.id.clone();
    let (crash_events, crash_repaint, crash_id) = (events.clone(), repaint.clone(), conn_id.clone());
    let (spawn_events, spawn_id) = (events.clone(), conn_id.clone());
    let spawned = thread::Builder::new().name(format!("db-{}", config.name)).spawn(move || {
        // a driver panic must not leave the UI waiting forever on a dead thread
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let send = |e: Event| {
                let _ = events.send(e);
                repaint.request_repaint();
            };
            let mut driver = match rbeaver_drivers::connect(&config) {
                Ok(d) => d,
                Err(error) => return send(Event::ConnectFailed { conn: conn_id, error }),
            };
            let limit = (config.conn_type == ConnectionType::Prod).then_some(config.engine);
            let version = driver.server_version().unwrap_or_default();
            let mut remotes = Remotes::default();
            match driver.list_objects() {
                Ok(tree) => {
                    let cancel = remotes.cancel_handle(driver.cancel_handle());
                    send(Event::Connected { conn: conn_id.clone(), version, tree, cancel });
                }
                Err(error) => return send(Event::ConnectFailed { conn: conn_id, error }),
            }
            let mut state = Tx { manual, ..Default::default() };
            let tx_event = |t: &Tx| Event::Tx { conn: conn_id.clone(), manual: t.manual, pending: t.pending };
            // runs until every Sender (the Session) is dropped
            for req in rx {
                match req {
                    Request::Execute { editor, statements, fetch_size, others } => {
                        remotes.sources = others;
                        for sql in statements {
                            let r = remotes
                                .prepare(driver.as_mut(), &sql, true)
                                .and_then(|()| limited(&sql, limit, fetch_size, |q| execute(driver.as_mut(), &mut state, q, fetch_size)))
                                .map_err(|e| (sql.clone(), e));
                            let failed = r.is_err();
                            send(Event::Statement { editor, result: r });
                            if failed {
                                break;
                            }
                        }
                        send(tx_event(&state));
                        send(Event::Finished { editor });
                    }
                    Request::FetchMore { editor, idx, sql, skip, fetch_size } => {
                        let result = remotes.prepare(driver.as_mut(), &sql, false).and_then(|()| {
                            limited(&sql, limit, skip.saturating_add(fetch_size), |q| driver.fetch_page(q, skip, fetch_size))
                        });
                        send(Event::Fetched { editor, idx, sql, skip, result });
                    }
                    Request::Apply { editor, idx, statements } => {
                        let result = apply(driver.as_mut(), &mut state, &statements, true);
                        send(tx_event(&state));
                        send(Event::Applied { editor, idx, result });
                    }
                    Request::EstimateRows { id, danger, sql } => {
                        send(Event::RowEstimate { id, danger, rows: estimate(driver.execute(&sql, 1)) });
                    }
                    Request::RefreshTree => {
                        let tree = driver.list_objects().map_err(|e| e.to_string());
                        send(Event::Tree { conn: conn_id.clone(), tree });
                    }
                    Request::TableInfo { tab, schema, table } => {
                        let result = driver.table_info(schema.as_deref(), &table).map_err(|e| e.to_string());
                        send(Event::TableInfo { tab, result });
                    }
                    Request::RoutineInfo { tab, schema, name } => {
                        let result = driver.routine_info(schema.as_deref(), &name).map_err(|e| e.to_string());
                        send(Event::RoutineInfo { tab, result });
                    }
                    Request::ApplyRoutine { tab, statements, transactional } => {
                        let result = apply_routine(driver.as_mut(), &mut state, &statements, transactional);
                        send(tx_event(&state));
                        send(Event::RoutineApplied { tab, conn: conn_id.clone(), result });
                    }
                    Request::ForeignKeys { tab, schema } => {
                        let result = driver.foreign_keys(schema.as_deref()).map_err(|e| e.to_string());
                        send(Event::ForeignKeys { tab, result });
                    }
                    Request::Compare { id, side, what } => {
                        let result = match what {
                            What::Rows(sql) => driver.execute(&sql, crate::compare::MAX_ROWS).map(Got::Rows),
                            What::Schema { schema, tables } => tables
                                .into_iter()
                                .map(|t| driver.table_info(schema.as_deref(), &t).map(|i| (t, i)))
                                .collect::<Result<Vec<_>, _>>()
                                .map(Got::Schema),
                        };
                        send(Event::Compared { id, side, result: result.map_err(|e| e.to_string()) });
                    }
                    Request::MockData { schema, table, rows, seed } => {
                        let made = crate::mock_data::statements(driver.as_mut(), config.engine, schema.as_deref(), &table, rows, seed);
                        let result = made.and_then(|(n, sql)| {
                            // ClickHouse has no transactions
                            let done = if config.engine == Engine::ClickHouse {
                                apply_routine(driver.as_mut(), &mut state, &sql, false)
                            } else {
                                apply(driver.as_mut(), &mut state, &sql, false).map(|_| ())
                            };
                            // the error ends with the statement, which lists every row
                            done.map(|()| n).map_err(|e| e.split("\nINSERT INTO").next().unwrap_or_default().to_string())
                        });
                        send(tx_event(&state));
                        send(Event::MockData { conn: conn_id.clone(), table, result });
                    }
                    Request::SetManual(manual) => {
                        // leaving manual mode commits what is pending, like DBeaver
                        let result = if manual { Ok(()) } else { finish(driver.as_mut(), &mut state, true) };
                        state.manual = manual;
                        if let Err(e) = result {
                            send(Event::TxDone { committed: true, result: Err(e) });
                        }
                        send(tx_event(&state));
                    }
                    Request::Commit | Request::Rollback => {
                        let committed = matches!(req, Request::Commit);
                        let result = finish(driver.as_mut(), &mut state, committed);
                        send(Event::TxDone { committed, result });
                        send(tx_event(&state));
                    }
                }
            }
            let _ = finish(driver.as_mut(), &mut state, false);
            send(Event::Disconnected { conn: conn_id });
        }));
        if let Err(payload) = outcome {
            let error = panic_message(payload.as_ref());
            log::error!("connection worker {crash_id} panicked: {error}");
            let _ = crash_events.send(Event::Crashed { conn: crash_id, error });
            crash_repaint.request_repaint();
        }
    });
    if let Err(e) = spawned {
        let _ = spawn_events
            .send(Event::ConnectFailed { conn: spawn_id, error: DriverError::Connect(format!("can't start connection thread: {e}")) });
    }
    Session { tx, cancel: None }
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbeaver_drivers::sqlite::SqliteDriver;

    fn driver() -> SqliteDriver {
        let mut d = SqliteDriver::open(&{
            let mut c = ConnectionConfig::new("m", rbeaver_core::Engine::Sqlite);
            c.path = ":memory:".into();
            c
        })
        .unwrap();
        d.execute("create table t (id integer primary key, v text)", 1).unwrap();
        d.execute("insert into t values (1, 'a'), (2, 'b')", 1).unwrap();
        d
    }

    fn count(d: &mut SqliteDriver) -> Value {
        d.execute("select count(*) from t", 1).unwrap().rows[0][0].clone()
    }

    #[test]
    fn manual_mode_opens_and_rolls_back() {
        let mut d = driver();
        let mut tx = Tx { manual: true, ..Default::default() };
        execute(&mut d, &mut tx, "select * from t", 10).unwrap();
        assert!(!tx.open, "reads don't open a transaction");
        execute(&mut d, &mut tx, "delete from t where id = 1", 10).unwrap();
        execute(&mut d, &mut tx, "delete from t where id = 2", 10).unwrap();
        assert!(tx.open);
        assert_eq!(tx.pending, 2);
        finish(&mut d, &mut tx, false).unwrap();
        assert_eq!((tx.open, tx.pending), (false, 0));
        assert_eq!(count(&mut d), Value::Int(2));
        execute(&mut d, &mut tx, "delete from t", 10).unwrap();
        finish(&mut d, &mut tx, true).unwrap();
        assert_eq!(count(&mut d), Value::Int(0));
    }

    #[test]
    fn production_queries_only_ask_for_the_rows_shown() {
        let mut d = driver();
        let mut sent = Vec::new();
        let mut run = |sql: &str, limit, rows: usize| {
            limited(sql, limit, rows, |q| {
                sent.push(q.to_string());
                d.execute(q, rows)
            })
            .unwrap()
        };
        let r = run("select * from t;", Some(Engine::Sqlite), 1);
        assert_eq!((r.rows.len(), r.truncated, r.sql.as_str()), (1, true, "select * from t"));
        assert!(!run("select * from t", Some(Engine::Sqlite), 2).truncated);
        run("select * from t", None, 1);
        run("select * from t", Some(Engine::Sqlite), usize::MAX);
        assert_eq!(sent, ["select * from t\nLIMIT 2", "select * from t\nLIMIT 3", "select * from t", "select * from t"]);
    }

    #[test]
    fn apply_is_atomic() {
        let mut d = driver();
        let mut tx = Tx::default();
        let bad = vec!["update t set v = 'x' where id = 1".to_string(), "update t set nope = 1 where id = 2".to_string()];
        assert!(apply(&mut d, &mut tx, &bad, true).is_err());
        assert_eq!(d.execute("select v from t where id = 1", 1).unwrap().rows[0][0], Value::Text("a".into()));
        // a statement that hits no row (stale key) rolls everything back too
        let stale = vec!["update t set v = 'x' where id = 1".to_string(), "delete from t where id = 99".to_string()];
        assert!(apply(&mut d, &mut tx, &stale, true).unwrap_err().contains("exactly 1 row"));
        let good = vec!["update t set v = 'x' where id = 1".to_string(), "delete from t where id = 2".to_string()];
        assert_eq!(apply(&mut d, &mut tx, &good, true).unwrap(), 2);
        assert_eq!(count(&mut d), Value::Int(1));
    }

    #[test]
    fn user_typed_transaction_statements_are_tracked() {
        let mut d = driver();
        let mut tx = Tx::default();
        execute(&mut d, &mut tx, "begin", 1).unwrap();
        execute(&mut d, &mut tx, "delete from t", 1).unwrap();
        assert_eq!((tx.open, tx.pending), (true, 1));
        execute(&mut d, &mut tx, "rollback -- back to start", 1).unwrap();
        assert_eq!((tx.open, tx.pending), (false, 0));
        assert_eq!(count(&mut d), Value::Int(2));
        assert!(ends_transaction("COMMIT; -- note to self"));
        assert!(!ends_transaction("ROLLBACK /* keep */ TO sp1"));
    }

    #[test]
    fn apply_uses_savepoint_in_manual_mode() {
        let mut d = driver();
        let mut tx = Tx { manual: true, ..Default::default() };
        execute(&mut d, &mut tx, "insert into t values (3, 'c')", 1).unwrap();
        assert!(tx.open);
        let stale = vec!["update t set v = 'x' where id = 1".to_string(), "delete from t where id = 99".to_string()];
        assert!(apply(&mut d, &mut tx, &stale, true).unwrap_err().contains("exactly 1 row"));
        // the batch was rolled back, but the earlier manual-mode insert is still intact
        assert!(tx.open);
        assert_eq!(d.execute("select v from t where id = 1", 1).unwrap().rows[0][0], Value::Text("a".into()));
        assert_eq!(count(&mut d), Value::Int(3));
        let bad = vec!["update t set v = 'y' where id = 1".to_string(), "update t set nope = 1 where id = 2".to_string()];
        assert!(apply(&mut d, &mut tx, &bad, true).is_err());
        assert_eq!(d.execute("select v from t where id = 1", 1).unwrap().rows[0][0], Value::Text("a".into()));
        assert_eq!(count(&mut d), Value::Int(3));
    }
}
