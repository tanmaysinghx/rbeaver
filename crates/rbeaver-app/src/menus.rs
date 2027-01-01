//! The main menu bar, item for item as DBeaver 26.3 (reference: `design/reference/dbeaver-26.3-linux/light-menu-*.png`).
//! Items RBeaver can't do yet are shown disabled, never hidden, so the menus read exactly like DBeaver's.

use egui::{Align2, Key, Modifiers, Rect, Sense, Vec2, pos2};
use rbeaver_ui::icons::{self, Icon};
use rbeaver_ui::{Theme, theme};

use crate::dialogs::Dialog;
use crate::state::{Action, AppState, ExecMode, Tab};
use crate::workbench::Workbench;
use crate::{editor, navigator};

const ROW_H: f32 = 27.0;

/// Each menu's width in DBeaver 26.3 (measured from the reference shots); submenus use `SUB_W`.
fn menu_width(title: &str) -> f32 {
    match title {
        "File" => 300.0,
        "Edit" => 404.0,
        "Navigate" => 342.0,
        "Search" => 273.0,
        "SQL Editor" => 424.0,
        "Database" => 398.0,
        "Window" => 260.0,
        _ => 260.0,
    }
}
const SUB_W: f32 = 280.0;

/// One menu row: icon column, label, right-aligned shortcut, optional checkmark. Returns true when clicked.
fn item(ui: &mut egui::Ui, icon: Option<Icon>, label: &str, keys: &str, enabled: bool) -> bool {
    let r = row(ui, icon, None, label, keys, enabled, false);
    clicked(ui, r)
}

fn check(ui: &mut egui::Ui, icon: Option<Icon>, label: &str, on: bool, enabled: bool) -> bool {
    let r = row(ui, icon, Some(on), label, "", enabled, false);
    clicked(ui, r)
}

fn clicked(ui: &mut egui::Ui, resp: egui::Response) -> bool {
    let c = resp.clicked();
    if c {
        ui.close();
    }
    c
}

/// Draw one row at the menu's full width and return its response.
fn row(
    ui: &mut egui::Ui,
    icon: Option<Icon>,
    checked: Option<bool>,
    label: &str,
    keys: &str,
    enabled: bool,
    submenu: bool,
) -> egui::Response {
    let t = theme::tokens(ui.ctx());
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, ROW_H), if enabled { Sense::click() } else { Sense::hover() });
    // expose the label to accessibility (screen readers, kittest)
    resp.widget_info(|| match checked {
        Some(on) => egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, on, label),
        None => egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label),
    });
    let p = ui.painter();
    let hovered = enabled && resp.hovered();
    if hovered {
        p.rect_filled(rect, 0.0, t.tree_selection);
    }
    let fg = if !enabled {
        t.text_muted
    } else if hovered {
        t.tree_selection_text
    } else {
        t.text
    };
    // fixed columns: [check 16][icon 22][label …][shortcut / chevron]
    let mut x = rect.left() + 8.0;
    if let Some(on) = checked {
        let b = Rect::from_center_size(pos2(x + 6.0, rect.center().y), Vec2::splat(12.0));
        p.rect_stroke(b, 1.5, egui::Stroke::new(1.2, fg), egui::StrokeKind::Inside);
        if on {
            icons::paint(p, b.shrink(1.0), Icon::Check, fg);
        }
        x += 16.0;
    }
    if let Some(ic) = icon {
        let color = if enabled { t.accent } else { t.text_muted };
        icons::paint(p, Rect::from_center_size(pos2(x + 8.0, rect.center().y), Vec2::splat(16.0)), ic, if hovered { fg } else { color });
    }
    if icon.is_some() || checked.is_none() {
        x += 22.0;
    }
    let font = egui::FontId::proportional(rbeaver_ui::fonts::UI_SIZE);
    p.text(pos2(x, rect.center().y), Align2::LEFT_CENTER, label, font.clone(), fg);
    if submenu {
        icons::paint(p, Rect::from_center_size(pos2(rect.right() - 12.0, rect.center().y), Vec2::splat(12.0)), Icon::ChevronRight, fg);
    } else if !keys.is_empty() {
        let kc = if hovered { fg } else { t.text_muted };
        p.text(pos2(rect.right() - 10.0, rect.center().y), Align2::RIGHT_CENTER, keys, font, kc);
    }
    resp
}

