//! The main window: menu bar, main toolbar, workbench (see `workbench.rs`) and status line, laid out like
//! DBeaver 26.3 (reference: `design/reference/dbeaver-26.3-linux/light-01-sql-editor.png`).

use std::path::PathBuf;

use egui::{Align2, Key, KeyboardShortcut, Modifiers, Rect, Sense, Stroke, Vec2, pos2};
use rbeaver_core::ConnectionType;
use rbeaver_ui::icons::{self, Icon};
use rbeaver_ui::{fonts, theme, widgets};
use serde::{Deserialize, Serialize};

use crate::dialogs::{self, Dialog};
use crate::fit;
use crate::state::{Action, AppState, Closing, ExecMode, Tab};
use crate::workbench::Workbench;
use crate::{ai_chat, editor, er, files_view, menus, navigator, palette, routine, splash, table, workbench};

/// Editors restored on the next start: their script files.
const SCRIPTS_KEY: &str = "rbeaver-open-scripts";
/// Before scripts were files, open editors were kept here (migrated once into script files).
const LEGACY_KEY: &str = "rbeaver-editors";

#[derive(Serialize, Deserialize, Default)]
struct OpenScripts {
    files: Vec<PathBuf>,
}

#[derive(Serialize, Deserialize, Default)]
struct LegacyEditors {
    editors: Vec<(String, Option<String>, String)>,
}

const MENU_H: f32 = 27.0;
const TOOLBAR_H: f32 = 36.0;
const STATUS_H: f32 = 32.0;

pub struct RBeaverApp {
    pub(crate) wb: Workbench,
    state: AppState,
    /// Status-line timezone abbreviation and locale (read once).
    tz: String,
    locale: String,
}

