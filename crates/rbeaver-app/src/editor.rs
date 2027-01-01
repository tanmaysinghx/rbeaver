//! SQL editor tab: DBeaver's side toolbar, the code editor and the results panel.

use egui::text::{CCursor, CCursorRange};
use egui::{Align, Align2, Key, Layout, Margin, Modifiers, Rect, RichText, Sense, TextBuffer, Vec2, pos2};
use rbeaver_core::complete::{self, Catalog, SuggestKind};
use rbeaver_core::export::Format;
use rbeaver_core::history::History;
use rbeaver_core::{Engine, format, sql};
use rbeaver_ui::icons::{self, Icon};
use rbeaver_ui::{Tokens, fonts, grid, highlight, theme, widgets};

use crate::export::{self, FileKind};
use crate::fit;
use crate::state::{AppState, Closing, Completion, EditorDoc, Presentation, ResultView};

/// DBeaver's SQL editor gutter: statement bars and fold markers, no line numbers (DBeaver's default).
const GUTTER: i8 = 45;

pub fn toggle_comment(s: &mut AppState, id: u64) {
    if let Some(doc) = s.editors.get_mut(&id) {
        let (a, b) = (doc.selection.start.min(doc.selection.end), doc.selection.start.max(doc.selection.end));
        let before = doc.sql.len();
        doc.sql = sql::toggle_line_comment(&doc.sql, a..b);
        let delta = doc.sql.len() as isize - before as isize;
        let end = (doc.selection.end as isize + delta).clamp(0, doc.sql.len() as isize) as usize;
        doc.selection = end..end;
    }
}

/// Format the selection, or the whole script when nothing is selected (Ctrl+Shift+F).
pub fn format_sql(s: &mut AppState, id: u64) {
    let Some(doc) = s.editors.get_mut(&id) else { return };
    let (a, b) = (doc.selection.start.min(doc.selection.end), doc.selection.start.max(doc.selection.end));
    if a == b {
        doc.sql = format::format_sql(&doc.sql);
        doc.set_cursor = Some(doc.sql.len());
    } else if let Some(part) = doc.sql.get(a..b) {
        let formatted = format::format_sql(part);
        let formatted = formatted.trim_end();
        doc.sql.replace_range(a..b, formatted);
        doc.set_cursor = Some(a + formatted.len());
    }
}

fn byte_of_char(s: &str, ci: usize) -> usize {
    s.char_indices().nth(ci).map(|(b, _)| b).unwrap_or(s.len())
}

fn char_of_byte(s: &str, byte: usize) -> usize {
    s[..byte.min(s.len())].chars().count()
}

/// Things the results area asks for; applied once the editor borrow is released.
enum ResAction {
    Exec(crate::state::ExecMode),
    Format,
    Assistant,
    ApplyFilter(usize),
    SaveChanges(usize),
    Rerun(usize),
    /// Fetch further rows of a result: the next page, or (`true`) all of them.
    FetchMore(usize, bool),
    Copy(usize, Format),
    SaveAs(usize, FileKind),
    InsertSql(String),
    CloseResult(usize),
    ClearHistory,
}

pub fn ui(ui: &mut egui::Ui, s: &mut AppState, id: u64) {
    show(ui, s, id, false);
}

/// Only the results of an editor, for the "Data" page of a table.
pub fn data_ui(ui: &mut egui::Ui, s: &mut AppState, id: u64) {
    show(ui, s, id, true);
}

fn error_line(ui: &mut egui::Ui, t: &Tokens, doc: &mut EditorDoc) {
    let Some(err) = doc.error.clone() else { return };
    egui::Frame::new().fill(t.pending).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
        ui.horizontal(|ui| {
            icons::icon(ui, Icon::Close, t.danger, 14.0);
            ui.label(RichText::new(err).color(t.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("Dismiss").clicked() {
                    doc.error = None;
                }
            });
        });
    });
}

fn show(ui: &mut egui::Ui, s: &mut AppState, id: u64, only_data: bool) {
    let ctx = ui.ctx().clone();
    let t = theme::tokens(&ctx);
    let th = s.theme;
    let size = s.settings.editor_font_size;
    let conn = s.editors.get(&id).and_then(|d| d.conn.clone());
    let engine = conn.as_deref().map(|c| s.engine_of(c)).unwrap_or(Engine::Sqlite);
    // the catalog is only built while autocomplete is in use
    let is_active = s.active_editor == Some(id);
    let ctrl_space = is_active && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Space));
    let wants_catalog = ctrl_space || s.editors.get(&id).is_some_and(|d| d.completion.is_some());
    let catalog = wants_catalog.then(|| Catalog::from_tree(s.tree_of(conn.as_deref().unwrap_or(""))));
    let connected = conn.as_deref().is_some_and(|c| s.is_connected(c));
    let sem = conn.as_deref().and_then(|c| s.semantics(c));
    let fetch_before = s.settings.fetch_size;
    let mut actions: Vec<ResAction> = Vec::new();
    {
        let AppState { editors, history, history_filter, settings, .. } = s;
        let Some(doc) = editors.get_mut(&id) else {
            ui.label("This script was closed.");
            return;
        };
        if ctrl_space && let Some(cat) = &catalog {
            open_completion(doc, cat);
        }
        let mut show_results = |ui: &mut egui::Ui, doc: &mut EditorDoc, actions: &mut Vec<ResAction>| {
            results(ui, doc, t, id, engine, history, history_filter, &mut settings.fetch_size, !only_data, actions)
        };
        if only_data {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(t.editor_chrome)).show(ui, |ui| {
                error_line(ui, t, doc);
                show_results(ui, doc, &mut actions);
            });
        } else {
            let avail = ui.available_height();
            egui::Panel::bottom(egui::Id::new(("results", id)))
                .resizable(true)
                .default_size(avail * 0.48)
                .size_range(60.0..=avail - 80.0)
                .frame(egui::Frame::new().fill(t.editor_chrome))
                .show(ui, |ui| show_results(ui, doc, &mut actions));
            egui::Panel::left(egui::Id::new(("side-toolbar", id)))
                .exact_size(SIDE_W)
                .resizable(false)
                .frame(egui::Frame::new().fill(t.editor_chrome))
                .show(ui, |ui| side_toolbar(ui, t, doc, connected, &mut actions));
            egui::CentralPanel::default().frame(egui::Frame::new().fill(t.editor_bg)).show(ui, |ui| {
                error_line(ui, t, doc);
                code_editor(ui, doc, th, size, t, id, catalog.as_ref(), sem.as_deref());
            });
        }
    }
    if s.settings.fetch_size != fetch_before {
        s.save_settings();
    }
    for a in actions {
        match a {
            ResAction::Exec(mode) => s.execute(id, mode, &ctx),
            ResAction::Format => format_sql(s, id),
            ResAction::ApplyFilter(i) => s.apply_filter(id, i, &ctx),
            ResAction::Assistant => s.actions.push(crate::state::Action::ShowAi),
            ResAction::SaveChanges(i) => s.apply_changes(id, i),
            ResAction::Rerun(i) => {
                if let Some(sql) = s.editors.get(&id).and_then(|d| d.results.get(i)).map(|r| r.sql.clone()) {
                    s.run_statements(id, vec![sql], &ctx);
                }
            }
            ResAction::FetchMore(i, all) => s.fetch_more(id, i, all),
            ResAction::Copy(i, fmt) => {
                if let Some((text, n)) = export_text(s, id, i, fmt, engine) {
                    ctx.copy_text(text);
                    s.toast = Some((format!("Copied {n} rows as {}", fmt.label()), true));
                }
            }
            ResAction::SaveAs(i, kind) => {
                let events = s.events_tx.clone();
                if let Some(doc) = s.editors.get_mut(&id)
                    && let Some(r) = doc.results.get(i).cloned()
                {
                    let rows = doc.grid.display_order(&r);
                    let source = doc.meta.get(i).and_then(|m| m.source.clone());
                    let table = source.as_ref().map(|src| src.qualified(engine)).unwrap_or_else(|| "table_name".into());
                    let name = source.map(|src| src.table).unwrap_or_else(|| doc.title.trim_end_matches(".sql").to_string());
                    export::save_as(kind, r, rows, table, engine, name, events, ctx.clone());
                }
            }
            ResAction::InsertSql(text) => {
                if let Some(doc) = s.editors.get_mut(&id) {
                    if !doc.sql.is_empty() && !doc.sql.ends_with('\n') {
                        doc.sql.push('\n');
                    }
                    doc.sql.push_str(text.trim_end());
                    doc.sql.push('\n');
                    doc.set_cursor = Some(doc.sql.len());
                }
            }
            ResAction::CloseResult(i) => s.ask_close(Closing::Result(id, i)),
            ResAction::ClearHistory => s.clear_history(),
        }
    }
}