/// A submenu row: same columns as the other rows, DBeaver's chevron, and the submenu opening at the right edge.
fn sub(ui: &mut egui::Ui, icon: Option<Icon>, label: &str, enabled: bool, add: impl FnOnce(&mut egui::Ui)) {
    let resp = row(ui, icon, None, label, "", enabled, true);
    if enabled {
        egui::containers::menu::SubMenu::default().show(ui, &resp, |ui| {
            ui.set_width(SUB_W);
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui);
        });
    }
}

fn sep(ui: &mut egui::Ui) {
    let t = theme::tokens(ui.ctx());
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, egui::Stroke::new(1.0, t.border));
}

/// A top-level menu title with DBeaver's mnemonic underline under `mnemonic` (char index).
fn top(ui: &mut egui::Ui, title: &str, mnemonic: usize, add: impl FnOnce(&mut egui::Ui)) {
    let resp = ui.menu_button(title, |ui| {
        ui.set_width(menu_width(title));
        ui.spacing_mut().item_spacing.y = 0.0;
        add(ui);
    });
    let t = theme::tokens(ui.ctx());
    let r = resp.response.rect;
    let font = egui::FontId::proportional(rbeaver_ui::fonts::UI_SIZE);
    let pre: String = title.chars().take(mnemonic).collect();
    let ch: String = title.chars().skip(mnemonic).take(1).collect();
    let x0 = ui.painter().layout_no_wrap(pre, font.clone(), t.text).size().x;
    let cw = ui.painter().layout_no_wrap(ch, font.clone(), t.text).size().x;
    let left = r.center().x - ui.painter().layout_no_wrap(title.into(), font, t.text).size().x / 2.0;
    let y = r.center().y + 8.0;
    ui.painter().hline((left + x0)..=(left + x0 + cw), y, egui::Stroke::new(1.0, t.text));
}