impl RBeaverApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        // `--portable <dir>` keeps config, data and (in-memory) passwords away from the user profile
        let args: Vec<String> = std::env::args().collect();
        let portable = args.iter().position(|a| a == "--portable").and_then(|i| args.get(i + 1));
        let mut state = match portable {
            Some(dir) => {
                let mut s = AppState::rooted(std::path::Path::new(dir));
                s.show_splash = s.settings.show_splash;
                s
            }
            None => AppState::load(),
        };
        if std::env::args().any(|a| a == "--no-splash") {
            state.show_splash = false;
        }
        // the window is already the splash: run it, so that it becomes the main window again
        state.show_splash |= splash::has_window();
        state.check_for_updates(false, &cc.egui_ctx);
        let demo = std::env::args().any(|a| a == "--demo");
        Self::with_state(cc, state, demo)
    }

    /// Build the app around an existing state (tests pass a state rooted in a temp dir).
    pub fn with_state(cc: &eframe::CreationContext<'_>, mut state: AppState, demo: bool) -> Self {
        fonts::install(&cc.egui_ctx);
        state.logo = splash::load_logo(&cc.egui_ctx);
        state.logo_small = splash::load_small_logo(&cc.egui_ctx);
        state.engine_icons = splash::load_engine_icons(&cc.egui_ctx);
        let mut wb = Workbench::default();
        if let Some(storage) = cc.storage {
            let mut files = eframe::get_value::<OpenScripts>(storage, SCRIPTS_KEY).unwrap_or_default().files;
            if files.is_empty()
                && let Some(legacy) = eframe::get_value::<LegacyEditors>(storage, LEGACY_KEY)
                && let Some(store) = state.scripts()
            {
                for (_, conn, sql) in legacy.editors {
                    if let Ok(f) = store.create(&sql, conn.as_deref()) {
                        files.push(f.path);
                    }
                }
            }
            for path in files.into_iter().filter(|p| p.exists()) {
                if let Some(id) = state.open_script_file(None, &path) {
                    wb.push(Tab::Editor(id));
                }
            }
        }
        if demo {
            state.open_demo(&cc.egui_ctx, true);
        }
        Self { wb, state, tz: crate::clock::zone_label(), locale: locale() }
    }

    #[cfg(test)]
    pub fn state_mut(&mut self) -> &mut AppState {
        &mut self.state
    }

    #[cfg(test)]
    pub fn has_tab(&self, tab: Tab) -> bool {
        self.wb.has_tab(tab)
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let cmd = Modifiers::COMMAND;
        let sc = |m: Modifiers, k: Key| KeyboardShortcut::new(m, k);
        // exact modifier match: egui's consume_shortcut ignores an extra Shift, so Ctrl+N would also fire on
        // Shift+Ctrl+N (New Database Connection), Ctrl+S on Shift+Ctrl+S (Save All), Ctrl+O on Shift+Ctrl+O …
        let pressed = |s: KeyboardShortcut| {
            ctx.input_mut(|i| {
                let hit = i.events.iter().position(|e| {
                    matches!(e, egui::Event::Key { key, pressed: true, modifiers, .. }
                        if *key == s.logical_key && modifiers.matches_exact(s.modifiers))
                });
                hit.map(|p| i.events.remove(p)).is_some()
            })
        };
        if ctx.memory(|m| m.has_focus(ai_chat::prompt_id())) && pressed(sc(cmd, Key::Enter)) {
            ai_chat::send(&mut self.state, ctx);
        }
        if pressed(sc(cmd, Key::Num3)) {
            palette::open(&mut self.state);
        }
        if pressed(sc(cmd, Key::I)) {
            self.state.actions.push(Action::ShowAi);
        }
        let editor = self.state.active_editor;
        if let Some(id) = editor {
            if pressed(sc(cmd, Key::Enter)) {
                self.state.execute(id, ExecMode::Statement, ctx);
            }
            if pressed(sc(Modifiers::ALT, Key::X)) {
                self.state.execute(id, ExecMode::Script, ctx);
            }
            if pressed(sc(cmd | Modifiers::SHIFT, Key::E)) {
                self.state.execute(id, ExecMode::Explain, ctx);
            }
            if pressed(sc(cmd, Key::Slash)) {
                editor::toggle_comment(&mut self.state, id);
            }
            if pressed(sc(cmd | Modifiers::SHIFT, Key::F)) {
                editor::format_sql(&mut self.state, id);
            }
            if let Some(conn) = self.state.active_conn.clone() {
                // DBeaver 26.3 lists Ctrl+4 / Ctrl+8; Ctrl+Alt+C / R are the long-standing DBeaver bindings
                if pressed(sc(cmd | Modifiers::ALT, Key::C)) || pressed(sc(cmd, Key::Num4)) {
                    self.state.commit(&conn);
                }
                if pressed(sc(cmd | Modifiers::ALT, Key::R)) || pressed(sc(cmd, Key::Num8)) {
                    self.state.rollback(&conn);
                }
            }
            if pressed(sc(cmd | Modifiers::SHIFT, Key::Backspace)) {
                self.state.cancel(id);
            }
        }
        if pressed(sc(cmd, Key::W))
            && let Some(tab) = self.wb.active()
        {
            self.state.actions.push(Action::CloseTab(tab));
        }
        if pressed(sc(cmd | Modifiers::SHIFT, Key::S)) {
            self.state.save_all_scripts();
        }
        if pressed(sc(cmd, Key::S)) {
            menus::save_active(&mut self.state, &self.wb);
        }
        if pressed(sc(cmd, Key::CloseBracket)) || pressed(sc(cmd, Key::N)) {
            self.state.open_new_script();
        }
        if pressed(sc(cmd, Key::O)) || pressed(sc(Modifiers::NONE, Key::F3)) {
            self.state.open_file_dialog();
        }
        if pressed(sc(cmd | Modifiers::SHIFT, Key::N)) {
            self.state.dialog = Some(Dialog::new_connection());
        }
        if pressed(sc(cmd | Modifiers::SHIFT, Key::O)) || pressed(sc(cmd, Key::H)) {
            ctx.memory_mut(|m| m.request_focus(egui::Id::new("search-objects")));
        }
        if pressed(sc(cmd | Modifiers::SHIFT, Key::D)) {
            ctx.memory_mut(|m| m.request_focus(egui::Id::new("nav-filter")));
        }
        if pressed(sc(Modifiers::NONE, Key::F4)) {
            menus::open_selected(&mut self.state);
        }
        if pressed(sc(Modifiers::NONE, Key::F5)) {
            let ids: Vec<String> = self.state.sessions.keys().cloned().collect();
            ids.iter().for_each(|c| self.state.refresh(c));
            match self.wb.active() {
                Some(Tab::Table(id)) => self.state.reload_table(id),
                Some(Tab::Routine(id)) => self.state.reload_routine(id),
                _ => {}
            }
        }
        if pressed(sc(cmd, Key::Q)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn apply_actions(&mut self, ctx: &egui::Context) {
        for action in std::mem::take(&mut self.state.actions) {
            match action {
                Action::OpenEditor { conn, title, sql, run } => {
                    let id = self.state.new_editor(conn, title, sql);
                    self.open_editor(id, run, ctx);
                }
                Action::OpenScript { conn, path, run } => {
                    if let Some(id) = self.state.open_script_file(conn, &path) {
                        self.open_editor(id, run, ctx);
                    }
                }
                Action::OpenTable { conn, schema, table } => {
                    let id = self.state.new_table_tab(conn, schema, table);
                    self.wb.push(Tab::Table(id));
                }
                Action::OpenRoutine { conn, schema, name } => {
                    let id = self.state.new_routine_tab(conn, schema, name);
                    self.wb.push(Tab::Routine(id));
                }
                Action::OpenEr { conn, schema } => {
                    let id = self.state.new_er_tab(conn, schema);
                    self.wb.push(Tab::Er(id));
                }
                Action::ShowAi => {
                    self.wb.show_view(Tab::AiChat);
                    self.state.ai.focus_input = true;
                }
                Action::CloseTab(tab) => self.state.ask_close(Closing::Tab(tab)),
                Action::Close(Closing::Result(id, i)) => self.state.close_result(id, i),
                Action::Close(Closing::Tab(tab)) => {
                    self.wb.close(tab);
                    match tab {
                        Tab::Editor(id) => {
                            // DBeaver saves scripts when their editor closes
                            self.state.save_script(id);
                            self.state.editors.remove(&id);
                            if self.state.active_editor == Some(id) {
                                self.state.active_editor = None;
                            }
                        }
                        Tab::Table(id) => {
                            if let Some(doc) = self.state.tables.remove(&id).and_then(|t| t.data) {
                                self.state.editors.remove(&doc);
                            }
                        }
                        Tab::Routine(id) => {
                            self.state.routines.remove(&id);
                        }
                        Tab::Er(id) => {
                            self.state.diagrams.remove(&id);
                        }
                        _ => {}
                    }
                }
            }
        }
        if let Some(id) = self.state.focus_editor.take() {
            self.wb.push(Tab::Editor(id));
        }
        // results whose edits were just saved are re-read from the database
        for (editor, sql) in std::mem::take(&mut self.state.pending_rerun) {
            self.state.run_statements(editor, vec![sql], ctx);
        }
    }

    fn open_editor(&mut self, id: u64, run: bool, ctx: &egui::Context) {
        self.wb.push(Tab::Editor(id));
        self.state.active_editor = Some(id);
        if run {
            if let Some(d) = self.state.editors.get_mut(&id) {
                d.selection = 0..0;
            }
            self.state.execute(id, ExecMode::Statement, ctx);
        }
    }
}

impl eframe::App for RBeaverApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.state.theme_dirty {
            theme::apply(&ctx, self.state.theme, self.state.settings.ui_font_size);
            self.state.theme_dirty = false;
            ctx.request_repaint();
        }
        self.state.drain_events();
        if splash::show_window(ui, &mut self.state) {
            return;
        }
        self.state.follow_tab(self.wb.active(), &self.wb.editors);
        self.shortcuts(&ctx);
        let t = theme::tokens(&ctx);

        egui::Panel::top("menu")
            .exact_size(MENU_H)
            .frame(egui::Frame::new().fill(t.menu_bg).inner_margin(egui::Margin::symmetric(0, 0)))
            .show(ui, |ui| {
                ui.spacing_mut().button_padding = Vec2::new(8.0, 4.0);
                menus::menu_bar(ui, &mut self.state, &mut self.wb);
            });
        egui::Panel::top("toolbar")
            .exact_size(TOOLBAR_H)
            .frame(egui::Frame::new().fill(t.toolbar_bg).inner_margin(egui::Margin::symmetric(2, 0)))
            .show(ui, |ui| toolbar(ui, &mut self.state));
        egui::Panel::bottom("status")
            .exact_size(STATUS_H)
            .frame(egui::Frame::new().fill(t.status_bg))
            .show(ui, |ui| status_bar(ui, &self.state, &self.wb, &self.tz, &self.locale));
        egui::CentralPanel::default().frame(egui::Frame::new().fill(t.app_bg)).show(ui, |ui| {
            workbench::show(ui, &mut self.state, &mut self.wb);
        });

        palette::show(&ctx, &mut self.state, &mut self.wb);
        dialogs::show(&ctx, &mut self.state);
        toast(&ctx, &mut self.state);
        self.apply_actions(&ctx);
        if std::mem::take(&mut self.state.quit) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if !splash::has_window() {
            splash::show_overlay(&ctx, &mut self.state);
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.state.save_all_scripts();
        let files =
            self.wb.editor_ids().into_iter().filter_map(|id| self.state.editors.get(&id)).filter_map(|d| d.script.clone()).collect();
        eframe::set_value(storage, SCRIPTS_KEY, &OpenScripts { files });
        eframe::set_value(storage, LEGACY_KEY, &LegacyEditors::default());
    }
}

