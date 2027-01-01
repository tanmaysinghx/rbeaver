//! ER diagram tab: one box per table, a line per foreign key.
//! Drag a table to move it, drag the background to pan, click to highlight relations, right-click to change the structure
//! (see `er_edit`: changes become a script, they are never run from here).

use std::collections::HashMap;

use egui::{Align2, Pos2, Rect, RichText, Sense, Stroke, Vec2, pos2};
use rbeaver_core::ForeignKey;
use rbeaver_core::complete::CatalogTable;
use rbeaver_core::ddl;
use rbeaver_ui::icons::{self, Icon};
use rbeaver_ui::{Tokens, fonts, grid, theme, widgets};

use crate::dialogs::Dialog;
use crate::er_edit::{self, ErForm};
use crate::state::{Action, AppState, ErTab};

const HEAD_H: f32 = 24.0;
const ROW_H: f32 = 20.0;
const MAX_ROWS: usize = 12;
const GAP: Vec2 = Vec2::new(70.0, 44.0);
const TOOLS_H: f32 = 33.0;
const ZOOM: std::ops::RangeInclusive<f32> = 0.25..=3.0;

type Column = (String, String);

/// The columns in DBeaver's order: the primary key in a compartment of its own, then the others.
fn ordered(t: &CatalogTable) -> (Vec<&Column>, Vec<&Column>) {
    t.columns.iter().partition(|c| c.1.contains("PK"))
}

fn rows(t: &CatalogTable) -> usize {
    t.columns.len().min(MAX_ROWS) + usize::from(t.columns.len() > MAX_ROWS)
}

/// A box is as wide as its longest name needs, and as high as its columns.
fn box_size(t: &CatalogTable) -> Vec2 {
    let longest = t.columns.iter().map(|c| c.0.chars().count()).max().unwrap_or(0) as f32 * 7.0 + 36.0;
    let title = t.name.chars().count() as f32 * 7.2 + 48.0;
    Vec2::new(longest.max(title).clamp(104.0, 260.0).round(), HEAD_H + rows(t) as f32 * ROW_H + 8.0)
}

/// Y offset of the middle of row `i`; rows after the primary key's are a little lower.
fn row_y(i: usize, keys: usize) -> f32 {
    HEAD_H + 2.0 + i as f32 * ROW_H + ROW_H / 2.0 + if i >= keys && keys > 0 { 4.0 } else { 0.0 }
}

/// Y offset of a column inside its table box (hidden columns point at the "… more" row).
fn column_y(t: &CatalogTable, column: &str) -> f32 {
    let (keys, others) = ordered(t);
    let i = keys.iter().chain(&others).position(|c| c.0.eq_ignore_ascii_case(column)).unwrap_or(0).min(MAX_ROWS);
    row_y(i, keys.len())
}

/// Place tables on a grid, most-connected first, so related tables start close together.
pub fn auto_layout(tables: &[CatalogTable], fks: &[ForeignKey]) -> HashMap<String, Pos2> {
    let degree = |name: &str| fks.iter().filter(|f| f.table == name || f.ref_table == name).count();
    let mut order: Vec<&CatalogTable> = tables.iter().collect();
    order.sort_by(|a, b| degree(&b.name).cmp(&degree(&a.name)).then(a.name.cmp(&b.name)));
    let per_row = ((order.len() as f32).sqrt().ceil() as usize).max(1);
    let mut out = HashMap::new();
    let mut y = 24.0;
    for row in order.chunks(per_row) {
        let mut x = 24.0;
        let mut tallest: f32 = 0.0;
        for t in row {
            out.insert(t.name.clone(), pos2(x, y));
            x += box_size(t).x + GAP.x;
            tallest = tallest.max(box_size(t).y);
        }
        y += tallest + GAP.y;
    }
    out
}