/// Width of DBeaver's vertical toolbar at the left of the SQL editor.
const SIDE_W: f32 = 34.0;

/// A 16px icon button for the editor's side toolbar / the results toolbars.
pub fn icon_button(ui: &mut egui::Ui, rect: Rect, icon: Icon, color: egui::Color32, tip: &str, enabled: bool) -> egui::Response {
    let t = theme::tokens(ui.ctx());
    let resp = ui.interact(rect, ui.id().with(("ib", tip)), if enabled { Sense::click() } else { Sense::hover() }).on_hover_text(tip);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, tip));
    if resp.hovered() && enabled {
        ui.painter().rect_filled(rect, t.radius, t.hover);
    }
    let c = if enabled { color } else { t.icon_secondary };
    icons::paint(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(16.0)), icon, c);
    resp
}

/// The ✕ of a tab; register it after the tab itself, so that it lies on top.
fn close_button(ui: &egui::Ui, center: egui::Pos2, name: &str, enabled: bool) -> egui::Response {
    let t = theme::tokens(ui.ctx());
    let r = Rect::from_center_size(center, Vec2::splat(20.0));
    let resp = ui.interact(r, ui.id().with(name), if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, name));
    let color = match enabled {
        false => t.icon_secondary,
        true if resp.hovered() => t.danger,
        true => t.text,
    };
    icons::paint(ui.painter(), Rect::from_center_size(center, Vec2::splat(10.0)), Icon::Close, color);
    resp
}

/// DBeaver's vertical toolbar left of the SQL editor: execute statement / in new tab / script, explain, AI,
/// console; at the bottom settings, export, problems, format, outline.
fn side_toolbar(ui: &mut egui::Ui, t: &Tokens, doc: &EditorDoc, connected: bool, actions: &mut Vec<ResAction>) {
    let r = ui.max_rect();
    let can_run = doc.conn.is_some() && !doc.running;
    let x = r.center().x;
    let slot = |i: usize| Rect::from_center_size(pos2(x, r.top() + 18.0 + i as f32 * 27.0), Vec2::splat(24.0));
    if icon_button(ui, slot(0), Icon::Play, t.icon_function, "Execute SQL query (Ctrl+Enter)", can_run).clicked() {
        actions.push(ResAction::Exec(crate::state::ExecMode::Statement));
    }
    icon_button(ui, slot(1), Icon::PlayAdd, t.icon_function, "Execute SQL in new tab (Ctrl+\\)", false);
    if icon_button(ui, slot(2), Icon::Script, t.accent, "Execute SQL script (Alt+X)", can_run).clicked() {
        actions.push(ResAction::Exec(crate::state::ExecMode::Script));
    }
    if icon_button(ui, slot(3), Icon::Plan, t.accent, "Explain execution plan (Shift+Ctrl+E)", can_run && connected).clicked() {
        actions.push(ResAction::Exec(crate::state::ExecMode::Explain));
    }
    if icon_button(ui, slot(4), Icon::Ai, t.accent, "AI assistant (Ctrl+I)", true).clicked() {
        actions.push(ResAction::Assistant);
    }
    icon_button(ui, slot(5), Icon::Console, t.accent, "Open SQL console (Ctrl+Alt+Enter)", false);
    // bottom group; in a short editor only the buttons clear of the top group are shown
    let fits = |i: usize| r.bottom() - 18.0 - i as f32 * 27.0 >= r.top() + 18.0 + 6.0 * 27.0;
    let bslot = |i: usize| Rect::from_center_size(pos2(x, r.bottom() - 18.0 - i as f32 * 27.0), Vec2::splat(24.0));
    if fits(0) {
        icon_button(ui, bslot(0), Icon::Outline, t.accent, "Show outline", false);
    }
    if fits(1) && icon_button(ui, bslot(1), Icon::FormatSql, t.accent, "Format SQL (Shift+Ctrl+F)", true).clicked() {
        actions.push(ResAction::Format);
    }
    if fits(2) {
        icon_button(ui, bslot(2), Icon::Problems, t.accent, "Show problems", false);
    }
    if fits(3) {
        icon_button(ui, bslot(3), Icon::Export, t.accent, "Export SQL script", false);
    }
    let dots = bslot(4);
    for i in 0..if fits(4) { 4 } else { 0 } {
        ui.painter().circle_filled(pos2(dots.left() + 6.0 + i as f32 * 4.0, dots.center().y), 0.9, t.text_muted);
    }
    if fits(5) {
        icon_button(ui, bslot(5), Icon::Gear, t.accent, "SQL editor settings", false);
    }
}

/// Result `idx` rendered as text in display order, plus the row count.
fn export_text(s: &mut AppState, id: u64, idx: usize, fmt: Format, engine: Engine) -> Option<(String, usize)> {
    let doc = s.editors.get_mut(&id)?;
    let r = doc.results.get(idx)?;
    let rows = doc.grid.display_order(r);
    let table = doc.meta.get(idx).and_then(|m| m.source.as_ref()).map(|src| src.qualified(engine)).unwrap_or_else(|| "table_name".into());
    Some((rbeaver_core::export::render(r, &rows, fmt, &table, engine), rows.len()))
}

fn open_completion(doc: &mut EditorDoc, catalog: &Catalog) {
    let (range, items) = complete::complete(&doc.sql, doc.cursor(), catalog);
    doc.completion = (!items.is_empty()).then_some(Completion { range, items, selected: 0 });
}

fn accept_completion(doc: &mut EditorDoc) {
    let Some(c) = doc.completion.take() else { return };
    let Some(item) = c.items.get(c.selected) else { return };
    let mut text = item.label.clone();
    // put the caret inside the parentheses of a function call
    let caret_back = if text.ends_with("()") { 1 } else { 0 };
    if item.kind == SuggestKind::Keyword {
        text.push(' ');
    }
    if c.range.end <= doc.sql.len() && doc.sql.is_char_boundary(c.range.start) && doc.sql.is_char_boundary(c.range.end) {
        doc.sql.replace_range(c.range.clone(), &text);
        doc.set_cursor = Some(c.range.start + text.len() - caret_back);
    }
}