/// Icon and title for a workbench tab, as DBeaver labels them.
pub fn tab_title(s: &AppState, tab: Tab) -> (Icon, String) {
    match tab {
        Tab::Navigator => (Icon::Database, "Connections".into()),
        Tab::Projects => (Icon::Panels, "Projects".into()),
        Tab::Files => (Icon::Panels, "Files".into()),
        Tab::AiChat => (Icon::Ai, "Chat".into()),
        Tab::Table(id) => (Icon::Table, s.tables.get(&id).map(|t| t.table.clone()).unwrap_or_default()),
        Tab::Routine(id) => (Icon::Function, s.routines.get(&id).map(|r| r.name.clone()).unwrap_or_default()),
        Tab::Er(id) => {
            let d = s.diagrams.get(&id);
            let name = d.and_then(|d| d.schema.clone().or_else(|| s.connection(&d.conn).map(|c| c.name.clone()))).unwrap_or_default();
            (Icon::Diagram, name)
        }
        Tab::Editor(id) => {
            let doc = s.editors.get(&id);
            let title = doc.map(|d| d.title.clone()).unwrap_or_default();
            let conn = doc.and_then(|d| d.conn.as_deref()).and_then(|c| s.connection(c)).map(|c| c.name.clone());
            (Icon::SqlScroll, format!("<{}> {title}", conn.as_deref().unwrap_or("None")))
        }
    }
}