pub fn ui(ui: &mut egui::Ui, s: &mut AppState, id: u64) {
    let t = theme::tokens(ui.ctx());
    let Some(d) = s.diagrams.get(&id) else {
        ui.label("This diagram was closed.");
        return;
    };
    let conn = d.conn.clone();
    let schema = d.schema.clone();
    let known = d.fks.as_ref().and_then(|f| f.as_ref().ok()).cloned().unwrap_or_default();
    let (tables, fks, touched) = er_edit::edited(er_edit::tables_of(s, &conn, &schema), known, &d.edits);
    let conn_name = s.connection(&conn).map(|c| c.name.clone()).unwrap_or_default();
    let engine = s.engine_of(&conn);
    let can_edit = s.connection(&conn).is_some_and(|c| !c.read_only);
    let mut open_table: Option<String> = None;
    let mut form: Option<ErForm> = None;
    let mut script: Option<String> = None;
    let Some(d) = s.diagrams.get_mut(&id) else { return };

    // DBeaver's toolbar is below the diagram
    let whole = ui.available_rect_before_wrap();
    let tools = Rect::from_min_max(pos2(whole.left(), whole.bottom() - TOOLS_H), whole.max);
    let (mut relayout, mut reload, mut zoomed) = (false, false, None);
    ui.painter().rect_filled(tools, 0.0, t.app_bg);
    ui.painter().hline(tools.x_range(), tools.top() + 0.5, Stroke::new(1.0, t.section_border));
    let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(tools.shrink2(Vec2::new(4.0, 2.0))));
    bar.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let changed = !d.edits.is_empty();
        reload = icons::tool_button(ui, Icon::Refresh, t.accent, Some("Refresh"), "Read the relations again", true).clicked();
        ui.separator();
        let tip = "Open the script of the changes in an SQL editor";
        if icons::tool_button(ui, Icon::Save, t.accent, Some("Generate SQL"), tip, changed).clicked() {
            let title = format!("Changes to {}", schema.as_deref().unwrap_or(&conn_name));
            script = Some(ddl::script(&d.edits, engine, schema.as_deref(), &title));
        }
        if icons::tool_button(ui, Icon::Undo, t.accent, Some("Revert"), "Forget the changes", changed).clicked() {
            d.edits.clear();
        }
        ui.separator();
        relayout = icons::tool_button(ui, Icon::Diagram, t.success, Some("Auto layout"), "Arrange the tables again", true).clicked();
        ui.separator();
        let (r, resp) = ui.allocate_exact_size(Vec2::new(64.0, 26.0), Sense::click());
        ui.painter().rect(r, f32::from(t.radius), t.input_bg, Stroke::new(1.0, t.input_border), egui::StrokeKind::Inside);
        let percent = format!("{:.0}%", d.zoom * 100.0);
        ui.painter().text(r.center(), Align2::CENTER_CENTER, percent, egui::FontId::proportional(fonts::UI_SIZE), t.text);
        if resp.on_hover_text("Back to 100% (Ctrl+wheel zooms)").clicked() {
            zoomed = Some(1.0);
        }
        if icons::tool_button(ui, Icon::Plus, t.accent, None, "Zoom In", d.zoom < *ZOOM.end()).clicked() {
            zoomed = Some(d.zoom * 1.25);
        }
        if icons::tool_button(ui, Icon::Minus, t.accent, None, "Zoom Out", d.zoom > *ZOOM.start()).clicked() {
            zoomed = Some(d.zoom / 1.25);
        }
        // what there is no room for is left out, never cut in half
        let n = d.edits.len();
        let mut info = format!("{} objects · {} relations", tables.len(), fks.len());
        if changed {
            info = format!("{n} change{} · {info}", if n == 1 { "" } else { "s" });
        }
        let g = ui.painter().layout_no_wrap(info, egui::FontId::proportional(12.0), t.text_secondary);
        if g.size().x + 12.0 < ui.available_width() {
            let at = pos2(tools.right() - g.size().x - 10.0, tools.center().y - g.size().y / 2.0);
            ui.painter().galley(at, g, t.text_secondary);
        }
    });

    if let Some(Err(e)) = &d.fks {
        ui.label(RichText::new(format!("Couldn't load relations: {e}")).color(t.danger));
    }
    if relayout || (d.pos.is_empty() && d.fks.is_some()) || tables.iter().any(|tb| !d.pos.contains_key(&tb.name)) && d.fks.is_some() {
        let fresh = auto_layout(&tables, &fks);
        if relayout {
            d.pos = fresh;
            d.pan = Vec2::ZERO;
        } else {
            for (k, v) in fresh {
                d.pos.entry(k).or_insert(v);
            }
        }
    }

    let size = Vec2::new(ui.available_width(), (tools.top() - ui.cursor().top()).max(0.0));
    let (canvas, bg) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let p = ui.painter_at(canvas);
    p.rect_filled(canvas, 0.0, t.editor_bg);
    // the wheel scrolls; with Ctrl (or a pinch) it zooms, and the point under the pointer stays where it is
    if let Some(at) = ui.input(|i| i.pointer.hover_pos()).filter(|p| canvas.contains(*p))
        && bg.contains_pointer() | ui.rect_contains_pointer(canvas)
    {
        let (pinch, scroll) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta()));
        if pinch != 1.0 {
            set_zoom(d, d.zoom * pinch, at - canvas.min);
        } else {
            d.pan += scroll;
        }
    }
    if let Some(z) = zoomed {
        set_zoom(d, z, canvas.size() / 2.0);
    }
    let zoom = d.zoom;
    if d.fks.is_none() {
        p.text(canvas.center(), Align2::CENTER_CENTER, "Loading relations…", egui::FontId::proportional(13.0), t.text_secondary);
        return;
    }
    if tables.is_empty() {
        p.text(canvas.center(), Align2::CENTER_CENTER, "No tables to draw", egui::FontId::proportional(13.0), t.text_secondary);
    }
    if bg.dragged() {
        d.pan += bg.drag_delta();
    }
    if bg.clicked() {
        d.selected = None;
    }
    let origin = canvas.min.to_vec2() + d.pan;
    if bg.secondary_clicked()
        && let Some(at) = bg.interact_pointer_pos()
    {
        d.new_at = (at - origin) / zoom;
    }
    bg.context_menu(|ui| {
        widgets::menu(ui);
        if ui.add_enabled(can_edit, egui::Button::new("Create New Table")).clicked() {
            form = Some(ErForm::table(id, engine));
            ui.close();
        }
    });
    let rect_of = |d_pos: &HashMap<String, Pos2>, tb: &CatalogTable| -> Rect {
        let at = d_pos.get(&tb.name).copied().unwrap_or(pos2(24.0, 24.0));
        Rect::from_min_size((at.to_vec2() * zoom + origin).to_pos2(), box_size(tb) * zoom)
    };

    // relations (under the boxes)
    let mut lines: Vec<[Pos2; 4]> = Vec::new();
    for fk in &fks {
        let (Some(from), Some(to)) = (tables.iter().find(|x| x.name == fk.table), tables.iter().find(|x| x.name == fk.ref_table)) else {
            continue;
        };
        let (ra, rb) = (rect_of(&d.pos, from), rect_of(&d.pos, to));
        let ya = ra.top() + zoom * column_y(from, fk.columns.first().map(String::as_str).unwrap_or(""));
        let yb = rb.top() + zoom * column_y(to, fk.ref_columns.first().map(String::as_str).unwrap_or(""));
        // leave from the sides facing each other; stacked tables (and self references) loop out on the right
        let stacked = ra.right() + 16.0 > rb.left() && rb.right() + 16.0 > ra.left();
        let (xa, xb, da) = if stacked {
            (ra.right(), rb.right(), 1.0)
        } else if ra.center().x < rb.center().x {
            (ra.right(), rb.left(), 1.0)
        } else {
            (ra.left(), rb.right(), -1.0)
        };
        let (a, b) = (pos2(xa, ya), pos2(xb, yb));
        let active = d.selected.as_deref().is_some_and(|sel| sel == fk.table || sel == fk.ref_table);
        let stroke = if active { Stroke::new(2.0, t.er_border) } else { Stroke::new(1.0, t.er_line) };
        // right angles, like DBeaver's
        let line = route(a, b, stacked.then(|| ra.right().max(rb.right())), zoom, &lines);
        p.add(egui::Shape::line(line.to_vec(), stroke));
        lines.push(line);
        // the dot is on the side of the foreign key
        p.circle_filled(a + Vec2::new(4.0 * zoom * da, 0.0), (4.5 * zoom).max(2.0), if active { t.er_border } else { t.er_dot });
    }

    // table boxes
    for tb in &tables {
        let rect = rect_of(&d.pos, tb);
        if !canvas.intersects(rect) {
            continue;
        }
        let resp = ui.interact(rect.intersect(canvas), ui.id().with(("er-table", id, &tb.name)), Sense::click_and_drag());
        if resp.dragged()
            && let Some(at) = d.pos.get_mut(&tb.name)
        {
            *at += resp.drag_delta() / zoom;
        }
        if resp.clicked() || resp.drag_started() {
            d.selected = Some(tb.name.clone());
        }
        if resp.double_clicked() {
            open_table = Some(tb.name.clone());
        }
        resp.context_menu(|ui| {
            widgets::menu(ui);
            if ui.add_enabled(!er_edit::is_new(&d.edits, &tb.name), egui::Button::new("Open table")).clicked() {
                open_table = Some(tb.name.clone());
                ui.close();
            }
            ui.separator();
            ui.add_enabled_ui(can_edit, |ui| er_edit::table_menu(ui, id, engine, tb, &fks, &mut d.edits, &mut form));
        });
        let selected = d.selected.as_deref() == Some(tb.name.as_str());
        draw_table(&p, t, rect, zoom, tb, selected, touched.contains(&tb.name));
        // the type of the column under the pointer
        if let Some(at) = resp.hover_pos() {
            let (keys, others) = ordered(tb);
            let y = (at.y - rect.top()) / zoom;
            let under =
                keys.iter().chain(&others).take(MAX_ROWS).enumerate().find(|(i, _)| (row_y(*i, keys.len()) - y).abs() < ROW_H / 2.0);
            if let Some((_, (name, ty))) = under {
                resp.on_hover_text(format!("{name}: {ty}"));
            }
        }
    }

    if reload && let Some(session) = s.sessions.get(&conn) {
        session.send(crate::worker::Request::ForeignKeys { tab: id, schema: schema.clone() });
    }
    if let Some(f) = form {
        s.dialog = Some(Dialog::ErForm(f));
    }
    if let Some(sql) = script {
        s.new_script(Some(conn.clone()), &sql, false);
    }
    if let Some(table) = open_table.filter(|n| !not_there_yet(s, id, n)) {
        s.actions.push(Action::OpenTable { conn, schema, table });
    }
}

