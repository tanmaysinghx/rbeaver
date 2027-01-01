//! "Find Actions" (Ctrl+3): type a few letters to run a command or to open a table or a script.

use egui::{Align2, Key, Modifiers, Rect, RichText, Sense, Stroke, Vec2, pos2};
use rbeaver_core::complete::Catalog;
use rbeaver_ui::icons::{self, Icon};
use rbeaver_ui::{Theme, fonts, theme, widgets};

use crate::dialogs::Dialog;
use crate::state::{Action, AppState, ConnState, ExecMode, Tab};
use crate::workbench::Workbench;

const WIDTH: f32 = 560.0;
const ROW_H: f32 = 22.0;
/// Matches shown per group.
const PER_GROUP: usize = 12;

#[derive(Default)]
pub struct Palette {
    query: String,
    selected: usize,
    /// Everything that can be found, collected when the palette opens.
    entries: Vec<Entry>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Group {
    Commands,
    Tables,
    Scripts,
}

impl Group {
    const ALL: [Group; 3] = [Group::Commands, Group::Tables, Group::Scripts];

    fn label(self) -> &'static str {
        match self {
            Group::Commands => "Commands",
            Group::Tables => "Tables",
            Group::Scripts => "Scripts",
        }
    }
}

type Run = fn(&mut AppState, &mut Workbench, &egui::Context);

#[derive(Clone)]
enum What {
    Command(Run),
    Table { conn: String, schema: Option<String>, table: String },
    Script(std::path::PathBuf),
}

#[derive(Clone)]
struct Entry {
    group: Group,
    label: String,
    /// Shortcut of a command, connection of a table.
    detail: String,
    what: What,
}

/// What a command needs before it can be offered.
#[derive(Clone, Copy, PartialEq)]
enum Needs {
    Nothing,
    Editor,
    Connection,
}

fn with_editor(s: &mut AppState, f: impl FnOnce(&mut AppState, u64)) {
    if let Some(id) = s.active_editor {
        f(s, id);
    }
}

fn editor_conn(s: &AppState) -> Option<String> {
    s.active_conn.clone()
}

const COMMANDS: &[(&str, &str, Needs, Run)] = &[
    ("Execute SQL query", "Ctrl+Enter", Needs::Editor, |s, _, c| with_editor(s, |s, id| s.execute(id, ExecMode::Statement, c))),
    ("Execute SQL script", "Alt+X", Needs::Editor, |s, _, c| with_editor(s, |s, id| s.execute(id, ExecMode::Script, c))),
    ("Explain Execution Plan", "Shift+Ctrl+E", Needs::Editor, |s, _, c| with_editor(s, |s, id| s.execute(id, ExecMode::Explain, c))),
    ("Format SQL", "Shift+Ctrl+F", Needs::Editor, |s, _, _| with_editor(s, crate::editor::format_sql)),
    ("Toggle Line Comment", "Ctrl+/", Needs::Editor, |s, _, _| with_editor(s, crate::editor::toggle_comment)),
    ("New SQL script", "Ctrl+]", Needs::Nothing, |s, _, _| s.open_new_script()),
    ("Open File...", "Ctrl+O", Needs::Nothing, |s, _, _| s.open_file_dialog()),
    ("Save All", "Shift+Ctrl+S", Needs::Nothing, |s, _, _| s.save_all_scripts()),
    ("Commit", "Ctrl+4", Needs::Connection, |s, _, _| {
        if let Some(c) = editor_conn(s) {
            s.commit(&c);
        }
    }),
    ("Rollback", "Ctrl+8", Needs::Connection, |s, _, _| {
        if let Some(c) = editor_conn(s) {
            s.rollback(&c);
        }
    }),
    ("Disconnect", "", Needs::Connection, |s, _, _| {
        if let Some(c) = editor_conn(s) {
            s.disconnect(&c);
        }
    }),
    ("New Database Connection", "Shift+Ctrl+N", Needs::Nothing, |s, _, _| s.dialog = Some(Dialog::new_connection())),
    ("AI assistant", "Ctrl+I", Needs::Nothing, |s, _, _| s.actions.push(Action::ShowAi)),
    ("AI settings", "", Needs::Nothing, |s, _, _| s.dialog = Some(Dialog::ai_settings(s))),
    ("Show Connections view", "", Needs::Nothing, |_, wb, _| wb.show_view(Tab::Navigator)),
    ("Show Files view", "", Needs::Nothing, |_, wb, _| wb.show_view(Tab::Files)),
    ("Reset Perspective", "", Needs::Nothing, |_, wb, _| wb.reset()),
    ("Light theme", "", Needs::Nothing, |s, _, _| s.set_theme(Theme::Light)),
    ("Dark theme", "", Needs::Nothing, |s, _, _| s.set_theme(Theme::Dark)),
    ("Sand theme", "", Needs::Nothing, |s, _, _| s.set_theme(Theme::Sand)),
    ("Ember theme", "", Needs::Nothing, |s, _, _| s.set_theme(Theme::Ember)),
    ("Midnight theme", "", Needs::Nothing, |s, _, _| s.set_theme(Theme::Midnight)),
    ("Forest theme", "", Needs::Nothing, |s, _, _| s.set_theme(Theme::Forest)),
    ("Preferences", "", Needs::Nothing, |s, _, _| s.dialog = Some(Dialog::preferences(s))),
    ("Show Key Assist", "Shift+Ctrl+L", Needs::Nothing, |s, _, _| s.dialog = Some(Dialog::Shortcuts)),
    ("Check for Updates", "", Needs::Nothing, |s, _, c| s.check_for_updates(true, c)),
];

