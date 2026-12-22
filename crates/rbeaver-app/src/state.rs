//! Application state that is independent of the dock layout.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

use rbeaver_core::complete::Suggestion;
use rbeaver_core::config::{self, Paths, Settings};
use rbeaver_core::edit::{self, ChangeSet, TableSource};
use rbeaver_core::history::{History, HistoryEntry};
use rbeaver_core::sql;
use rbeaver_core::{ConnectionConfig, DriverError, Engine, ForeignKey, ObjectNode, QueryResult, RoutineInfo, TableInfo};
use rbeaver_ui::Theme;
use rbeaver_ui::grid::GridState;

use crate::secrets::{Keychain, Memory, SecretStore};
use crate::worker::{self, Event, Request, Session};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tab {
    Navigator,
    Welcome,
    Editor(u64),
    Record,
    /// Table editor (columns / keys / indexes / DDL).
    Table(u64),
    /// Stored procedure / function / trigger editor & viewer.
    Routine(u64),
    /// ER diagram.
    Er(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultView {
    Result(usize),
    Log,
    History,
}

#[derive(Debug, Clone)]
pub struct LogEntry {
    pub time: String,
    pub sql: String,
    pub outcome: String,
    pub ok: bool,
}

/// Editing state of one result (parallel to `EditorDoc::results`).
#[derive(Debug, Clone, Default)]
pub struct ResultMeta {
    /// The table behind the result when it is a plain `SELECT * FROM table`.
    pub source: Option<TableSource>,
    pub changes: ChangeSet,
    /// Text of the WHERE filter bar.
    pub filter: String,
    /// Trailing `ORDER BY` / `LIMIT` clause preserved when applying a filter.
    pub tail: String,
    pub show_script: bool,
}

/// The open autocomplete popup.
#[derive(Debug, Clone)]
pub struct Completion {
    pub range: Range<usize>,
    pub items: Vec<Suggestion>,
    pub selected: usize,
}

pub struct EditorDoc {
    pub title: String,
    pub conn: Option<String>,
    pub sql: String,
    pub results: Vec<QueryResult>,
    pub meta: Vec<ResultMeta>,
    pub view: ResultView,
    pub log: Vec<LogEntry>,
    pub running: bool,
    pub grid: GridState,
    /// Byte range of the selection (cursor = end).
    pub selection: Range<usize>,
    pub cursor_line_y: Option<(f32, f32)>,
    pub request_focus: bool,
    /// Move the caret to this byte offset on the next frame.
    pub set_cursor: Option<usize>,
    pub completion: Option<Completion>,
    pub error: Option<String>,
}

impl EditorDoc {
    pub fn cursor(&self) -> usize {
        self.selection.end
    }
}

pub enum ConnState {
    Connecting,
    Connected { version: String, tree: Vec<ObjectNode> },
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecMode {
    /// Ctrl+Enter: selection, else the statement under the caret.
    Statement,
    /// Alt+X: every statement in the editor.
    Script,
    /// Ctrl+Shift+E: explain plan of the current statement.
    Explain,
}

/// Things that change the dock layout; applied after the dock is drawn.
pub enum Action {
    OpenEditor { conn: Option<String>, title: String, sql: String, run: bool },
    OpenTable { conn: String, schema: Option<String>, table: String },
    OpenRoutine { conn: String, schema: Option<String>, name: String },
    OpenEr { conn: String, schema: Option<String> },
    CloseTab(Tab),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TxState {
    pub manual: bool,
    /// Statements waiting for commit / rollback.
    pub pending: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TableView {
    #[default]
    Columns,
    Keys,
    Indexes,
    Ddl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RoutineView {
    #[default]
    Definition,
    Parameters,
}

pub struct RoutineTab {
    pub conn: String,
    pub schema: Option<String>,
    pub name: String,
    pub view: RoutineView,
    pub info: Option<Result<RoutineInfo, String>>,
    pub original_sql: String,
    pub sql: String,
    pub saving: bool,
    pub error: Option<String>,
    pub selection: Range<usize>,
    pub cursor_line_y: Option<(f32, f32)>,
    pub set_cursor: Option<usize>,
}

impl RoutineTab {
    pub fn is_dirty(&self) -> bool {
        self.info.as_ref().is_some_and(Result::is_ok) && self.sql != self.original_sql
    }

    pub fn cursor(&self) -> usize {
        self.selection.end
    }
}

pub struct TableTab {
    pub conn: String,
    pub schema: Option<String>,
    pub table: String,
    pub view: TableView,
    pub info: Option<Result<TableInfo, String>>,
}

pub struct ErTab {
    pub conn: String,
    pub schema: Option<String>,
    pub fks: Option<Result<Vec<ForeignKey>, String>>,
    /// Top-left corner of each table box, in diagram space.
    pub pos: HashMap<String, egui::Pos2>,
    pub pan: egui::Vec2,
    pub selected: Option<String>,
}

pub struct AppState {
    pub paths: Option<Paths>,
    pub settings: Settings,
    pub theme: Theme,
    pub connections: Vec<ConnectionConfig>,
    pub conn_state: HashMap<String, ConnState>,
    pub sessions: HashMap<String, Session>,
    pub tx: HashMap<String, TxState>,
    pub editors: HashMap<u64, EditorDoc>,
    pub tables: HashMap<u64, TableTab>,
    pub routines: HashMap<u64, RoutineTab>,
    pub diagrams: HashMap<u64, ErTab>,
    pub active_editor: Option<u64>,
    pub next_id: u64,
    pub events_tx: Sender<Event>,
    pub events_rx: Receiver<Event>,
    /// Executions waiting for their connection to open.
    pub queued: HashMap<String, Vec<(u64, Vec<String>)>>,
    pub expanded: HashSet<String>,
    pub nav_filter: String,
    pub nav_selected: Option<String>,
    pub actions: Vec<Action>,
    pub dialog: Option<crate::dialogs::Dialog>,
    pub toast: Option<(String, bool)>,
    pub theme_dirty: bool,
    /// Results to re-run after their edits were saved (needs a `Context`, so done by the app).
    pub pending_rerun: Vec<(u64, String)>,
    pub history: History,
    pub history_filter: String,
    pub secrets: Box<dyn SecretStore>,
    /// The app icon, uploaded once (splash, About, Welcome).
    pub logo: Option<egui::TextureHandle>,
    /// Official database engine logos, uploaded once (navigator, connection wizard).
    pub engine_icons: HashMap<Engine, egui::TextureHandle>,
    /// `egui` time at which the splash screen appeared; `None` once it is gone.
    pub splash_started: Option<f64>,
    pub show_splash: bool,
}

impl AppState {
    /// The user's real config and the OS keychain.
    pub fn load() -> Self {
        Self::with_paths(Paths::platform().ok(), Box::new(Keychain))
    }

    /// Everything under `dir`, passwords in memory, no splash (tests, portable mode).
    pub fn rooted(dir: &std::path::Path) -> Self {
        let mut s = Self::with_paths(Some(Paths::rooted(dir)), Box::<Memory>::default());
        s.show_splash = false;
        s
    }

    pub fn with_paths(paths: Option<Paths>, secrets: Box<dyn SecretStore>) -> Self {
        // A file we can't parse is moved aside before anything can save over it.
        let mut problems: Vec<String> = Vec::new();
        let mut recover = |what: &str, e: config::ConfigError| {
            log::error!("{what}: {e}");
            problems.push(match &e {
                config::ConfigError::Parse { path, .. } => match config::quarantine(path) {
                    Some(backup) => format!("Your {what} file couldn't be read and was backed up to {}", backup.display()),
                    None => format!("Your {what} file couldn't be read: {e}"),
                },
                _ => format!("Couldn't load {what}: {e}"),
            });
        };
        let (settings, connections, history) = match &paths {
            Some(p) => (
                config::load_settings(p).unwrap_or_else(|e| {
                    recover("settings", e);
                    Settings::default()
                }),
                config::load_connections(p).unwrap_or_else(|e| {
                    recover("connections", e);
                    Vec::new()
                }),
                History::load(p).unwrap_or_else(|e| {
                    recover("history", e);
                    History::default()
                }),
            ),
            None => (Settings::default(), Vec::new(), History::default()),
        };
        let (events_tx, events_rx) = channel();
        Self {
            theme: Theme::from_key(&settings.theme),
            show_splash: settings.show_splash,
            paths,
            settings,
            connections,
            conn_state: HashMap::new(),
            sessions: HashMap::new(),
            tx: HashMap::new(),
            editors: HashMap::new(),
            tables: HashMap::new(),
            routines: HashMap::new(),
            diagrams: HashMap::new(),
            active_editor: None,
            next_id: 1,
            events_tx,
            events_rx,
            queued: HashMap::new(),
            expanded: HashSet::new(),
            nav_filter: String::new(),
            nav_selected: None,
            actions: Vec::new(),
            dialog: None,
            toast: (!problems.is_empty()).then(|| (problems.join("\n"), false)),
            theme_dirty: true,
            pending_rerun: Vec::new(),
            history,
            history_filter: String::new(),
            secrets,
            logo: None,
            engine_icons: HashMap::new(),
            splash_started: None,
        }
    }

    pub fn connection(&self, id: &str) -> Option<&ConnectionConfig> {
        self.connections.iter().find(|c| c.id == id)
    }

    pub fn is_connected(&self, id: &str) -> bool {
        matches!(self.conn_state.get(id), Some(ConnState::Connected { .. }))
    }

    pub fn save_connections(&mut self) {
        if let Some(p) = &self.paths
            && let Err(e) = config::save_connections(p, &self.connections)
        {
            self.toast = Some((format!("Couldn't save connections: {e}"), false));
        }
    }

    pub fn save_settings(&mut self) {
        self.settings.theme = self.theme.key().into();
        if let Some(p) = &self.paths
            && let Err(e) = config::save_settings(p, &self.settings)
        {
            self.toast = Some((format!("Couldn't save settings: {e}"), false));
        }
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
        self.theme_dirty = true;
        self.save_settings();
    }

    pub fn connect(&mut self, id: &str, ctx: &egui::Context) {
        if self.sessions.contains_key(id) {
            return;
        }
        let Some(mut cfg) = self.connection(id).cloned() else { return };
        if cfg.password.is_empty() && !cfg.engine.is_file_based() {
            cfg.password = self.secrets.get(id).unwrap_or_default();
        }
        self.conn_state.insert(id.to_string(), ConnState::Connecting);
        self.expanded.insert(id.to_string());
        let manual = self.tx.get(id).is_some_and(|t| t.manual);
        let session = worker::spawn(cfg, manual, self.events_tx.clone(), ctx.clone());
        self.sessions.insert(id.to_string(), session);
    }

    pub fn disconnect(&mut self, id: &str) {
        if let Some(s) = self.sessions.remove(id) {
            s.cancel();
        }
        self.conn_state.remove(id);
        self.queued.remove(id);
        if let Some(t) = self.tx.get_mut(id) {
            t.pending = 0;
        }
        for doc in self.editors.values_mut() {
            if doc.conn.as_deref() == Some(id) {
                doc.running = false;
            }
        }
    }

    pub fn add_connection(&mut self, cfg: ConnectionConfig) {
        if !cfg.password.is_empty()
            && let Err(e) = self.secrets.set(&cfg.id, &cfg.password)
        {
            self.toast = Some((format!("Password not saved to the keychain ({e}); it is kept for this session only."), false));
        }
        if let Some(existing) = self.connections.iter_mut().find(|c| c.id == cfg.id) {
            *existing = cfg;
        } else {
            self.connections.push(cfg);
        }
        self.save_connections();
    }

    pub fn delete_connection(&mut self, id: &str) {
        self.disconnect(id);
        self.secrets.delete(id);
        self.connections.retain(|c| c.id != id);
        for doc in self.editors.values_mut() {
            if doc.conn.as_deref() == Some(id) {
                doc.conn = None;
            }
        }
        self.save_connections();
    }

    pub fn new_editor(&mut self, conn: Option<String>, title: String, sql: String) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let len = sql.len();
        self.editors.insert(
            id,
            EditorDoc {
                title,
                conn,
                sql,
                results: Vec::new(),
                meta: Vec::new(),
                view: ResultView::Log,
                log: Vec::new(),
                running: false,
                grid: GridState::default(),
                selection: len..len,
                cursor_line_y: None,
                request_focus: true,
                set_cursor: None,
                completion: None,
                error: None,
            },
        );
        self.active_editor = Some(id);
        id
    }

    pub fn next_script_title(&self) -> String {
        let n = (1..).find(|n| !self.editors.values().any(|d| d.title == format!("Script-{n}.sql"))).unwrap_or(1);
        format!("Script-{n}.sql")
    }

    /// Open a fresh script on the active (or first) connection — Ctrl+].
    pub fn open_new_script(&mut self) {
        let conn = self
            .active_editor
            .and_then(|id| self.editors.get(&id))
            .and_then(|d| d.conn.clone())
            .or_else(|| self.nav_selected.as_ref().and_then(|s| s.split('/').next().map(str::to_owned)))
            .or_else(|| self.connections.first().map(|c| c.id.clone()));
        self.actions.push(Action::OpenEditor { conn, title: self.next_script_title(), sql: String::new(), run: false });
    }

    pub fn execute(&mut self, editor: u64, mode: ExecMode, ctx: &egui::Context) {
        let Some(doc) = self.editors.get_mut(&editor) else { return };
        if doc.running {
            return;
        }
        let Some(conn) = doc.conn.clone() else {
            doc.error = Some("Choose a connection for this script first (toolbar ▸ active connection).".into());
            return;
        };
        let selected = (!doc.selection.is_empty()).then(|| {
            let (a, b) = (doc.selection.start.min(doc.selection.end), doc.selection.start.max(doc.selection.end));
            doc.sql.get(a..b).unwrap_or("").to_string()
        });
        let mut statements: Vec<String> = match (mode, selected) {
            (ExecMode::Script, _) => sql::split_statements(&doc.sql).into_iter().map(|r| doc.sql[r].to_string()).collect(),
            (_, Some(sel)) if !sel.trim().is_empty() => vec![sel.trim().trim_end_matches(';').to_string()],
            _ => sql::statement_at(&doc.sql, doc.cursor()).map(|r| vec![doc.sql[r].to_string()]).unwrap_or_default(),
        };
        if statements.is_empty() {
            doc.error = Some("Nothing to execute here.".into());
            return;
        }
        if mode == ExecMode::Explain {
            let engine = self.connections.iter().find(|c| c.id == conn).map(|c| c.engine);
            let prefix = if engine == Some(Engine::Sqlite) { "EXPLAIN QUERY PLAN " } else { "EXPLAIN " };
            statements = statements.into_iter().take(1).map(|s| format!("{prefix}{s}")).collect();
        }
        self.run_statements(editor, statements, ctx);
    }

    /// Run `statements` for `editor` on its connection (connecting first if needed).
    pub fn run_statements(&mut self, editor: u64, statements: Vec<String>, ctx: &egui::Context) {
        let fetch = self.settings.fetch_size;
        let Some(doc) = self.editors.get_mut(&editor) else { return };
        let Some(conn) = doc.conn.clone() else { return };
        if doc.running {
            return;
        }
        doc.error = None;
        doc.running = true;
        doc.results.clear();
        doc.meta.clear();
        doc.completion = None;
        doc.grid = GridState::default();
        if let Some(s) = self.sessions.get(&conn)
            && self.is_connected(&conn)
        {
            s.send(Request::Execute { editor, statements, fetch_size: fetch });
        } else {
            self.queued.entry(conn.clone()).or_default().push((editor, statements));
            self.connect(&conn, ctx);
        }
    }

    pub fn engine_of(&self, conn: &str) -> Engine {
        self.connection(conn).map(|c| c.engine).unwrap_or(Engine::Sqlite)
    }

    pub fn tree_of(&self, conn: &str) -> &[ObjectNode] {
        match self.conn_state.get(conn) {
            Some(ConnState::Connected { tree, .. }) => tree,
            _ => &[],
        }
    }

    /// The SQL that would save the pending edits of result `idx`.
    pub fn change_script(&self, editor: u64, idx: usize) -> Result<Vec<String>, String> {
        let doc = self.editors.get(&editor).ok_or("script closed")?;
        let (result, meta) = doc.results.get(idx).zip(doc.meta.get(idx)).ok_or("no result")?;
        let source = meta.source.as_ref().ok_or("This result is not a single table, so it can't be edited.")?;
        meta.changes.statements(result, source, self.engine_of(doc.conn.as_deref().unwrap_or("")))
    }

    /// Save the pending edits of result `idx` (one transaction).
    pub fn apply_changes(&mut self, editor: u64, idx: usize) {
        let script = self.change_script(editor, idx);
        let Some(doc) = self.editors.get_mut(&editor) else { return };
        match script {
            Ok(statements) if statements.is_empty() => {}
            Ok(statements) => match doc.conn.as_ref().and_then(|c| self.sessions.get(c)) {
                Some(session) => {
                    doc.running = true;
                    doc.error = None;
                    session.send(Request::Apply { editor, idx, statements });
                }
                None => doc.error = Some("Not connected.".into()),
            },
            Err(e) => doc.error = Some(e),
        }
    }

    /// Re-run result `idx` with the text of its filter bar as the WHERE clause.
    pub fn apply_filter(&mut self, editor: u64, idx: usize, ctx: &egui::Context) {
        let Some(doc) = self.editors.get(&editor) else { return };
        let Some(meta) = doc.meta.get(idx) else { return };
        let Some(source) = &meta.source else { return };
        let engine = self.engine_of(doc.conn.as_deref().unwrap_or(""));
        let filter = meta.filter.trim().trim_end_matches(';').trim().to_string();
        let mut sql = format!("SELECT * FROM {}", source.qualified(engine));
        if let Some(alias) = &source.alias {
            sql.push_str(&format!(" {}", engine.quote_ident(alias)));
        }
        if !filter.is_empty() {
            sql.push_str(&format!(" WHERE {filter}"));
        }
        if !meta.tail.is_empty() {
            sql.push_str(&format!(" {}", meta.tail));
        }
        // keep the editor text in sync when it is just this table's SELECT
        let was_simple =
            sql::split_statements(&doc.sql).len() == 1 && edit::parse_simple_select(&doc.sql).is_some_and(|s| s.table == source.table);
        if was_simple && let Some(doc) = self.editors.get_mut(&editor) {
            doc.sql = format!("{sql};\n");
            doc.set_cursor = Some(doc.sql.len());
        }
        self.run_statements(editor, vec![sql], ctx);
    }

    pub fn set_manual(&mut self, conn: &str, manual: bool) {
        self.tx.entry(conn.to_string()).or_default().manual = manual;
        if let Some(s) = self.sessions.get(conn) {
            s.send(Request::SetManual(manual));
        }
    }

    pub fn commit(&mut self, conn: &str) {
        if let Some(s) = self.sessions.get(conn) {
            s.send(Request::Commit);
        }
    }

    pub fn rollback(&mut self, conn: &str) {
        if let Some(s) = self.sessions.get(conn) {
            s.send(Request::Rollback);
        }
    }

    pub fn new_table_tab(&mut self, conn: String, schema: Option<String>, table: String) -> u64 {
        if let Some((id, _)) = self.tables.iter().find(|(_, t)| t.conn == conn && t.schema == schema && t.table == table) {
            return *id;
        }
        let id = self.next_id;
        self.next_id += 1;
        if let Some(s) = self.sessions.get(&conn) {
            s.send(Request::TableInfo { tab: id, schema: schema.clone(), table: table.clone() });
        }
        self.tables.insert(id, TableTab { conn, schema, table, view: TableView::default(), info: None });
        id
    }

    pub fn reload_table(&mut self, id: u64) {
        if let Some(t) = self.tables.get_mut(&id)
            && let Some(s) = self.sessions.get(&t.conn)
        {
            t.info = None;
            s.send(Request::TableInfo { tab: id, schema: t.schema.clone(), table: t.table.clone() });
        }
    }

    pub fn new_routine_tab(&mut self, conn: String, schema: Option<String>, name: String) -> u64 {
        if let Some((id, _)) = self.routines.iter().find(|(_, r)| r.conn == conn && r.schema == schema && r.name == name) {
            return *id;
        }
        let id = self.next_id;
        self.next_id += 1;
        if let Some(s) = self.sessions.get(&conn) {
            s.send(Request::RoutineInfo { tab: id, schema: schema.clone(), name: name.clone() });
        }
        self.routines.insert(
            id,
            RoutineTab {
                conn,
                schema,
                name,
                view: RoutineView::default(),
                info: None,
                original_sql: String::new(),
                sql: String::new(),
                saving: false,
                error: None,
                selection: 0..0,
                cursor_line_y: None,
                set_cursor: None,
            },
        );
        id
    }

    pub fn reload_routine(&mut self, id: u64) {
        if let Some(r) = self.routines.get_mut(&id)
            && let Some(s) = self.sessions.get(&r.conn)
        {
            r.info = None;
            r.error = None;
            r.saving = false;
            s.send(Request::RoutineInfo { tab: id, schema: r.schema.clone(), name: r.name.clone() });
        }
    }

    pub fn save_routine(&mut self, id: u64) {
        let Some(r) = self.routines.get_mut(&id) else { return };
        if r.saving {
            return;
        }
        let engine = self.connections.iter().find(|c| c.id == r.conn).map(|c| c.engine).unwrap_or(Engine::Sqlite);
        let edited = r.sql.trim();
        if edited.is_empty() {
            r.error = Some("Definition is empty.".into());
            return;
        }
        let kind = r.info.as_ref().and_then(|i| i.as_ref().ok()).map(|i| i.kind.as_str()).unwrap_or("");
        let leading = sql::leading_keyword(edited);
        let transactional = matches!(engine, Engine::Sqlite | Engine::Postgres);
        let statements = match engine {
            // SQLite trigger bodies contain internal `;` inside BEGIN … END; never split them.
            Engine::Sqlite if kind == "trigger" && leading == "CREATE" => {
                vec![format!("DROP TRIGGER IF EXISTS {}", engine.quote_ident(&r.name)), edited.to_string()]
            }
            Engine::Sqlite => vec![edited.to_string()],
            // MySQL/MariaDB bodies contain internal `;` inside BEGIN … END; only split a leading DROP from CREATE.
            Engine::MySql | Engine::MariaDb => {
                let upper = edited.to_ascii_uppercase();
                if leading == "DROP" {
                    match edited.find(';').map(|i| (edited[..i].trim(), edited[i + 1..].trim())) {
                        Some((drop_stmt, rest)) if !rest.is_empty() => vec![drop_stmt.to_string(), rest.to_string()],
                        _ => vec![edited.to_string()],
                    }
                } else if leading == "CREATE" && !upper.contains("OR REPLACE") {
                    let kw = if kind == "procedure" { "PROCEDURE" } else { "FUNCTION" };
                    let q = match &r.schema {
                        Some(sch) => format!("{}.{}", engine.quote_ident(sch), engine.quote_ident(&r.name)),
                        None => engine.quote_ident(&r.name),
                    };
                    r.error = Some(format!(
                        "MySQL does not support CREATE OR REPLACE for {kw}s atomically. Add `DROP {kw} IF EXISTS {q};` above your CREATE statement (or use MariaDB `CREATE OR REPLACE`) to save safely."
                    ));
                    return;
                } else {
                    vec![edited.to_string()]
                }
            }
            // Postgres dollar-quotes protect function/procedure bodies from splitting on internal `;`.
            _ => {
                let parts: Vec<String> = sql::split_statements(edited).into_iter().map(|rg| edited[rg].to_string()).collect();
                if parts.is_empty() { vec![edited.trim_end_matches(';').to_string()] } else { parts }
            }
        };
        let Some(session) = self.sessions.get(&r.conn) else {
            r.error = Some("Not connected.".into());
            return;
        };
        r.saving = true;
        r.error = None;
        session.send(Request::ApplyRoutine { tab: id, statements, transactional });
    }

    pub fn new_er_tab(&mut self, conn: String, schema: Option<String>) -> u64 {
        if let Some((id, _)) = self.diagrams.iter().find(|(_, d)| d.conn == conn && d.schema == schema) {
            return *id;
        }
        let id = self.next_id;
        self.next_id += 1;
        if let Some(s) = self.sessions.get(&conn) {
            s.send(Request::ForeignKeys { tab: id, schema: schema.clone() });
        }
        self.diagrams.insert(id, ErTab { conn, schema, fks: None, pos: HashMap::new(), pan: egui::Vec2::ZERO, selected: None });
        id
    }

    /// Import connections from DBeaver. `file = None` looks in DBeaver's default workspace.
    pub fn import_dbeaver(&mut self, file: Option<PathBuf>) {
        let files = match file {
            Some(f) => vec![f],
            None => rbeaver_core::dbeaver::default_files(),
        };
        if files.is_empty() {
            self.toast = Some(("No DBeaver workspace found (looked for data-sources.json in DBeaverData).".into(), false));
            return;
        }
        let (mut added, mut skipped) = (0, 0);
        for f in files {
            let parsed = std::fs::read_to_string(&f).map_err(|e| e.to_string()).and_then(|j| rbeaver_core::dbeaver::import(&j));
            match parsed {
                Ok((conns, unknown)) => {
                    skipped += unknown.len();
                    for c in conns {
                        let dup = self
                            .connections
                            .iter()
                            .any(|x| x.name == c.name && x.engine == c.engine && x.host == c.host && x.path == c.path);
                        if !dup {
                            self.connections.push(c);
                            added += 1;
                        }
                    }
                }
                Err(e) => {
                    self.toast = Some((format!("{}: {e}", f.display()), false));
                    return;
                }
            }
        }
        self.save_connections();
        let extra = if skipped > 0 { format!(" · {skipped} skipped (engine not supported)") } else { String::new() };
        self.toast = Some((format!("Imported {added} connection{} from DBeaver{extra}", if added == 1 { "" } else { "s" }), true));
    }

    fn record_history(&mut self, conn: Option<&str>, sql: &str, ok: bool, summary: String) {
        let connection = conn.and_then(|c| self.connection(c)).map(|c| c.name.clone()).unwrap_or_default();
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        self.history.push(HistoryEntry { at, connection, sql: sql.to_string(), ok, summary });
    }

    pub fn cancel(&mut self, editor: u64) {
        if let Some(conn) = self.editors.get(&editor).and_then(|d| d.conn.clone())
            && let Some(s) = self.sessions.get(&conn)
        {
            s.cancel();
        }
    }

    pub fn refresh(&mut self, conn: &str) {
        if let Some(s) = self.sessions.get(conn) {
            s.send(Request::RefreshTree);
        }
    }

    /// Apply worker events. Returns true if anything changed.
    pub fn drain_events(&mut self) -> bool {
        let mut any = false;
        while let Ok(ev) = self.events_rx.try_recv() {
            any = true;
            match ev {
                Event::Connected { conn, version, tree, cancel } => {
                    if let Some(s) = self.sessions.get_mut(&conn) {
                        s.cancel = Some(cancel);
                    }
                    for name in tree.iter().filter(|n| n.name == "Tables").map(|n| format!("{conn}/{}", n.name)) {
                        self.expanded.insert(name);
                    }
                    self.conn_state.insert(conn.clone(), ConnState::Connected { version, tree });
                    if let Some(queue) = self.queued.remove(&conn) {
                        for (editor, statements) in queue {
                            if let Some(s) = self.sessions.get(&conn) {
                                s.send(Request::Execute { editor, statements, fetch_size: self.settings.fetch_size });
                            }
                        }
                    }
                }
                Event::ConnectFailed { conn, error } => {
                    self.sessions.remove(&conn);
                    for (editor, _) in self.queued.remove(&conn).unwrap_or_default() {
                        if let Some(d) = self.editors.get_mut(&editor) {
                            d.running = false;
                            d.error = Some(format!("Can't connect: {error}"));
                        }
                    }
                    self.toast = Some((format!("Connection failed: {error}"), false));
                    self.conn_state.insert(conn, ConnState::Failed(error));
                }
                Event::Tree { conn, tree } => match tree {
                    Ok(tree) => {
                        if let Some(ConnState::Connected { tree: t, .. }) = self.conn_state.get_mut(&conn) {
                            *t = tree;
                        }
                    }
                    Err(e) => self.toast = Some((format!("Refresh failed: {e}"), false)),
                },
                Event::Statement { editor, result } => {
                    let mut ddl = None;
                    let conn = self.editors.get(&editor).and_then(|d| d.conn.clone());
                    let (sql, ok, summary) = match &result {
                        Ok(r) => (r.sql.clone(), true, r.summary()),
                        Err((sql, e)) => (sql.clone(), false, e.to_string()),
                    };
                    self.record_history(conn.as_deref(), &sql, ok, summary.clone());
                    let source = match &result {
                        Ok(r) if r.is_query() => edit::table_source(&r.sql, self.tree_of(conn.as_deref().unwrap_or(""))),
                        _ => None,
                    };
                    if let Some(doc) = self.editors.get_mut(&editor) {
                        doc.log.push(LogEntry { time: now_hms(), sql, outcome: summary, ok });
                        match result {
                            Ok(r) => {
                                if !r.is_query() && looks_like_ddl(&r.sql) {
                                    ddl = doc.conn.clone();
                                }
                                if r.is_query() || doc.results.is_empty() {
                                    let sel = edit::parse_simple_select(&r.sql);
                                    let (filter, tail) = sel.map(|s| (s.filter, s.tail)).unwrap_or_default();
                                    doc.meta.push(ResultMeta { source, filter, tail, ..Default::default() });
                                    doc.results.push(r);
                                    doc.view = ResultView::Result(doc.results.len() - 1);
                                }
                            }
                            Err((_, e)) => {
                                doc.error =
                                    Some(if matches!(e, DriverError::Cancelled) { "Query cancelled.".into() } else { e.to_string() });
                                doc.view = ResultView::Log;
                            }
                        }
                    }
                    if let Some(conn) = ddl {
                        self.refresh(&conn);
                    }
                }
                Event::Finished { editor } => {
                    if let Some(p) = &self.paths
                        && let Err(e) = self.history.save(p)
                    {
                        log::warn!("history: {e}");
                    }
                    if let Some(doc) = self.editors.get_mut(&editor) {
                        doc.running = false;
                        if doc.error.is_none() && doc.results.iter().all(|r| !r.is_query()) && !doc.results.is_empty() {
                            doc.view = ResultView::Result(0);
                        }
                    }
                }
                Event::Crashed { conn, error } => {
                    self.sessions.remove(&conn);
                    self.tx.remove(&conn);
                    self.queued.remove(&conn);
                    let msg = format!("Connection crashed: {error}. Reconnect to continue; uncommitted changes were lost.");
                    for d in self.editors.values_mut().filter(|d| d.running && d.conn.as_deref() == Some(conn.as_str())) {
                        d.running = false;
                        d.error = Some(msg.clone());
                    }
                    self.toast = Some((msg, false));
                    self.conn_state.insert(conn, ConnState::Failed(error));
                }
                Event::Disconnected { conn } => {
                    if !self.sessions.contains_key(&conn) {
                        self.conn_state.remove(&conn);
                    }
                }
                Event::Applied { editor, idx, result } => {
                    let mut rerun = None;
                    if let Some(doc) = self.editors.get_mut(&editor) {
                        doc.running = false;
                        match result {
                            Ok(n) => {
                                self.toast = Some((format!("Saved {n} row change{}", if n == 1 { "" } else { "s" }), true));
                                rerun = doc.results.get(idx).map(|r| r.sql.clone());
                            }
                            Err(e) => doc.error = Some(format!("Save failed, nothing was changed: {e}")),
                        }
                    }
                    if let Some(sql) = rerun {
                        self.pending_rerun.push((editor, sql));
                    }
                }
                Event::TableInfo { tab, result } => {
                    if let Some(t) = self.tables.get_mut(&tab) {
                        t.info = Some(result);
                    }
                }
                Event::RoutineInfo { tab, result } => {
                    if let Some(r) = self.routines.get_mut(&tab) {
                        if let Ok(info) = &result {
                            r.original_sql = info.definition.clone();
                            r.sql = info.definition.clone();
                            r.set_cursor = Some(0);
                        }
                        r.info = Some(result);
                    }
                }
                Event::RoutineApplied { tab, conn, result } => {
                    let mut refresh = false;
                    if let Some(r) = self.routines.get_mut(&tab) {
                        r.saving = false;
                        match result {
                            Ok(()) => {
                                r.original_sql = r.sql.clone();
                                r.error = None;
                                self.toast = Some((format!("Saved {}", r.name), true));
                                refresh = true;
                            }
                            Err(e) => {
                                r.error = Some(format!("Save failed: {e}"));
                            }
                        }
                    }
                    if refresh {
                        self.refresh(&conn);
                    }
                }
                Event::ForeignKeys { tab, result } => {
                    if let Some(d) = self.diagrams.get_mut(&tab) {
                        d.fks = Some(result);
                    }
                }
                Event::Tx { conn, manual, pending } => {
                    self.tx.insert(conn, TxState { manual, pending });
                }
                Event::TxDone { committed, result } => {
                    self.toast = Some(match result {
                        Ok(()) => (if committed { "Transaction committed".into() } else { "Transaction rolled back".into() }, true),
                        Err(e) => (format!("{} failed: {e}", if committed { "Commit" } else { "Rollback" }), false),
                    });
                }
                Event::Toast { message, ok } => self.toast = Some((message, ok)),
            }
        }
        any
    }

    /// Create (once) and register the bundled demo SQLite database, then connect to it.
    pub fn open_demo(&mut self, ctx: &egui::Context, run: bool) {
        let Some(paths) = &self.paths else {
            self.toast = Some(("No data directory available for the demo database.".into(), false));
            return;
        };
        let path = paths.data_dir.join("demo-shop.sqlite");
        if !path.exists()
            && let Err(e) = rbeaver_drivers::demo::create(&path)
        {
            self.toast = Some((format!("Couldn't create the demo database: {e}"), false));
            return;
        }
        let id = match self.connections.iter().find(|c| c.engine == Engine::Sqlite && c.path == path.to_string_lossy()) {
            Some(c) => c.id.clone(),
            None => {
                let mut cfg = ConnectionConfig::new("demo-shop.sqlite", Engine::Sqlite);
                cfg.path = path.to_string_lossy().into_owned();
                let id = cfg.id.clone();
                self.add_connection(cfg);
                id
            }
        };
        self.connect(&id, ctx);
        self.actions.push(Action::OpenEditor { conn: Some(id), title: self.next_script_title(), sql: DEMO_SQL.into(), run });
    }
}

pub const DEMO_SQL: &str = "-- Top customers by revenue, last 30 days
SELECT o.customer_id,
       c.email,
       count(*)              AS orders,
       round(sum(o.total), 2) AS revenue
FROM   orders o
JOIN   customers c ON c.id = o.customer_id
WHERE  o.status <> 'cancelled'
GROUP  BY o.customer_id, c.email
ORDER  BY revenue DESC
LIMIT  200;

SELECT * FROM orders o WHERE o.created_at >= '2026-11-01' ORDER BY o.id;
";

fn looks_like_ddl(sql: &str) -> bool {
    matches!(sql::leading_keyword(sql).as_str(), "CREATE" | "DROP" | "ALTER")
}

fn now_hms() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    format!("{:02}:{:02}:{:02}", secs / 3600 % 24, secs / 60 % 60, secs % 60)
}
