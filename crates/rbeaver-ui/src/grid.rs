//! The result grid: virtualized rows (only visible rows are laid out), resizable columns,
//! sticky header with column types, type-aware cells, click-to-sort, row/cell selection,
//! and inline editing with pending-change highlighting.

use egui::{Align, Layout, RichText, Sense};
use egui_extras::{Column as GridColumn, TableBuilder};
use rbeaver_core::edit::{ChangeSet, parse_input};
use rbeaver_core::{QueryResult, Value};

use crate::fonts;
use crate::icons::{self, Icon};

#[derive(Debug, Default, Clone)]
pub struct GridState {
    /// (display row, column + 1); column 0 is the row-number gutter.
    pub selected: Option<(usize, usize)>,
    /// (column, ascending)
    pub sort: Option<(usize, bool)>,
    /// The cell being edited: (row index, column, text buffer, focus requested?).
    pub editing: Option<(usize, usize, String, bool)>,
    /// The keyboard moved the selection: scroll sideways to it.
    reveal: bool,
    reveal_at: Option<egui::Rect>,
    /// How far the columns are scrolled to the left, in points.
    pub sideways: f32,
    order: Vec<usize>,
    order_for: Option<(usize, bool, usize)>,
}

impl GridState {
    /// Row index for display row `i` (applies client-side sorting). Rows past the
    /// result's own rows are pending inserts and map to themselves.
    pub fn row_at(&self, i: usize) -> usize {
        self.order.get(i).copied().unwrap_or(i)
    }

    pub fn selected_row(&self) -> Option<usize> {
        self.selected.map(|(r, _)| self.row_at(r))
    }

    /// `added` rows were appended to a result that had `before` rows. Pending inserts come after the result's own rows, so
    /// a selected or edited one moves down.
    pub fn rows_added(&mut self, before: usize, added: usize) {
        if let Some((row, _, _, _)) = &mut self.editing
            && *row >= before
        {
            *row += added;
        }
        match &mut self.selected {
            Some((row, _)) if *row >= before => *row += added,
            // sorting puts the new rows in between: the same position is another row now
            _ if self.sort.is_some() => self.selected = None,
            _ => {}
        }
    }

    /// Row indexes in display order (for export).
    pub fn display_order(&mut self, result: &QueryResult) -> Vec<usize> {
        self.ensure_order(result);
        self.order.clone()
    }

    fn ensure_order(&mut self, result: &QueryResult) {
        let key = self.sort.map(|(c, asc)| (c, asc, result.rows.len()));
        if key == self.order_for && self.order.len() == result.rows.len() {
            return;
        }
        self.order_for = key;
        self.order = (0..result.rows.len()).collect();
        if let Some((c, asc)) = self.sort {
            let numeric_col = result.columns.get(c).is_some_and(|col| is_numeric_type(&col.type_name));
            self.order.sort_by(|&a, &b| {
                let o = cmp_values(&result.rows[a][c], &result.rows[b][c], numeric_col);
                if asc { o } else { o.reverse() }
            });
        }
    }
}

fn is_numeric_type(type_name: &str) -> bool {
    let ty = type_name.to_ascii_lowercase();
    ["int", "serial", "real", "float", "double", "numeric", "number", "decimal", "money"].iter().any(|k| ty.contains(k))
}

fn cmp_values(a: &Value, b: &Value, numeric_col: bool) -> std::cmp::Ordering {
    use Value::*;
    use std::cmp::Ordering::*;
    match (a, b) {
        (Null, Null) => Equal,
        (Null, _) => Less,
        (_, Null) => Greater,
        (Int(x), Int(y)) => x.cmp(y),
        (Int(x), Float(y)) => (*x as f64).total_cmp(y),
        (Float(x), Int(y)) => x.total_cmp(&(*y as f64)),
        (Float(x), Float(y)) => x.total_cmp(y),
        (Text(x), Text(y)) if numeric_col => match (x.parse::<f64>(), y.parse::<f64>()) {
            (Ok(p), Ok(q)) => p.total_cmp(&q),
            (Ok(_), Err(_)) => Less,
            (Err(_), Ok(_)) => Greater,
            (Err(_), Err(_)) => x.cmp(y),
        },
        (Text(x), Text(y)) => x.cmp(y),
        _ => a.to_string().cmp(&b.to_string()),
    }
}