/// Whether the diagram's table `name` isn't in the database yet.
fn not_there_yet(s: &AppState, id: u64, name: &str) -> bool {
    s.diagrams.get(&id).is_some_and(|d| er_edit::is_new(&d.edits, name))
}

/// How much of two lines lies on top of each other. Where they end at the same column they have to meet: that is free.
fn overlap(a: &[Pos2; 4], b: &[Pos2; 4]) -> f32 {
    let near = |x: f32, y: f32| (x - y).abs() < 3.0;
    let shared = |x0: f32, x1: f32, y0: f32, y1: f32| (x0.max(x1).min(y0.max(y1)) - x0.min(x1).max(y0.min(y1))).max(0.0);
    let mut sum = 0.0;
    // the level parts: (where the line ends, where it turns)
    for (end_a, turn_a) in [(a[0], a[1]), (a[3], a[2])] {
        for (end_b, turn_b) in [(b[0], b[1]), (b[3], b[2])] {
            let same_end = near(end_a.x, end_b.x) && near(end_a.y, end_b.y);
            if near(end_a.y, end_b.y) && !same_end {
                sum += shared(end_a.x, turn_a.x, end_b.x, turn_b.x);
            }
        }
    }
    if near(a[1].x, b[1].x) {
        sum += shared(a[1].y, a[2].y, b[1].y, b[2].y);
    }
    sum
}

