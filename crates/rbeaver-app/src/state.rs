//! Application state that is independent of the dock layout.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

use rbeaver_core::complete::Suggestion;
use rbeaver_core::config::{self, Paths, Settings};
use rbeaver_core::ddl;
use rbeaver_core::edit::{self, ChangeSet, TableSource};
use rbeaver_core::guard;
use rbeaver_core::history::{History, HistoryEntry};
use rbeaver_core::mask;
use rbeaver_core::plan::{self, PlanNode};
use rbeaver_core::scripts::ScriptStore;
use rbeaver_core::sql;
use rbeaver_core::{
    ConnectionConfig, ConnectionType, DriverError, Engine, ForeignKey, HostKeyPrompt, ObjectNode, QueryResult, RoutineInfo, SshQuestion,
    TableInfo,
};
use rbeaver_ui::Theme;
use rbeaver_ui::grid::GridState;

use crate::federate;
use crate::secrets::{self, Keychain, Memory, SecretStore};
use crate::update;
use crate::worker::{self, Event, Request, Session};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tab {
    /// "Connections" view (DBeaver's Database Navigator).
    Navigator,
    /// "Projects" view, tabbed with Connections.
    Projects,
    /// "Files" view under the navigator (Bookmarks / Dashboards / Diagrams / Scripts).
    Files,
    /// "AI Chat" view on the right.
    AiChat,
    Editor(u64),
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
    /// The execution plan, if the result is one.
    pub plan: Option<PlanNode>,
    /// Text of the results filter box (DBeaver's: starts empty, ANDed with the query's own WHERE).
    pub filter: String,
    /// The query's own WHERE condition, kept so filters are added on top of it.
    pub base_where: String,
    /// Trailing `ORDER BY` / `LIMIT` clause preserved when applying a filter.
    pub tail: String,
    pub show_script: bool,
    /// When the rows were fetched (unix seconds), for DBeaver's "… fetched - 0.005s, on <date> at <time>".
    pub fetched_at: u64,
    /// The query may be run again to fetch further rows.
    pub pageable: bool,
    /// Fetching the next page failed: don't retry on every frame, only when the user asks.
    pub page_failed: bool,
}

/// How the current result is shown: DBeaver's vertical Grid / Text / Record tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Presentation {
    #[default]
    Grid,
    Text,
    Record,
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
    /// The `.sql` file behind this editor (DBeaver scripts); `None` for ad-hoc editors like "Read data".
    pub script: Option<PathBuf>,
    /// File content as last saved, to show DBeaver's dirty dot.
    pub saved: String,
    pub presentation: Presentation,
    /// DBeaver's Value panel at the right of the results.
    pub value_panel: bool,
    /// The user opened the Value panel although the results are too narrow to show it by default.
    pub value_panel_forced: bool,
    /// (base WHERE, filter) of a filter re-run in flight, restored onto the result it produces.
    pub pending_filter: Option<(String, String)>,
}

impl EditorDoc {
    pub fn cursor(&self) -> usize {
        self.selection.end
    }

    pub fn is_dirty(&self) -> bool {
        self.script.is_some() && self.sql != self.saved
    }

    /// Changed rows that aren't in the database yet.
    fn has_row_changes(&self) -> bool {
        self.meta.iter().any(|m| !m.changes.is_empty())
    }

    /// The title of a result's tab.
    pub fn result_name(&self, i: usize) -> String {
        let query = self.results.get(i).is_some_and(|r| r.is_query());
        let meta = self.meta.get(i);
        let kind = match meta.and_then(|m| m.source.as_ref()) {
            Some(src) if query => src.table.as_str(),
            _ if meta.is_some_and(|m| m.plan.is_some()) => "Execution plan -",
            _ if query => "Results",
            _ => "Statistics",
        };
        format!("{kind} {}", i + 1)
    }

    /// Close a result; the one on screen stays there, or its neighbour takes its place.
    fn close_result(&mut self, i: usize) {
        if self.running || i >= self.results.len() {
            return;
        }
        self.results.remove(i);
        self.meta.remove(i);
        if let ResultView::Result(shown) = self.view {
            if shown == i {
                self.grid = GridState::default();
            }
            let shown = if shown > i { shown - 1 } else { shown };
            self.view = ResultView::Result(shown.min(self.results.len().saturating_sub(1)));
        }
    }
}

/// What is about to be closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closing {
    Tab(Tab),
    /// A result of an editor.
    Result(u64, usize),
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

/// How many rows a dangerous statement would hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowEstimate {
    Pending,
    Unknown,
    Rows(u64),
}

/// Statements waiting for the user's confirmation, and why.
#[derive(Debug, Clone)]
pub struct DangerQuestion {
    pub id: u64,
    pub editor: u64,
    pub conn: String,
    pub statements: Vec<String>,
    pub items: Vec<(guard::Danger, RowEstimate)>,
}