/// How a cell is drawn, from its value and declared column type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellStyle {
    Null,
    Number,
    Bool,
    Temporal,
    Json,
    Text,
}

pub fn cell_style(v: &Value, type_name: &str) -> CellStyle {
    let ty = type_name.to_ascii_lowercase();
    match v {
        Value::Null => CellStyle::Null,
        Value::Int(_) | Value::Float(_) => CellStyle::Number,
        Value::Bool(_) => CellStyle::Bool,
        Value::Bytes(_) => CellStyle::Text,
        Value::Text(s) => {
            if ty.contains("json") {
                CellStyle::Json
            } else if ["numeric", "number", "decimal", "money"].iter().any(|k| ty.contains(k)) {
                CellStyle::Number
            } else if ["date", "time"].iter().any(|k| ty.contains(k)) {
                CellStyle::Temporal
            } else if ty.is_empty() && (s.starts_with('{') && s.ends_with('}') || s.starts_with("[{") && s.ends_with(']')) {
                CellStyle::Json
            } else {
                CellStyle::Text
            }
        }
    }
}

/// DBeaver's grid metrics (measured from the 26.3 reference at 1920×1080).
pub const ROW_H: f32 = 19.0;
pub const HEADER_H: f32 = 22.0;

enum Badge {
    Text(&'static str),
    Icon(Icon),
}

/// The small type marker DBeaver draws before a column name.
fn type_badge(type_name: &str) -> Badge {
    let ty = type_name.to_ascii_lowercase();
    if ty.contains("bool") {
        Badge::Icon(Icon::Check)
    } else if ["date", "time"].iter().any(|k| ty.contains(k)) {
        Badge::Icon(Icon::Clock)
    } else if is_numeric_type(&ty) {
        Badge::Text("123")
    } else {
        Badge::Text("AZ")
    }
}

/// Draw the type marker of `type_name` in `r`, from its left edge.
pub fn type_mark(p: &egui::Painter, r: egui::Rect, type_name: &str, color: egui::Color32) {
    type_mark_sized(p, r, type_name, color, 1.0);
}

pub fn type_mark_sized(p: &egui::Painter, r: egui::Rect, type_name: &str, color: egui::Color32, scale: f32) {
    match type_badge(type_name) {
        Badge::Text(b) => {
            p.text(r.left_center(), egui::Align2::LEFT_CENTER, b, egui::FontId::proportional(9.0 * scale), color);
        }
        Badge::Icon(ic) => {
            let at = egui::pos2(r.left() + 7.0 * scale, r.center().y);
            icons::paint(p, egui::Rect::from_center_size(at, egui::Vec2::splat(12.0 * scale)), ic, color);
        }
    }
}

/// DBeaver aligns by the column's declared type: integer columns stay left, decimal / floating-point columns are
/// right-aligned (so a `0` stored as an integer in a NUMERIC column still lines up on the right).
fn right_aligned(v: &Value, type_name: &str) -> bool {
    let ty = type_name.to_ascii_lowercase();
    if ty.is_empty() {
        return matches!(v, Value::Float(_));
    }
    ["numeric", "number", "decimal", "real", "float", "double", "money"].iter().any(|k| ty.contains(k))
}

/// Insert thousands separators into the integer part of a plain decimal number ("-1933.4" → "-1,933.4").
/// Anything that isn't a plain decimal (exponents, text) is returned unchanged.
pub fn group_digits(s: &str) -> String {
    let (sign, rest) = match s.strip_prefix('-') {
        Some(r) => ("-", r),
        None => ("", s),
    };
    let (int, frac) = match rest.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (rest, None),
    };
    if int.is_empty() || !int.bytes().all(|b| b.is_ascii_digit()) || frac.is_some_and(|f| !f.bytes().all(|b| b.is_ascii_digit())) {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() + int.len() / 3);
    out.push_str(sign);
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if let Some(f) = frac {
        out.push('.');
        out.push_str(f);
    }
    out
}