/// The body of a workbench tab.
pub fn tab_ui(ui: &mut egui::Ui, s: &mut AppState, tab: Tab) {
    match tab {
        Tab::Navigator => navigator::ui(ui, s),
        Tab::Projects => files_view::projects(ui, s),
        Tab::Files => files_view::files(ui, s),
        Tab::AiChat => ai_chat::ui(ui, s),
        Tab::Table(id) => table::ui(ui, s, id),
        Tab::Routine(id) => routine::ui(ui, s, id),
        Tab::Er(id) => er::ui(ui, s, id),
        Tab::Editor(id) => editor::ui(ui, s, id),
    }
}

// --------------------------------------------------------------------------- main toolbar

/// A toolbar button: icon, optional caption, optional ▾ drop-down. Returns the button response; when
/// `dropdown` is set the ▾ part opens `menu`.
fn tb(
    ui: &mut egui::Ui,
    icon: Icon,
    color: egui::Color32,
    caption: Option<&str>,
    tooltip: &str,
    enabled: bool,
    dropdown: Option<&mut dyn FnMut(&mut egui::Ui)>,
) -> egui::Response {
    let t = theme::tokens(ui.ctx());
    let font = egui::FontId::proportional(fonts::UI_SIZE);
    let fg = if enabled { t.text } else { t.text_muted };
    let g = caption.map(|c| ui.painter().layout_no_wrap(c.to_owned(), font, fg));
    let w = 26.0 + g.as_ref().map_or(0.0, |g| g.size().x + 8.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), if enabled { Sense::click() } else { Sense::hover() });
    if resp.hovered() && enabled {
        ui.painter().rect_filled(rect, t.radius, t.hover);
    }
    let c = if enabled { color } else { t.icon_secondary };
    if icon == Icon::PlugAdd {
        icons::paint2(
            ui.painter(),
            Rect::from_center_size(pos2(rect.left() + 13.0, rect.center().y), Vec2::splat(16.0)),
            icon,
            c,
            t.success,
        );
    } else {
        icons::paint(ui.painter(), Rect::from_center_size(pos2(rect.left() + 13.0, rect.center().y), Vec2::splat(16.0)), icon, c);
    }
    if let Some(g) = g {
        ui.painter().galley(pos2(rect.left() + 28.0, rect.center().y - g.size().y / 2.0), g, fg);
    }
    let resp = resp.on_hover_text(tooltip);
    if let Some(menu) = dropdown {
        let (ar, aresp) = ui.allocate_exact_size(Vec2::new(16.0, 30.0), if enabled { Sense::click() } else { Sense::hover() });
        if aresp.hovered() && enabled {
            ui.painter().rect_filled(ar, t.radius, t.hover);
        }
        icons::paint(ui.painter(), Rect::from_center_size(ar.center(), Vec2::splat(12.0)), Icon::ChevronDown, fg);
        egui::Popup::menu(&aresp).show(|ui| {
            widgets::menu(ui);
            ui.set_min_width(220.0);
            menu(ui);
        });
    }
    resp
}