/// Things that change the dock layout; applied after the dock is drawn.
pub enum Action {
    OpenEditor {
        conn: Option<String>,
        title: String,
        sql: String,
        run: bool,
    },
    /// Open a script file (Files ▸ Scripts, or a new script just created on disk).
    OpenScript {
        conn: Option<String>,
        path: PathBuf,
        run: bool,
    },
    OpenTable {
        conn: String,
        schema: Option<String>,
        table: String,
    },
    OpenRoutine {
        conn: String,
        schema: Option<String>,
        name: String,
    },
    OpenEr {
        conn: String,
        schema: Option<String>,
    },
    /// Close a tab, asking first if that loses changes.
    CloseTab(Tab),
    /// Close it whatever it holds.
    Close(Closing),
    /// Bring up the AI Chat view, ready to type.
    ShowAi,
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
    ForeignKeys,
    Indexes,
    References,
    Ddl,
}

/// The pages of the table editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TablePage {
    #[default]
    Properties,
    Data,
    Diagram,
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
    pub page: TablePage,
    pub view: TableView,
    pub info: Option<Result<TableInfo, String>>,
    /// Name of the selected column or foreign key.
    pub selected: Option<String>,
    /// The editor that holds the rows of the "Data" page; it has no tab of its own.
    pub data: Option<u64>,
}

#[derive(Default)]
pub struct ErTab {
    pub conn: String,
    pub schema: Option<String>,
    pub fks: Option<Result<Vec<ForeignKey>, String>>,
    /// Top-left corner of each table box, in diagram space.
    pub pos: HashMap<String, egui::Pos2>,
    pub pan: egui::Vec2,
    /// 1.0 = 100 %.
    pub zoom: f32,
    pub selected: Option<String>,
    /// Changes made in the diagram that aren't in the database yet.
    pub edits: Vec<ddl::Change>,
    /// Where the background was right-clicked, in diagram space: a new table goes there.
    pub new_at: egui::Pos2,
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
    /// Connection of the tab in front, whatever its kind: what the main toolbar, commit and rollback are about.
    pub active_conn: Option<String>,
    /// The tab in front.
    pub front: Option<Tab>,
    pub next_id: u64,
    pub events_tx: Sender<Event>,
    pub events_rx: Receiver<Event>,
    /// Executions waiting for their connection to open.
    pub queued: HashMap<String, Vec<(u64, Vec<String>)>>,
    /// Connections waiting for the user to confirm their SSH server's key.
    pub host_keys: Vec<(String, HostKeyPrompt)>,
    /// Connections whose SSH server asks for something, such as a one-time code, and what is typed so far.
    pub ssh_questions: Vec<(String, SshQuestion, String)>,
    /// Answers given while a connection is being made (see `SshConfig::answers`).
    pub ssh_answers: HashMap<String, Vec<(String, String)>>,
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
    /// Bring this already-open editor to the front (Files ▸ Scripts on an open script).
    pub focus_editor: Option<u64>,
    /// Schema names per connection for semantic SQL colours, keyed by the tree they were built from.
    semantics: HashMap<String, (usize, std::sync::Arc<rbeaver_ui::highlight::Semantics>)>,
    pub splash_started: Option<f64>,
    /// Frames since the splash window started turning into the main window.
    pub splash_closing: Option<u32>,
    pub logo_small: Option<egui::TextureHandle>,
    pub show_splash: bool,
    /// A newer release than this one, and what is being done about it.
    pub update: Option<crate::update::Release>,
    pub update_status: crate::update::Status,
    pub update_source: crate::update::Source,
    pub ai: crate::ai::Assistant,
    /// "Find Actions", while it is open.
    pub palette: Option<crate::palette::Palette>,
    /// Close the window: the new version is taking over.
    pub quit: bool,
}

impl AppState {
    /// The user's real config and the OS keychain.
    pub fn load() -> Self {
        let mut s = Self::with_paths(Paths::platform().ok(), Box::new(Keychain));
        // connections saved by Rowcraft may still point into its (moved) data folder
        if let (Some(old), Some(p)) = (Paths::legacy_data_dir(), s.paths.clone())
            && config::rebase_moved_paths(&mut s.connections, &old, &p.data_dir)
        {
            s.save_connections();
        }
        s.load_team();
        s
    }