/// How DBeaver shows a value in the grid: numbers grouped, everything else as text.
pub fn display_value(v: &Value, type_name: &str) -> String {
    match v {
        Value::Int(_) | Value::Float(_) => group_digits(&v.to_string()),
        Value::Text(s) if cell_style(v, type_name) == CellStyle::Number => group_digits(s),
        _ => v.to_string(),
    }
}

/// What the user asked for through the grid this frame.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct GridResponse {
    pub selection_changed: bool,
    pub changed: bool,
    /// The last row is on screen (time to fetch the next page).
    pub at_end: bool,
    /// Text to put on the clipboard ("Copy value" / "Copy row").
    pub copy: Option<String>,
}

/// Draw `result` as a grid. `changes` enables editing (double-click a cell).
pub fn show(ui: &mut egui::Ui, id: egui::Id, result: &QueryResult, state: &mut GridState, changes: Option<&mut ChangeSet>) -> GridResponse {
    let t = crate::theme::tokens(ui.ctx());
    state.ensure_order(result);
    let before = state.selected;
    let ncols = result.columns.len();
    let base_rows = result.rows.len();
    let total_rows = base_rows + changes.as_ref().map_or(0, |c| c.inserts.len());
    let digits = total_rows.max(1).to_string().len() as f32;
    let editable = changes.is_some();
    let mut out = GridResponse::default();
    let empty = ChangeSet::default();

    // deferred mutations (the table body borrows `changes` immutably while drawing)
    enum Op {
        Set(usize, usize, Value),
        Delete(usize),
        Add,
    }
    let mut ops: Vec<Op> = Vec::new();
    let mut edit_done = false;

    let font = fonts::grid(fonts::GRID_SIZE);
    let hfont = egui::FontId::proportional(fonts::GRID_SIZE);
    let badge_font = egui::FontId::proportional(9.0);
    ui.push_id(id, |ui| {
        ui.style_mut().spacing.item_spacing = egui::vec2(0.0, 0.0);
        // the grid takes the keyboard when a cell is clicked
        let area = ui.available_rect_before_wrap();
        let focus = ui.interact(area, id, Sense::focusable_noninteractive());
        let to_row = if focus.has_focus() {
            let filter = egui::EventFilter { vertical_arrows: true, horizontal_arrows: true, ..Default::default() };
            ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
            keyboard(
                ui,
                state,
                result,
                changes.as_deref().unwrap_or(&empty),
                total_rows,
                ((area.height() / ROW_H) as usize).saturating_sub(2),
                editable,
                &mut out,
            )
        } else {
            None
        };
        // after the keys, which may have moved it
        let sel_row = state.selected.map(|(r, _)| r);
        let sel_col = state.selected.map(|(_, c)| c);
        // the table scrolls sideways as a whole; its vertical bar stays in view at the right edge
        let overflows = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        let bar_w = if overflows { ui.spacing().scroll.allocated_width() } else { 0.0 };
        let left = egui::Rect::from_min_max(area.min, area.max - egui::vec2(bar_w, 0.0));
        let jump = ui.data_mut(|d| d.remove_temp::<f32>(id.with("jump")));
        // the row numbers on screen: drawn again at the left edge while the columns are scrolled, as in DBeaver
        let numbers_w = 14.0 + 7.0 * digits.max(2.0);
        let mut numbers: Vec<(usize, egui::Rect, String, egui::Color32)> = Vec::new();
        let sideways = |ui: &mut egui::Ui| {
            let mut table = TableBuilder::new(ui)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .min_scrolled_height(0.0)
                .animate_scrolling(false)
                .striped(false)
                .resizable(true)
                .sense(Sense::click())
                .cell_layout(Layout::left_to_right(Align::Center))
                .max_scroll_height(f32::INFINITY)
                .auto_shrink([false, false])
                .column(GridColumn::exact(numbers_w));
            for (ci, c) in result.columns.iter().enumerate() {
                // DBeaver sizes columns from the header and a sample of values (≈ 7 px per char at 12 px)
                let sample = result
                    .rows
                    .iter()
                    .take(64)
                    .map(|r| display_value(&result.shown(ci, &r[ci]), &c.type_name).chars().count())
                    .max()
                    .unwrap_or(0);
                let head = c.name.chars().count() + 6;
                let w = (sample.max(head) as f32 * 7.0 + 30.0).clamp(60.0, 360.0);
                table = table.column(GridColumn::initial(w).at_least(40.0).clip(true));
            }
            if let Some(row) = to_row {
                table = table.scroll_to_row(row, None);
            } else if let Some(offset) = jump {
                table = table.vertical_scroll_offset(offset);
            }
            let view: &ChangeSet = changes.as_deref().unwrap_or(&empty);
            let out = table
                .header(HEADER_H, |mut header| {
                    header.col(|ui| {
                        numbers_head(ui.painter(), ui.max_rect(), t);
                    });
                    for (ci, c) in result.columns.iter().enumerate() {
                        let (_, resp) = header.col(|ui| {
                            let r = ui.max_rect();
                            let fill = if sel_col == Some(ci + 1) { t.grid_header_selected } else { t.grid_header };
                            let p = ui.painter();
                            p.rect_filled(r, 0.0, fill);
                            p.vline(r.right() - 0.5, r.y_range(), egui::Stroke::new(1.0, t.grid_line));
                            p.hline(r.x_range(), r.bottom() - 0.5, egui::Stroke::new(1.0, t.grid_rownum_sep));
                            // type badge, name, then the sort / filter arrow at the right edge
                            let mut x = r.left() + 6.0;
                            match type_badge(&c.type_name) {
                                Badge::Text(b) => {
                                    let g = p.layout_no_wrap(b.to_owned(), badge_font.clone(), t.accent);
                                    p.galley(egui::pos2(x, r.center().y - g.size().y / 2.0), g.clone(), t.accent);
                                    x += g.size().x + 4.0;
                                }
                                Badge::Icon(ic) => {
                                    icons::paint(
                                        p,
                                        egui::Rect::from_min_size(egui::pos2(x, r.center().y - 6.0), egui::vec2(12.0, 12.0)),
                                        ic,
                                        t.accent,
                                    );
                                    x += 16.0;
                                }
                            }
                            let g = p.layout_no_wrap(c.name.clone(), hfont.clone(), t.text);
                            p.galley(egui::pos2(x, r.center().y - g.size().y / 2.0), g, t.text);
                            let ax = r.right() - 12.0;
                            let (a, b, cc) = match state.sort {
                                Some((sc, false)) if sc == ci => {
                                    ((ax - 4.0, r.center().y + 2.0), (ax + 4.0, r.center().y + 2.0), (ax, r.center().y - 3.0))
                                }
                                _ => ((ax - 4.0, r.center().y - 2.0), (ax + 4.0, r.center().y - 2.0), (ax, r.center().y + 3.0)),
                            };
                            p.add(egui::Shape::convex_polygon(
                                vec![egui::pos2(a.0, a.1), egui::pos2(b.0, b.1), egui::pos2(cc.0, cc.1)],
                                t.accent,
                                egui::Stroke::NONE,
                            ));
                        });
                        if resp.clicked() {
                            state.sort = match state.sort {
                                Some((sc, true)) if sc == ci => Some((ci, false)),
                                Some((sc, false)) if sc == ci => None,
                                _ => Some((ci, true)),
                            };
                            state.ensure_order(result);
                        }
                    }
                })
                .body(|body| {
                    body.rows(ROW_H, total_rows, |mut row| {
                        let di = row.index();
                        out.at_end |= di + 1 == total_rows;
                        let ri = state.row_at(di);
                        let inserted = ri >= base_rows;
                        let deleted = view.deletes.contains(&ri);
                        let row_selected = sel_row == Some(di);
                        // DBeaver tints display rows 3, 5, 7 … (0-based even rows after the first)
                        let row_fill = if row_selected {
                            Some(t.grid_row_selected)
                        } else if di % 2 == 0 && di > 0 {
                            Some(t.grid_alt)
                        } else {
                            None
                        };
                        let (_, resp) = row.col(|ui| {
                            let r = ui.max_rect();
                            let (txt, color) = if inserted {
                                ("+".to_string(), t.success)
                            } else if deleted {
                                ("−".to_string(), t.danger)
                            } else {
                                ((di + 1).to_string(), t.text)
                            };
                            row_number(ui.painter(), r, &txt, font.clone(), color, row_selected, t);
                            numbers.push((di, r, txt, color));
                        });
                        if resp.clicked() {
                            resp.ctx.memory_mut(|m| m.request_focus(id));
                            state.selected = Some((di, 0));
                        }
                        for ci in 0..ncols {
                            let shown = result.shown(ci, view.get(result, ri, ci));
                            let v = shown.as_ref();
                            // opening a hidden value for editing would reveal it
                            let editable_cell = editable && (inserted || !result.is_masked(ci));
                            let cell_changed = view.updates.contains_key(&(ri, ci));
                            let editing_here = matches!(&state.editing, Some((r, c, _, _)) if *r == ri && *c == ci);
                            let ty = result.columns[ci].type_name.as_str();
                            let cell_selected = row_selected && sel_col == Some(ci + 1);
                            let (_, resp) = row.col(|ui| {
                                let r = ui.max_rect();
                                let fill = if inserted {
                                    Some(t.cell_new)
                                } else if deleted {
                                    Some(t.cell_deleted)
                                } else if cell_changed {
                                    Some(t.pending)
                                } else if cell_selected {
                                    Some(t.grid_cell_selected)
                                } else {
                                    row_fill
                                };
                                if let Some(f) = fill {
                                    ui.painter().rect_filled(r, 0.0, f);
                                }
                                ui.painter().vline(r.right() - 0.5, r.y_range(), egui::Stroke::new(1.0, t.grid_line));
                                if editing_here {
                                    if let Some((_, _, buf, focused)) = &mut state.editing {
                                        let edit = egui::TextEdit::singleline(buf)
                                            .font(font.clone())
                                            .frame(egui::Frame::NONE.fill(t.input_bg).inner_margin(egui::Margin::symmetric(3, 0)))
                                            .desired_width(f32::INFINITY);
                                        let r = ui.add(edit);
                                        if !*focused {
                                            r.request_focus();
                                            *focused = true;
                                        } else if r.lost_focus() {
                                            edit_done = true;
                                        }
                                    }
                                    return;
                                }
                                let style = cell_style(v, ty);
                                let color = match style {
                                    CellStyle::Null => t.null_value,
                                    _ => t.text,
                                };
                                let mut text = RichText::new(display_value(v, ty)).font(font.clone()).color(color);
                                if deleted {
                                    text = text.strikethrough();
                                }
                                if right_aligned(v, ty) {
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.add_space(4.0);
                                        ui.add(egui::Label::new(text).truncate());
                                    });
                                } else {
                                    ui.add_space(4.0);
                                    ui.add(egui::Label::new(text).truncate());
                                }
                            });
                            if cell_selected && !editing_here {
                                ui_focus_ring(&resp, resp.rect, t.text);
                                if std::mem::take(&mut state.reveal) {
                                    // not under the row numbers
                                    let r = resp.rect;
                                    state.reveal_at = Some(r.with_min_x(r.left() - numbers_w));
                                }
                            }
                            if resp.clicked() {
                                resp.ctx.memory_mut(|m| m.request_focus(id));
                                state.selected = Some((di, ci + 1));
                            }
                            if editable_cell && !deleted && resp.double_clicked() {
                                let text = if v.is_null() { String::new() } else { v.to_string() };
                                state.editing = Some((ri, ci, text, false));
                                state.selected = Some((di, ci + 1));
                            }
                            resp.context_menu(|ui| {
                                crate::widgets::menu(ui);
                                if ui.button("Copy value").clicked() {
                                    out.copy = Some(if v.is_null() { String::new() } else { v.to_string() });
                                    ui.close();
                                }
                                if ui.button("Copy row (TSV)").clicked() {
                                    let cells: Vec<String> = (0..ncols)
                                        .map(|c| result.shown(c, view.get(result, ri, c)))
                                        .map(|v| if v.is_null() { String::new() } else { v.to_string() })
                                        .collect();
                                    out.copy = Some(cells.join("\t"));
                                    ui.close();
                                }
                                if editable {
                                    ui.separator();
                                    if ui
                                        .add_enabled(!deleted && editable_cell, egui::Button::new("Edit cell").shortcut_text("F2"))
                                        .clicked()
                                    {
                                        state.editing = Some((ri, ci, if v.is_null() { String::new() } else { v.to_string() }, false));
                                        ui.close();
                                    }
                                    if ui.add_enabled(!deleted && !v.is_null(), egui::Button::new("Set NULL")).clicked() {
                                        ops.push(Op::Set(ri, ci, Value::Null));
                                        ui.close();
                                    }
                                    if ui.button(if deleted { "Restore row" } else { "Delete row" }).clicked() {
                                        ops.push(Op::Delete(ri));
                                        ui.close();
                                    }
                                    if ui.button("Add row").clicked() {
                                        ops.push(Op::Add);
                                        ui.close();
                                    }
                                }
                            });
                        }
                    });
                });
            // the table scrolls only up and down; this reaches the sideways area around it
            if let Some(rect) = state.reveal_at.take() {
                ui.scroll_to_rect_animation(rect, None, egui::style::ScrollAnimation::none());
            }
            out
        };
        let (body, offset) = ui
            .scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
                let area = egui::ScrollArea::horizontal().id_salt("sideways").auto_shrink([false, false]).show(ui, sideways);
                (area.inner, area.state.offset.x)
            })
            .inner;
        state.sideways = offset;
        if offset > 0.0 {
            let pinned = |y: egui::Rangef| egui::Rect::from_x_y_ranges(left.left()..=left.left() + numbers_w, y);
            let head = pinned(egui::Rangef::new(left.top(), left.top() + HEADER_H));
            numbers_head(&ui.painter_at(head), head, t);
            let p = ui.painter_at(pinned(body.inner_rect.y_range()));
            for (di, r, txt, color) in numbers {
                let r = pinned(r.y_range());
                row_number(&p, r, &txt, font.clone(), color, sel_row == Some(di), t);
                if ui.interact(r.intersect(p.clip_rect()), id.with(("number", di)), Sense::click()).clicked() {
                    ui.memory_mut(|m| m.request_focus(id));
                    state.selected = Some((di, 0));
                }
            }
        }
        let too_tall = body.content_size.y > body.inner_rect.height() + 0.5;
        if too_tall != overflows {
            ui.data_mut(|d| d.insert_temp(id, too_tall));
            ui.ctx().request_repaint();
        }
        if too_tall && overflows {
            let track = egui::Rect::from_x_y_ranges(left.right()..=area.right(), body.inner_rect.y_range());
            if let Some(offset) = crate::widgets::scroll_bar(ui, id.with("bar"), track, body.state.offset.y, body.content_size.y) {
                ui.data_mut(|d| d.insert_temp(id.with("jump"), offset));
                ui.ctx().request_repaint();
            }
        }
    });

    // finish an edit: Enter or clicking elsewhere commits, Escape cancels
    if edit_done && let Some((ri, ci, buf, _)) = state.editing.take() {
        let (escape, enter) = ui.input(|i| (i.key_pressed(egui::Key::Escape), i.key_pressed(egui::Key::Enter)));
        if escape || enter {
            // the arrow keys go on from the edited cell
            ui.memory_mut(|m| m.request_focus(id));
        }
        if !escape && let Some(changes) = changes.as_deref() {
            let previous = changes.get(result, ri, ci).clone();
            let unchanged = if previous.is_null() { buf.is_empty() } else { previous.to_string() == buf };
            if !unchanged {
                ops.push(Op::Set(ri, ci, parse_input(&buf, &previous, &result.columns[ci].type_name)));
            }
        }
    }

    if let Some(changes) = changes {
        for op in ops {
            out.changed = true;
            match op {
                Op::Set(r, c, v) => changes.set(result, r, c, v),
                Op::Delete(r) => {
                    changes.toggle_delete(result, r);
                    state.editing = None;
                }
                Op::Add => {
                    let r = changes.add_row(result);
                    state.selected = Some((r, 1));
                }
            }
        }
    }
    out.selection_changed = before != state.selected;
    out
}

