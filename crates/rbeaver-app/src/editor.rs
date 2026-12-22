//! SQL editor tab (code + results), the Record side panel and the Welcome tab.

use egui::text::{CCursor, CCursorRange};
use egui::{Align, Key, Layout, Margin, Modifiers, Rect, RichText, Sense, TextBuffer, Vec2, pos2};
use rbeaver_core::complete::{self, Catalog, SuggestKind};
use rbeaver_core::export::Format;
use rbeaver_core::history::{self, History};
use rbeaver_core::{Engine, format, sql};
use rbeaver_ui::icons::{self, Icon};
use rbeaver_ui::{Tokens, fonts, grid, highlight, theme};

use crate::dialogs::Dialog;
use crate::export::{self, FileKind};
use crate::state::{AppState, Completion, EditorDoc, ResultView};

const GUTTER: i8 = 56;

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
    ApplyFilter(usize),
    SaveChanges(usize),
    Rerun(usize),
    Copy(usize, Format),
    SaveAs(usize, FileKind),
    InsertSql(String),
    ClearHistory,
}

pub fn ui(ui: &mut egui::Ui, s: &mut AppState, id: u64) {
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
    let mut actions: Vec<ResAction> = Vec::new();
    {
        let AppState { editors, history, history_filter, .. } = s;
        let Some(doc) = editors.get_mut(&id) else {
            ui.label("This script was closed.");
            return;
        };
        if ctrl_space && let Some(cat) = &catalog {
            open_completion(doc, cat);
        }
        let avail = ui.available_height();
        egui::Panel::bottom(egui::Id::new(("results", id)))
            .resizable(true)
            .default_size(avail * 0.48)
            .size_range(60.0..=avail - 80.0)
            .frame(egui::Frame::new().fill(t.panel))
            .show(ui, |ui| results(ui, doc, t, id, engine, history, history_filter, &mut actions));
        egui::CentralPanel::default().frame(egui::Frame::new().fill(t.editor_bg)).show(ui, |ui| {
            if let Some(err) = doc.error.clone() {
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
            code_editor(ui, doc, th, size, t, id, catalog.as_ref());
        });
    }
    for a in actions {
        match a {
            ResAction::ApplyFilter(i) => s.apply_filter(id, i, &ctx),
            ResAction::SaveChanges(i) => s.apply_changes(id, i),
            ResAction::Rerun(i) => {
                if let Some(sql) = s.editors.get(&id).and_then(|d| d.results.get(i)).map(|r| r.sql.clone()) {
                    s.run_statements(id, vec![sql], &ctx);
                }
            }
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
            ResAction::ClearHistory => {
                s.history.entries.clear();
                if let Some(p) = &s.paths {
                    let _ = s.history.save(p);
                }
            }
        }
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

fn code_editor(ui: &mut egui::Ui, doc: &mut EditorDoc, th: rbeaver_ui::Theme, size: f32, t: &Tokens, id: u64, catalog: Option<&Catalog>) {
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
            ui.painter().rect_filled(Rect::from_min_size(r.min, Vec2::new(2.0, r.height())), 0.0, t.accent);
        }
        let mut layouter = |ui: &egui::Ui, buf: &dyn TextBuffer, _wrap: f32| {
            let job = highlight::layout_job(buf.as_str(), th, size, f32::INFINITY);
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let out = egui::TextEdit::multiline(&mut doc.sql)
            .id(egui::Id::new(("sql", id)))
            .font(fonts::mono(size))
            .code_editor()
            .frame(egui::Frame::NONE.inner_margin(Margin { left: GUTTER, right: 8, top: 6, bottom: 6 }))
            .desired_width(f32::INFINITY)
            .desired_rows(24)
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

        // gutter with line numbers
        let painter = ui.painter();
        let cur_line = sql::line_col(&doc.sql, doc.cursor()).0;
        let mut line = 1;
        for (i, row) in out.galley.rows.iter().enumerate() {
            let starts_line = i == 0 || out.galley.rows[i - 1].ends_with_newline;
            if !starts_line {
                continue;
            }
            let rr = row.rect().translate(out.galley_pos.to_vec2());
            let color = if line == cur_line { t.text } else { t.gutter };
            painter.text(
                pos2(out.galley_pos.x - 14.0, rr.center().y),
                egui::Align2::RIGHT_CENTER,
                line.to_string(),
                fonts::mono(size - 1.0),
                color,
            );
            line += 1;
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

#[allow(clippy::too_many_arguments)]
fn results(
    ui: &mut egui::Ui,
    doc: &mut EditorDoc,
    t: &Tokens,
    id: u64,
    engine: Engine,
    history: &History,
    history_filter: &mut String,
    actions: &mut Vec<ResAction>,
) {
    // tab strip
    let strip = egui::Frame::new().fill(t.panel).inner_margin(Margin { left: 4, right: 8, top: 0, bottom: 0 });
    strip.show(ui, |ui| {
        ui.set_height(30.0);
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (i, r) in doc.results.iter().enumerate() {
                let label = if r.is_query() { format!("Results {}", i + 1) } else { "Statistics".into() };
                if result_tab(ui, t, &label, Some(&r.summary()), doc.view == ResultView::Result(i)).clicked() {
                    doc.view = ResultView::Result(i);
                    doc.grid = Default::default();
                }
            }
            let errors = doc.log.iter().filter(|l| !l.ok).count();
            let meta = (errors > 0).then(|| format!("{errors} error{}", if errors == 1 { "" } else { "s" }));
            if result_tab(ui, t, "Execution Log", meta.as_deref(), doc.view == ResultView::Log).clicked() {
                doc.view = ResultView::Log;
            }
            if result_tab(ui, t, "History", Some(&history.entries.len().to_string()), doc.view == ResultView::History).clicked() {
                doc.view = ResultView::History;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if doc.running {
                    ui.label(RichText::new("Executing…").color(t.text_secondary));
                    ui.add(egui::Spinner::new().size(14.0).color(t.accent));
                }
            });
        });
    });
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(r.x_range(), r.top(), egui::Stroke::new(1.0, t.border));

    let current = match doc.view {
        ResultView::Result(i) if doc.results.get(i).is_some_and(|r| r.is_query()) => Some(i),
        _ => None,
    };
    let source = current.and_then(|i| doc.meta.get(i)).and_then(|m| m.source.clone());
    let editable = source.as_ref().is_some_and(|s| !s.pk.is_empty());

    // filter bar (single-table results)
    if let (Some(i), Some(src)) = (current, &source) {
        egui::Panel::top(egui::Id::new(("filter", id)))
            .exact_size(30.0)
            .frame(egui::Frame::new().fill(t.panel).inner_margin(Margin::symmetric(8, 0)))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    icons::icon(ui, Icon::Filter, t.text_muted, 14.0);
                    ui.label(RichText::new(&src.table).font(fonts::semibold(12.0)));
                    ui.label(RichText::new("WHERE").font(fonts::mono(11.5)).color(t.syn_keyword));
                    let meta = &mut doc.meta[i];
                    let has_filter = !meta.filter.trim().is_empty();
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icons::tool_button(ui, Icon::Refresh, t.icon, None, "Refresh (re-run this query)", !doc.running).clicked() {
                            actions.push(ResAction::Rerun(i));
                        }
                        if icons::tool_button(ui, Icon::Close, t.icon, None, "Clear filter", has_filter).clicked() {
                            meta.filter.clear();
                            actions.push(ResAction::ApplyFilter(i));
                        }
                        let edit = egui::TextEdit::singleline(&mut meta.filter)
                            .id(egui::Id::new(("filter-text", id)))
                            .font(fonts::mono(12.0))
                            .hint_text("status = 'shipped' AND total > 100   — Enter to apply")
                            .desired_width(f32::INFINITY);
                        let resp = ui.add(edit);
                        if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                            actions.push(ResAction::ApplyFilter(i));
                        }
                    });
                });
            });
    }

    // footer
    egui::Panel::bottom(egui::Id::new(("results-footer", id)))
        .exact_size(30.0)
        .frame(egui::Frame::new().fill(t.panel).inner_margin(Margin::symmetric(8, 0)))
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                match (doc.view, current) {
                    (ResultView::Result(i), Some(_)) => {
                        let r = &doc.results[i];
                        let meta = &mut doc.meta[i];
                        if editable {
                            let pending = meta.changes.len();
                            if icons::tool_button(ui, Icon::Plus, t.success, None, "Add row", true).clicked() {
                                let row = meta.changes.add_row(r);
                                doc.grid.selected = Some((row, 1));
                            }
                            let sel = doc.grid.selected_row();
                            if icons::tool_button(ui, Icon::Minus, t.danger, None, "Delete selected row", sel.is_some()).clicked()
                                && let Some(row) = sel
                            {
                                meta.changes.toggle_delete(r, row);
                            }
                            ui.add_space(4.0);
                            let save = egui::Button::new(
                                RichText::new(format!("Save ({pending})")).color(t.on_accent).font(fonts::semibold(12.0)),
                            )
                            .fill(t.accent);
                            if ui
                                .add_enabled(pending > 0 && !doc.running, save)
                                .on_hover_text("Write the pending changes to the database")
                                .clicked()
                            {
                                actions.push(ResAction::SaveChanges(i));
                            }
                            if ui
                                .add_enabled(pending > 0, egui::Button::new("Cancel"))
                                .on_hover_text("Discard the pending changes")
                                .clicked()
                            {
                                meta.changes.clear();
                                doc.grid.editing = None;
                            }
                            if ui
                                .add_enabled(pending > 0, egui::Button::selectable(meta.show_script, "Script"))
                                .on_hover_text("Preview the SQL")
                                .clicked()
                            {
                                meta.show_script = !meta.show_script;
                            }
                            if pending > 0 {
                                ui.label(RichText::new(format!("{pending} pending")).size(11.5).color(t.warning));
                            }
                        } else if source.is_some() {
                            ui.label(RichText::new("Read-only: no primary key").size(11.5).color(t.text_muted));
                        } else {
                            ui.label(RichText::new("Read-only result").size(11.5).color(t.text_muted));
                        }
                        let sel = doc
                            .grid
                            .selected
                            .map(|(row, _)| format!("row {} of {}", row + 1, r.rows.len() + meta.changes.inserts.len()))
                            .unwrap_or_default();
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.menu_button("Export", |ui| {
                                if r.truncated {
                                    ui.label(
                                        RichText::new(format!("Fetched rows only ({} rows; fetch size reached)", r.rows.len()))
                                            .size(11.0)
                                            .color(t.warning),
                                    );
                                    ui.separator();
                                }
                                ui.label(RichText::new("COPY TO CLIPBOARD").font(fonts::semibold(10.5)).color(t.text_muted));
                                for f in Format::ALL {
                                    if ui.button(format!("Copy as {}", f.label())).clicked() {
                                        actions.push(ResAction::Copy(i, f));
                                        ui.close();
                                    }
                                }
                                ui.separator();
                                ui.label(RichText::new("SAVE TO FILE").font(fonts::semibold(10.5)).color(t.text_muted));
                                for k in FileKind::ALL {
                                    if ui.button(format!("{}…", k.label())).clicked() {
                                        actions.push(ResAction::SaveAs(i, k));
                                        ui.close();
                                    }
                                }
                            });
                            ui.add_space(6.0);
                            ui.label(RichText::new(r.summary()).size(11.5).color(t.text_muted));
                            if r.truncated {
                                ui.label(RichText::new("·").size(11.5).color(t.border));
                                ui.label(RichText::new("fetch size reached").size(11.5).color(t.warning));
                            }
                            if !sel.is_empty() {
                                ui.label(RichText::new("·").size(11.5).color(t.border));
                                ui.label(RichText::new(sel).size(11.5).color(t.text_secondary));
                            }
                        });
                    }
                    (ResultView::Result(i), None) => {
                        if let Some(r) = doc.results.get(i) {
                            ui.label(RichText::new(r.summary()).size(11.5).color(t.text_secondary));
                        }
                    }
                    (ResultView::Log, _) => {
                        ui.label(RichText::new(format!("{} statements", doc.log.len())).size(11.5).color(t.text_muted));
                    }
                    (ResultView::History, _) => {
                        ui.label(RichText::new("Double-click an entry to add it to the script").size(11.5).color(t.text_muted));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add_enabled(!history.entries.is_empty(), egui::Button::new("Clear history")).clicked() {
                                actions.push(ResAction::ClearHistory);
                            }
                        });
                    }
                }
            });
        });

    // SQL preview of the pending changes
    if let Some(i) = current
        && doc.meta[i].show_script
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

    egui::CentralPanel::default().frame(egui::Frame::new().fill(t.editor_bg)).show(ui, |ui| match doc.view {
        ResultView::Result(i) => match doc.results.get(i) {
            Some(r) if r.is_query() => {
                if r.rows.is_empty() {
                    ui.add_space(4.0);
                }
                let changes = if editable { doc.meta.get_mut(i).map(|m| &mut m.changes) } else { None };
                let resp = grid::show(ui, egui::Id::new(("grid", id, i)), r, &mut doc.grid, changes);
                if let Some(text) = resp.copy {
                    ui.ctx().copy_text(text);
                }
            }
            Some(r) => {
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    icons::icon(ui, Icon::Check, t.success, 16.0);
                    ui.label(RichText::new(r.summary()).font(fonts::semibold(13.0)));
                });
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    ui.label(RichText::new(&r.sql).font(fonts::mono(12.0)).color(t.text_secondary));
                });
            }
            None => {}
        },
        ResultView::Log => exec_log(ui, doc, t),
        ResultView::History => history_view(ui, t, history, history_filter, actions),
    });
}

