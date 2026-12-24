//! "Generate mock data": the dialog, and the part that reads the table and adds the rows on the connection's thread.

use egui::{Align, Layout, RichText, Vec2};
use rbeaver_core::driver::TableInfo;
use rbeaver_core::edit::TableSource;
use rbeaver_core::{Driver, Engine, Value, testdata};
use rbeaver_ui::fonts;
use rbeaver_ui::theme::Tokens;

use crate::dialogs::{hairline, header, modal_frame};
use crate::state::AppState;
use crate::worker::Request;

/// More would keep the connection busy for minutes.
pub const MAX_ROWS: usize = 100_000;
/// How many rows of a referenced table new rows may point to.
const PARENTS: usize = 1000;

pub struct MockForm {
    pub conn: String,
    pub schema: Option<String>,
    pub table: String,
    pub rows: usize,
}

/// "customers.id, orders.id": quoted `names` for a SELECT.
fn list(names: &[String], engine: Engine) -> String {
    names.iter().map(|n| engine.quote_ident(n)).collect::<Vec<_>>().join(", ")
}

fn number(v: &Value) -> i64 {
    match v {
        Value::Int(i) => *i,
        Value::Float(f) => *f as i64,
        Value::Text(t) => t.trim().parse::<f64>().map_or(0, |f| f as i64),
        _ => 0,
    }
}

/// Statements that add `rows` made-up rows to a table.
pub fn statements(
    driver: &mut dyn Driver,
    engine: Engine,
    schema: Option<&str>,
    table: &str,
    rows: usize,
    seed: u64,
) -> Result<(usize, Vec<String>), String> {
    let name =
        |table: &str| TableSource { schema: schema.map(String::from), table: table.into(), alias: None, pk: Vec::new() }.qualified(engine);
    let mut info: TableInfo = driver.table_info(schema, table).map_err(|e| e.to_string())?;
    let mut parents: testdata::Parents = Vec::new();
    for key in &mut info.foreign_keys {
        // SQLite's `REFERENCES customers` names no column and means the primary key
        if key.ref_columns.iter().any(String::is_empty) {
            let parent = driver.table_info(schema, &key.ref_table).map_err(|e| e.to_string())?;
            key.ref_columns = parent.columns.into_iter().filter(|c| c.pk).map(|c| c.name).collect();
        }
        let sql = format!("SELECT {} FROM {}", list(&key.ref_columns, engine), name(&key.ref_table));
        let mut known = driver.execute(&sql, PARENTS).map_err(|e| format!("{e}\n{sql}"))?.rows;
        known.retain(|r| !r.iter().any(Value::is_null));
        parents.push(known);
    }
    // new numbers start above everything in the table
    let unique = |c: &str| info.indexes.iter().any(|i| (i.unique || i.primary) && i.columns.iter().any(|n| n == c));
    let whole = |t: &str| {
        let t = t.to_ascii_lowercase();
        (t.contains("int") || t.contains("serial") || t.starts_with("number")) && !t.contains("interval") && !t.contains("point")
    };
    let mut wanted = vec!["count(*)".to_string()];
    for c in info.columns.iter().filter(|c| whole(&c.type_name) && (c.pk || unique(&c.name))) {
        wanted.push(format!("max({})", engine.quote_ident(&c.name)));
    }
    let sql = format!("SELECT {} FROM {}", wanted.join(", "), name(table));
    let highest = driver.execute(&sql, 1).map_err(|e| format!("{e}\n{sql}"))?;
    let start = highest.rows.iter().flatten().map(number).max().unwrap_or(0).max(0) + 1;
    let (columns, made) = testdata::generate(&info, engine, &parents, start, rows, seed)?;
    if made.is_empty() {
        return Err("Every possible combination of its keys is already in the table.".into());
    }
    Ok((made.len(), testdata::inserts(&name(table), engine, &columns, &made)))
}

/// Returns whether the dialog stays open.
pub fn show(ctx: &egui::Context, s: &mut AppState, f: &mut MockForm, t: &Tokens) -> bool {
    let (mut keep, mut go) = (true, false);
    let resp = egui::Modal::new(egui::Id::new("mock-data")).frame(modal_frame(ctx, t)).show(ctx, |ui| {
        ui.set_width(480.0);
        let place = s.connection(&f.conn).map(|c| c.name.clone()).unwrap_or_default();
        if header(ui, t, "Generate mock data", &format!("{} · {place}", f.table)) {
            keep = false;
        }
        ui.add_space(12.0);
        ui.label(RichText::new("Number of rows").size(11.5).color(t.text_secondary));
        ui.add(egui::DragValue::new(&mut f.rows).range(1..=MAX_ROWS).speed(10.0));
        ui.add_space(8.0);
        ui.label(
            RichText::new(
                "Adds made-up rows that suit the column names and types. Foreign keys point to rows that exist. \
                 Either every row is added or none.",
            )
            .size(12.0)
            .color(t.text_secondary),
        );
        ui.add_space(12.0);
        hairline(ui, t.border);
        ui.add_space(12.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let ok = egui::Button::new(RichText::new("Generate").color(t.on_accent).font(fonts::semibold(12.5)))
                .fill(t.accent)
                .stroke(egui::Stroke::NONE)
                .min_size(Vec2::new(80.0, 28.0));
            go = ui.add(ok).clicked();
            if ui.add(egui::Button::new("Cancel").min_size(Vec2::new(76.0, 28.0))).clicked() {
                keep = false;
            }
        });
    });
    if go {
        keep = false;
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
        if let Some(session) = s.sessions.get(&f.conn) {
            session.send(Request::MockData { schema: f.schema.clone(), table: f.table.clone(), rows: f.rows, seed });
            s.toast = Some((format!("Adding rows to {}…", f.table), true));
        } else {
            s.toast = Some(("Connect first.".into(), false));
        }
    }
    keep && !resp.should_close()
}
