use egui::{Key, KeyboardShortcut, Modifiers, RichText, Vec2};
use egui_dock::{DockArea, DockState, NodeIndex, SurfaceIndex, TabViewer};
use rbeaver_ui::icons::{self, Icon};
use rbeaver_ui::{Theme, fonts, theme};
use serde::{Deserialize, Serialize};

use crate::dialogs::{self, Dialog};
use crate::state::{Action, AppState, ExecMode, Tab};
use crate::{editor, er, navigator, routine, splash, table};

const SAVED_KEY: &str = "rbeaver-editors";

#[derive(Serialize, Deserialize, Default)]
struct SavedEditors {
    editors: Vec<(String, Option<String>, String)>,
}

pub struct RBeaverApp {
    dock: DockState<Tab>,
    state: AppState,
}

pub fn default_layout() -> DockState<Tab> {
    let mut dock = DockState::new(vec![Tab::Welcome]);
    let surface = dock.main_surface_mut();
    let [center, _nav] = surface.split_left(NodeIndex::root(), 0.18, vec![Tab::Navigator]);
    surface.split_right(center, 0.80, vec![Tab::Record]);
    dock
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
        let demo = std::env::args().any(|a| a == "--demo");
        Self::with_state(cc, state, demo)
    }

    /// Build the app around an existing state (tests pass a state rooted in a temp dir).
    pub fn with_state(cc: &eframe::CreationContext<'_>, mut state: AppState, demo: bool) -> Self {
        fonts::install(&cc.egui_ctx);
        state.logo = splash::load_logo(&cc.egui_ctx);
        state.engine_icons = splash::load_engine_icons(&cc.egui_ctx);
        let mut dock = default_layout();
        if let Some(saved) = cc.storage.and_then(|s| eframe::get_value::<SavedEditors>(s, SAVED_KEY)) {
            for (title, conn, sql) in saved.editors {
                let conn = conn.filter(|c| state.connection(c).is_some());
                let id = state.new_editor(conn, title, sql);
                push_editor(&mut dock, id);
            }
        }
        if demo {
            state.open_demo(&cc.egui_ctx, true);
        }
        Self { dock, state }
    }

    #[cfg(test)]
    pub fn state_mut(&mut self) -> &mut AppState {
        &mut self.state
    }

    #[cfg(test)]
    pub fn has_tab(&self, tab: Tab) -> bool {
        self.dock.find_tab(&tab).is_some()
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let cmd = Modifiers::COMMAND;
        let sc = |m: Modifiers, k: Key| KeyboardShortcut::new(m, k);
        let pressed = |s: KeyboardShortcut| ctx.input_mut(|i| i.consume_shortcut(&s));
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
            if let Some(conn) = self.state.editors.get(&id).and_then(|d| d.conn.clone()) {
                if pressed(sc(cmd | Modifiers::ALT, Key::C)) {
                    self.state.commit(&conn);
                }
                if pressed(sc(cmd | Modifiers::ALT, Key::R)) {
                    self.state.rollback(&conn);
                }
            }
            if pressed(sc(cmd, Key::W)) {
                self.state.actions.push(Action::CloseTab(Tab::Editor(id)));
            }
            if pressed(sc(cmd | Modifiers::SHIFT, Key::Backspace)) {
                self.state.cancel(id);
            }
        }
        if pressed(sc(cmd, Key::CloseBracket)) {
            self.state.open_new_script();
        }
        if pressed(sc(cmd | Modifiers::SHIFT, Key::N)) {
            self.state.dialog = Some(Dialog::new_connection());
        }
        if pressed(sc(cmd | Modifiers::SHIFT, Key::O)) {
            ctx.memory_mut(|m| m.request_focus(egui::Id::new("search-objects")));
        }
        if pressed(sc(Modifiers::NONE, Key::F4)) {
            navigator::open_selected(&mut self.state);
        }
        if pressed(sc(cmd, Key::S))
            && let Some((_, Tab::Routine(id))) = self.dock.find_active_focused()
        {
            let id = *id;
            self.state.save_routine(id);
        }
        if pressed(sc(Modifiers::NONE, Key::F5)) {
            let ids: Vec<String> = self.state.sessions.keys().cloned().collect();
            ids.iter().for_each(|c| self.state.refresh(c));
            match self.dock.find_active_focused() {
                Some((_, Tab::Table(id))) => {
                    let id = *id;
                    self.state.reload_table(id);
                }
                Some((_, Tab::Routine(id))) => {
                    let id = *id;
                    self.state.reload_routine(id);
                }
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
                    push_editor(&mut self.dock, id);
                    if run {
                        if let Some(d) = self.state.editors.get_mut(&id) {
                            d.selection = 0..0;
                        }
                        self.state.execute(id, ExecMode::Statement, ctx);
                    }
                }
                Action::OpenTable { conn, schema, table } => {
                    let id = self.state.new_table_tab(conn, schema, table);
                    self.focus_or_push(Tab::Table(id));
                }
                Action::OpenRoutine { conn, schema, name } => {
                    let id = self.state.new_routine_tab(conn, schema, name);
                    self.focus_or_push(Tab::Routine(id));
                }
                Action::OpenEr { conn, schema } => {
                    let id = self.state.new_er_tab(conn, schema);
                    self.focus_or_push(Tab::Er(id));
                }
                Action::CloseTab(tab) => {
                    if let Some(path) = self.dock.find_tab(&tab) {
                        self.dock.remove_tab(path);
                    }
                    match tab {
                        Tab::Editor(id) => {
                            self.state.editors.remove(&id);
                            if self.state.active_editor == Some(id) {
                                self.state.active_editor = self.state.editors.keys().max().copied();
                            }
                        }
                        Tab::Table(id) => {
                            self.state.tables.remove(&id);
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
        // results whose edits were just saved are re-read from the database
        for (editor, sql) in std::mem::take(&mut self.state.pending_rerun) {
            self.state.run_statements(editor, vec![sql], ctx);
        }
        // the editor area is never left empty
        if !self.dock.iter_all_tabs().any(|(_, t)| is_center(t)) {
            push_center(&mut self.dock, Tab::Welcome);
        }
    }

    fn focus_or_push(&mut self, tab: Tab) {
        match self.dock.find_tab(&tab) {
            Some(path) => {
                let _ = self.dock.set_active_tab(path);
                self.dock.set_focused_node_and_surface(path.node_path());
            }
            None => {
                push_center(&mut self.dock, tab);
                if let Some(p) = self.dock.find_tab(&Tab::Welcome) {
                    self.dock.remove_tab(p);
                }
            }
        }
    }
}

/// Tabs that live in the central (editor) area.
fn is_center(t: &Tab) -> bool {
    matches!(t, Tab::Editor(_) | Tab::Welcome | Tab::Table(_) | Tab::Routine(_) | Tab::Er(_))
}

fn find_center_leaf(dock: &DockState<Tab>) -> Option<egui_dock::NodePath> {
    dock.iter_all_tabs().find(|(_, t)| is_center(t)).map(|(p, _)| p.node_path())
}

fn push_center(dock: &mut DockState<Tab>, tab: Tab) {
    match find_center_leaf(dock) {
        Some(path) => {
            dock.set_focused_node_and_surface(path);
            dock.push_to_focused_leaf(tab);
        }
        None => {
            // place it right of the navigator
            match dock.find_tab(&Tab::Navigator) {
                Some(p) if p.surface == SurfaceIndex::main() => {
                    dock.main_surface_mut().split_right(p.node, 0.22, vec![tab]);
                }
                _ => dock.push_to_first_leaf(tab),
            }
        }
    }
}

fn push_editor(dock: &mut DockState<Tab>, id: u64) {
    push_center(dock, Tab::Editor(id));
    if let Some(p) = dock.find_tab(&Tab::Welcome) {
        dock.remove_tab(p);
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
        if let Some((_, Tab::Editor(id))) = self.dock.find_active_focused() {
            self.state.active_editor = Some(*id);
        }
        self.shortcuts(&ctx);
        let t = theme::tokens(&ctx);

        egui::Panel::top("menu")
            .frame(egui::Frame::new().fill(t.menu_bg).inner_margin(egui::Margin::symmetric(6, 2)))
            .show(ui, |ui| menu_bar(ui, &mut self.state, &mut self.dock));
        egui::Panel::top("toolbar")
            .exact_size(40.0)
            .frame(egui::Frame::new().fill(t.toolbar_bg).inner_margin(egui::Margin::symmetric(10, 0)))
            .show(ui, |ui| toolbar(ui, &mut self.state));
        egui::Panel::bottom("status")
            .exact_size(24.0)
            .frame(egui::Frame::new().fill(t.status_bg).inner_margin(egui::Margin::symmetric(10, 0)))
            .show(ui, |ui| status_bar(ui, &self.state));
        egui::CentralPanel::default().frame(egui::Frame::new().fill(t.app_bg)).show(ui, |ui| {
            let mut style = egui_dock::Style::from_egui(ui.style());
            dock_style(&mut style, t);
            let mut viewer = Viewer { state: &mut self.state };
            DockArea::new(&mut self.dock)
                .style(style)
                .show_leaf_collapse_buttons(false)
                .show_leaf_close_all_buttons(false)
                .show_inside(ui, &mut viewer);
        });

        dialogs::show(&ctx, &mut self.state);
        toast(&ctx, &mut self.state);
        self.apply_actions(&ctx);
        splash::show(&ctx, &mut self.state);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        let mut ids: Vec<u64> =
            self.dock.iter_all_tabs().filter_map(|(_, t)| if let Tab::Editor(id) = t { Some(*id) } else { None }).collect();
        ids.sort();
        let editors = ids
            .into_iter()
            .filter_map(|id| self.state.editors.get(&id))
            .map(|d| (d.title.clone(), d.conn.clone(), d.sql.clone()))
            .collect();
        eframe::set_value(storage, SAVED_KEY, &SavedEditors { editors });
    }
}

fn dock_style(s: &mut egui_dock::Style, t: &rbeaver_ui::Tokens) {
    let r = egui::CornerRadius::same(t.radius);
    s.main_surface_border_stroke = egui::Stroke::NONE;
    s.dock_area_padding = None;
    s.separator.width = 1.0;
    s.separator.color_idle = t.border;
    s.separator.color_hovered = t.focus;
    s.separator.color_dragged = t.focus;
    s.tab_bar.bg_fill = t.panel;
    s.tab_bar.height = 30.0;
    s.tab_bar.hline_color = t.border;
    s.tab_bar.corner_radius = egui::CornerRadius::ZERO;
    s.tab.tab_body.bg_fill = t.panel;
    s.tab.tab_body.stroke = egui::Stroke::NONE;
    s.tab.tab_body.inner_margin = egui::Margin::ZERO;
    s.tab.hline_below_active_tab_name = true;
    for (st, bg, fg) in [
        (&mut s.tab.active, t.editor_bg, t.text),
        (&mut s.tab.focused, t.editor_bg, t.text),
        (&mut s.tab.active_with_kb_focus, t.editor_bg, t.text),
        (&mut s.tab.focused_with_kb_focus, t.editor_bg, t.text),
        (&mut s.tab.inactive, t.panel, t.text_secondary),
        (&mut s.tab.inactive_with_kb_focus, t.panel, t.text_secondary),
        (&mut s.tab.hovered, t.elevated, t.text),
    ] {
        st.bg_fill = bg;
        st.text_color = fg;
        st.outline_color = t.border;
        st.corner_radius = r;
    }
    s.tab.focused.outline_color = t.focus;
    s.buttons.close_tab_color = t.text_muted;
    s.buttons.close_tab_active_color = t.text;
    s.buttons.close_tab_bg_fill = t.elevated;
    s.overlay.selection_color = t.selection;
}

struct Viewer<'a> {
    state: &'a mut AppState,
}

impl TabViewer for Viewer<'_> {
    type Tab = Tab;

    fn id(&mut self, tab: &mut Tab) -> egui::Id {
        egui::Id::new(("rbeaver-tab", *tab))
    }

    fn title(&mut self, tab: &mut Tab) -> egui::WidgetText {
        match tab {
            Tab::Navigator => "Database Navigator".into(),
            Tab::Welcome => "Welcome".into(),
            Tab::Record => "Record".into(),
            Tab::Table(id) => self.state.tables.get(id).map(|t| t.table.clone()).unwrap_or_default().into(),
            Tab::Routine(id) => {
                let r = self.state.routines.get(id);
                let name = r.map(|r| r.name.clone()).unwrap_or_default();
                let dirty = if r.is_some_and(crate::state::RoutineTab::is_dirty) { "  ●" } else { "" };
                format!("{name}{dirty}").into()
            }
            Tab::Er(id) => {
                let d = self.state.diagrams.get(id);
                let name =
                    d.and_then(|d| d.schema.clone().or_else(|| self.state.connection(&d.conn).map(|c| c.name.clone()))).unwrap_or_default();
                format!("ER · {name}").into()
            }
            Tab::Editor(id) => {
                let doc = self.state.editors.get(id);
                let title = doc.map(|d| d.title.clone()).unwrap_or_default();
                let conn = doc.and_then(|d| d.conn.as_deref()).and_then(|c| self.state.connection(c)).map(|c| c.name.clone());
                let running = if doc.is_some_and(|d| d.running) { "  ●" } else { "" };
                match conn {
                    Some(c) => format!("{title}  ·  {c}{running}").into(),
                    None => format!("{title}{running}").into(),
                }
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Tab) {
        match tab {
            Tab::Navigator => navigator::ui(ui, self.state),
            Tab::Welcome => editor::welcome(ui, self.state),
            Tab::Record => editor::record_panel(ui, self.state),
            Tab::Table(id) => table::ui(ui, self.state, *id),
            Tab::Routine(id) => routine::ui(ui, self.state, *id),
            Tab::Er(id) => er::ui(ui, self.state, *id),
            Tab::Editor(id) => editor::ui(ui, self.state, *id),
        }
    }

    fn is_closeable(&self, tab: &Tab) -> bool {
        is_center(tab)
    }

    fn on_close(&mut self, tab: &mut Tab) -> egui_dock::widgets::tab_viewer::OnCloseResponse {
        match tab {
            Tab::Editor(id) => {
                self.state.editors.remove(id);
                if self.state.active_editor == Some(*id) {
                    self.state.active_editor = None;
                }
            }
            Tab::Table(id) => {
                self.state.tables.remove(id);
            }
            Tab::Routine(id) => {
                self.state.routines.remove(id);
            }
            Tab::Er(id) => {
                self.state.diagrams.remove(id);
            }
            _ => {}
        }
        egui_dock::widgets::tab_viewer::OnCloseResponse::Close
    }

    fn scroll_bars(&self, _tab: &Tab) -> [bool; 2] {
        [false, false]
    }

    fn allowed_in_windows(&self, _tab: &mut Tab) -> bool {
        false
    }
}

// --------------------------------------------------------------------------- chrome

fn shortcut_item(ui: &mut egui::Ui, label: &str, keys: &str) -> bool {
    ui.add(egui::Button::new(label).shortcut_text(keys)).clicked()
}

fn menu_bar(ui: &mut egui::Ui, s: &mut AppState, dock: &mut DockState<Tab>) {
    let ctx = ui.ctx().clone();
    egui::MenuBar::new().ui(ui, |ui| {
        ui.menu_button("File", |ui| {
            if shortcut_item(ui, "New Connection…", "Ctrl+Shift+N") {
                s.dialog = Some(Dialog::new_connection());
            }
            if shortcut_item(ui, "New SQL Script", "Ctrl+]") {
                s.open_new_script();
            }
            if ui.button("Open Demo Database").clicked() {
                s.open_demo(&ctx, false);
            }
            if ui.button("Import DBeaver Connections").on_hover_text("Reads data-sources.json from your DBeaver workspace").clicked() {
                s.import_dbeaver(None);
            }
            ui.separator();
            if shortcut_item(ui, "Close Tab", "Ctrl+W")
                && let Some(id) = s.active_editor
            {
                s.actions.push(Action::CloseTab(Tab::Editor(id)));
            }
            if shortcut_item(ui, "Exit", "Ctrl+Q") {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
        ui.menu_button("Edit", |ui| {
            if shortcut_item(ui, "Toggle Line Comment", "Ctrl+/")
                && let Some(id) = s.active_editor
            {
                editor::toggle_comment(s, id);
            }
            if shortcut_item(ui, "Format SQL", "Ctrl+Shift+F")
                && let Some(id) = s.active_editor
            {
                editor::format_sql(s, id);
            }
        });
        ui.menu_button("Navigate", |ui| {
            if shortcut_item(ui, "Search Objects", "Ctrl+Shift+O") {
                ctx.memory_mut(|m| m.request_focus(egui::Id::new("search-objects")));
            }
        });
        ui.menu_button("Search", |ui| {
            if ui.button("Filter Navigator").clicked() {
                ctx.memory_mut(|m| m.request_focus(egui::Id::new("nav-filter")));
            }
        });
        ui.menu_button("SQL Editor", |ui| {
            let id = s.active_editor;
            ui.add_enabled_ui(id.is_some(), |ui| {
                let id = id.unwrap_or_default();
                if shortcut_item(ui, "Execute SQL Statement", "Ctrl+Enter") {
                    s.execute(id, ExecMode::Statement, &ctx);
                }
                if shortcut_item(ui, "Execute SQL Script", "Alt+X") {
                    s.execute(id, ExecMode::Script, &ctx);
                }
                if shortcut_item(ui, "Explain Execution Plan", "Ctrl+Shift+E") {
                    s.execute(id, ExecMode::Explain, &ctx);
                }
                if shortcut_item(ui, "Cancel Query", "Ctrl+Shift+Backspace") {
                    s.cancel(id);
                }
                ui.separator();
                if shortcut_item(ui, "Format SQL", "Ctrl+Shift+F") {
                    editor::format_sql(s, id);
                }
                if shortcut_item(ui, "Content Assist", "Ctrl+Space") {
                    ctx.input_mut(|i| {
                        i.events.push(egui::Event::Key {
                            key: Key::Space,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: Modifiers::COMMAND,
                        })
                    });
                }
            });
            ui.separator();
            if shortcut_item(ui, "New SQL Script", "Ctrl+]") {
                s.open_new_script();
            }
        });
        ui.menu_button("Database", |ui| {
            if shortcut_item(ui, "New Connection…", "Ctrl+Shift+N") {
                s.dialog = Some(Dialog::new_connection());
            }
            if shortcut_item(ui, "Refresh", "F5") {
                let ids: Vec<String> = s.sessions.keys().cloned().collect();
                ids.iter().for_each(|c| s.refresh(c));
            }
            ui.separator();
            let conn = s.active_editor.and_then(|id| s.editors.get(&id)).and_then(|d| d.conn.clone());
            let tx = conn.as_deref().and_then(|c| s.tx.get(c)).copied().unwrap_or_default();
            ui.add_enabled_ui(conn.is_some(), |ui| {
                let conn = conn.clone().unwrap_or_default();
                if ui.radio(!tx.manual, "Auto-commit").clicked() {
                    s.set_manual(&conn, false);
                }
                if ui.radio(tx.manual, "Manual commit").clicked() {
                    s.set_manual(&conn, true);
                }
                if ui.add_enabled(tx.pending > 0, egui::Button::new("Commit").shortcut_text("Ctrl+Alt+C")).clicked() {
                    s.commit(&conn);
                }
                if ui.add_enabled(tx.pending > 0, egui::Button::new("Rollback").shortcut_text("Ctrl+Alt+R")).clicked() {
                    s.rollback(&conn);
                }
            });
            ui.separator();
            if ui.button("Disconnect All").clicked() {
                let ids: Vec<String> = s.sessions.keys().cloned().collect();
                ids.iter().for_each(|c| s.disconnect(c));
            }
        });
        ui.menu_button("Window", |ui| {
            ui.menu_button("Theme", |ui| {
                for th in Theme::ALL {
                    if ui.radio(s.theme == th, th.label()).clicked() {
                        s.set_theme(th);
                    }
                }
            });
            if ui.button("Preferences…").clicked() {
                s.dialog = Some(Dialog::Preferences);
            }
            if ui.button("Reset Layout").clicked() {
                let editors: Vec<u64> =
                    dock.iter_all_tabs().filter_map(|(_, t)| if let Tab::Editor(id) = t { Some(*id) } else { None }).collect();
                *dock = default_layout();
                for id in editors {
                    push_editor(dock, id);
                }
            }
        });
        ui.menu_button("Help", |ui| {
            if ui.button("Keyboard Shortcuts").clicked() {
                s.dialog = Some(Dialog::Shortcuts);
            }
            if ui.button("About RBeaver").clicked() {
                s.dialog = Some(Dialog::About(Default::default()));
            }
        });
    });
}

fn separator(ui: &mut egui::Ui) {
    let t = theme::tokens(ui.ctx());
    let (r, _) = ui.allocate_exact_size(Vec2::new(9.0, 22.0), egui::Sense::hover());
    ui.painter().vline(r.center().x, r.y_range(), egui::Stroke::new(1.0, t.border));
}

fn toolbar(ui: &mut egui::Ui, s: &mut AppState) {
    let ctx = ui.ctx().clone();
    let t = theme::tokens(&ctx);
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        // active connection of the current editor
        let editor = s.active_editor;
        let current = editor.and_then(|id| s.editors.get(&id)).and_then(|d| d.conn.clone());
        let label = current.as_deref().and_then(|c| s.connection(c)).map(|c| c.name.clone()).unwrap_or_else(|| "No connection".into());
        let mut chosen = None;
        ui.add_enabled_ui(editor.is_some(), |ui| {
            egui::ComboBox::from_id_salt("active-connection")
                .width(190.0)
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for c in &s.connections {
                        if ui
                            .selectable_label(current.as_deref() == Some(c.id.as_str()), format!("{}  ·  {}", c.name, c.engine.label()))
                            .clicked()
                        {
                            chosen = Some(c.id.clone());
                        }
                    }
                })
                .response
                .on_hover_text("Active connection of this script");
        });
        if let (Some(c), Some(id)) = (chosen, editor) {
            if let Some(d) = s.editors.get_mut(&id) {
                d.conn = Some(c.clone());
            }
            s.connect(&c, &ctx);
        }
        let dot = match current.as_deref() {
            Some(c) if s.is_connected(c) => t.success,
            Some(c) if s.conn_state.contains_key(c) => t.warning,
            _ => t.text_muted,
        };
        let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
        ui.painter().circle_filled(r.center(), 3.5, dot);
        separator(ui);

        // transaction mode + commit / rollback
        let tx = current.as_deref().and_then(|c| s.tx.get(c)).copied().unwrap_or_default();
        ui.add_enabled_ui(current.is_some(), |ui| {
            let conn = current.clone().unwrap_or_default();
            let label =
                |txt: &str, on: bool| if on { RichText::new(txt).font(fonts::semibold(12.0)) } else { RichText::new(txt).size(12.0) };
            if ui
                .add(egui::Button::selectable(!tx.manual, label("Auto", !tx.manual)))
                .on_hover_text("Auto-commit: every statement is committed immediately")
                .clicked()
            {
                s.set_manual(&conn, false);
            }
            if ui
                .add(egui::Button::selectable(tx.manual, label("Manual", tx.manual)))
                .on_hover_text("Manual commit: changes stay in a transaction until you commit or roll back")
                .clicked()
            {
                s.set_manual(&conn, true);
            }
            let pending = tx.pending > 0;
            if icons::tool_button(ui, Icon::Check, t.success, None, "Commit (Ctrl+Alt+C)", pending).clicked() {
                s.commit(&conn);
            }
            if icons::tool_button(ui, Icon::Undo, t.danger, None, "Rollback (Ctrl+Alt+R)", pending).clicked() {
                s.rollback(&conn);
            }
            if tx.manual {
                let (text, color) =
                    if pending { (format!("{} pending", tx.pending), t.warning) } else { ("no changes".to_string(), t.text_muted) };
                ui.label(RichText::new(text).size(11.5).color(color));
            }
        });
        separator(ui);

        if icons::tool_button(ui, Icon::File, t.icon, None, "New SQL script (Ctrl+])", true).clicked() {
            s.open_new_script();
        }
        let running = editor.and_then(|id| s.editors.get(&id)).is_some_and(|d| d.running);
        let can_run = editor.is_some() && !running;
        if icons::tool_button(ui, Icon::Play, t.success, Some("Ctrl+Enter"), "Execute SQL statement (Ctrl+Enter)", can_run).clicked()
            && let Some(id) = editor
        {
            s.execute(id, ExecMode::Statement, &ctx);
        }
        if icons::tool_button(ui, Icon::Script, t.success, None, "Execute SQL script (Alt+X)", can_run).clicked()
            && let Some(id) = editor
        {
            s.execute(id, ExecMode::Script, &ctx);
        }
        if icons::tool_button(ui, Icon::Plan, t.icon, None, "Explain execution plan (Ctrl+Shift+E)", can_run).clicked()
            && let Some(id) = editor
        {
            s.execute(id, ExecMode::Explain, &ctx);
        }
        if icons::tool_button(ui, Icon::Stop, t.danger, None, "Cancel running query", running).clicked()
            && let Some(id) = editor
        {
            s.cancel(id);
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let edit = egui::TextEdit::singleline(&mut s.nav_filter)
                .id(egui::Id::new("search-objects"))
                .hint_text("Search objects")
                .desired_width(260.0);
            ui.add(edit).on_hover_text("Filter the Database Navigator (Ctrl+Shift+O)");
            icons::icon(ui, Icon::Search, t.text_muted, 16.0);
        });
    });
}