fn history_view(ui: &mut egui::Ui, t: &Tokens, history: &History, filter: &mut String, actions: &mut Vec<ResAction>) {
    egui::Frame::new().inner_margin(Margin::symmetric(8, 4)).show(ui, |ui| {
        ui.horizontal(|ui| {
            icons::icon(ui, Icon::Search, t.text_muted, 14.0);
            ui.add(egui::TextEdit::singleline(filter).hint_text("Search query history").desired_width(f32::INFINITY));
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
                        ui.label(RichText::new(history::format_time(e.at)).font(fonts::mono(11.5)).color(t.text_muted));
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

fn result_tab(ui: &mut egui::Ui, t: &Tokens, label: &str, meta: Option<&str>, active: bool) -> egui::Response {
    let font = if active { fonts::semibold(12.0) } else { egui::FontId::proportional(12.0) };
    let g = ui.painter().layout_no_wrap(label.to_owned(), font, if active { t.text } else { t.text_secondary });
    let mg = meta.map(|m| ui.painter().layout_no_wrap(m.to_owned(), egui::FontId::proportional(11.0), t.text_muted));
    let w = 24.0 + g.size().x + mg.as_ref().map(|m| m.size().x + 8.0).unwrap_or(0.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::click());
    let p = ui.painter();
    if active {
        p.rect_filled(rect, 0.0, t.editor_bg);
        p.rect_filled(Rect::from_min_size(rect.min, Vec2::new(rect.width(), 2.0)), 0.0, t.focus);
    } else if resp.hovered() {
        p.rect_filled(rect, 0.0, t.elevated);
    }
    let x = rect.left() + 12.0;
    let gh = g.size().y;
    p.galley(pos2(x, rect.center().y - gh / 2.0), g.clone(), t.text);
    if let Some(m) = mg {
        let mh = m.size().y;
        p.galley(pos2(x + g.size().x + 8.0, rect.center().y - mh / 2.0), m, t.text_muted);
    }
    resp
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

pub fn record_panel(ui: &mut egui::Ui, s: &mut AppState) {
    let t = theme::tokens(ui.ctx());
    let doc = s.active_editor.and_then(|id| s.editors.get(&id));
    let current = doc.and_then(|d| match d.view {
        ResultView::Result(i) => d.results.get(i).filter(|r| r.is_query()).map(|r| (d, r)),
        ResultView::Log | ResultView::History => None,
    });
    let Some((doc, result)) = current else {
        placeholder(ui, t, "No result selected", "Run a query and click a row to see it here as a record.");
        return;
    };
    let Some(row) = doc.grid.selected_row() else {
        placeholder(ui, t, "No row selected", "Click a row in the results grid.");
        return;
    };
    let focus_col = doc.grid.selected.map(|(_, c)| c).unwrap_or(0);
    let changes = match doc.view {
        ResultView::Result(i) => doc.meta.get(i).map(|m| &m.changes),
        _ => None,
    };
    let inserts = changes.map_or(0, |c| c.inserts.len());
    if row >= result.rows.len() + inserts {
        placeholder(ui, t, "No row selected", "Click a row in the results grid.");
        return;
    }
    egui::Frame::new().inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
        ui.label(RichText::new(format!("{} · row {}", doc.title, row + 1)).font(fonts::semibold(11.5)).color(t.text_secondary));
    });
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (ci, col) in result.columns.iter().enumerate() {
            let v = match changes {
                Some(c) => c.get(result, row, ci),
                None => &result.rows[row][ci],
            };
            let fill = if focus_col == ci + 1 { t.selection } else { t.panel };
            egui::Frame::new().fill(fill).inner_margin(Margin::symmetric(10, 4)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(96.0, 18.0), Sense::hover());
                    ui.painter().text(
                        r.left_center(),
                        egui::Align2::LEFT_CENTER,
                        &col.name,
                        egui::FontId::proportional(11.5),
                        t.text_secondary,
                    );
                    let txt = RichText::new(v.to_string()).font(if v.is_null() { fonts::mono_italic(12.0) } else { fonts::mono(12.0) });
                    let txt = txt.color(if v.is_null() { t.null_value } else { t.text });
                    let resp = ui.add(egui::Label::new(txt).wrap().sense(Sense::click()));
                    if resp.on_hover_text("Click to copy").clicked() {
                        ui.ctx().copy_text(v.to_string());
                    }
                });
            });
        }
    });
}