#[allow(clippy::too_many_arguments)]
fn code_editor(
    ui: &mut egui::Ui,
    doc: &mut EditorDoc,
    th: rbeaver_ui::Theme,
    size: f32,
    t: &Tokens,
    id: u64,
    catalog: Option<&Catalog>,
    sem: Option<&highlight::Semantics>,
) {
    // the popup owns the navigation keys while it is open
    if let Some(c) = &mut doc.completion {
        let n = c.items.len().max(1);
        let (down, up, accept, cancel) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::Enter) || i.consume_key(Modifiers::NONE, Key::Tab),
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        if down {
            c.selected = (c.selected + 1) % n;
        }
        if up {
            c.selected = (c.selected + n - 1) % n;
        }
        if cancel {
            doc.completion = None;
        } else if accept {
            accept_completion(doc);
        }
    }

    egui::ScrollArea::both().id_salt(("sql-scroll", id)).auto_shrink([false, false]).show(ui, |ui| {
        let top = ui.cursor().min;
        let full_w = ui.available_width().max(ui.clip_rect().width());
        if let Some((y0, y1)) = doc.cursor_line_y {
            let r = Rect::from_x_y_ranges(top.x..=top.x + full_w, top.y + y0..=top.y + y1);
            ui.painter().rect_filled(r, 0.0, t.current_line);
        }
        let mut layouter = |ui: &egui::Ui, buf: &dyn TextBuffer, _wrap: f32| {
            let job = highlight::layout_job_with(buf.as_str(), th, size, f32::INFINITY, sem);
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let out = egui::TextEdit::multiline(&mut doc.sql)
            .id(egui::Id::new(("sql", id)))
            .font(fonts::mono(size))
            .code_editor()
            .frame(egui::Frame::NONE.inner_margin(Margin { left: GUTTER, right: 8, top: 6, bottom: 6 }))
            .desired_width(f32::INFINITY)
            .desired_rows(1)
            .min_size(Vec2::new(0.0, ui.available_height()))
            .lock_focus(true)
            .hint_text("-- Write SQL here. Ctrl+Enter runs the statement under the caret, Alt+X runs the script, Ctrl+Space completes.")
            .layouter(&mut layouter)
            .show(ui);

        let mut cursor_range = out.cursor_range;
        let forced = if doc.request_focus { Some(doc.sql.len()) } else { doc.set_cursor.take() };
        if let Some(byte) = forced {
            out.response.request_focus();
            let mut state = out.state.clone();
            let c = CCursor::new(char_of_byte(&doc.sql, byte));
            state.cursor.set_char_range(Some(CCursorRange::one(c)));
            state.store(ui.ctx(), out.response.id);
            doc.request_focus = false;
            cursor_range = Some(CCursorRange::one(c));
        }

        // caret / selection → byte range and current-line band
        if let Some(range) = cursor_range {
            let a = byte_of_char(&doc.sql, range.secondary.index.0);
            let b = byte_of_char(&doc.sql, range.primary.index.0);
            doc.selection = a..b;
            let r = out.galley.pos_from_cursor(range.primary);
            let gy = out.galley_pos.y - top.y;
            doc.cursor_line_y = Some((gy + r.top() - 1.0, gy + r.bottom() + 1.0));
        }

        // matching bracket
        if out.response.has_focus()
            && doc.selection.is_empty()
            && let Some((a, b)) = format::matching_bracket(&doc.sql, doc.cursor())
        {
            for byte in [a, b] {
                let ci = char_of_byte(&doc.sql, byte);
                let r0 = out.galley.pos_from_cursor(CCursor::new(ci));
                let r1 = out.galley.pos_from_cursor(CCursor::new(ci + 1));
                let rect = Rect::from_min_max(r0.left_top(), pos2(r1.left(), r0.bottom())).translate(out.galley_pos.to_vec2());
                if rect.width() > 0.0 {
                    ui.painter().rect(rect.expand(1.0), 2.0, t.selection, egui::Stroke::new(1.0, t.focus), egui::StrokeKind::Outside);
                }
            }
        }

        // keep the popup in sync with what is being typed
        if doc.completion.is_some() {
            let still_valid = out.response.has_focus() || forced.is_some();
            match catalog {
                Some(cat) if still_valid && out.response.changed() => {
                    let selected = doc.completion.as_ref().map(|c| c.selected).unwrap_or(0);
                    open_completion(doc, cat);
                    if let Some(c) = &mut doc.completion {
                        c.selected = selected.min(c.items.len().saturating_sub(1));
                    }
                }
                _ if !still_valid => doc.completion = None,
                _ => {}
            }
            let moved_out = doc.completion.as_ref().is_some_and(|c| doc.selection.end < c.range.start);
            if moved_out {
                doc.completion = None;
            }
        }
        if let (Some(c), Some(range)) = (&mut doc.completion, cursor_range) {
            let caret = out.galley.pos_from_cursor(range.primary).translate(out.galley_pos.to_vec2());
            if let Some(clicked) = completion_popup(ui, t, c, caret.left_bottom() + Vec2::new(0.0, 4.0), id) {
                c.selected = clicked;
                accept_completion(doc);
            }
        }

        // gutter: a bar beside each statement block (blank lines delimit statements, DBeaver's default) and a
        // fold marker on the first line of multi-line blocks
        let painter = ui.painter();
        let mut line_rows: Vec<Rect> = Vec::new();
        for (i, row) in out.galley.rows.iter().enumerate() {
            if i == 0 || out.galley.rows[i - 1].ends_with_newline {
                line_rows.push(row.rect().translate(out.galley_pos.to_vec2()));
            }
        }
        let gx = out.galley_pos.x - GUTTER as f32;
        let lines: Vec<&str> = doc.sql.split('\n').collect();
        let mut i = 0;
        while i < lines.len().min(line_rows.len()) {
            if lines[i].trim().is_empty() {
                i += 1;
                continue;
            }
            let start = i;
            while i < lines.len().min(line_rows.len()) && !lines[i].trim().is_empty() {
                i += 1;
            }
            let (a, b) = (line_rows[start], line_rows[i - 1]);
            painter.rect_filled(Rect::from_min_max(pos2(gx + 12.0, a.top()), pos2(gx + 20.0, b.bottom())), 0.0, t.stmt_bar);
            if i - start > 1 {
                let c = pos2(gx + 37.0, a.center().y);
                painter.circle_stroke(c, 4.5, egui::Stroke::new(1.0, t.fold_marker));
                painter.hline((c.x - 2.5)..=(c.x + 2.5), c.y, egui::Stroke::new(1.0, t.fold_marker));
            }
        }
    });
}

/// The autocomplete list under the caret. Returns the index that was clicked.
fn completion_popup(ui: &egui::Ui, t: &Tokens, c: &Completion, at: egui::Pos2, id: u64) -> Option<usize> {
    let mut clicked = None;
    egui::Area::new(egui::Id::new(("completion", id))).order(egui::Order::Foreground).fixed_pos(at).show(ui.ctx(), |ui| {
        egui::Frame::popup(ui.style()).fill(t.elevated).stroke(egui::Stroke::new(1.0, t.border)).inner_margin(2).show(ui, |ui| {
            ui.set_width(340.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::vertical().max_height(22.0 * 9.0).show(ui, |ui| {
                for (i, item) in c.items.iter().enumerate() {
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 22.0), Sense::click());
                    let p = ui.painter();
                    if i == c.selected {
                        p.rect_filled(rect, t.radius, t.selection);
                        if !ui.is_rect_visible(rect) {
                            ui.scroll_to_rect(rect, None);
                        }
                    } else if resp.hovered() {
                        p.rect_filled(rect, t.radius, t.grid_alt);
                    }
                    let (ic, color) = match item.kind {
                        SuggestKind::Column => (Icon::Column, t.text_muted),
                        SuggestKind::Table => (Icon::Table, t.icon_table),
                        SuggestKind::View => (Icon::View, t.icon_view),
                        SuggestKind::Schema => (Icon::Schema, t.icon_index),
                        SuggestKind::Function => (Icon::Function, t.icon_function),
                        SuggestKind::Keyword => (Icon::Script, t.syn_keyword),
                    };
                    icons::paint(p, Rect::from_min_size(pos2(rect.left() + 6.0, rect.center().y - 7.0), Vec2::splat(14.0)), ic, color);
                    p.text(pos2(rect.left() + 28.0, rect.center().y), egui::Align2::LEFT_CENTER, &item.label, fonts::mono(12.0), t.text);
                    p.text(
                        pos2(rect.right() - 8.0, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        &item.detail,
                        egui::FontId::proportional(11.0),
                        t.text_muted,
                    );
                    if resp.clicked() {
                        clicked = Some(i);
                    }
                }
            });
        });
    });
    clicked
}