pub fn open(s: &mut AppState) {
    let connected = editor_conn(s).is_some_and(|c| s.is_connected(&c));
    let mut entries: Vec<Entry> = COMMANDS
        .iter()
        .filter(|c| match c.2 {
            Needs::Nothing => true,
            Needs::Editor => s.active_editor.is_some(),
            Needs::Connection => connected,
        })
        .map(|(label, keys, _, run)| Entry {
            group: Group::Commands,
            label: (*label).into(),
            detail: (*keys).into(),
            what: What::Command(*run),
        })
        .collect();
    for c in &s.connections {
        let Some(ConnState::Connected { tree, .. }) = s.conn_state.get(&c.id) else { continue };
        entries.extend(Catalog::from_tree(tree).tables.into_iter().map(|t| Entry {
            group: Group::Tables,
            label: t.schema.as_ref().map_or(t.name.clone(), |sch| format!("{sch}.{}", t.name)),
            detail: c.name.clone(),
            what: What::Table { conn: c.id.clone(), schema: t.schema, table: t.name },
        }));
    }
    entries.extend(s.scripts().map(|st| st.list()).unwrap_or_default().into_iter().map(|f| Entry {
        group: Group::Scripts,
        label: f.name,
        detail: String::new(),
        what: What::Script(f.path),
    }));
    s.palette = Some(Palette { entries, ..Default::default() });
}

/// How well `text` fits `query`; `None` if its letters don't occur in that order. Higher is better.
fn score(text: &str, query: &str) -> Option<i32> {
    let (text, query) = (text.to_lowercase(), query.trim().to_lowercase());
    if query.is_empty() {
        return Some(0);
    }
    let len = text.chars().count() as i32;
    if let Some(at) = text.find(&query) {
        let word = text[..at].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        return Some(
            if at == 0 {
                3000
            } else if word {
                2000
            } else {
                1000
            } - len,
        );
    }
    // letters in order; those that start a word count for more ("nsc" → New SQL sCript)
    let mut chars = text.chars();
    let (mut prev, mut points) = (' ', 0);
    for q in query.chars().filter(|c| !c.is_whitespace()) {
        loop {
            let c = chars.next()?;
            let start = !prev.is_alphanumeric();
            prev = c;
            if c == q {
                points += if start { 20 } else { 1 };
                break;
            }
        }
    }
    Some(points - len)
}

/// Indexes into `entries`, best first within each group.
fn find(entries: &[Entry], query: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for g in Group::ALL {
        let mut hits: Vec<(i32, usize)> =
            entries.iter().enumerate().filter(|(_, e)| e.group == g).filter_map(|(i, e)| Some((score(&e.label, query)?, i))).collect();
        hits.sort_by_key(|(score, i)| (-score, *i));
        out.extend(hits.into_iter().take(PER_GROUP).map(|(_, i)| i));
    }
    out
}