pub fn menu_bar(ui: &mut egui::Ui, s: &mut AppState, wb: &mut Workbench) {
    let ctx = ui.ctx().clone();
    let editor_id = s.active_editor;
    let has_editor = editor_id.is_some();
    let conn = s.active_conn.clone();
    let connected = conn.as_deref().is_some_and(|c| s.is_connected(c));
    let running = editor_id.and_then(|id| s.editors.get(&id)).is_some_and(|d| d.running);
    let tx = conn.as_deref().and_then(|c| s.tx.get(c)).copied().unwrap_or_default();
    egui::MenuBar::new().ui(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.spacing_mut().button_padding = Vec2::new(8.0, 4.0);
        top(ui, "File", 0, |ui| {
            sub(ui, None, "Recent editors", false, |_| {});
            if item(ui, Some(Icon::Folder), "Open File...", "Ctrl+O", true) {
                s.open_file_dialog();
            }
            if item(ui, Some(Icon::File), "New", "Ctrl+N", true) {
                s.open_new_script();
            }
            if item(ui, Some(Icon::Save), "Save", "Ctrl+S", has_editor || wb.active_routine().is_some()) {
                save_active(s, wb);
            }
            item(ui, Some(Icon::Save), "Save As", "", false);
            if item(ui, Some(Icon::Save), "Save All", "Shift+Ctrl+S", true) {
                s.save_all_scripts();
            }
            if item(ui, None, "Close", "Ctrl+W", wb.active().is_some())
                && let Some(tab) = wb.active()
            {
                s.actions.push(Action::CloseTab(tab));
            }
            item(ui, Some(Icon::File), "Print", "Ctrl+P", false);
            item(ui, Some(Icon::File), "Rename", "F2", false);
            item(ui, Some(Icon::Refresh), "Refresh", "F5", false);
            sep(ui);
            sub(ui, Some(Icon::Download), "Import", true, |ui| {
                if item(ui, None, "DBeaver connections (data-sources.json)", "", true) {
                    s.import_dbeaver(None);
                }
            });
            item(ui, Some(Icon::Export), "Export", "", false);
            sep(ui);
            item(ui, Some(Icon::Gear), "Properties", "Alt+Enter", false);
            sep(ui);
            if item(ui, None, "Exit", "", true) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            sub(ui, None, "Switch Workspace", false, |_| {});
        });
        top(ui, "Edit", 0, |ui| {
            item(ui, Some(Icon::Grid), "Toggle Block Selection Mode", "Shift+Alt+A", false);
            sep(ui);
            item(ui, Some(Icon::Undo), "Undo", "Ctrl+Z", false);
            item(ui, None, "Redo", "Shift+Ctrl+Z", false);
            if item(ui, None, "Cut", "Ctrl+X", has_editor) {
                ctx.input_mut(|i| i.events.push(egui::Event::Cut));
            }
            if item(ui, Some(Icon::RowCopy), "Copy", "Ctrl+C", true) {
                ctx.input_mut(|i| i.events.push(egui::Event::Copy));
            }
            item(ui, None, "Copy SQL as source code", "Shift+Ctrl+C", false);
            item(ui, Some(Icon::File), "Paste", "Ctrl+V", false);
            item(ui, Some(Icon::Trash), "Delete", "Delete", false);
            if item(ui, None, "Select All", "Ctrl+A", has_editor) {
                ctx.input_mut(|i| {
                    i.events.push(egui::Event::Key {
                        key: Key::A,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::COMMAND,
                    })
                });
            }
            sep(ui);
            item(ui, None, "Find Next", "Ctrl+K", false);
            item(ui, None, "Find Previous", "", false);
            item(ui, None, "Incremental Find Next", "Ctrl+J", false);
            item(ui, None, "Incremental Find Previous", "", false);
            item(ui, Some(Icon::Search), "Find and Replace", "Ctrl+F", false);
            sep(ui);
            sub(ui, None, "Format", has_editor, |ui| {
                if item(ui, None, "Format SQL", "Shift+Ctrl+F", true)
                    && let Some(id) = editor_id
                {
                    editor::format_sql(s, id);
                }
            });
            sep(ui);
            item(ui, Some(Icon::Record), "Generate UUID", "Shift+Ctrl+Alt+U", false);
            sep(ui);
            if item(ui, None, "Toggle Line Comment", "Ctrl+/", has_editor)
                && let Some(id) = editor_id
            {
                editor::toggle_comment(s, id);
            }
            item(ui, None, "Toggle Block Comment", "Shift+Ctrl+/", false);
            sep(ui);
            item(ui, None, "Show Tooltip Description", "F2", false);
            sep(ui);
            item(ui, None, "Word Completion", "Shift+Ctrl+Space", false);
            item(ui, None, "Quick Fix", "Ctrl+1", false);
            sep(ui);
            if item(ui, None, "SQL Assist", "Ctrl+Space", has_editor) {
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
            item(ui, None, "SQL Template", "Ctrl+Alt+Space", false);
            item(ui, None, "SQL Context Information", "F2", false);
            if item(ui, None, "Format SQL", "Shift+Ctrl+F", has_editor)
                && let Some(id) = editor_id
            {
                editor::format_sql(s, id);
            }
            item(ui, None, "Set Encoding...", "", false);
        });
        top(ui, "Navigate", 0, |ui| {
            item(ui, Some(Icon::Prev), "Previous Edit Location", "Ctrl+Q", false);
            item(ui, Some(Icon::Next), "Next Edit Location", "", false);
            sub(ui, None, "Data", false, |_| {});
            if item(ui, None, "Open Database Object ...", "Shift+Ctrl+D", true) {
                ctx.memory_mut(|m| m.request_focus(egui::Id::new("nav-filter")));
            }
            item(ui, None, "Open Resource", "Shift+Ctrl+R", false);
            item(ui, None, "Go to Line...", "Ctrl+L", false);
            sep(ui);
            item(ui, None, "Backward History", "", false);
            item(ui, None, "Forward History", "", false);
            sep(ui);
            item(ui, None, "Next query", "", false);
            item(ui, None, "Previous query", "", false);
            item(ui, None, "Go to matching bracket", "Shift+Ctrl+[", false);
            item(ui, None, "Select to the matching bracket", "Shift+Ctrl+]", false);
            sep(ui);
            item(ui, None, "Next Annotation", "Ctrl+.", false);
            item(ui, None, "Previous Annotation", "Ctrl+,", false);
        });
        top(ui, "Search", 2, |ui| {
            if item(ui, Some(Icon::Search), "Search...", "Ctrl+H", true) {
                ctx.memory_mut(|m| m.request_focus(egui::Id::new("search-objects")));
            }
            item(ui, Some(Icon::File), "File...", "", false);
            if item(ui, Some(Icon::Database), "DB Metadata", "", true) {
                ctx.memory_mut(|m| m.request_focus(egui::Id::new("nav-filter")));
            }
            item(ui, Some(Icon::TextView), "DB Full-Text", "", false);
            sep(ui);
            sub(ui, None, "Text", false, |_| {});
            sep(ui);
            item(ui, None, "Quick Search...", "Shift+Ctrl+Alt+F", false);
        });
        top(ui, "SQL Editor", 0, |ui| {
            if item(ui, Some(Icon::SqlScroll), "Open SQL script", "F3", true) {
                s.open_file_dialog();
            }
            item(ui, Some(Icon::SqlScroll), "Last edited SQL script", "Ctrl+Enter", false);
            if item(ui, Some(Icon::SqlScroll), "New SQL script", "Ctrl+]", true) {
                s.open_new_script();
            }
            item(ui, Some(Icon::Console), "Open SQL console", "Ctrl+Alt+Enter", false);
            sep(ui);
            let can_run = has_editor && !running;
            if item(ui, Some(Icon::Play), "Execute SQL query", "Ctrl+Enter", can_run)
                && let Some(id) = editor_id
            {
                s.execute(id, ExecMode::Statement, &ctx);
            }
            item(ui, Some(Icon::PlayAdd), "Execute SQL in new tab", "Ctrl+Backslash", false);
            if item(ui, Some(Icon::Script), "Execute SQL script", "Alt+X", can_run)
                && let Some(id) = editor_id
            {
                s.execute(id, ExecMode::Script, &ctx);
            }
            item(ui, Some(Icon::Script), "Execute SQL Script natively", "Alt+N", false);
            item(ui, None, "Execute SQL script from the position", "Alt+P", false);
            item(ui, Some(Icon::PlayAdd), "Execute queries in separate tabs", "Shift+Ctrl+Alt+X", false);
            if item(ui, Some(Icon::Stop), "Cancel active query", "", running)
                && let Some(id) = editor_id
            {
                s.cancel(id);
            }
            item(ui, None, "Select row count", "", false);
            item(ui, None, "Select all rows", "Shift+Ctrl+Alt+A", false);
            item(ui, None, "Evaluate SQL expression", "Ctrl+Alt+'", false);
            sep(ui);
            if item(ui, Some(Icon::Ai), "AI assistant", "Ctrl+I", true) {
                s.actions.push(Action::ShowAi);
            }
            item(ui, Some(Icon::Panels), "Show multiple results in a single tab", "", false);
            sep(ui);
            if item(ui, Some(Icon::Plan), "Explain Execution Plan", "Shift+Ctrl+E", can_run)
                && let Some(id) = editor_id
            {
                s.execute(id, ExecMode::Explain, &ctx);
            }
            item(ui, Some(Icon::Plan), "Load Execution Plan", "", false);
            sep(ui);
            item(ui, Some(Icon::Download), "Import SQL script", "Shift+Ctrl+Alt+O", false);
            item(ui, Some(Icon::Export), "Export SQL script", "", false);
            sep(ui);
            sub(ui, None, "Panels", false, |_| {});
            sub(ui, None, "Layout", false, |_| {});
            sep(ui);
            sub(ui, None, "Context", false, |_| {});
            sep(ui);
            check(ui, None, "Auto-sync connection with navigator", false, false);
            sub(ui, None, "Open separate connection", false, |_| {});
        });
        top(ui, "Database", 0, |ui| {
            if item(ui, Some(Icon::PlugAdd), "New Database Connection", "Shift+Ctrl+N", true) {
                s.dialog = Some(Dialog::new_connection());
            }
            item(ui, Some(Icon::Database), "New Connection from JDBC URL", "", false);
            item(ui, Some(Icon::Database), "Driver Manager", "", false);
            sep(ui);
            let target = conn.clone().or_else(|| s.nav_selected.as_ref().and_then(|k| k.split('/').next().map(str::to_owned)));
            let target_connected = target.as_deref().is_some_and(|c| s.is_connected(c));
            if item(ui, Some(Icon::Plug), "Connect", "", target.is_some() && !target_connected)
                && let Some(c) = &target
            {
                s.connect(c, &ctx);
            }
            if item(ui, Some(Icon::Reconnect), "Invalidate/Reconnect", "", target_connected)
                && let Some(c) = &target
            {
                s.refresh(c);
            }
            if item(ui, Some(Icon::Disconnect), "Disconnect", "", target_connected)
                && let Some(c) = &target
            {
                s.disconnect(c);
            }
            if item(ui, None, "Disconnect All", "", !s.sessions.is_empty()) {
                let ids: Vec<String> = s.sessions.keys().cloned().collect();
                ids.iter().for_each(|c| s.disconnect(c));
            }
            let others = s.sessions.len() > usize::from(target_connected);
            if item(ui, None, "Disconnect Others", "", target_connected && others) {
                let ids: Vec<String> = s.sessions.keys().filter(|k| Some(k.as_str()) != target.as_deref()).cloned().collect();
                ids.iter().for_each(|c| s.disconnect(c));
            }
            sep(ui);
            let c = conn.clone().unwrap_or_default();
            if item(ui, Some(Icon::Commit), "Commit", "Ctrl+4", connected && tx.pending > 0) {
                s.commit(&c);
            }
            if item(ui, Some(Icon::Rollback), "Rollback", "Ctrl+8", connected && tx.pending > 0) {
                s.rollback(&c);
            }
            sub(ui, None, "Transaction mode", connected, |ui| {
                if check(ui, None, "Auto-Commit", !tx.manual, true) {
                    s.set_manual(&c, false);
                }
                if check(ui, None, "Manual Commit", tx.manual, true) {
                    s.set_manual(&c, true);
                }
            });
            item(ui, Some(Icon::TxLog), "Transaction log", "", false);
            item(ui, None, "Pending transactions", "", false);
            check(ui, Some(Icon::Lock), "Read-only", conn.as_deref().and_then(|c| s.connection(c)).is_some_and(|c| c.read_only), false);
            sep(ui);
            item(ui, Some(Icon::Gauge), "Open Dashboard", "Shift+Ctrl+Alt+B", false);
            sub(ui, None, "Tools", false, |_| {});
            item(ui, None, "Context tools", "Alt+`", false);
            sub(ui, Some(Icon::Tasks), "Tasks", false, |_| {});
        });
        top(ui, "Window", 0, |ui| {
            item(ui, None, "Open in New Window", "", false);
            sub(ui, None, "Editor", false, |_| {});
            sub(ui, None, "Appearance", true, |ui| {
                for th in Theme::ALL {
                    if th == Theme::FIRST_OWN {
                        sep(ui);
                    }
                    if check(ui, None, th.label(), s.theme == th, true) {
                        s.set_theme(th);
                    }
                }
            });
            sep(ui);
            for (tab, icon, label) in [
                (Tab::Navigator, Icon::Database, "Connections"),
                (Tab::Projects, Icon::Panels, "Projects"),
                (Tab::Files, Icon::Panels, "Files"),
                (Tab::AiChat, Icon::Ai, "AI Chat"),
            ] {
                if check(ui, Some(icon), label, wb.is_open(tab), true) {
                    wb.toggle_view(tab);
                }
            }
            check(ui, Some(Icon::Tasks), "Database Tasks", false, false);
            sub(ui, None, "Show View", false, |_| {});
            sep(ui);
            item(ui, None, "Customize Perspective", "", false);
            if item(ui, None, "Reset Perspective", "", true) {
                wb.reset();
            }
            sep(ui);
            sub(ui, None, "Navigation", false, |_| {});
            sep(ui);
            if item(ui, None, "Preferences", "", true) {
                s.dialog = Some(Dialog::preferences(s));
            }
        });
        top(ui, "Help", 0, |ui| {
            if item(ui, None, "About", "", true) {
                s.dialog = Some(Dialog::About(Default::default()));
            }
            item(ui, None, "Help Contents", "", false);
            item(ui, None, "Installation Information", "", false);
            if item(ui, Some(Icon::Database), "Create Sample Database", "", true) {
                s.open_demo(&ctx, false);
            }
            if item(ui, None, "Show Active Keybindings...", "", true) {
                s.dialog = Some(Dialog::Shortcuts);
            }
            item(ui, None, "Show \"Tip of the day\"", "", false);
            item(ui, None, "Show Product Configuration...", "", false);
            item(ui, None, "Show End-User License Agreement", "", false);
            let idle = !matches!(s.update_status, crate::update::Status::Checking | crate::update::Status::Downloading(..));
            if item(ui, Some(Icon::Download), "Check for Updates", "", idle) {
                s.check_for_updates(true, &ctx);
            }
            item(ui, None, "Install New Software...", "", false);
            item(ui, None, "Collect Diagnostic Info", "", false);
            item(ui, None, "Reset Settings...", "", false);
            if item(ui, None, "Clear History...", "", !s.history.entries.is_empty()) {
                s.clear_history();
            }
        });
    });
}

/// Ctrl+S on whatever is active: a script file or a routine.
pub fn save_active(s: &mut AppState, wb: &Workbench) {
    match wb.active() {
        Some(Tab::Editor(id)) => s.save_script(id),
        Some(Tab::Routine(id)) => s.save_routine(id),
        _ => {}
    }
}

/// F4 / Enter on the navigator selection (kept here so the menu and keyboard share it).
pub fn open_selected(s: &mut AppState) {
    navigator::open_selected(s);
}