/// DBeaver's tinted "Update" button at the right end of the toolbar, shown while a new release is waiting.
fn update_button(ui: &mut egui::Ui, s: &mut AppState, w: f32) {
    let t = theme::tokens(ui.ctx());
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::click());
    let resp = resp.on_hover_text(format!("RBeaver {} is available", s.update.as_ref().map_or("", |r| r.version.as_str())));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Update"));
    let p = ui.painter();
    p.rect_filled(rect, 0.0, t.grid_row_selected);
    icons::paint(p, Rect::from_center_size(pos2(rect.left() + 13.0, rect.center().y), Vec2::splat(16.0)), Icon::Download, t.accent);
    p.text(pos2(rect.left() + 28.0, rect.center().y), Align2::LEFT_CENTER, "Update", egui::FontId::proportional(fonts::UI_SIZE), t.text);
    let arrow = Rect::from_min_max(pos2(rect.right() - 22.0, rect.top()), rect.max);
    icons::paint(p, Rect::from_center_size(arrow.center(), Vec2::splat(12.0)), Icon::ChevronDown, t.text);
    let menu = ui.interact(arrow, ui.id().with("update-menu"), Sense::click());
    if resp.clicked() {
        s.dialog = Some(Dialog::Update);
    }
    egui::Popup::menu(&menu).show(|ui| {
        widgets::menu(ui);
        ui.set_min_width(180.0);
        if ui.button("What's new…").clicked() {
            s.dialog = Some(Dialog::Update);
        }
        if ui.button("Skip this version").clicked() {
            s.skip_update();
        }
    });
}

fn grip(ui: &mut egui::Ui) {
    let t = theme::tokens(ui.ctx());
    let (r, _) = ui.allocate_exact_size(Vec2::new(8.0, 30.0), Sense::hover());
    icons::paint(ui.painter(), Rect::from_center_size(r.center(), Vec2::new(8.0, 16.0)), Icon::Grip, t.text_muted);
}

fn separator(ui: &mut egui::Ui) {
    let t = theme::tokens(ui.ctx());
    let (r, _) = ui.allocate_exact_size(Vec2::new(9.0, 30.0), Sense::hover());
    ui.painter().vline(r.center().x, (r.top() + 5.0)..=(r.bottom() - 5.0), Stroke::new(1.0, t.border));
}