/// DBeaver's results panel (reference: `design/reference/dbeaver-26.3-linux/light-01-sql-editor.png`):
/// result tabs; filter row; vertical Grid / Text / Record tabs; grid; Value panel + Panels strip; toolbar; fetch line.
#[allow(clippy::too_many_arguments)]
fn results(
    ui: &mut egui::Ui,
    doc: &mut EditorDoc,
    t: &Tokens,
    id: u64,
    engine: Engine,
    history: &History,
    history_filter: &mut String,
    fetch_size: &mut usize,
    closable: bool,
    actions: &mut Vec<ResAction>,
) {
    let font = egui::FontId::proportional(fonts::UI_SIZE);
    // ---- result tabs: "<table> 1" (or "Results 1" / "Statistics 1"), with log / history toggles at the right
    egui::Panel::top(egui::Id::new(("res-tabs", id))).exact_size(RES_TABS_H).frame(egui::Frame::new().fill(t.editor_chrome)).show(
        ui,
        |ui| {
            let r = ui.max_rect();
            let mut x = r.left() + 2.0;
            for i in 0..doc.results.len() {
                let res = &doc.results[i];
                let name = doc.result_name(i);
                let g = ui.painter().layout_no_wrap(name.clone(), font.clone(), t.text);
                let width = g.size().x + if closable { 54.0 } else { 36.0 };
                let tr = Rect::from_min_size(pos2(x, r.top() + 1.0), Vec2::new(width, RES_TABS_H - 1.0));
                let resp = ui.interact(tr, ui.id().with(("res-tab", i)), Sense::click());
                let active = doc.view == ResultView::Result(i);
                resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, active, &name));
                let p = ui.painter();
                if active {
                    p.rect_filled(tr, 0.0, t.tab_active);
                    p.vline(tr.right() - 0.5, tr.y_range(), egui::Stroke::new(1.0, t.border));
                    p.rect_filled(
                        Rect::from_min_size(tr.left_bottom() - Vec2::new(0.0, 2.0), Vec2::new(tr.width(), 2.0)),
                        0.0,
                        t.tab_highlight_inactive,
                    );
                }
                icons::paint(
                    p,
                    Rect::from_center_size(pos2(tr.left() + 13.0, tr.center().y), Vec2::splat(15.0)),
                    if res.is_query() { Icon::Table } else { Icon::Info },
                    t.accent,
                );
                p.galley(pos2(tr.left() + 25.0, tr.center().y - g.size().y / 2.0), g, t.text);
                if closable {
                    // not while rows are on their way: they are matched to their result by its position
                    let at = pos2(tr.right() - 13.0, tr.center().y);
                    if close_button(ui, at, &format!("Close {name}"), !doc.running).clicked() {
                        actions.push(ResAction::CloseResult(i));
                    }
                }
                if resp.clicked() {
                    doc.view = ResultView::Result(i);
                    doc.grid = Default::default();
                }
                x = tr.right();
            }
            // execution log / query history (DBeaver opens these from the editor; here they are toggles)
            let mut rx = r.right() - 4.0;
            for (view, icon, tip) in [(ResultView::History, Icon::Clock, "Query history"), (ResultView::Log, Icon::TxLog, "Execution log")]
            {
                let br = Rect::from_min_size(pos2(rx - 24.0, r.top() + 2.0), Vec2::splat(24.0));
                rx -= 26.0;
                let on = doc.view == view;
                if on {
                    ui.painter().rect_filled(br, t.radius, t.grid_header_selected);
                }
                if icon_button(ui, br, icon, t.accent, tip, true).clicked() {
                    doc.view = if on { ResultView::Result(doc.results.len().saturating_sub(1)) } else { view };
                }
            }
            if doc.running {
                ui.painter().text(pos2(rx - 6.0, r.center().y), Align2::RIGHT_CENTER, "Executing…", font.clone(), t.text_secondary);
            }
        },
    );

    let current = match doc.view {
        ResultView::Result(i) if doc.results.get(i).is_some_and(|r| r.is_query()) => Some(i),
        _ => None,
    };
    match doc.view {
        ResultView::Log => {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(t.editor_bg)).show(ui, |ui| exec_log(ui, doc, t));
            return;
        }
        ResultView::History => {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(t.editor_bg))
                .show(ui, |ui| history_view(ui, t, history, history_filter, actions));
            return;
        }
        ResultView::Result(i) if current.is_none() => {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(t.editor_bg)).show(ui, |ui| {
                if let Some(r) = doc.results.get(i) {
                    statistics(ui, t, r, doc.meta.get(i).map_or(0, |m| m.fetched_at));
                }
            });
            return;
        }
        ResultView::Result(_) => {}
    }
    let Some(i) = current else { return };
    let source = doc.meta.get(i).and_then(|m| m.source.clone());
    let editable = source.as_ref().is_some_and(|s| !s.pk.is_empty());

    // ---- filter row: the query (green) | ⤢ | filter expression box | apply ▸ / history ▾ | clear, filter, back, forward | search
    egui::Panel::top(egui::Id::new(("filter", id))).exact_size(FILTER_H).frame(egui::Frame::new().fill(t.editor_chrome)).show(ui, |ui| {
        let r = ui.max_rect();
        let p = ui.painter().clone();
        p.hline(r.x_range(), r.top() + 0.5, egui::Stroke::new(1.0, t.border));
        icons::paint(&p, Rect::from_center_size(pos2(r.left() + 12.0, r.center().y), Vec2::splat(14.0)), Icon::Filter, t.filter_sql);
        let sql = doc.results[i].sql.split_whitespace().collect::<Vec<_>>().join(" ");
        let fr = fit::filter_row(r.width());
        if fr.query_w > 0.0 {
            let g = fit::elided(&p, &sql, egui::FontId::proportional(12.0), t.filter_sql, fr.query_w);
            p.galley(pos2(r.left() + 24.0, r.center().y - g.size().y / 2.0), g, t.filter_sql);
        }
        let box_left = r.left() + fr.box_left;
        p.vline(box_left - 22.0, (r.top() + 5.0)..=(r.bottom() - 5.0), egui::Stroke::new(1.0, t.border));
        icons::paint(&p, Rect::from_center_size(pos2(box_left - 10.0, r.center().y), Vec2::splat(13.0)), Icon::Expand, t.text_secondary);
        let box_rect = Rect::from_min_max(pos2(box_left, r.top() + 3.0), pos2(r.left() + fr.box_right, r.bottom() - 3.0));
        p.rect_filled(box_rect, 0.0, t.filter_bg);
        let meta = &mut doc.meta[i];
        let has_filter = !meta.filter.trim().is_empty();
        let resp = ui.put(
            box_rect.shrink2(Vec2::new(4.0, 1.0)),
            egui::TextEdit::singleline(&mut meta.filter)
                .id(egui::Id::new(("filter-text", id)))
                .font(egui::FontId::proportional(12.0))
                .frame(egui::Frame::NONE)
                .hint_text("Enter a SQL expression to filter results (use Ctrl+Space)")
                .desired_width(f32::INFINITY),
        );
        let can_filter = source.is_some() && !doc.running;
        if can_filter && resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            actions.push(ResAction::ApplyFilter(i));
        }
        let mut bx = box_rect.right() + 4.0;
        let slot = |bx: &mut f32, w: f32| {
            let s = Rect::from_min_size(pos2(*bx, r.top() + 2.0), Vec2::new(w, FILTER_H - 4.0));
            *bx += w;
            s
        };
        if icon_button(ui, slot(&mut bx, 20.0), Icon::Next, t.text_secondary, "Apply filter", can_filter).clicked() {
            actions.push(ResAction::ApplyFilter(i));
        }
        icon_button(ui, slot(&mut bx, 18.0), Icon::ChevronDown, t.text_secondary, "Filter history", false);
        bx += 8.0;
        if icon_button(ui, slot(&mut bx, 22.0), Icon::Close, t.accent, "Remove all filters", has_filter && can_filter).clicked() {
            meta.filter.clear();
            actions.push(ResAction::ApplyFilter(i));
        }
        if fr.nav {
            icon_button(ui, slot(&mut bx, 22.0), Icon::Filter, t.accent, "Filter settings", false);
            icon_button(ui, slot(&mut bx, 22.0), Icon::Prev, t.icon_secondary, "Back", false);
            icon_button(ui, slot(&mut bx, 22.0), Icon::Next, t.icon_secondary, "Forward", false);
        }
        icon_button(
            ui,
            Rect::from_min_size(pos2(r.right() - 28.0, r.top() + 2.0), Vec2::new(24.0, FILTER_H - 4.0)),
            Icon::Search,
            t.accent,
            "Find",
            false,
        );
    });

    // ---- bottom: fetch status line, then the results toolbar above it
    egui::Panel::bottom(egui::Id::new(("fetch-status", id)))
        .exact_size(STATUS_LINE_H)
        .frame(egui::Frame::new().fill(t.editor_chrome))
        .show(ui, |ui| {
            let r = ui.max_rect();
            let res = &doc.results[i];
            let rows = res.rows.len();
            let secs = res.elapsed.as_secs_f64();
            let when = format_local(doc.meta[i].fetched_at);
            let text = format!("{rows} row(s) fetched - {secs:.3}s, on {when}");
            for k in 0..3 {
                ui.painter().circle_filled(pos2(r.left() + 12.0 + k as f32 * 4.0, r.center().y), 0.9, t.text_muted);
            }
            ui.painter().text(pos2(r.left() + 32.0, r.center().y), Align2::LEFT_CENTER, text, egui::FontId::proportional(12.0), t.text);
        });
    egui::Panel::bottom(egui::Id::new(("res-toolbar", id))).exact_size(RES_TOOLBAR_H).frame(egui::Frame::new().fill(t.editor_chrome)).show(
        ui,
        |ui| {
            results_toolbar(ui, doc, t, i, editable, fetch_size, actions);
        },
    );

    // ---- right: Panels strip and the Value panel (hidden while the results are too narrow, unless asked for)
    let results_w = ui.available_width();
    let roomy = results_w >= fit::VALUE_PANEL_MIN_RESULTS;
    let show_value = doc.value_panel && (roomy || doc.value_panel_forced);
    let toggle_value = |doc: &mut EditorDoc| {
        doc.value_panel = !show_value;
        doc.value_panel_forced = !show_value && !roomy;
    };
    egui::Panel::right(egui::Id::new(("panels-strip", id)))
        .exact_size(PANELS_W)
        .resizable(false)
        .frame(egui::Frame::new().fill(t.editor_chrome))
        .show(ui, |ui| {
            let r = ui.max_rect();
            let p = ui.painter().clone();
            let label_h = p.layout_no_wrap("Panels".into(), font.clone(), t.text).size().x;
            let br = Rect::from_min_size(pos2(r.left() + 1.0, r.top() + 4.0), Vec2::new(r.width() - 2.0, 28.0 + label_h));
            if show_value {
                p.rect(br, 0.0, t.tab_active, egui::Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
            }
            icons::paint(&p, Rect::from_center_size(pos2(br.center().x, br.top() + 11.0), Vec2::splat(14.0)), Icon::Panels, t.accent);
            vertical_text(&p, pos2(br.center().x, br.top() + 22.0), "Panels", t.text, true);
            if ui.interact(br, ui.id().with("panels-toggle"), Sense::click()).on_hover_text("Show/hide panels").clicked() {
                toggle_value(doc);
            }
            let icons_list = [
                (Icon::Grid, "Metadata"),
                (Icon::Target, "Statistics"),
                (Icon::Gauge, "Grouping"),
                (Icon::Table, "Calc"),
                (Icon::Record, "Value"),
            ];
            for (k, (ic, tip)) in icons_list.into_iter().enumerate() {
                let sr = Rect::from_center_size(pos2(r.center().x, br.bottom() + 16.0 + k as f32 * 22.0), Vec2::splat(20.0));
                let on = k == 4 && show_value;
                if on {
                    p.rect(sr, 0.0, t.tab_active, egui::Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
                }
                if icon_button(ui, sr, ic, t.accent, tip, k == 4).clicked() {
                    toggle_value(doc);
                }
            }
        });
    if show_value {
        let (default_w, max_w) = fit::value_panel_width(results_w, VTABS_W + PANELS_W);
        egui::Panel::right(egui::Id::new(("value-panel", id)))
            .resizable(true)
            .default_size(default_w)
            .size_range(default_w.min(120.0)..=max_w)
            .frame(egui::Frame::new().fill(t.editor_chrome).inner_margin(Margin { left: 6, right: 2, top: 4, bottom: 0 }))
            .show(ui, |ui| value_panel(ui, doc, t, i));
    }

    // ---- left: vertical presentation tabs
    egui::Panel::left(egui::Id::new(("presentations", id)))
        .exact_size(VTABS_W)
        .resizable(false)
        .frame(egui::Frame::new().fill(t.editor_chrome))
        .show(ui, |ui| {
            let r = ui.max_rect();
            let p = ui.painter().clone();
            let tabs = [
                (Presentation::Grid, Icon::Grid, "Grid", true),
                (Presentation::Text, Icon::TextView, "Text", true),
                (Presentation::Record, Icon::Record, "Record", false),
            ];
            let label_h = |label: &str| p.layout_no_wrap(label.into(), font.clone(), t.text).size().x;
            // too short for the labels: icons only
            let labels = tabs.iter().map(|(_, _, l, _)| 26.0 + label_h(l)).sum::<f32>() + 8.0 <= r.height();
            let mut y = r.top() + 4.0;
            for (pres, icon, label, top) in tabs {
                let h = if labels { 26.0 + label_h(label) } else { 22.0 };
                let tr = if top {
                    let tr = Rect::from_min_size(pos2(r.left() + 1.0, y), Vec2::new(r.width() - 2.0, h));
                    y += h;
                    tr
                } else {
                    Rect::from_min_max(pos2(r.left() + 1.0, r.bottom() - h - 4.0), pos2(r.right() - 1.0, r.bottom() - 4.0))
                };
                let on = doc.presentation == pres;
                if on {
                    p.rect(tr, 0.0, t.tab_active, egui::Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
                }
                let resp = ui.interact(tr, ui.id().with(("pres", label)), Sense::click()).on_hover_text(label);
                if resp.clicked() {
                    doc.presentation = pres;
                }
                if labels {
                    vertical_text(&p, pos2(tr.center().x, tr.top() + 4.0), label, t.text, false);
                }
                icons::paint(&p, Rect::from_center_size(pos2(tr.center().x, tr.bottom() - 11.0), Vec2::splat(14.0)), icon, t.accent);
            }
        });

    // SQL preview of the pending changes
    if doc.meta[i].show_script
        && !doc.meta[i].changes.is_empty()
        && let Some(src) = &source
    {
        let script = doc.meta[i].changes.statements(&doc.results[i], src, engine);
        egui::Panel::bottom(egui::Id::new(("script", id)))
            .resizable(true)
            .default_size(96.0)
            .frame(egui::Frame::new().fill(t.elevated).inner_margin(8))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match script {
                    Ok(stmts) => {
                        let text = stmts.iter().map(|s| format!("{s};")).collect::<Vec<_>>().join("\n");
                        let job = highlight::layout_job(&text, theme::current(ui.ctx()), 12.0, f32::INFINITY);
                        ui.label(job);
                    }
                    Err(e) => {
                        ui.label(RichText::new(e).color(t.danger));
                    }
                });
            });
    }

    egui::CentralPanel::default().frame(egui::Frame::new().fill(t.editor_bg)).show(ui, |ui| {
        let r = &doc.results[i];
        match doc.presentation {
            Presentation::Grid if doc.meta.get(i).is_some_and(|m| m.plan.is_some()) => {
                if let Some(plan) = &doc.meta[i].plan {
                    crate::plan_view::ui(ui, t, plan);
                }
            }
            Presentation::Grid => {
                let changes = if editable { doc.meta.get_mut(i).map(|m| &mut m.changes) } else { None };
                let resp = grid::show(ui, egui::Id::new(("grid", id, i)), r, &mut doc.grid, changes);
                if let Some(text) = resp.copy {
                    ui.ctx().copy_text(text);
                }
                // DBeaver loads the next page when the last row scrolls into view. Not while sorted here: the new rows would
                // land in between the ones being read.
                let more = doc.results[i].truncated && doc.meta[i].pageable && !doc.meta[i].page_failed;
                if resp.at_end && more && !doc.running && doc.grid.sort.is_none() {
                    actions.push(ResAction::FetchMore(i, false));
                }
            }
            Presentation::Text => {
                let order = doc.grid.display_order(r);
                let text = text_presentation(r, &order);
                egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                    ui.add(
                        egui::Label::new(RichText::new(text).font(fonts::mono(12.0)).color(t.text)).wrap_mode(egui::TextWrapMode::Extend),
                    );
                });
            }
            Presentation::Record => record_presentation(ui, doc, t, i),
        }
    });
}