fn status_bar(ui: &mut egui::Ui, s: &AppState) {
    let t = theme::tokens(ui.ctx());
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        let small = |txt: String, c| RichText::new(txt).size(11.5).color(c);
        let doc = s.active_editor.and_then(|id| s.editors.get(&id));
        let conn = doc.and_then(|d| d.conn.as_deref()).and_then(|c| s.connection(c));
        match conn {
            Some(c) => {
                let (dot, ver) = match s.conn_state.get(&c.id) {
                    Some(crate::state::ConnState::Connected { version, .. }) => (t.success, version.clone()),
                    Some(crate::state::ConnState::Connecting) => (t.warning, "connecting…".into()),
                    Some(crate::state::ConnState::Failed(_)) => (t.danger, "failed".into()),
                    None => (t.text_muted, "not connected".into()),
                };
                let (r, _) = ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 3.5, dot);
                ui.label(RichText::new(&c.name).size(11.5).color(t.status_text).strong());
                ui.label(small(ver, t.status_text));
                let tx = s.tx.get(&c.id).copied().unwrap_or_default();
                let mode = match (tx.manual, tx.pending) {
                    (false, _) => "Auto-commit".to_string(),
                    (true, 0) => "Manual commit".to_string(),
                    (true, n) => format!("Manual commit · {n} pending"),
                };
                ui.label(small(mode, if tx.pending > 0 { t.warning } else { t.status_text }));
            }
            None => {
                ui.label(small("No active connection".into(), t.status_text));
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(small(format!("RBeaver {}", env!("CARGO_PKG_VERSION")), t.status_text));
            if let Some(d) = doc {
                ui.label(small("SQL".into(), t.status_text));
                ui.label(small("LF".into(), t.status_text));
                ui.label(small("UTF-8".into(), t.status_text));
                let (l, c) = rbeaver_core::sql::line_col(&d.sql, d.cursor());
                ui.label(small(format!("Ln {l}, Col {c}"), t.status_text));
            }
        });
    });
}

fn toast(ctx: &egui::Context, s: &mut AppState) {
    let Some((msg, ok)) = s.toast.clone() else { return };
    let t = theme::tokens(ctx);
    let mut close = false;
    egui::Area::new(egui::Id::new("toast")).anchor(egui::Align2::RIGHT_BOTTOM, [-16.0, -36.0]).show(ctx, |ui| {
        egui::Frame::popup(ui.style()).fill(t.elevated).show(ui, |ui| {
            ui.horizontal(|ui| {
                icons::icon(ui, if ok { Icon::Check } else { Icon::Close }, if ok { t.success } else { t.danger }, 16.0);
                ui.label(&msg);
                if ui.small_button("Dismiss").clicked() {
                    close = true;
                }
            });
        });
    });
    if close {
        s.toast = None;
    }
}