/// The corner above the row numbers.
fn numbers_head(p: &egui::Painter, r: egui::Rect, t: &crate::Tokens) {
    p.rect_filled(r, 0.0, t.grid_header);
    p.vline(r.right() - 0.5, r.y_range(), egui::Stroke::new(1.0, t.grid_rownum_sep));
    p.hline(r.x_range(), r.bottom() - 0.5, egui::Stroke::new(1.0, t.grid_rownum_sep));
    let at = egui::Rect::from_center_size(r.center() + egui::vec2(6.0, 0.0), egui::vec2(12.0, 12.0));
    icons::paint(p, at, Icon::Target, t.success);
}

fn row_number(p: &egui::Painter, r: egui::Rect, text: &str, font: egui::FontId, color: egui::Color32, selected: bool, t: &crate::Tokens) {
    p.rect_filled(r, 0.0, if selected { t.grid_rownum_selected } else { t.grid_header });
    p.vline(r.right() - 0.5, r.y_range(), egui::Stroke::new(1.0, t.grid_rownum_sep));
    p.text(egui::pos2(r.left() + 4.0, r.center().y), egui::Align2::LEFT_CENTER, text, font, color);
}

/// The cell `key` leads to from `at` (display row, column + 1) in a grid of `rows` × `cols`.
fn moved(at: (usize, usize), key: egui::Key, ctrl: bool, rows: usize, cols: usize, page: usize) -> Option<(usize, usize)> {
    use egui::Key;
    let (row, col) = at;
    let (last_row, last_col) = (rows.checked_sub(1)?, cols.max(1));
    Some(match key {
        Key::ArrowUp => (row.saturating_sub(1), col),
        Key::ArrowDown => ((row + 1).min(last_row), col),
        Key::ArrowLeft => (row, col.saturating_sub(1).max(1)),
        Key::ArrowRight => (row, (col + 1).min(last_col)),
        Key::PageUp => (row.saturating_sub(page), col),
        Key::PageDown => ((row + page).min(last_row), col),
        Key::Home => (if ctrl { 0 } else { row }, 1),
        Key::End => (if ctrl { last_row } else { row }, last_col),
        _ => return None,
    })
}