const RES_TABS_H: f32 = 28.0;
const FILTER_H: f32 = 27.0;
const RES_TOOLBAR_H: f32 = 30.0;
const STATUS_LINE_H: f32 = 22.0;
const VTABS_W: f32 = 22.0;
const PANELS_W: f32 = 22.0;

/// DBeaver's vertical tab labels, occupying the text's width downwards from `top_center`. Grid / Text / Record read
/// upwards, Panels reads downwards (`down`).
fn vertical_text(p: &egui::Painter, top_center: egui::Pos2, text: &str, color: egui::Color32, down: bool) {
    let g = p.layout_no_wrap(text.to_owned(), egui::FontId::proportional(fonts::UI_SIZE), color);
    let (w, h) = (g.size().x, g.size().y);
    // the galley rotates around its top-left corner: −90° puts that corner at the bottom left, +90° at the top right
    let (pos, angle) = if down {
        (pos2(top_center.x + h / 2.0, top_center.y), std::f32::consts::FRAC_PI_2)
    } else {
        (pos2(top_center.x - h / 2.0, top_center.y + w), -std::f32::consts::FRAC_PI_2)
    };
    p.add(egui::Shape::Text(egui::epaint::TextShape::new(pos, g, color).with_angle(angle)));
}

/// The results toolbar: Refresh ▾ │ Save ▾ Cancel │ edit / add / copy / delete row │ first prev next last │ ⤢ │
/// Export data ▾ │ ⚙ │ fetch size │ fetch all.
fn results_toolbar(
    ui: &mut egui::Ui,
    doc: &mut EditorDoc,
    t: &Tokens,
    i: usize,
    editable: bool,
    fetch_size: &mut usize,
    actions: &mut Vec<ResAction>,
) {
    let r = ui.max_rect();
    let font = egui::FontId::proportional(fonts::UI_SIZE);
    let p = ui.painter().clone();
    let mut x = r.left() + 4.0;
    let pending = doc.meta[i].changes.len();
    let running = doc.running;
    // Groups that don't fit are hidden, least useful first. Widths mirror the drawing code below.
    let text_w = |s: &str| p.layout_no_wrap(s.to_owned(), font.clone(), t.text).size().x;
    const SEP: f32 = 8.0;
    let widths = [
        text_w("Refresh") + 50.0,
        SEP + text_w("Save") + 50.0 + text_w("Cancel") + 34.0,
        SEP + 4.0 * 27.0,
        SEP + 4.0 * 27.0,
        SEP + 27.0,
        SEP + text_w("Export data") + 52.0,
        SEP + 30.0,
        78.0,
        70.0,
    ];
    let [_, _, show_rows, show_nav, show_max, show_export, show_gear, show_fetch, show_count] =
        fit::visible_groups(widths, &[4, 6, 3, 8, 7, 5, 2], r.width() - 8.0);
    let labeled =
        |ui: &mut egui::Ui, x: &mut f32, icon: Icon, color: egui::Color32, label: &str, tip: &str, enabled: bool, dropdown: bool| -> bool {
            let g = p.layout_no_wrap(label.to_owned(), font.clone(), if enabled { t.text } else { t.text_muted });
            let w = 26.0 + g.size().x + if dropdown { 22.0 } else { 6.0 };
            let br = Rect::from_min_size(pos2(*x, r.top() + 3.0), Vec2::new(w, RES_TOOLBAR_H - 6.0));
            *x += w + 2.0;
            let resp =
                ui.interact(br, ui.id().with(("rtb", label)), if enabled { Sense::click() } else { Sense::hover() }).on_hover_text(tip);
            if resp.hovered() && enabled {
                p.rect_filled(br, t.radius, t.hover);
            }
            icons::paint(
                &p,
                Rect::from_center_size(pos2(br.left() + 12.0, br.center().y), Vec2::splat(15.0)),
                icon,
                if enabled { color } else { t.icon_secondary },
            );
            p.galley(pos2(br.left() + 26.0, br.center().y - g.size().y / 2.0), g.clone(), t.text);
            if dropdown {
                icons::paint(
                    &p,
                    Rect::from_center_size(pos2(br.right() - 10.0, br.center().y), Vec2::splat(11.0)),
                    Icon::ChevronDown,
                    if enabled { t.text } else { t.text_muted },
                );
            }
            resp.clicked()
        };
    if labeled(ui, &mut x, Icon::Refresh, t.accent, "Refresh", "Refresh (F5)", !running, true) {
        actions.push(ResAction::Rerun(i));
    }
    let sep = |x: &mut f32| {
        p.vline(*x + 3.0, (r.top() + 7.0)..=(r.bottom() - 7.0), egui::Stroke::new(1.0, t.border));
        *x += 8.0;
    };
    sep(&mut x);
    if labeled(ui, &mut x, Icon::Check, t.success, "Save", "Save changes to the database", editable && pending > 0 && !running, true) {
        actions.push(ResAction::SaveChanges(i));
    }
    if labeled(ui, &mut x, Icon::Close, t.danger, "Cancel", "Cancel changes", pending > 0, false) {
        doc.meta[i].changes.clear();
        doc.grid.editing = None;
    }
    let sel = doc.grid.selected_row();
    let total = doc.results[i].rows.len() + doc.meta[i].changes.inserts.len();
    let ib = |ui: &mut egui::Ui, x: &mut f32, icon: Icon, color: egui::Color32, tip: &str, enabled: bool| -> bool {
        let br = Rect::from_min_size(pos2(*x, r.top() + 3.0), Vec2::new(26.0, RES_TOOLBAR_H - 6.0));
        *x += 27.0;
        icon_button(ui, br, icon, color, tip, enabled).clicked()
    };
    if show_rows {
        sep(&mut x);
        if ib(
            ui,
            &mut x,
            Icon::RowEdit,
            t.accent,
            "Edit cell",
            editable && doc.grid.selected.is_some_and(|(_, c)| c > 0 && !doc.results[i].is_masked(c - 1)),
        ) && let Some((row, c)) = doc.grid.selected
        {
            let ri = doc.grid.row_at(row);
            let v = doc.meta[i].changes.get(&doc.results[i], ri, c - 1).clone();
            doc.grid.editing = Some((ri, c - 1, if v.is_null() { String::new() } else { v.to_string() }, false));
        }
        if ib(ui, &mut x, Icon::RowAdd, t.accent, "Add row", editable) {
            let row = doc.meta[i].changes.add_row(&doc.results[i]);
            doc.grid.selected = Some((row, 1));
        }
        ib(ui, &mut x, Icon::RowCopy, t.accent, "Duplicate row", false);
        if ib(ui, &mut x, Icon::RowDelete, t.danger, "Delete row", editable && sel.is_some())
            && let Some(row) = sel
        {
            doc.meta[i].changes.toggle_delete(&doc.results[i], row);
        }
    }
    if show_nav {
        sep(&mut x);
        let cur = doc.grid.selected.map(|(r, _)| r);
        let col = doc.grid.selected.map_or(1, |(_, c)| c.max(1));
        let moves: [(Icon, &str, Option<usize>); 4] = [
            (Icon::First, "First row", (total > 0).then_some(0)),
            (Icon::Prev, "Previous row", cur.and_then(|c| c.checked_sub(1))),
            (Icon::Next, "Next row", cur.map_or((total > 0).then_some(0), |c| (c + 1 < total).then_some(c + 1))),
            (Icon::Last, "Last row", total.checked_sub(1)),
        ];
        for (icon, tip, target) in moves {
            if ib(ui, &mut x, icon, t.accent, tip, target.is_some_and(|tg| Some(tg) != cur))
                && let Some(tg) = target
            {
                doc.grid.selected = Some((tg, col));
            }
        }
    }
    if show_max {
        sep(&mut x);
        ib(ui, &mut x, Icon::Expand, t.accent, "Maximize results panel", false);
    }
    let truncated = doc.results[i].truncated;
    let fetched = doc.results[i].rows.len();
    if show_export {
        sep(&mut x);
        // Export data ▾ (copy as / save to file)
        let g = p.layout_no_wrap("Export data".into(), font.clone(), t.text);
        let er = Rect::from_min_size(pos2(x, r.top() + 3.0), Vec2::new(g.size().x + 50.0, RES_TOOLBAR_H - 6.0));
        x += er.width() + 2.0;
        let eresp = ui.interact(er, ui.id().with("export-data"), Sense::click()).on_hover_text("Export data");
        if eresp.hovered() {
            p.rect_filled(er, t.radius, t.hover);
        }
        icons::paint(&p, Rect::from_center_size(pos2(er.left() + 12.0, er.center().y), Vec2::splat(15.0)), Icon::Export, t.accent);
        p.galley(pos2(er.left() + 26.0, er.center().y - g.size().y / 2.0), g, t.text);
        icons::paint(&p, Rect::from_center_size(pos2(er.right() - 10.0, er.center().y), Vec2::splat(11.0)), Icon::ChevronDown, t.text);
        egui::Popup::menu(&eresp).show(|ui| {
            widgets::menu(ui);
            ui.set_min_width(240.0);
            if truncated {
                ui.label(RichText::new(format!("Fetched rows only ({fetched} rows; fetch size reached)")).size(11.0).color(t.warning));
                ui.separator();
            }
            for f in Format::ALL {
                if ui.button(format!("Copy as {}", f.label())).clicked() {
                    actions.push(ResAction::Copy(i, f));
                }
            }
            ui.separator();
            for k in FileKind::ALL {
                if ui.button(format!("{}…", k.label())).clicked() {
                    actions.push(ResAction::SaveAs(i, k));
                }
            }
        });
    }
    if show_gear {
        sep(&mut x);
        let gr = Rect::from_min_size(pos2(x, r.top() + 3.0), Vec2::new(26.0, RES_TOOLBAR_H - 6.0));
        x += 30.0;
        icon_button(ui, gr, Icon::Gear, t.accent, "Results settings", false);
    }
    if show_fetch {
        // fetch size box and fetch-all
        let fr = Rect::from_min_size(pos2(x, r.top() + 3.0), Vec2::new(72.0, RES_TOOLBAR_H - 6.0));
        x += 78.0;
        ui.painter().rect(fr, 0.0, t.input_bg, egui::Stroke::new(1.0, t.input_border), egui::StrokeKind::Inside);
        let mut text = fetch_size.to_string();
        let resp = ui.put(
            fr.shrink2(Vec2::new(6.0, 3.0)),
            egui::TextEdit::singleline(&mut text).frame(egui::Frame::NONE).font(font.clone()).desired_width(f32::INFINITY),
        );
        if resp.changed()
            && let Ok(n) = text.trim().parse::<usize>()
            && n > 0
        {
            *fetch_size = n;
        }
    }
    if show_count {
        let ar = Rect::from_min_size(pos2(x, r.top() + 3.0), Vec2::new(70.0, RES_TOOLBAR_H - 6.0));
        let can_fetch = truncated && doc.meta[i].pageable && !running;
        let resp = ui.interact(ar, ui.id().with("fetch-all"), if can_fetch { Sense::click() } else { Sense::hover() });
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, can_fetch, "Fetch all data"));
        if resp.hovered() && can_fetch {
            p.rect_filled(ar, t.radius, t.hover);
        }
        let color = if can_fetch { t.accent } else { t.text_muted };
        icons::paint(&p, Rect::from_center_size(pos2(ar.left() + 10.0, ar.center().y), Vec2::splat(15.0)), Icon::FetchAll, color);
        let count = if truncated { format!("{fetched}+") } else { fetched.to_string() };
        p.text(pos2(ar.left() + 24.0, ar.center().y), Align2::LEFT_CENTER, count, font, t.text);
        let tip = if can_fetch { "Fetch all data" } else { "Rows fetched (+ = more rows are available)" };
        if resp.on_hover_text(tip).clicked() {
            actions.push(ResAction::FetchMore(i, true));
        }
    }
}