fn toolbar(ui: &mut egui::Ui, s: &mut AppState) {
    let ctx = ui.ctx().clone();
    let t = theme::tokens(&ctx);
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let editor = s.active_editor;
        let current = s.active_conn.clone();
        let target = current.clone().or_else(|| s.nav_selected.as_ref().and_then(|k| k.split('/').next().map(str::to_owned)));
        let target_connected = target.as_deref().is_some_and(|c| s.is_connected(c));

        // Active connection's name, and which groups fit beside it. Buttons that don't work yet are hidden first, then
        // the Commit / Rollback captions, then "Find database object"; what is left over goes to the name.
        let font = egui::FontId::proportional(fonts::UI_SIZE);
        let name = current.as_deref().and_then(|c| s.connection(c)).map(|c| c.name.clone()).unwrap_or_else(|| "N/A".into());
        let text_w = |txt: &str| ui.painter().layout_no_wrap(txt.to_owned(), font.clone(), t.text).size().x;
        let update_w = if s.update.is_some() { 26.0 + 8.0 + text_w("Update") + 24.0 } else { 0.0 };
        let fit::MainToolbar { ai, dashboard, tx_tools, captions, find, name_w } =
            fit::main_toolbar(ui.available_width() - update_w, text_w("SQL"), text_w("Commit") + text_w("Rollback"), text_w(&name));

        grip(ui);
        if tb(
            ui,
            Icon::PlugAdd,
            t.accent,
            None,
            "New Database Connection (Shift+Ctrl+N)",
            true,
            Some(&mut |ui: &mut egui::Ui| {
                if ui.button("New Database Connection").clicked() {
                    s.dialog = Some(Dialog::new_connection());
                }
                if ui.button("Import DBeaver connections").clicked() {
                    s.import_dbeaver(None);
                }
            }),
        )
        .clicked()
        {
            s.dialog = Some(Dialog::new_connection());
        }
        separator(ui);
        if tb(ui, Icon::Plug, t.accent, None, "Connect", target.is_some() && !target_connected, None).clicked()
            && let Some(c) = &target
        {
            s.connect(c, &ctx);
        }
        if tb(ui, Icon::Reconnect, t.accent, None, "Invalidate/Reconnect", target_connected, None).clicked()
            && let Some(c) = &target
        {
            s.refresh(c);
        }
        if tb(ui, Icon::Disconnect, t.danger, None, "Disconnect", target_connected, None).clicked()
            && let Some(c) = &target
        {
            s.disconnect(c);
        }
        separator(ui);
        if ai {
            let mut settings = false;
            let menu = &mut |ui: &mut egui::Ui| settings = ui.button("AI settings…").clicked();
            if tb(ui, Icon::Ai, t.accent, None, "AI assistant (Ctrl+I)", true, Some(menu)).clicked() {
                s.actions.push(Action::ShowAi);
            }
            if settings {
                s.dialog = Some(Dialog::ai_settings(s));
            }
            separator(ui);
        }
        if tb(
            ui,
            Icon::SqlScroll,
            t.accent,
            Some("SQL"),
            "Open SQL editor (Ctrl+])",
            true,
            Some(&mut |ui: &mut egui::Ui| {
                if ui.button("New SQL script").clicked() {
                    s.open_new_script();
                }
                if ui.button("Open SQL script…").clicked() {
                    s.open_file_dialog();
                }
            }),
        )
        .clicked()
        {
            s.open_new_script();
        }
        grip(ui);
        let tx = current.as_deref().and_then(|c| s.tx.get(c)).copied().unwrap_or_default();
        let can_tx = current.as_deref().is_some_and(|c| s.is_connected(c)) && tx.pending > 0;
        let conn = current.clone().unwrap_or_default();
        if tb(ui, Icon::Commit, t.accent, captions.then_some("Commit"), "Commit (Ctrl+4)", can_tx, Some(&mut |_ui: &mut egui::Ui| {}))
            .clicked()
        {
            s.commit(&conn);
        }
        if tb(ui, Icon::Rollback, t.accent, captions.then_some("Rollback"), "Rollback (Ctrl+8)", can_tx, Some(&mut |_ui: &mut egui::Ui| {}))
            .clicked()
        {
            s.rollback(&conn);
        }
        let connected = current.as_deref().is_some_and(|c| s.is_connected(c));
        tb(
            ui,
            Icon::TxMode,
            t.icon,
            None,
            "Transaction mode",
            connected,
            Some(&mut |ui: &mut egui::Ui| {
                if widgets::radio(ui, !tx.manual, "Auto-Commit").clicked() {
                    s.set_manual(&conn, false);
                }
                if widgets::radio(ui, tx.manual, "Manual Commit").clicked() {
                    s.set_manual(&conn, true);
                }
            }),
        );
        grip(ui);
        if dashboard {
            tb(ui, Icon::Gauge, t.accent, None, "Open Dashboard", false, Some(&mut |_ui: &mut egui::Ui| {}));
            tb(ui, Icon::Tasks, t.accent, None, "Database Tasks", false, Some(&mut |_ui: &mut egui::Ui| {}));
            grip(ui);
        }
        // the commit-mode box: shows Auto / Manual and toggles on click, like DBeaver's
        let label = if !connected {
            String::new()
        } else if tx.manual {
            if tx.pending > 0 { format!("{} pending", tx.pending) } else { "Manual".into() }
        } else {
            "Auto".into()
        };
        let (br, bresp) = ui.allocate_exact_size(Vec2::new(fit::MODE_W, 28.0), if connected { Sense::click() } else { Sense::hover() });
        ui.painter().rect(br.shrink(1.0), 0.0, t.input_bg, Stroke::new(1.0, t.input_border), egui::StrokeKind::Inside);
        let lc = if tx.manual && tx.pending > 0 { t.warning } else { t.text };
        ui.painter().text(br.center(), Align2::CENTER_CENTER, label, egui::FontId::proportional(fonts::UI_SIZE), lc);
        if bresp.on_hover_text("Switch between Auto-Commit and Manual Commit").clicked() {
            s.set_manual(&conn, !tx.manual);
        }
        if tx_tools {
            tb(ui, Icon::TxLog, t.accent, None, "Transaction log", false, Some(&mut |_ui: &mut egui::Ui| {}));
            tb(ui, Icon::Lock, t.accent, None, "Read-only connection", false, None);
        }
        grip(ui);
        // active connection of the current script
        let mut chosen = None;
        let enabled = editor.is_some();
        let g = fit::elided(ui.painter(), &name, font, if enabled { t.text } else { t.text_muted }, name_w);
        let (cr, cresp) = ui.allocate_exact_size(Vec2::new(g.size().x + 54.0, 30.0), if enabled { Sense::click() } else { Sense::hover() });
        let kind = current.as_deref().and_then(|c| s.connection(c)).map(|c| c.conn_type).unwrap_or_default();
        let tint = match kind {
            ConnectionType::Prod => Some(t.conn_prod),
            ConnectionType::Test => Some(t.conn_test),
            ConnectionType::Dev => None,
        };
        if let Some(c) = tint {
            ui.painter().rect_filled(cr, t.radius, c);
        } else if cresp.hovered() && enabled {
            ui.painter().rect_filled(cr, t.radius, t.hover);
        }
        let engine = current.as_deref().map(|c| s.engine_of(c));
        let ir = Rect::from_center_size(pos2(cr.left() + 12.0, cr.center().y), Vec2::splat(16.0));
        match engine {
            Some(e) => icons::engine_badge(ui.painter(), ir, e, t),
            None => icons::paint(ui.painter(), ir, Icon::Database, t.icon_secondary),
        }
        ui.painter().galley(pos2(cr.left() + 28.0, cr.center().y - g.size().y / 2.0), g, t.text);
        icons::paint(
            ui.painter(),
            Rect::from_center_size(pos2(cr.right() - 10.0, cr.center().y), Vec2::splat(12.0)),
            Icon::ChevronDown,
            t.text,
        );
        let cresp = cresp.on_hover_text(format!("Active datasource (connection) of this script: {name} ({})", kind.label()));
        egui::Popup::menu(&cresp).show(|ui| {
            widgets::menu(ui);
            ui.set_min_width(260.0);
            for c in &s.connections {
                if ui.selectable_label(current.as_deref() == Some(c.id.as_str()), format!("{}  ·  {}", c.name, c.engine.label())).clicked()
                {
                    chosen = Some(c.id.clone());
                }
            }
        });
        // a table or diagram belongs to its connection; only a script can be moved to another
        if let (Some(c), Some(Tab::Editor(id))) = (chosen, s.front) {
            if let Some(d) = s.editors.get_mut(&id) {
                d.conn = Some(c.clone());
            }
            s.connect(&c, &ctx);
        }
        grip(ui);
        if find
            && tb(ui, Icon::Search, t.accent, None, "Find database object (Shift+Ctrl+D)", true, Some(&mut |_ui: &mut egui::Ui| {}))
                .clicked()
        {
            ctx.memory_mut(|m| m.request_focus(egui::Id::new("nav-filter")));
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if s.update.is_some() {
                update_button(ui, s, update_w);
            }
            ui.add_space(8.0);
            let wide = ctx.memory(|m| m.has_focus(egui::Id::new("search-objects")));
            // only the icon until it is used, like DBeaver's
            if wide {
                let edit = egui::TextEdit::singleline(&mut s.nav_filter)
                    .id(egui::Id::new("search-objects"))
                    .hint_text("Search")
                    .desired_width((ui.available_width() - 40.0).clamp(0.0, 220.0));
                widgets::text_edit_with(ui, edit, egui::Margin::symmetric(8, 4));
            }
            if tb(ui, Icon::Search, t.icon, None, "Search (Ctrl+H)", true, None).clicked() {
                ctx.memory_mut(|m| m.request_focus(egui::Id::new("search-objects")));
            }
        });
    });
}