    /// Everything under `dir`, passwords in memory, no splash (tests, portable mode).
    pub fn rooted(dir: &std::path::Path) -> Self {
        let mut s = Self::with_paths(Some(Paths::rooted(dir)), Box::<Memory>::default());
        s.show_splash = false;
        s.load_team();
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
            active_conn: None,
            front: None,
            next_id: 1,
            events_tx,
            events_rx,
            queued: HashMap::new(),
            host_keys: Vec::new(),
            ssh_questions: Vec::new(),
            ssh_answers: HashMap::new(),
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
            focus_editor: None,
            semantics: HashMap::new(),
            splash_started: None,
            splash_closing: None,
            logo_small: None,
            update: None,
            update_status: Default::default(),
            update_source: Default::default(),
            ai: Default::default(),
            palette: None,
            quit: false,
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

    /// Look for a new release: when the user asks, else once a day.
    pub fn check_for_updates(&mut self, manual: bool, ctx: &egui::Context) {
        let now = unix_now();
        let due = self.settings.check_updates && now.saturating_sub(self.settings.last_update_check) >= update::CHECK_EVERY;
        if !(manual || due) || matches!(self.update_status, update::Status::Checking | update::Status::Downloading(..)) {
            return;
        }
        self.settings.last_update_check = now;
        self.save_settings();
        self.update_status = update::Status::Checking;
        update::check(self.update_source.clone(), manual, self.events_tx.clone(), ctx.clone());
    }

    fn update_checked(&mut self, manual: bool, result: Result<Option<update::Release>, String>) {
        self.update_status = update::Status::Idle;
        match result {
            Ok(Some(r)) if update::is_newer(&r.version, update::VERSION) && !r.suits(&update::Method::detect()) => {
                if manual {
                    self.toast = Some((format!("RBeaver {} is out, but its download for this system isn't there yet.", r.version), true));
                }
            }
            Ok(Some(r)) if update::is_newer(&r.version, update::VERSION) => {
                if manual {
                    self.dialog = Some(crate::dialogs::Dialog::Update);
                } else if r.version == self.settings.skipped_version {
                    return;
                } else {
                    self.toast =
                        Some((format!("RBeaver {} is available. Click Update in the toolbar to see what's new.", r.version), true));
                }
                self.update = Some(r);
            }
            Ok(_) if manual => self.toast = Some((format!("RBeaver {} is up to date.", update::VERSION), true)),
            Err(e) if manual => self.toast = Some((format!("Couldn't check for updates: {e}"), false)),
            Err(e) => log::warn!("update check: {e}"),
            Ok(_) => {}
        }
    }

    /// Replace this copy with the new release, or show its download page when that isn't possible.
    pub fn install_update(&mut self, ctx: &egui::Context) {
        let Some(release) = self.update.clone() else { return };
        let method = update::Method::detect();
        let dir = self.paths.as_ref().map(|p| p.data_dir.join("updates")).filter(|_| method != update::Method::Page);
        let Some(dir) = dir else { return update::open_page(ctx, &self.update_source.page) };
        self.update_status = update::Status::Downloading(0, 0);
        update::fetch(self.update_source.clone(), release, method, dir, self.events_tx.clone(), ctx.clone());
    }

    pub fn skip_update(&mut self) {
        if let Some(r) = self.update.take() {
            self.settings.skipped_version = r.version;
            self.save_settings();
        }
    }

    /// Hide or show sensitive columns again after the setting or a connection's type changed.
    pub fn refresh_masks(&mut self) {
        let Self { editors, connections, settings, .. } = self;
        for doc in editors.values_mut() {
            for r in &mut doc.results {
                let hide = settings.mask_sensitive.applies_to(data_kind(connections, doc.conn.as_deref(), &r.sql));
                r.masked = if hide { mask::sensitive_columns(r) } else { Vec::new() };
            }
            doc.grid.editing = None;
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
        self.fill_ssh_password(&mut cfg);
        cfg.ssh.answers = self.ssh_answers.get(id).cloned().unwrap_or_default();
        self.conn_state.insert(id.to_string(), ConnState::Connecting);
        self.expanded.insert(id.to_string());
        let manual = self.tx.get(id).is_some_and(|t| t.manual);
        let session = worker::spawn(cfg, manual, self.events_tx.clone(), ctx.clone());
        self.sessions.insert(id.to_string(), session);
    }

    /// Take the saved SSH passwords and passphrases from the secret store, unless they were typed.
    pub fn fill_ssh_password(&self, cfg: &mut ConnectionConfig) {
        if cfg.ssh.enabled {
            for (key, server) in secrets::ssh_secrets(cfg) {
                if server.save && server.password.is_empty() {
                    *server.password = self.secrets.get(&key).unwrap_or_default();
                }
            }
        }
    }

    /// The user's answer to the oldest question of an SSH server (`None` = cancelled): connect again with it.
    pub fn answer_ssh_question(&mut self, answer: Option<String>, ctx: &egui::Context) {
        if self.ssh_questions.is_empty() {
            return;
        }
        let (conn, q, _) = self.ssh_questions.remove(0);
        let Some(text) = answer else {
            self.ssh_answers.remove(&conn);
            return self.connect_failed(conn, q.to_string());
        };
        let answers = self.ssh_answers.entry(conn.clone()).or_default();
        answers.retain(|(key, _)| *key != q.key());
        answers.push((q.key(), text));
        self.connect(&conn, ctx);
    }

    pub fn disconnect(&mut self, id: &str) {
        if let Some(s) = self.sessions.remove(id) {
            s.cancel();
        }
        self.conn_state.remove(id);
        self.queued.remove(id);
        self.host_keys.retain(|(conn, _)| conn != id);
        self.ssh_questions.retain(|(conn, ..)| conn != id);
        self.ssh_answers.remove(id);
        if let Some(t) = self.tx.get_mut(id) {
            t.pending = 0;
        }
        for doc in self.editors.values_mut() {
            if doc.conn.as_deref() == Some(id) {
                doc.running = false;
            }
        }
    }

    fn connect_failed(&mut self, conn: String, error: String) {
        for (editor, _) in self.queued.remove(&conn).unwrap_or_default() {
            if let Some(d) = self.editors.get_mut(&editor) {
                d.running = false;
                d.error = Some(format!("Can't connect: {error}"));
            }
        }
        self.toast = Some((format!("Connection failed: {error}"), false));
        self.conn_state.insert(conn, ConnState::Failed(error));
    }

    /// The user's answer to the oldest unknown SSH host key: remember the key and connect again, or give up.
    pub fn answer_host_key(&mut self, trust: bool, ctx: &egui::Context) {
        if self.host_keys.is_empty() {
            return;
        }
        let (conn, key) = self.host_keys.remove(0);
        if !trust {
            return self.connect_failed(conn, key.to_string());
        }
        match rbeaver_drivers::trust_host_key(&key) {
            Ok(()) => self.connect(&conn, ctx),
            Err(e) => self.connect_failed(conn, format!("SSH tunnel: {e}")),
        }
    }

    pub fn add_connection(&mut self, mut cfg: ConnectionConfig) {
        // a changed team connection becomes the user's own
        cfg.team = false;
        if !cfg.password.is_empty()
            && let Err(e) = self.secrets.set(&cfg.id, &cfg.password)
        {
            self.toast = Some((format!("Password not saved to the keychain ({e}); it is kept for this session only."), false));
        }
        cfg.ssh.answers.clear();
        let mut kept = Vec::new();
        for (key, server) in secrets::ssh_secrets(&mut cfg) {
            if !server.save {
                self.secrets.delete(&key);
            } else if !server.password.is_empty()
                && let Err(e) = self.secrets.set(&key, server.password)
            {
                self.toast = Some((format!("SSH password not saved to the keychain ({e}); it is kept for this session only."), false));
            }
            kept.push(key);
        }
        // the passwords of jump servers that were removed
        if let Some(mut old) = self.connection(&cfg.id).cloned() {
            for (key, _) in secrets::ssh_secrets(&mut old) {
                if !kept.contains(&key) {
                    self.secrets.delete(&key);
                }
            }
        }
        if let Some(existing) = self.connections.iter_mut().find(|c| c.id == cfg.id) {
            *existing = cfg;
        } else {
            self.connections.push(cfg);
        }
        self.save_connections();
        self.refresh_masks();
    }

    /// Read the team's connections again. A connection the user has changed is their own and hides the team's version.
    pub fn load_team(&mut self) {
        let file = self.settings.team_file.trim().to_string();
        let team = if file.is_empty() {
            Vec::new()
        } else {
            config::load_team(std::path::Path::new(&file)).unwrap_or_else(|e| {
                self.toast = Some((format!("Couldn't read the team's connections: {e}"), false));
                Vec::new()
            })
        };
        let gone: Vec<String> =
            self.connections.iter().filter(|c| c.team && !team.iter().any(|t| t.id == c.id)).map(|c| c.id.clone()).collect();
        for id in &gone {
            self.disconnect(id);
        }
        self.connections.retain(|c| !c.team);
        for c in team {
            if self.connection(&c.id).is_none() {
                self.connections.push(c);
            }
        }
    }

    pub fn share_with_team(&mut self, id: &str) {
        let Some(c) = self.connection(id) else { return };
        let name = c.name.clone();
        self.toast = Some(match config::share_with_team(std::path::Path::new(self.settings.team_file.trim()), c) {
            Ok(()) => (format!("Added {name} to the team's file, without user name and password"), true),
            Err(e) => (format!("Couldn't write the team's file: {e}"), false),
        });
    }

    pub fn delete_connection(&mut self, id: &str) {
        if self.connection(id).is_some_and(|c| c.team) {
            self.toast = Some(("This connection comes from the team's file; remove it there.".into(), false));
            return;
        }
        self.disconnect(id);
        self.secrets.delete(id);
        if let Some(mut old) = self.connection(id).cloned() {
            for (key, _) in secrets::ssh_secrets(&mut old) {
                self.secrets.delete(&key);
            }
        }
        self.connections.retain(|c| c.id != id);
        for doc in self.editors.values_mut() {
            if doc.conn.as_deref() == Some(id) {
                doc.conn = None;
            }
        }
        self.save_connections();
        // the team's version of a connection the user had changed
        self.load_team();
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
                script: None,
                saved: String::new(),
                presentation: Presentation::Grid,
                value_panel: true,
                value_panel_forced: false,
                pending_filter: None,
            },
        );
        self.active_editor = Some(id);
        id
    }