/// The Value panel: header tab, its toolbar, and the selected cell's full value.
fn value_panel(ui: &mut egui::Ui, doc: &mut EditorDoc, t: &Tokens, i: usize) {
    let font = egui::FontId::proportional(fonts::UI_SIZE);
    let (hr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::hover());
    let p = ui.painter().clone();
    let g = p.layout_no_wrap("Value".into(), font.clone(), t.text);
    let tr = Rect::from_min_size(hr.min, Vec2::new(g.size().x + 54.0, hr.height()));
    p.rect(tr, 0.0, t.tab_active, egui::Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
    icons::paint(&p, Rect::from_center_size(pos2(tr.left() + 13.0, tr.center().y), Vec2::splat(15.0)), Icon::Record, t.accent);
    p.galley(pos2(tr.left() + 26.0, tr.center().y - g.size().y / 2.0), g, t.text);
    let minimize = Rect::from_center_size(pos2(hr.right() - 14.0, hr.center().y), Vec2::splat(22.0));
    let closed = close_button(ui, pos2(tr.right() - 12.0, tr.center().y), "Close Value", true).clicked();
    if icon_button(ui, minimize, Icon::Minimize, t.text, "Hide the panel", true).clicked() || closed {
        doc.value_panel = false;
        doc.value_panel_forced = false;
    }
    // toolbar: Save ▾ (save value to file: not yet) and the kebab
    let (bar, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::hover());
    icons::paint(&p, Rect::from_center_size(pos2(bar.left() + 12.0, bar.center().y), Vec2::splat(15.0)), Icon::Save, t.success);
    p.text(pos2(bar.left() + 28.0, bar.center().y), Align2::LEFT_CENTER, "Save", font.clone(), t.text);
    icons::paint(&p, Rect::from_center_size(pos2(bar.left() + 74.0, bar.center().y), Vec2::splat(11.0)), Icon::ChevronDown, t.text);
    icons::paint(&p, Rect::from_center_size(pos2(bar.right() - 12.0, bar.center().y), Vec2::splat(14.0)), Icon::Kebab, t.text_muted);
    let r = &doc.results[i];
    let value = doc.grid.selected.and_then(|(row, c)| {
        let ri = doc.grid.row_at(row);
        (c > 0 && ri < r.rows.len() + doc.meta[i].changes.inserts.len())
            .then(|| r.shown(c - 1, doc.meta[i].changes.get(r, ri, c - 1)).into_owned())
    });
    let body = ui.available_rect_before_wrap();
    ui.painter().rect_filled(body, 0.0, t.editor_bg);
    egui::ScrollArea::vertical().id_salt("value-body").auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(2.0);
        if let Some(v) = value {
            let text = if v.is_null() { "[NULL]".to_string() } else { v.to_string() };
            let color = if v.is_null() { t.null_value } else { t.text };
            ui.add(egui::Label::new(RichText::new(text).font(egui::FontId::proportional(12.0)).color(color)).wrap().selectable(true));
        }
    });
}