// --------------------------------------------------------------------------- status line

fn status_bar(ui: &mut egui::Ui, s: &AppState, wb: &Workbench, tz: &str, locale: &str) {
    let t = theme::tokens(ui.ctx());
    let r = ui.max_rect();
    let p = ui.painter();
    p.hline(r.x_range(), r.top() + 0.5, Stroke::new(1.0, t.border));
    let font = egui::FontId::proportional(fonts::UI_SIZE);
    let about = if wb.focused == workbench::Stack::Left { navigator::status_text(s) } else { None };
    let mut segs: Vec<(String, f32)> = vec![(tz.into(), 0.0), (locale.into(), 0.0)];
    if let Some(Tab::Editor(id)) = wb.active()
        && let Some(d) = s.editors.get(&id)
    {
        let (l, c) = rbeaver_core::sql::line_col(&d.sql, d.cursor());
        let offset = d.sql.get(..d.cursor()).map_or(0, |p| p.chars().count());
        let (a, b) = (d.selection.start.min(d.selection.end), d.selection.start.max(d.selection.end));
        let sel = d.sql.get(a..b).unwrap_or("");
        let sel_lines = if sel.is_empty() { 0 } else { sel.lines().count() };
        let read_only = d.conn.as_deref().and_then(|c| s.connection(c)).is_some_and(|c| c.read_only);
        segs.push((if read_only { "Read-Only" } else { "Writable" }.into(), 120.0));
        segs.push(("Smart Insert".into(), 140.0));
        segs.push((format!("{l} : {c} : {offset}"), 140.0));
        segs.push((format!("Sel: {} | {sel_lines}", sel.chars().count()), 140.0));
    }
    // segments are right-aligned in DBeaver, each followed by a keyline; a grip closes the line
    let widths: Vec<f32> =
        segs.iter().map(|(txt, min)| (p.layout_no_wrap(txt.clone(), font.clone(), t.status_text).size().x + 20.0).max(*min)).collect();
    // DBeaver leaves 330 px free at the right; a narrow window gives that up first
    let total = widths.iter().sum::<f32>();
    let mut x = r.right() - total - (r.width() - total).clamp(14.0, 330.0);
    if let Some(about) = about {
        let g = fit::elided(p, &about, font.clone(), t.status_text, x - r.left() - 16.0);
        p.galley(pos2(r.left() + 4.0, r.center().y - g.size().y / 2.0), g, t.status_text);
    }
    for ((txt, _), w) in segs.iter().zip(widths) {
        p.vline(x, (r.top() + 4.0)..=(r.bottom() - 4.0), Stroke::new(1.0, t.border));
        p.text(pos2(x + 10.0, r.center().y), Align2::LEFT_CENTER, txt, font.clone(), t.status_text);
        x += w;
    }
    p.vline(x, (r.top() + 4.0)..=(r.bottom() - 4.0), Stroke::new(1.0, t.border));
    icons::paint(p, Rect::from_center_size(pos2(x + 6.0, r.center().y), Vec2::new(8.0, 14.0)), Icon::Grip, t.text_muted);
}