/// Arrow keys, Page Up / Down, Home, End, Enter (edit) and Ctrl+C. Returns the row to scroll to.
#[allow(clippy::too_many_arguments)]
fn keyboard(
    ui: &egui::Ui,
    state: &mut GridState,
    result: &QueryResult,
    changes: &ChangeSet,
    rows: usize,
    page: usize,
    editable: bool,
    out: &mut GridResponse,
) -> Option<usize> {
    use egui::{Key, Modifiers};
    let (row, col) = state.selected.filter(|(r, _)| *r < rows)?;
    let index = state.row_at(row);
    let cell = (col > 0).then(|| changes.get(result, index, col - 1));
    let masked = col > 0 && index < result.rows.len() && result.is_masked(col - 1);
    if ui.input(|i| i.events.contains(&egui::Event::Copy))
        && let Some(v) = cell
    {
        let shown = result.shown(col - 1, v);
        out.copy = Some(if shown.is_null() { String::new() } else { shown.to_string() });
    }
    if editable
        && !masked
        && !changes.deletes.contains(&index)
        && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter) || i.consume_key(Modifiers::NONE, Key::F2))
        && let Some(v) = cell
    {
        state.editing = Some((index, col - 1, if v.is_null() { String::new() } else { v.to_string() }, false));
        return None;
    }
    const PLAIN: [Key; 8] =
        [Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight, Key::PageUp, Key::PageDown, Key::Home, Key::End];
    let pressed = ui.input_mut(|i| {
        let ctrl = [Key::Home, Key::End].into_iter().find(|k| i.consume_key(Modifiers::COMMAND, *k)).map(|k| (k, true));
        ctrl.or_else(|| PLAIN.into_iter().find(|k| i.consume_key(Modifiers::NONE, *k)).map(|k| (k, false)))
    });
    let (key, ctrl) = pressed?;
    let to = moved((row, col), key, ctrl, rows, result.columns.len(), page)?;
    state.selected = Some(to);
    state.reveal = true;
    Some(to.0)
}