/// A line from `a` to `b` with two right angles, turning where it covers the least of the lines drawn before it.
/// `outside`: both ends are on the right of their tables, which reach to this x.
fn route(a: Pos2, b: Pos2, outside: Option<f32>, zoom: f32, drawn: &[[Pos2; 4]]) -> [Pos2; 4] {
    let step = 9.0 * zoom;
    let turns: Vec<f32> = match outside {
        Some(x) => (2..8).map(|i| x + i as f32 * step).collect(),
        None => {
            let (middle, room) = ((a.x + b.x) / 2.0, ((a.x - b.x).abs() / 2.0 - step).max(0.0));
            let around = (1..8).flat_map(|i| [i as f32 * step, i as f32 * -step]).filter(|d| d.abs() <= room);
            std::iter::once(0.0).chain(around).map(|d| middle + d).collect()
        }
    };
    let line = |x: f32| [a, pos2(x, a.y), pos2(x, b.y), b];
    let covered = |x: f32| drawn.iter().map(|d| overlap(&line(x), d)).sum::<f32>();
    // the first of the best: the nearest to the middle
    let best = turns.into_iter().map(|x| (covered(x), x)).reduce(|best, next| if next.0 < best.0 { next } else { best });
    line(best.map_or(a.x, |(_, x)| x))
}