/// Locale for the status line ("en_US"), from the environment like the JVM does.
fn locale() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.is_empty() && v != "C" && v != "POSIX")
        .map(|v| v.split(['.', '@']).next().unwrap_or("en_US").to_string())
        .unwrap_or_else(|| "en_US".into())
}

/// How long a message about something that worked stays. Errors stay until they are dismissed.
const TOAST_SECS: f64 = 8.0;

fn toast(ctx: &egui::Context, s: &mut AppState) {
    let Some((msg, ok)) = s.toast.clone() else { return };
    let t = theme::tokens(ctx);
    let mut close = false;
    let area = egui::Area::new(egui::Id::new("toast")).anchor(Align2::RIGHT_BOTTOM, [-16.0, -44.0]).show(ctx, |ui| {
        let frame = egui::Frame::popup(ui.style()).fill(t.elevated).stroke(Stroke::new(1.0, t.section_border));
        frame.inner_margin(egui::Margin { left: 14, right: 6, top: 6, bottom: 6 }).show(ui, |ui| {
            let font = egui::FontId::proportional(fonts::UI_SIZE);
            let g = ui.painter().layout(msg.clone(), font, t.text, 360.0);
            ui.horizontal(|ui| {
                let (r, text) = ui.allocate_exact_size(Vec2::new(g.size().x + 30.0, g.size().y.max(28.0)), Sense::hover());
                text.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &msg));
                let icon = Rect::from_center_size(pos2(r.left() + 9.0, r.center().y), Vec2::splat(16.0));
                let (mark, color) = if ok { (Icon::Check, t.success) } else { (Icon::Problems, t.danger) };
                icons::paint(ui.painter(), icon, mark, color);
                ui.painter().galley(pos2(r.left() + 26.0, r.center().y - g.size().y / 2.0), g, t.text);
                close = icons::tool_button(ui, Icon::Close, t.text_muted, None, "Dismiss", true).clicked();
            });
            // the colour tells a failure from a success at a glance
            let r = ui.min_rect().expand2(Vec2::new(0.0, 6.0));
            let bar = Rect::from_min_max(pos2(r.left() - 14.0, r.top()), pos2(r.left() - 11.0, r.bottom()));
            ui.painter().rect_filled(bar, 0.0, if ok { t.success } else { t.danger });
        });
    });
    // the time starts again for another message, and while the pointer is on it
    let id = egui::Id::new("toast-since");
    let now = ctx.input(|i| i.time);
    let since = ctx.data(|d| d.get_temp::<(String, f64)>(id)).filter(|(text, _)| *text == msg).map(|(_, at)| at);
    let since = match since {
        Some(at) if !area.response.contains_pointer() => at,
        _ => {
            ctx.data_mut(|d| d.insert_temp(id, (msg, now)));
            now
        }
    };
    let left = TOAST_SECS - (now - since);
    if ok && left > 0.0 {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
    }
    if close || ok && left <= 0.0 {
        ctx.data_mut(|d| d.remove_temp::<(String, f64)>(id));
        s.toast = None;
    }
}