fn ui_focus_ring(resp: &egui::Response, rect: egui::Rect, color: egui::Color32) {
    let painter = resp.ctx.layer_painter(resp.layer_id).with_clip_rect(resp.interact_rect);
    painter.rect_stroke(rect.shrink(0.5), 0.0, egui::Stroke::new(1.0, color), egui::StrokeKind::Inside);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_stay_inside_the_grid() {
        use egui::Key;
        let go = |at, key, ctrl| moved(at, key, ctrl, 5, 3, 2);
        assert_eq!(go((0, 1), Key::ArrowUp, false), Some((0, 1)));
        assert_eq!(go((4, 3), Key::ArrowDown, false), Some((4, 3)));
        assert_eq!(go((4, 3), Key::ArrowRight, false), Some((4, 3)));
        assert_eq!(go((2, 1), Key::ArrowLeft, false), Some((2, 1)));
        assert_eq!(go((1, 2), Key::PageDown, false), Some((3, 2)));
        assert_eq!(go((1, 2), Key::End, false), Some((1, 3)));
        assert_eq!(go((1, 2), Key::End, true), Some((4, 3)));
        assert_eq!(moved((0, 1), Key::ArrowDown, false, 0, 3, 2), None);
    }

    #[test]
    fn groups_digits_like_dbeaver() {
        assert_eq!(group_digits("10421"), "10,421");
        assert_eq!(group_digits("1933.4"), "1,933.4");
        assert_eq!(group_digits("-1234567.25"), "-1,234,567.25");
        assert_eq!(group_digits("999"), "999");
        assert_eq!(group_digits("1e10"), "1e10");
        assert_eq!(group_digits("abc"), "abc");
        assert_eq!(display_value(&Value::Int(10421), "integer"), "10,421");
        assert_eq!(display_value(&Value::Text("1182.23".into()), "numeric"), "1,182.23");
        assert_eq!(display_value(&Value::Text("12345".into()), "text"), "12345");
        assert!(!right_aligned(&Value::Int(5), "integer"));
        assert!(right_aligned(&Value::Text("1.5".into()), "numeric"));
        assert!(right_aligned(&Value::Int(0), "NUMERIC"));
        assert!(right_aligned(&Value::Float(1.5), ""));
    }

    #[test]
    fn styles_cells_by_value_and_type() {
        assert_eq!(cell_style(&Value::Null, "int"), CellStyle::Null);
        assert_eq!(cell_style(&Value::Int(1), ""), CellStyle::Number);
        assert_eq!(cell_style(&Value::Text("12.50".into()), "numeric(10,2)"), CellStyle::Number);
        assert_eq!(cell_style(&Value::Text("2026-01-01".into()), "timestamptz"), CellStyle::Temporal);
        assert_eq!(cell_style(&Value::Text("{\"a\":1}".into()), "jsonb"), CellStyle::Json);
        assert_eq!(cell_style(&Value::Text("{\"a\":1}".into()), ""), CellStyle::Json);
        assert_eq!(cell_style(&Value::Text("hello".into()), "text"), CellStyle::Text);
        assert_eq!(cell_style(&Value::Bool(true), "bool"), CellStyle::Bool);
    }

    #[test]
    fn sorts_numeric_text_numerically() {
        use std::cmp::Ordering::*;
        assert_eq!(cmp_values(&Value::Text("9.5".into()), &Value::Text("10".into()), true), Less);
        assert_eq!(cmp_values(&Value::Text("9.5".into()), &Value::Text("10".into()), false), Greater);
        assert_eq!(cmp_values(&Value::Text("b".into()), &Value::Text("a".into()), false), Greater);
        assert_eq!(cmp_values(&Value::Null, &Value::Int(0), true), Less);
        // mixed text + numeric strings in a numeric column must stay strictly ordered (transitive)
        let mut vals = vec![
            Value::Text("1a".into()),
            Value::Text("10".into()),
            Value::Text("2".into()),
            Value::Text("b".into()),
            Value::Text("9".into()),
            Value::Null,
        ];
        vals.sort_by(|a, b| cmp_values(a, b, true));
        assert_eq!(
            vals,
            vec![
                Value::Null,
                Value::Text("2".into()),
                Value::Text("9".into()),
                Value::Text("10".into()),
                Value::Text("1a".into()),
                Value::Text("b".into()),
            ]
        );
    }
}