    pub fn scripts(&self) -> Option<ScriptStore> {
        self.paths.as_ref().map(ScriptStore::new)
    }

    /// Create the next `Script-n.sql` (DBeaver's naming) on disk and open it. Without a data directory the
    /// script is an unsaved editor.
    pub fn new_script(&mut self, conn: Option<String>, sql: &str, run: bool) {
        match self.scripts().map(|st| st.create(sql, conn.as_deref())) {
            Some(Ok(f)) => self.actions.push(Action::OpenScript { conn, path: f.path, run }),
            other => {
                if let Some(Err(e)) = other {
                    self.toast = Some((format!("Couldn't create the script file: {e}"), false));
                }
                self.actions.push(Action::OpenEditor { conn, title: "Script".into(), sql: sql.into(), run });
            }
        }
    }

    /// Open a script file in a new editor; returns its id.
    pub fn open_script_file(&mut self, conn: Option<String>, path: &std::path::Path) -> Option<u64> {
        let sql = match std::fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) => {
                self.toast = Some((format!("Couldn't open {}: {e}", path.display()), false));
                return None;
            }
        };
        let conn = conn.or_else(|| self.scripts().and_then(|st| st.connection_of(path))).filter(|c| self.connection(c).is_some());
        let title = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Script".into());
        let id = self.new_editor(conn, title, sql.clone());
        if let Some(d) = self.editors.get_mut(&id) {
            d.script = Some(path.to_path_buf());
            d.saved = sql;
        }
        Some(id)
    }

    /// Ctrl+S: write the script to its file (and remember its connection).
    pub fn save_script(&mut self, id: u64) {
        let store = self.scripts();
        let Some(doc) = self.editors.get_mut(&id) else { return };
        let Some(path) = doc.script.clone() else { return };
        match rbeaver_core::scripts::save(&path, &doc.sql) {
            Ok(()) => {
                doc.saved = doc.sql.clone();
                if let Some(st) = store {
                    let _ = st.set_connection(&path, doc.conn.as_deref());
                }
            }
            Err(e) => self.toast = Some((format!("Couldn't save {}: {e}", path.display()), false)),
        }
    }

    /// Save every modified script (on exit, like DBeaver's auto-save).
    pub fn save_all_scripts(&mut self) {
        let dirty: Vec<u64> = self.editors.iter().filter(|(_, d)| d.is_dirty()).map(|(id, _)| *id).collect();
        for id in dirty {
            self.save_script(id);
        }
    }

    /// Table / column names of `conn` for DBeaver's semantic SQL colours (rebuilt when its tree changes).
    pub fn semantics(&mut self, conn: &str) -> Option<std::sync::Arc<rbeaver_ui::highlight::Semantics>> {
        let tree = match self.conn_state.get(conn) {
            Some(ConnState::Connected { tree, .. }) => tree,
            _ => return None,
        };
        let key = tree.as_ptr() as usize ^ tree.len();
        if let Some((k, sem)) = self.semantics.get(conn)
            && *k == key
        {
            return Some(sem.clone());
        }
        let sem = std::sync::Arc::new(rbeaver_ui::highlight::Semantics::from_catalog(&rbeaver_core::complete::Catalog::from_tree(tree)));
        self.semantics.insert(conn.to_string(), (key, sem.clone()));
        Some(sem)
    }

    /// File ▸ Open File… / SQL Editor ▸ Open SQL script (F3): pick a .sql file and open it.
    pub fn open_file_dialog(&mut self) {
        let mut dlg = rfd::FileDialog::new().add_filter("SQL scripts", &["sql"]).add_filter("All files", &["*"]);
        if let Some(dir) = self.scripts().map(|st| st.dir().to_path_buf()).filter(|d| d.is_dir()) {
            dlg = dlg.set_directory(dir);
        }
        if let Some(path) = dlg.pick_file() {
            self.actions.push(Action::OpenScript { conn: None, path, run: false });
        }
    }

    /// Help ▸ Clear History…
    pub fn clear_history(&mut self) {
        self.history.entries.clear();
        if let Some(p) = &self.paths {
            let _ = self.history.save(p);
        }
    }

    /// Open a fresh script on the active (or first) connection — Ctrl+].
    pub fn open_new_script(&mut self) {
        let conn = self
            .active_editor
            .and_then(|id| self.editors.get(&id))
            .and_then(|d| d.conn.clone())
            .or_else(|| self.nav_selected.as_ref().and_then(|s| s.split('/').next().map(str::to_owned)))
            .or_else(|| self.connections.first().map(|c| c.id.clone()));
        self.new_script(conn, "", false);
    }

    /// The selection, else the statement under the caret.
    pub fn current_sql(&self, editor: u64) -> Option<String> {
        let doc = self.editors.get(&editor)?;
        let (a, b) = (doc.selection.start.min(doc.selection.end), doc.selection.start.max(doc.selection.end));
        let engine = doc.conn.as_deref().map_or(Engine::Sqlite, |c| self.engine_of(c));
        let selected = doc.sql.get(a..b).map(str::trim).filter(|q| !q.is_empty());
        let sql = selected.or_else(|| sql::statement_at_for(&doc.sql, doc.cursor(), engine).map(|r| doc.sql[r].trim()))?;
        (!sql.is_empty()).then(|| sql.to_string())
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
        let engine = self.connections.iter().find(|c| c.id == conn).map(|c| c.engine).unwrap_or(Engine::Sqlite);
        let selected = (!doc.selection.is_empty()).then(|| {
            let (a, b) = (doc.selection.start.min(doc.selection.end), doc.selection.start.max(doc.selection.end));
            doc.sql.get(a..b).unwrap_or("").to_string()
        });
        let mut statements: Vec<String> = match (mode, selected) {
            (ExecMode::Script, _) => sql::split_statements_for(&doc.sql, engine).into_iter().map(|r| doc.sql[r].to_string()).collect(),
            (_, Some(sel)) if !sel.trim().is_empty() => vec![sel.trim().trim_end_matches(';').to_string()],
            _ => sql::statement_at_for(&doc.sql, doc.cursor(), engine).map(|r| vec![doc.sql[r].to_string()]).unwrap_or_default(),
        };
        if statements.is_empty() {
            doc.error = Some("Nothing to execute here.".into());
            return;
        }
        if mode == ExecMode::Explain {
            statements.truncate(1);
            let prefix = match engine {
                Engine::Sqlite => "EXPLAIN QUERY PLAN ",
                Engine::Oracle => "EXPLAIN PLAN FOR ",
                // the only form with costs and nesting; MariaDB doesn't have it
                Engine::MySql => "EXPLAIN FORMAT=TREE ",
                Engine::DuckDb => "EXPLAIN (FORMAT JSON) ",
                _ => "EXPLAIN ",
            };
            statements[0].insert_str(0, prefix);
            if engine == Engine::Oracle {
                // EXPLAIN only stores the plan; this shows it
                statements.push("SELECT PLAN_TABLE_OUTPUT FROM TABLE(DBMS_XPLAN.DISPLAY())".into());
            }
        }
        let prod = self.connection(&conn).is_some_and(|c| c.conn_type == ConnectionType::Prod);
        if self.settings.confirm_dangerous || prod {
            let dangers: Vec<_> = statements.iter().flat_map(|q| guard::dangers(q, engine)).collect();
            if !dangers.is_empty() {
                return self.ask_dangerous(editor, conn, statements, dangers);
            }
        }
        self.run_statements(editor, statements, ctx);
    }

    /// Hold `statements` back until the user confirms them, and look up how many rows they would hit.
    fn ask_dangerous(&mut self, editor: u64, conn: String, statements: Vec<String>, dangers: Vec<guard::Danger>) {
        let engine = self.engine_of(&conn);
        let id = self.next_id;
        self.next_id += 1;
        let session = self.sessions.get(&conn).filter(|_| self.is_connected(&conn));
        let items = dangers
            .into_iter()
            .enumerate()
            .map(|(i, danger)| {
                let query = guard::row_estimate_query(&danger, engine);
                let rows = match (query, session) {
                    (Some(sql), Some(s)) => {
                        s.send(Request::EstimateRows { id, danger: i, sql });
                        RowEstimate::Pending
                    }
                    _ => RowEstimate::Unknown,
                };
                (danger, rows)
            })
            .collect();
        self.dialog = Some(crate::dialogs::Dialog::ConfirmDangerous(DangerQuestion { id, editor, conn, statements, items }));
    }

    /// Close something, asking first if that loses changes which aren't in the database yet.
    pub fn ask_close(&mut self, what: Closing) {
        let rows = |id: &u64| self.editors.get(id).is_some_and(|d| d.has_row_changes());
        let loses = match &what {
            Closing::Tab(Tab::Editor(id)) => rows(id),
            Closing::Tab(Tab::Table(id)) => self.tables.get(id).and_then(|t| t.data.as_ref()).is_some_and(rows),
            Closing::Tab(Tab::Er(id)) => self.diagrams.get(id).is_some_and(|d| !d.edits.is_empty()),
            Closing::Tab(_) => false,
            Closing::Result(id, i) => self.editors.get(id).and_then(|d| d.meta.get(*i)).is_some_and(|m| !m.changes.is_empty()),
        };
        if loses {
            self.dialog = Some(crate::dialogs::Dialog::ConfirmClose(what));
        } else {
            self.actions.push(Action::Close(what));
        }
    }

    pub fn close_result(&mut self, editor: u64, i: usize) {
        if let Some(doc) = self.editors.get_mut(&editor) {
            doc.close_result(i);
        }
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
            let others = self.others_in(&conn, &statements);
            s.send(Request::Execute { editor, statements, fetch_size: fetch, others });
        } else {
            self.queued.entry(conn.clone()).or_default().push((editor, statements));
            self.connect(&conn, ctx);
        }
    }

    /// The other connections that `statements` name, ready to connect; only DuckDB can read from them.
    fn others_in(&self, conn: &str, statements: &[String]) -> Vec<ConnectionConfig> {
        if self.engine_of(conn) != Engine::DuckDb {
            return Vec::new();
        }
        let candidates: Vec<ConnectionConfig> = self.connections.iter().filter(|c| c.id != conn).cloned().collect();
        let mut used = federate::named_in(&statements.join(";\n"), &candidates).into_iter().cloned().collect::<Vec<_>>();
        for c in &mut used {
            if c.password.is_empty() && !c.engine.is_file_based() {
                c.password = self.secrets.get(&c.id).unwrap_or_default();
            }
            self.fill_ssh_password(c);
        }
        used
    }

    /// Fetch the next page of a result (`all`: every remaining row) by running its query again, as DBeaver does.
    pub fn fetch_more(&mut self, editor: u64, idx: usize, all: bool) {
        let fetch_size = if all { usize::MAX } else { self.settings.fetch_size };
        let Some(doc) = self.editors.get_mut(&editor) else { return };
        let (Some(conn), Some(r), Some(m)) = (&doc.conn, doc.results.get(idx), doc.meta.get_mut(idx)) else { return };
        let Some(session) = self.sessions.get(conn) else { return };
        if doc.running || !r.truncated || !m.pageable || !matches!(self.conn_state.get(conn), Some(ConnState::Connected { .. })) {
            return;
        }
        m.page_failed = false;
        doc.running = true;
        session.send(Request::FetchMore { editor, idx, sql: r.sql.clone(), skip: r.rows.len(), fetch_size });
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
    /// Re-run a single-table result with the filter box ANDed onto the query's own WHERE, like DBeaver. The
    /// script itself is left alone.
    pub fn apply_filter(&mut self, editor: u64, idx: usize, ctx: &egui::Context) {
        let Some(doc) = self.editors.get(&editor) else { return };
        let Some(meta) = doc.meta.get(idx) else { return };
        let Some(source) = &meta.source else { return };
        let engine = self.engine_of(doc.conn.as_deref().unwrap_or(""));
        let base = meta.base_where.trim().to_string();
        let filter = meta.filter.trim().trim_end_matches(';').trim().to_string();
        let mut sql = format!("SELECT * FROM {}", source.qualified(engine));
        if let Some(alias) = &source.alias {
            sql.push_str(&format!(" {}", engine.quote_ident(alias)));
        }
        match (base.is_empty(), filter.is_empty()) {
            (true, true) => {}
            (false, true) => sql.push_str(&format!(" WHERE {base}")),
            (true, false) => sql.push_str(&format!(" WHERE {filter}")),
            (false, false) => sql.push_str(&format!(" WHERE ({base}) AND ({filter})")),
        }
        if !meta.tail.is_empty() {
            sql.push_str(&format!(" {}", meta.tail));
        }
        if let Some(doc) = self.editors.get_mut(&editor) {
            doc.pending_filter = Some((base, filter));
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

    /// Keep `active_editor` and `active_conn` in step with the tab in front.
    pub fn follow_tab(&mut self, tab: Option<Tab>, open: &[Tab]) {
        self.front = tab;
        match tab {
            Some(Tab::Editor(id)) => self.active_editor = Some(id),
            // the rows of a table are run, saved and exported like those of a script
            Some(Tab::Table(id)) if self.tables.get(&id).is_some_and(|t| t.page == TablePage::Data) => {
                self.active_editor = self.tables[&id].data;
            }
            _ => {
                if self.active_editor.is_some_and(|id| !open.contains(&Tab::Editor(id))) {
                    self.active_editor = None;
                }
            }
        }
        self.active_conn = match tab {
            Some(Tab::Table(id)) => self.tables.get(&id).map(|t| t.conn.clone()),
            Some(Tab::Er(id)) => self.diagrams.get(&id).map(|d| d.conn.clone()),
            Some(Tab::Routine(id)) => self.routines.get(&id).map(|r| r.conn.clone()),
            _ => self.active_editor.and_then(|id| self.editors.get(&id)).and_then(|d| d.conn.clone()),
        };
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
        self.tables.insert(
            id,
            TableTab {
                conn,
                schema,
                table,
                page: TablePage::default(),
                view: TableView::default(),
                info: None,
                selected: None,
                data: None,
            },
        );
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
        let transactional = matches!(engine, Engine::Sqlite | Engine::Postgres | Engine::SqlServer);
        let statements = match engine {
            // SQLite trigger bodies contain internal `;` inside BEGIN … END; never split them.
            Engine::Sqlite if kind == "trigger" && leading == "CREATE" => {
                vec![format!("DROP TRIGGER IF EXISTS {}", engine.quote_ident(&r.name)), edited.to_string()]
            }
            Engine::Sqlite => vec![edited.to_string()],
            Engine::Oracle => sql::split_statements_for(edited, engine).into_iter().map(|rg| edited[rg].to_string()).collect(),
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
                let parts: Vec<String> = sql::split_statements_for(edited, engine).into_iter().map(|rg| edited[rg].to_string()).collect();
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
        let tab = ErTab {
            conn,
            schema,
            fks: None,
            pos: HashMap::new(),
            pan: egui::Vec2::ZERO,
            zoom: 1.0,
            selected: None,
            edits: Vec::new(),
            new_at: egui::Pos2::ZERO,
        };
        self.diagrams.insert(id, tab);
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
                    self.ssh_answers.remove(&conn);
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
                                let others = self.others_in(&conn, &statements);
                                s.send(Request::Execute { editor, statements, fetch_size: self.settings.fetch_size, others });
                            }
                        }
                    }
                }
                Event::ConnectFailed { conn, error } => {
                    self.sessions.remove(&conn);
                    match error {
                        // queued statements wait for the answer
                        DriverError::HostKey(key) => self.host_keys.push((conn, *key)),
                        DriverError::SshQuestion(q) => self.ssh_questions.push((conn, *q, String::new())),
                        e => {
                            self.ssh_answers.remove(&conn);
                            self.connect_failed(conn, e.to_string());
                        }
                    }
                }
                Event::Tree { conn, tree } => match tree {
                    Ok(tree) => {
                        if let Some(ConnState::Connected { tree: t, .. }) = self.conn_state.get_mut(&conn) {
                            *t = tree;
                        }
                        if let Some(session) = self.sessions.get(&conn) {
                            for (tab, d) in self.diagrams.iter().filter(|(_, d)| d.conn == conn) {
                                session.send(Request::ForeignKeys { tab: *tab, schema: d.schema.clone() });
                            }
                            for (tab, d) in self.tables.iter().filter(|(_, d)| d.conn == conn) {
                                session.send(Request::TableInfo { tab: *tab, schema: d.schema.clone(), table: d.table.clone() });
                            }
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
                    let hide = self.settings.mask_sensitive.applies_to(data_kind(&self.connections, conn.as_deref(), &sql));
                    if let Some(doc) = self.editors.get_mut(&editor) {
                        doc.log.push(LogEntry { time: now_hms(), sql, outcome: summary, ok });
                        match result {
                            Ok(mut r) => {
                                if hide {
                                    r.masked = mask::sensitive_columns(&r);
                                }
                                if !r.is_query() && looks_like_ddl(&r.sql) {
                                    ddl = doc.conn.clone();
                                }
                                if r.is_query() || doc.results.is_empty() {
                                    let sel = edit::parse_simple_select(&r.sql);
                                    let (parsed_where, tail) = sel.map(|s| (s.filter, s.tail)).unwrap_or_default();
                                    let (base_where, filter) = doc.pending_filter.take().unwrap_or((parsed_where, String::new()));
                                    let fetched_at = std::time::SystemTime::now()
                                        .duration_since(std::time::UNIX_EPOCH)
                                        .map(|d| d.as_secs())
                                        .unwrap_or(0);
                                    let pageable = r.truncated && sql::can_run_again(&r.sql);
                                    doc.meta.push(ResultMeta {
                                        source,
                                        plan: plan::parse(&r),
                                        filter,
                                        base_where,
                                        tail,
                                        fetched_at,
                                        pageable,
                                        ..Default::default()
                                    });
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
                Event::Fetched { editor, idx, sql, skip, result } => {
                    let Some(doc) = self.editors.get_mut(&editor) else { continue };
                    doc.running = false;
                    let (Some(r), Some(m)) = (doc.results.get_mut(idx), doc.meta.get_mut(idx)) else { continue };
                    if r.sql != sql || r.rows.len() != skip {
                        continue; // the answer to a result that is gone
                    }
                    match result {
                        Ok(mut page) => {
                            if matches!(doc.view, ResultView::Result(i) if i == idx) {
                                doc.grid.rows_added(skip, page.rows.len());
                            }
                            r.rows.append(&mut page.rows);
                            r.truncated = page.truncated;
                        }
                        Err(e) => {
                            m.page_failed = true;
                            let text = if matches!(e, DriverError::Cancelled) {
                                "Fetching cancelled.".into()
                            } else {
                                format!("Fetch failed: {e}")
                            };
                            self.toast = Some((text, false));
                        }
                    }
                }
                Event::Ai { chat, update } => self.ai.apply(chat, update),
                Event::UpdateChecked { manual, result } => self.update_checked(manual, result),
                Event::UpdateProgress(got, total) => self.update_status = update::Status::Downloading(got, total),
                Event::UpdateReady(result) => match result {
                    Ok(quit) => {
                        self.update_status = update::Status::Idle;
                        self.quit = quit;
                    }
                    Err(e) => self.update_status = update::Status::Failed(e),
                },
                Event::RowEstimate { id, danger, rows } => {
                    if let Some(crate::dialogs::Dialog::ConfirmDangerous(q)) = &mut self.dialog
                        && q.id == id
                        && let Some((_, e)) = q.items.get_mut(danger)
                    {
                        *e = rows.map_or(RowEstimate::Unknown, RowEstimate::Rows);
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
                Event::Compared { id, side, result } => crate::compare::received(self, id, side, result),
                Event::MockData { conn, table, result } => match result {
                    Ok(n) => {
                        self.toast = Some((format!("Added {n} row{} to {table}", if n == 1 { "" } else { "s" }), true));
                        if let Some(session) = self.sessions.get(&conn) {
                            session.send(Request::RefreshTree);
                        }
                    }
                    Err(e) => self.toast = Some((format!("Couldn't add rows to {table}: {e}"), false)),
                },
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
                    crate::er_edit::forget_done(self, tab);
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
        self.new_script(Some(id), DEMO_SQL, run);
    }
}

/// The type of connection the rows of `sql` come from: production as soon as one of those it reads from is.
fn data_kind(connections: &[ConnectionConfig], conn: Option<&str>, sql: &str) -> ConnectionType {
    let Some(own) = connections.iter().find(|c| Some(c.id.as_str()) == conn) else { return ConnectionType::default() };
    let production =
        own.engine == Engine::DuckDb && federate::named_in(sql, connections).iter().any(|c| c.conn_type == ConnectionType::Prod);
    if production { ConnectionType::Prod } else { own.conn_type }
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

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn now_hms() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    format!("{:02}:{:02}:{:02}", secs / 3600 % 24, secs / 60 % 60, secs % 60)
}