pub fn show(ctx: &egui::Context, s: &mut AppState, wb: &mut Workbench) {
    let Some(mut p) = s.palette.take() else { return };
    let t = theme::tokens(ctx);
    let hits = find(&p.entries, &p.query);
    p.selected = p.selected.min(hits.len().saturating_sub(1));
    let key = |k: Key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
    let (up, down, enter, esc) = (key(Key::ArrowUp), key(Key::ArrowDown), key(Key::Enter), key(Key::Escape));
    if down && p.selected + 1 < hits.len() {
        p.selected += 1;
    }
    if up {
        p.selected = p.selected.saturating_sub(1);
    }
    let mut chosen = enter.then(|| hits.get(p.selected).copied()).flatten();
    let screen = ctx.content_rect();
    let w = WIDTH.min(screen.width() - 24.0);
    let area = egui::Area::new(egui::Id::new("find-actions"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos2(screen.center().x - w / 2.0, screen.top() + 80.0))
        .show(ctx, |ui| {
            let frame = egui::Frame::popup(ui.style()).fill(t.panel).stroke(Stroke::new(1.0, t.border)).inner_margin(8);
            frame.show(ui, |ui| {
                ui.set_width(w - 18.0);
                let edit = egui::TextEdit::singleline(&mut p.query)
                    .id(egui::Id::new("find-actions-query"))
                    .hint_text("Find actions, tables and scripts")
                    .desired_width(f32::INFINITY);
                let resp = widgets::text_edit(ui, edit);
                resp.request_focus();
                if resp.changed() {
                    p.selected = 0;
                }
                ui.add_space(6.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                let max = (screen.height() - 200.0).clamp(80.0, 420.0);
                egui::ScrollArea::vertical().max_height(max).auto_shrink([false, true]).show(ui, |ui| {
                    if hits.is_empty() {
                        ui.label(RichText::new("No matching items").color(t.text_muted));
                    }
                    let mut group = None;
                    for (n, &i) in hits.iter().enumerate() {
                        let e = &p.entries[i];
                        if group != Some(e.group) {
                            group = Some(e.group);
                            ui.add_space(4.0);
                            ui.label(RichText::new(e.group.label()).size(11.5).color(t.text_secondary));
                        }
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::click());
                        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &e.label));
                        let on = n == p.selected;
                        if on || resp.hovered() {
                            ui.painter().rect_filled(rect, 0.0, if on { t.selection } else { t.hover });
                        }
                        if on && (up || down) {
                            resp.scroll_to_me(None);
                        }
                        let icon = match e.group {
                            Group::Commands => Icon::Play,
                            Group::Tables => Icon::Table,
                            Group::Scripts => Icon::SqlScroll,
                        };
                        icons::paint(
                            ui.painter(),
                            Rect::from_center_size(pos2(rect.left() + 14.0, rect.center().y), Vec2::splat(14.0)),
                            icon,
                            t.accent,
                        );
                        let font = egui::FontId::proportional(fonts::UI_SIZE);
                        let detail = ui.painter().text(
                            pos2(rect.right() - 8.0, rect.center().y),
                            Align2::RIGHT_CENTER,
                            &e.detail,
                            font.clone(),
                            t.text_muted,
                        );
                        let g = crate::fit::elided(ui.painter(), &e.label, font, t.text, detail.left() - rect.left() - 40.0);
                        ui.painter().galley(pos2(rect.left() + 28.0, rect.center().y - g.size().y / 2.0), g, t.text);
                        if resp.clicked() {
                            chosen = Some(i);
                        }
                    }
                });
            });
        });
    if let Some(i) = chosen {
        ctx.memory_mut(|m| m.surrender_focus(egui::Id::new("find-actions-query")));
        match p.entries.swap_remove(i).what {
            What::Command(run) => run(s, wb, ctx),
            What::Table { conn, schema, table } => s.actions.push(Action::OpenTable { conn, schema, table }),
            What::Script(path) => s.actions.push(Action::OpenScript { conn: None, path, run: false }),
        }
        return;
    }
    let outside = ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|q| !area.response.rect.contains(q)));
    if !esc && !outside {
        s.palette = Some(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn better_matches_come_first() {
        let order = |q: &str, items: &[&str]| {
            let mut v: Vec<_> = items.iter().filter_map(|i| Some((score(i, q)?, i.to_string()))).collect();
            v.sort_by_key(|(s, _)| -s);
            v.into_iter().map(|(_, i)| i).collect::<Vec<_>>()
        };
        assert_eq!(order("ord", &["records", "shop.orders", "orders", "customers"]), ["orders", "shop.orders", "records"]);
        assert_eq!(order("nsc", &["Transactions", "New SQL script"])[0], "New SQL script");
        assert_eq!(score("Größe", "ß"), Some(1000 - 5));
        assert_eq!(score("orders", "x"), None);
    }
}
