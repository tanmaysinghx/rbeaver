//! ER diagram tab: one box per table, a line per foreign key.
//! Drag a table to move it, drag the background to pan, click to highlight relations, right-click to change the structure
//! (see `er_edit`: changes become a script, they are never run from here).

use std::collections::HashMap;

use egui::{Align2, Color32, Pos2, Rect, RichText, Sense, Stroke, Vec2, pos2};
use rbeaver_core::ForeignKey;
use rbeaver_core::complete::CatalogTable;
use rbeaver_core::ddl;
use rbeaver_ui::icons::{self, Icon};
use rbeaver_ui::{Tokens, fonts, theme};

use crate::dialogs::Dialog;
use crate::er_edit::{self, ErForm};
use crate::state::{Action, AppState};

const BOX_W: f32 = 230.0;
const HEAD_H: f32 = 28.0;
const ROW_H: f32 = 20.0;
const MAX_ROWS: usize = 12;
const GAP: Vec2 = Vec2::new(70.0, 44.0);

fn box_height(t: &CatalogTable) -> f32 {
    let rows = t.columns.len().min(MAX_ROWS) + usize::from(t.columns.len() > MAX_ROWS);
    HEAD_H + rows as f32 * ROW_H + 6.0
}

/// Y offset of a column inside its table box (hidden columns point at the "… more" row).
fn column_y(t: &CatalogTable, column: &str) -> f32 {
    let i = t.columns.iter().position(|c| c.0.eq_ignore_ascii_case(column)).unwrap_or(0).min(MAX_ROWS);
    HEAD_H + i as f32 * ROW_H + ROW_H / 2.0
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
            x += BOX_W + GAP.x;
            tallest = tallest.max(box_height(t));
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

    // toolbar
    let mut relayout = false;
    egui::Frame::new().fill(t.panel).inner_margin(egui::Margin::symmetric(12, 6)).show(ui, |ui| {
        ui.horizontal(|ui| {
            icons::icon(ui, Icon::Diagram, t.icon_index, 16.0);
            let title = match &schema {
                Some(sch) => format!("{conn_name} · {sch}"),
                None => conn_name.clone(),
            };
            ui.label(RichText::new(title).font(fonts::semibold(13.0)));
            ui.label(RichText::new(format!("{} tables · {} relations", tables.len(), fks.len())).size(11.5).color(t.text_muted));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !d.edits.is_empty() {
                    let label = RichText::new("Generate SQL").color(t.on_accent);
                    if ui.add(egui::Button::new(label).fill(t.accent).stroke(Stroke::NONE)).clicked() {
                        let title = format!("Changes to {}", schema.as_deref().unwrap_or(&conn_name));
                        script = Some(ddl::script(&d.edits, engine, schema.as_deref(), &title));
                    }
                    if ui.button("Revert").clicked() {
                        d.edits.clear();
                    }
                    let n = d.edits.len();
                    ui.label(RichText::new(if n == 1 { "1 change".into() } else { format!("{n} changes") }).size(12.0));
                }
                if ui.button("Auto layout").clicked() {
                    relayout = true;
                }
                if d.edits.is_empty() {
                    let hint = "Drag tables · drag background to pan · double-click opens the table";
                    ui.label(RichText::new(hint).size(11.5).color(t.text_muted));
                }
            });
        });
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

    let (canvas, bg) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    let p = ui.painter_at(canvas);
    p.rect_filled(canvas, 0.0, t.editor_bg);
    // dotted grid, like the design canvas
    let step = 24.0;
    let off = Vec2::new(d.pan.x.rem_euclid(step), d.pan.y.rem_euclid(step));
    let mut gx = canvas.left() + off.x;
    while gx < canvas.right() {
        let mut gy = canvas.top() + off.y;
        while gy < canvas.bottom() {
            p.circle_filled(pos2(gx, gy), 0.8, t.grid_line);
            gy += step;
        }
        gx += step;
    }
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
        d.new_at = at - origin;
    }
    bg.context_menu(|ui| {
        if ui.add_enabled(can_edit, egui::Button::new("Create New Table")).clicked() {
            form = Some(ErForm::table(id, engine));
            ui.close();
        }
    });
    let rect_of = |d_pos: &HashMap<String, Pos2>, tb: &CatalogTable| -> Rect {
        let at = d_pos.get(&tb.name).copied().unwrap_or(pos2(24.0, 24.0));
        Rect::from_min_size(at + origin, Vec2::new(BOX_W, box_height(tb)))
    };

    // relations (under the boxes)
    for fk in &fks {
        let (Some(from), Some(to)) = (tables.iter().find(|x| x.name == fk.table), tables.iter().find(|x| x.name == fk.ref_table)) else {
            continue;
        };
        let (ra, rb) = (rect_of(&d.pos, from), rect_of(&d.pos, to));
        let ya = ra.top() + column_y(from, fk.columns.first().map(String::as_str).unwrap_or(""));
        let yb = rb.top() + column_y(to, fk.ref_columns.first().map(String::as_str).unwrap_or(""));
        // leave from the sides facing each other; stacked tables (and self references) loop out on the right
        let stacked = (ra.center().x - rb.center().x).abs() < BOX_W * 0.75;
        let (xa, xb, da, db) = if stacked {
            (ra.right(), rb.right(), 1.0, 1.0)
        } else if ra.center().x < rb.center().x {
            (ra.right(), rb.left(), 1.0, -1.0)
        } else {
            (ra.left(), rb.right(), -1.0, 1.0)
        };
        let (a, b) = (pos2(xa, ya), pos2(xb, yb));
        let bend = if stacked { ((yb - ya).abs() * 0.35).clamp(28.0, 70.0) } else { ((xb - xa).abs() * 0.5).clamp(30.0, 120.0) };
        let active = d.selected.as_deref().is_some_and(|sel| sel == fk.table || sel == fk.ref_table);
        let stroke = if active { Stroke::new(1.8, t.focus) } else { Stroke::new(1.2, t.text_muted) };
        let curve = [a, a + Vec2::new(bend * da, 0.0), b + Vec2::new(bend * db, 0.0), b];
        p.add(egui::epaint::CubicBezierShape::from_points_stroke(curve, false, Color32::TRANSPARENT, stroke));
        // crow's foot on the many side, bar on the one side
        p.line_segment([a + Vec2::new(8.0 * da, 0.0), a + Vec2::new(0.0, -5.0)], stroke);
        p.line_segment([a + Vec2::new(8.0 * da, 0.0), a + Vec2::new(0.0, 5.0)], stroke);
        p.line_segment([b + Vec2::new(6.0 * db, -5.0), b + Vec2::new(6.0 * db, 5.0)], stroke);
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
            *at += resp.drag_delta();
        }
        if resp.clicked() || resp.drag_started() {
            d.selected = Some(tb.name.clone());
        }
        if resp.double_clicked() {
            open_table = Some(tb.name.clone());
        }
        resp.context_menu(|ui| {
            if ui.add_enabled(!er_edit::is_new(&d.edits, &tb.name), egui::Button::new("Open table")).clicked() {
                open_table = Some(tb.name.clone());
                ui.close();
            }
            ui.separator();
            ui.add_enabled_ui(can_edit, |ui| er_edit::table_menu(ui, id, engine, tb, &fks, &mut d.edits, &mut form));
        });
        let selected = d.selected.as_deref() == Some(tb.name.as_str());
        draw_table(&p, t, rect, tb, selected, touched.contains(&tb.name), &fks);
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