/// Zoom to `zoom`, keeping what is at `at` (from the canvas' corner) in place.
fn set_zoom(d: &mut ErTab, zoom: f32, at: Vec2) {
    let zoom = zoom.clamp(*ZOOM.start(), *ZOOM.end());
    d.pan = at - (at - d.pan) * (zoom / d.zoom);
    d.zoom = zoom;
}

/// DBeaver's table figure: a dark title (orange for the chosen table), the key columns, then the others.
fn draw_table(p: &egui::Painter, t: &Tokens, rect: Rect, z: f32, tb: &CatalogTable, selected: bool, changed: bool) {
    let edge = Stroke::new(if z < 0.6 { 1.0 } else { 2.0 }, t.er_border);
    let font = egui::FontId::proportional(12.0 * z);
    let bold = fonts::semibold(12.0 * z);
    p.rect_filled(rect, 0.0, t.er_body);
    let head = Rect::from_min_size(rect.min, Vec2::new(rect.width(), HEAD_H * z));
    let (fill, text) = match (selected, changed) {
        (true, _) => (t.er_head_main, t.er_head_text),
        (_, true) => (t.pending, t.text),
        _ => (t.er_head, t.er_head_text),
    };
    p.rect_filled(head, 0.0, fill);
    let name = if changed { format!("{} *", tb.name) } else { tb.name.clone() };
    let g = crate::fit::elided(p, &name, font.clone(), text, rect.width() - 34.0 * z);
    let x = head.center().x - (g.size().x + 20.0 * z) / 2.0;
    let icon = Rect::from_center_size(pos2(x + 7.0 * z, head.center().y), Vec2::splat(14.0 * z));
    icons::paint(p, icon, Icon::Table, if selected { text } else { t.icon_table });
    p.galley(pos2(x + 20.0 * z, head.center().y - g.size().y / 2.0), g, text);
    p.hline(rect.x_range(), head.bottom(), Stroke::new(1.0, t.er_border));

    let (keys, others) = ordered(tb);
    for (i, (name, ty)) in keys.iter().chain(&others).take(MAX_ROWS).enumerate() {
        let y = rect.top() + row_y(i, keys.len()) * z;
        let key = i < keys.len();
        let mark = Rect::from_center_size(pos2(rect.left() + 14.0 * z, y), Vec2::new(20.0, 14.0) * z);
        grid::type_mark_sized(p, mark, ty.split(" · ").next().unwrap_or(""), t.accent, z);
        if key {
            let at = Rect::from_center_size(mark.right_bottom() - Vec2::splat(4.0 * z), Vec2::splat(8.0 * z));
            icons::paint(p, at, Icon::Key, t.icon_function);
        }
        let font = if key { bold.clone() } else { font.clone() };
        let g = crate::fit::elided(p, name, font, t.text, rect.width() - 32.0 * z);
        p.galley(pos2(rect.left() + 26.0 * z, y - g.size().y / 2.0), g, t.text);
    }
    if !keys.is_empty() && !others.is_empty() && keys.len() < MAX_ROWS {
        let y = rect.top() + (row_y(keys.len(), keys.len()) - ROW_H / 2.0 - 2.0) * z;
        p.hline(rect.x_range(), y, Stroke::new(1.0, t.er_border));
    }
    if tb.columns.len() > MAX_ROWS {
        let y = rect.top() + row_y(MAX_ROWS, keys.len()) * z;
        let more = format!("… {} more", tb.columns.len() - MAX_ROWS);
        p.text(pos2(rect.left() + 26.0 * z, y), Align2::LEFT_CENTER, more, font, t.text_muted);
    }
    p.rect_stroke(rect, 0.0, edge, egui::StrokeKind::Inside);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relations_do_not_cover_each_other() {
        // one table's key is on the row where the other relation arrives
        let first = route(pos2(700.0, 215.0), pos2(774.0, 191.0), None, 1.0, &[]);
        assert_eq!(first[1].x, 737.0);
        let second = route(pos2(774.0, 215.0), pos2(683.0, 427.0), None, 1.0, &[first]);
        assert_eq!(overlap(&first, &second), 0.0);
        // relations to the same column meet there
        let same = route(pos2(700.0, 300.0), pos2(774.0, 191.0), None, 1.0, &[first]);
        assert_eq!(overlap(&first, &same), 0.0);
        // and two loops on the right of the same tables are side by side
        let loops = route(pos2(500.0, 100.0), pos2(500.0, 300.0), Some(500.0), 1.0, &[]);
        let other = route(pos2(500.0, 120.0), pos2(500.0, 280.0), Some(500.0), 1.0, &[loops]);
        assert!(loops[1].x != other[1].x);
    }

    #[test]
    fn layout_places_every_table_without_overlap() {
        let tables: Vec<CatalogTable> = ["a", "b", "c", "d", "e"]
            .iter()
            .map(|n| CatalogTable { name: n.to_string(), columns: vec![("id".into(), "int".into()); 3], ..Default::default() })
            .collect();
        let fks = vec![ForeignKey { table: "e".into(), ref_table: "d".into(), ..Default::default() }];
        let pos = auto_layout(&tables, &fks);
        assert_eq!(pos.len(), 5);
        let rects: Vec<Rect> = tables.iter().map(|t| Rect::from_min_size(pos[&t.name], box_size(t))).collect();
        for (i, a) in rects.iter().enumerate() {
            for b in &rects[i + 1..] {
                assert!(!a.intersects(*b), "{a:?} overlaps {b:?}");
            }
        }
        // zooming keeps the point under the pointer
        let mut d = ErTab { pan: Vec2::new(10.0, 20.0), zoom: 1.0, ..Default::default() };
        let at = Vec2::new(110.0, 70.0);
        set_zoom(&mut d, 2.0, at);
        assert_eq!((at - d.pan) / d.zoom, Vec2::new(100.0, 50.0));
        set_zoom(&mut d, 99.0, at);
        assert_eq!(d.zoom, *ZOOM.end());
        // the connected tables come first
        assert_eq!(pos["d"], pos2(24.0, 24.0));
    }
}