/// DBeaver's Record presentation: the selected (or first) row transposed into Name | Value.
fn record_presentation(ui: &mut egui::Ui, doc: &EditorDoc, t: &Tokens, i: usize) {
    let r = &doc.results[i];
    let changes = &doc.meta[i].changes;
    let total = r.rows.len() + changes.inserts.len();
    if total == 0 {
        return;
    }
    let row = doc.grid.selected_row().filter(|&x| x < total).unwrap_or(0);
    let font = egui::FontId::proportional(fonts::GRID_SIZE);
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let w = ui.available_width();
        let (hr, _) = ui.allocate_exact_size(Vec2::new(w, grid::HEADER_H), Sense::hover());
        let p = ui.painter();
        p.rect_filled(hr, 0.0, t.grid_header);
        p.hline(hr.x_range(), hr.bottom() - 0.5, egui::Stroke::new(1.0, t.grid_rownum_sep));
        p.text(pos2(hr.left() + 6.0, hr.center().y), Align2::LEFT_CENTER, "Name", font.clone(), t.text);
        p.text(pos2(hr.left() + 186.0, hr.center().y), Align2::LEFT_CENTER, "Value", font.clone(), t.text);
        for (ci, col) in r.columns.iter().enumerate() {
            let (rr, _) = ui.allocate_exact_size(Vec2::new(w, grid::ROW_H), Sense::hover());
            let p = ui.painter();
            if ci % 2 == 0 && ci > 0 {
                p.rect_filled(rr, 0.0, t.grid_alt);
            }
            p.vline(rr.left() + 180.0, rr.y_range(), egui::Stroke::new(1.0, t.grid_line));
            p.text(pos2(rr.left() + 6.0, rr.center().y), Align2::LEFT_CENTER, &col.name, font.clone(), t.text);
            let shown = r.shown(ci, changes.get(r, row, ci));
            let v = shown.as_ref();
            let (txt, color) =
                if v.is_null() { ("[NULL]".to_string(), t.null_value) } else { (grid::display_value(v, &col.type_name), t.text) };
            p.text(pos2(rr.left() + 186.0, rr.center().y), Align2::LEFT_CENTER, txt, font.clone(), color);
        }
    });
}