fn placeholder(ui: &mut egui::Ui, t: &Tokens, title: &str, body: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(40.0);
        ui.label(RichText::new(title).font(fonts::semibold(13.0)));
        ui.add_space(4.0);
        ui.label(RichText::new(body).size(12.0).color(t.text_secondary));
    });
}

pub fn welcome(ui: &mut egui::Ui, s: &mut AppState) {
    let ctx = ui.ctx().clone();
    let t = theme::tokens(&ctx);
    egui::Frame::new().fill(t.editor_bg).show(ui, |ui| {
        ui.set_min_size(ui.available_size());
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space((ui.available_height() * 0.12).max(24.0));
                crate::splash::logo(ui, s.logo.as_ref(), 72.0);
                ui.add_space(12.0);
                ui.label(RichText::new("Welcome to RBeaver").font(fonts::semibold(26.0)));
                ui.label(
                    RichText::new("A fast, native database client. Your DBeaver muscle memory works here.")
                        .size(14.0)
                        .color(t.text_secondary),
                );
                ui.add_space(24.0);
                let cards = [
                    (Icon::Plus, "New connection", "PostgreSQL, MySQL, SQLite…", "Ctrl+Shift+N", true),
                    (Icon::Database, "Open demo database", "A sample shop schema in SQLite", "", false),
                    (Icon::File, "New SQL script", "On the selected connection", "Ctrl+]", false),
                ];
                let total = cards.len() as f32 * 240.0 + (cards.len() - 1) as f32 * 14.0;
                ui.allocate_ui_with_layout(Vec2::new(total, 120.0), Layout::left_to_right(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    for (i, (ic, title, body, keys, primary)) in cards.into_iter().enumerate() {
                        if card(ui, t, ic, title, body, keys, primary).clicked() {
                            match i {
                                0 => s.dialog = Some(Dialog::new_connection()),
                                1 => s.open_demo(&ctx, false),
                                _ => s.open_new_script(),
                            }
                        }
                    }
                });
                ui.add_space(24.0);
                egui::Frame::new().fill(t.panel).stroke(egui::Stroke::new(1.0, t.border)).corner_radius(6.0).inner_margin(16).show(
                    ui,
                    |ui| {
                        ui.set_width(total - 16.0);
                        ui.label(RichText::new("FAMILIAR SHORTCUTS").font(fonts::semibold(11.5)).color(t.accent));
                        ui.add_space(6.0);
                        egui::Grid::new("welcome-keys").num_columns(4).striped(false).spacing([18.0, 6.0]).show(ui, |ui| {
                            for (i, (cmd, keys)) in crate::dialogs::SHORTCUTS.iter().take(8).map(|(_, c, k)| (c, k)).enumerate() {
                                ui.label(*cmd);
                                ui.label(RichText::new(*keys).font(fonts::mono(11.5)).color(t.text_secondary));
                                if i % 2 == 1 {
                                    ui.end_row();
                                }
                            }
                        });
                    },
                );
            });
        });
    });
}

fn card(ui: &mut egui::Ui, t: &Tokens, ic: Icon, title: &str, body: &str, keys: &str, primary: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(240.0, 112.0), Sense::click());
    let p = ui.painter();
    let (fill, stroke) = if primary || resp.hovered() { (t.selection, t.focus) } else { (t.elevated, t.border) };
    p.rect(rect, 6.0, fill, egui::Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
    let x = rect.left() + 16.0;
    icons::paint(p, Rect::from_min_size(pos2(x, rect.top() + 16.0), Vec2::splat(18.0)), ic, t.accent);
    p.text(pos2(x, rect.top() + 46.0), egui::Align2::LEFT_TOP, title, fonts::semibold(14.0), t.text);
    p.text(pos2(x, rect.top() + 68.0), egui::Align2::LEFT_TOP, body, egui::FontId::proportional(12.0), t.text_secondary);
    if !keys.is_empty() {
        p.text(pos2(x, rect.top() + 88.0), egui::Align2::LEFT_TOP, keys, fonts::mono(11.0), t.text_muted);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}