fn draw_table(p: &egui::Painter, t: &Tokens, rect: Rect, tb: &CatalogTable, selected: bool, changed: bool, fks: &[ForeignKey]) {
    let r = f32::from(t.radius);
    let border = if selected { Stroke::new(1.5, t.focus) } else { Stroke::new(1.0, t.border) };
    p.rect(rect, r, t.panel, border, egui::StrokeKind::Inside);
    let head = Rect::from_min_size(rect.min, Vec2::new(rect.width(), HEAD_H));
    p.rect_filled(head.shrink(1.0), r, if changed { t.pending } else { t.grid_header });
    icons::paint(p, Rect::from_min_size(head.min + Vec2::new(8.0, 6.0), Vec2::splat(16.0)), Icon::Table, t.icon_table);
    p.text(head.min + Vec2::new(30.0, HEAD_H / 2.0), Align2::LEFT_CENTER, &tb.name, fonts::semibold(12.5), t.text);
    p.hline(rect.x_range(), head.bottom(), Stroke::new(1.0, t.border));
    for (i, (name, ty)) in tb.columns.iter().take(MAX_ROWS).enumerate() {
        let y = head.bottom() + i as f32 * ROW_H + ROW_H / 2.0;
        let pk = ty.contains("PK");
        let fk = fks.iter().any(|f| f.table == tb.name && f.columns.iter().any(|c| c == name));
        let (ic, color) = if pk {
            (Icon::Key, t.accent)
        } else if fk {
            (Icon::Key, t.icon_index)
        } else {
            (Icon::Column, t.text_muted)
        };
        icons::paint(p, Rect::from_center_size(pos2(rect.left() + 15.0, y), Vec2::splat(12.0)), ic, color);
        let font = if pk { fonts::semibold(11.5) } else { fonts::mono(11.5) };
        p.text(pos2(rect.left() + 28.0, y), Align2::LEFT_CENTER, name, font, t.text);
        let short: String = ty.split(" · ").next().unwrap_or("").chars().take(14).collect();
        p.text(pos2(rect.right() - 8.0, y), Align2::RIGHT_CENTER, short.to_lowercase(), fonts::mono(10.5), t.text_muted);
    }
    if tb.columns.len() > MAX_ROWS {
        let y = head.bottom() + MAX_ROWS as f32 * ROW_H + ROW_H / 2.0;
        p.text(
            pos2(rect.left() + 28.0, y),
            Align2::LEFT_CENTER,
            format!("… {} more", tb.columns.len() - MAX_ROWS),
            egui::FontId::proportional(11.0),
            t.text_muted,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_places_every_table_without_overlap() {
        let tables: Vec<CatalogTable> = ["a", "b", "c", "d", "e"]
            .iter()
            .map(|n| CatalogTable { name: n.to_string(), columns: vec![("id".into(), "int".into()); 3], ..Default::default() })
            .collect();
        let fks = vec![ForeignKey { table: "e".into(), ref_table: "d".into(), ..Default::default() }];
        let pos = auto_layout(&tables, &fks);
        assert_eq!(pos.len(), 5);
        let rects: Vec<Rect> = tables.iter().map(|t| Rect::from_min_size(pos[&t.name], Vec2::new(BOX_W, box_height(t)))).collect();
        for (i, a) in rects.iter().enumerate() {
            for b in &rects[i + 1..] {
                assert!(!a.intersects(*b), "{a:?} overlaps {b:?}");
            }
        }
        // the connected tables come first
        assert_eq!(pos["d"], pos2(24.0, 24.0));
    }
}