/// DBeaver's Text presentation: fixed-width columns separated by `|`, with a `-+-` rule under the header.
pub fn text_presentation(r: &rbeaver_core::QueryResult, order: &[usize]) -> String {
    let cell = |v: &rbeaver_core::Value| if v.is_null() { "[NULL]".to_string() } else { v.to_string() };
    let mut widths: Vec<usize> = r.columns.iter().map(|c| c.name.chars().count()).collect();
    for &ri in order {
        for (ci, v) in r.shown_row(ri).enumerate() {
            widths[ci] = widths[ci].max(cell(&v).chars().count().min(80));
        }
    }
    let mut out = String::new();
    for (c, w) in r.columns.iter().zip(&widths) {
        out.push_str(&format!("{:<w$}|", c.name, w = *w));
    }
    out.push('\n');
    for w in &widths {
        out.push_str(&"-".repeat(*w));
        out.push('+');
    }
    out.push('\n');
    for &ri in order {
        for (v, w) in r.shown_row(ri).zip(&widths) {
            let mut s = cell(&v);
            if s.chars().count() > 80 {
                s = s.chars().take(79).collect::<String>() + "…";
            }
            out.push_str(&format!("{s:<w$}|", w = *w));
        }
        out.push('\n');
    }
    out
}

/// Non-query results: DBeaver's "Statistics" tab (Name | Value).
fn statistics(ui: &mut egui::Ui, t: &Tokens, r: &rbeaver_core::QueryResult, fetched_at: u64) {
    let font = egui::FontId::proportional(fonts::GRID_SIZE);
    let rows = [
        ("Updated Rows", r.affected.map(|n| n.to_string()).unwrap_or_else(|| "0".into())),
        ("Execute time", format!("{:.3}s", r.elapsed.as_secs_f64())),
        ("Start time", format_local(fetched_at)),
        ("Query", r.sql.split_whitespace().collect::<Vec<_>>().join(" ")),
    ];
    let w = ui.available_width();
    let (hr, _) = ui.allocate_exact_size(Vec2::new(w, grid::HEADER_H), Sense::hover());
    ui.painter().rect_filled(hr, 0.0, t.grid_header);
    ui.painter().hline(hr.x_range(), hr.bottom() - 0.5, egui::Stroke::new(1.0, t.grid_rownum_sep));
    ui.painter().text(pos2(hr.left() + 6.0, hr.center().y), Align2::LEFT_CENTER, "Name", font.clone(), t.text);
    ui.painter().text(pos2(hr.left() + 186.0, hr.center().y), Align2::LEFT_CENTER, "Value", font.clone(), t.text);
    for (k, (name, value)) in rows.into_iter().enumerate() {
        let (rr, _) = ui.allocate_exact_size(Vec2::new(w, grid::ROW_H), Sense::hover());
        if k % 2 == 0 && k > 0 {
            ui.painter().rect_filled(rr, 0.0, t.grid_alt);
        }
        ui.painter().text(pos2(rr.left() + 6.0, rr.center().y), Align2::LEFT_CENTER, name, font.clone(), t.text);
        ui.painter().text(pos2(rr.left() + 186.0, rr.center().y), Align2::LEFT_CENTER, value, font.clone(), t.text);
    }
}

/// "2026-12-22 at 22:49:39" in local time.
fn format_local(secs: u64) -> String {
    crate::clock::format(secs, "%Y-%m-%d at %H:%M:%S")
}

fn history_view(ui: &mut egui::Ui, t: &Tokens, history: &History, filter: &mut String, actions: &mut Vec<ResAction>) {
    egui::Frame::new().inner_margin(Margin::symmetric(8, 4)).show(ui, |ui| {
        ui.horizontal(|ui| {
            icons::icon(ui, Icon::Search, t.text_muted, 14.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(!history.entries.is_empty(), egui::Button::new("Clear history")).clicked() {
                    actions.push(ResAction::ClearHistory);
                }
                widgets::text_edit(ui, egui::TextEdit::singleline(filter).hint_text("Search query history").desired_width(f32::INFINITY));
            });
        });
    });
    if history.entries.is_empty() {
        ui.vertical_centered(|ui| {
            ui.add_space(12.0);
            ui.label(RichText::new("No queries yet").color(t.text_secondary));
            ui.label(RichText::new("Every statement you run is kept here, across restarts.").size(11.5).color(t.text_muted));
        });
        return;
    }
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (i, e) in history.search(filter).take(300).enumerate() {
            let fill = if i % 2 == 1 { t.grid_alt } else { t.editor_bg };
            let resp = egui::Frame::new()
                .fill(fill)
                .inner_margin(Margin::symmetric(10, 4))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        icons::icon(ui, if e.ok { Icon::Check } else { Icon::Close }, if e.ok { t.success } else { t.danger }, 14.0);
                        ui.label(RichText::new(crate::clock::format(e.at, "%Y-%m-%d %H:%M")).font(fonts::mono(11.5)).color(t.text_muted));
                        ui.label(RichText::new(&e.connection).size(11.5).color(t.text_secondary));
                        ui.label(RichText::new(&e.summary).size(11.5).color(if e.ok { t.text_muted } else { t.danger }));
                    });
                    let first = e.sql.lines().map(str::trim).collect::<Vec<_>>().join(" ");
                    ui.add(egui::Label::new(RichText::new(first).font(fonts::mono(12.0)).color(t.text)).truncate());
                })
                .response
                .interact(Sense::click());
            if resp.double_clicked() {
                actions.push(ResAction::InsertSql(e.sql.clone()));
            }
            resp.context_menu(|ui| {
                widgets::menu(ui);
                if ui.button("Add to script").clicked() {
                    actions.push(ResAction::InsertSql(e.sql.clone()));
                    ui.close();
                }
                if ui.button("Copy SQL").clicked() {
                    ui.ctx().copy_text(e.sql.clone());
                    ui.close();
                }
            });
        }
    });
}

fn exec_log(ui: &mut egui::Ui, doc: &EditorDoc, t: &Tokens) {
    if doc.log.is_empty() {
        ui.add_space(16.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("No statements executed yet").color(t.text_secondary));
            ui.label(
                RichText::new("Ctrl+Enter executes the statement under the caret · Alt+X executes the whole script")
                    .size(11.5)
                    .color(t.text_muted),
            );
        });
        return;
    }
    egui::ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (i, e) in doc.log.iter().enumerate() {
            let fill = if i % 2 == 1 { t.grid_alt } else { t.editor_bg };
            egui::Frame::new().fill(fill).inner_margin(Margin::symmetric(10, 4)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    icons::icon(ui, if e.ok { Icon::Check } else { Icon::Close }, if e.ok { t.success } else { t.danger }, 14.0);
                    ui.label(RichText::new(&e.time).font(fonts::mono(11.5)).color(t.text_muted));
                    ui.label(RichText::new(&e.outcome).color(if e.ok { t.text_secondary } else { t.danger }));
                });
                let first = e.sql.lines().map(str::trim).collect::<Vec<_>>().join(" ");
                ui.add(egui::Label::new(RichText::new(first).font(fonts::mono(12.0)).color(t.text)).truncate());
            });
        }
    });
}
