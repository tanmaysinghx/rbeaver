//! "Compare schemas" and "Compare data": pick two places, see what differs, open the SQL that would make the target like
//! the source. The script is only opened in an editor; running it is up to the user.

use egui::{Align, Layout, RichText, ScrollArea, Vec2};
use rbeaver_core::compare::{self, Change, DataDiff, Side};
use rbeaver_core::driver::TableInfo;
use rbeaver_core::edit::{TableSource, find_table};
use rbeaver_core::{Engine, ObjectKind, ObjectNode, QueryResult, mask};
use rbeaver_ui::fonts;
use rbeaver_ui::theme::Tokens;

use crate::dialogs::{Dialog, hairline, header, modal_frame};
use crate::state::{Action, AppState};
use crate::worker::Request;

/// Rows read from each table; more would also make a script nobody can review.
pub const MAX_ROWS: usize = 20_000;

/// A schema, or a table in it.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Place {
    pub conn: String,
    pub schema: Option<String>,
    pub table: String,
}

/// What a connection reads for one side.
pub enum What {
    Schema { schema: Option<String>, tables: Vec<String> },
    Rows(String),
}

pub enum Got {
    Schema(Vec<(String, TableInfo)>),
    Rows(QueryResult),
}

pub enum Outcome {
    /// Every change, and whether it goes into the script.
    Schema(Vec<(bool, Change)>),
    Data {
        diff: DataDiff,
        /// Sensitive columns that weren't compared, because the script would show their values.
        hidden: Vec<String>,
        delete: bool,
    },
}

#[derive(Default)]
pub struct CompareForm {
    /// Rows of two tables instead of two schemas.
    pub data: bool,
    /// Source and target.
    pub sides: [Place; 2],
    /// Answers to an earlier question are ignored.
    id: u64,
    pub running: bool,
    got: [Option<Got>; 2],
    pub outcome: Option<Result<Outcome, String>>,
}

impl CompareForm {
    /// `from` is where the menu was opened; the other side starts at the same place.
    pub fn new(data: bool, from: Place) -> Self {
        Self { data, sides: [from.clone(), from], ..Default::default() }
    }
}

/// The schemas of a connection that hold tables, with those tables. Engines without schemas have one, `None`.
fn schemas(tree: &[ObjectNode]) -> Vec<(Option<String>, Vec<String>)> {
    fn walk(nodes: &[ObjectNode], at: usize, out: &mut Vec<(Option<String>, Vec<String>)>) {
        for n in nodes {
            match n.kind {
                ObjectKind::Table => out[at].1.push(n.name.clone()),
                ObjectKind::Schema => {
                    out.push((Some(n.name.clone()), Vec::new()));
                    let at = out.len() - 1;
                    walk(n.children.as_deref().unwrap_or_default(), at, out);
                }
                ObjectKind::Database | ObjectKind::Folder => walk(n.children.as_deref().unwrap_or_default(), at, out),
                _ => {}
            }
        }
    }
    let mut out = vec![(None, Vec::new())];
    walk(tree, 0, &mut out);
    if out.len() > 1 && out[0].1.is_empty() {
        out.remove(0);
    }
    out
}

fn family(e: Engine) -> Engine {
    if e == Engine::MariaDb { Engine::MySql } else { e }
}

fn qualified(p: &Place, engine: Engine) -> String {
    TableSource { schema: p.schema.clone(), table: p.table.clone(), alias: None, pk: Vec::new() }.qualified(engine)
}

fn label(s: &AppState, p: &Place) -> String {
    let conn = s.connection(&p.conn).map(|c| c.name.clone()).unwrap_or_default();
    [Some(conn), p.schema.clone(), Some(p.table.clone()).filter(|t| !t.is_empty())].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// Ask both connections for their side.
pub fn start(s: &mut AppState, f: &mut CompareForm) {
    f.got = [None, None];
    f.outcome = None;
    let fail = |f: &mut CompareForm, m: &str| f.outcome = Some(Err(m.into()));
    if f.sides[0] == f.sides[1] {
        return fail(f, "Choose two different places.");
    }
    let engines: Vec<Engine> = f.sides.iter().filter_map(|p| s.connection(&p.conn)).map(|c| family(c.engine)).collect();
    if engines.len() != 2 || f.sides.iter().any(|p| !s.is_connected(&p.conn)) {
        return fail(f, "Connect both sides first.");
    }
    if engines[0] != engines[1] {
        return fail(f, "Both sides must be the same kind of database.");
    }
    s.next_id += 1;
    f.id = s.next_id;
    f.running = true;
    for (side, p) in f.sides.iter().enumerate() {
        let what = if f.data {
            What::Rows(format!("SELECT * FROM {}", qualified(p, engines[side])))
        } else {
            let tables = schemas(s.tree_of(&p.conn)).into_iter().find(|(n, _)| *n == p.schema).map(|(_, t)| t).unwrap_or_default();
            What::Schema { schema: p.schema.clone(), tables }
        };
        if let Some(session) = s.sessions.get(&p.conn) {
            session.send(Request::Compare { id: f.id, side, what });
        }
    }
}

/// One side has arrived; with the second one the result is worked out.
pub fn received(s: &mut AppState, id: u64, side: usize, result: Result<Got, String>) {
    let Some(Dialog::Compare(mut f)) = s.dialog.take() else { return };
    if f.id == id && f.running {
        match result {
            Ok(g) => f.got[side] = Some(g),
            Err(e) => {
                f.running = false;
                f.outcome = Some(Err(format!("{}: {e}", label(s, &f.sides[side]))));
            }
        }
        if let [Some(_), Some(_)] = f.got {
            f.running = false;
            f.outcome = Some(finish(s, &mut f));
        }
    }
    s.dialog = Some(Dialog::Compare(f));
}

fn finish(s: &AppState, f: &mut CompareForm) -> Result<Outcome, String> {
    let target = s.connection(&f.sides[1].conn).ok_or("The target connection was deleted.")?;
    match (f.got[0].take(), f.got[1].take()) {
        (Some(Got::Schema(a)), Some(Got::Schema(b))) => {
            let (a, b) =
                (Side { schema: f.sides[0].schema.as_deref(), tables: &a }, Side { schema: f.sides[1].schema.as_deref(), tables: &b });
            let changes = compare::schemas(&a, &b, target.engine);
            // what throws data away is left out until it is ticked
            Ok(Outcome::Schema(changes.into_iter().map(|c| (!c.destroys, c)).collect()))
        }
        (Some(Got::Rows(mut a)), Some(Got::Rows(b))) => {
            let place = &f.sides[0];
            let node = find_table(s.tree_of(&place.conn), place.schema.as_deref(), &place.table);
            let columns = node.and_then(|n| n.children.as_ref()).into_iter().flatten();
            let key: Vec<String> = columns.filter(|c| c.meta.contains("PK")).map(|c| c.name.clone()).collect();
            let mode = s.settings.mask_sensitive;
            let mask = f.sides.iter().filter_map(|p| s.connection(&p.conn)).any(|c| mode.applies_to(c.conn_type));
            let hide = if mask { mask::sensitive_columns(&a) } else { Vec::new() };
            let hidden: Vec<String> = a.columns.iter().zip(&hide).filter(|(_, h)| **h).map(|(c, _)| c.name.clone()).collect();
            if !hidden.is_empty() {
                let keep = |i: &mut usize| {
                    *i += 1;
                    !hide[*i - 1]
                };
                let mut i = 0;
                a.columns.retain(|_| keep(&mut i));
                for r in &mut a.rows {
                    let mut i = 0;
                    r.retain(|_| keep(&mut i));
                }
            }
            let diff = compare::rows(&a, &b, &key, &qualified(&f.sides[1], target.engine), target.engine)?;
            Ok(Outcome::Data { diff, hidden, delete: false })
        }
        _ => Err("The two sides don't match.".into()),
    }
}

/// The script for what is ticked, or `None` when that is nothing.
pub fn script(s: &AppState, f: &CompareForm) -> Option<String> {
    let title = format!("Makes {} like {}", label(s, &f.sides[1]), label(s, &f.sides[0]));
    match f.outcome.as_ref()?.as_ref().ok()? {
        Outcome::Schema(changes) => {
            let mut chosen = changes.iter().filter(|c| c.0).map(|c| &c.1).peekable();
            chosen.peek()?;
            Some(compare::script(chosen, &title))
        }
        Outcome::Data { diff, delete, .. } => {
            // the deletes come first
            let sql = &diff.sql[if *delete { 0 } else { diff.removed }..];
            let engine = s.connection(&f.sides[1].conn)?.engine;
            // Oracle opens a transaction by itself, ClickHouse has none
            let wrap = !matches!(engine, Engine::Oracle | Engine::ClickHouse);
            let begin = if engine == Engine::SqlServer { "BEGIN TRANSACTION;\n" } else { "BEGIN;\n" };
            let (begin, end) = if wrap { (begin, "COMMIT;\n") } else { ("", "") };
            let title = title.replace(['\n', '\r'], " ");
            (!sql.is_empty()).then(|| format!("-- {title}\n-- Review before running.\n{begin}{};\n{end}", sql.join(";\n")))
        }
    }
}

fn combo(ui: &mut egui::Ui, id: (&str, usize), width: f32, now: &str, all: &[(String, String)]) -> Option<String> {
    let mut picked = None;
    let shown = all.iter().find(|a| a.0 == now).map_or("", |a| &a.1);
    egui::ComboBox::from_id_salt(id).width(width).selected_text(shown).show_ui(ui, |ui| {
        for (key, name) in all {
            if ui.selectable_label(key == now, name).clicked() && key != now {
                picked = Some(key.clone());
            }
        }
    });
    picked
}

/// Connection, schema and table of one side. Returns whether another one was chosen.
fn picker(ui: &mut egui::Ui, s: &AppState, t: &Tokens, i: usize, p: &mut Place, data: bool) -> bool {
    let before = p.clone();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let name = if i == 0 { "Source" } else { "Target" };
        ui.allocate_ui_with_layout(Vec2::new(52.0, 24.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_width(52.0);
            ui.label(RichText::new(name).size(12.0).color(t.text_secondary));
        });
        let open: Vec<_> = s.connections.iter().filter(|c| s.is_connected(&c.id)).map(|c| (c.id.clone(), c.name.clone())).collect();
        if let Some(c) = combo(ui, ("compare-conn", i), 170.0, &p.conn, &open) {
            let first = schemas(s.tree_of(&c)).into_iter().next().unwrap_or_default();
            // the same table on the other connection, if it has one
            let table = first.1.iter().find(|n| **n == p.table).cloned().unwrap_or_default();
            *p = Place { conn: c, schema: first.0, table };
        }
        let all = schemas(s.tree_of(&p.conn));
        if all.iter().any(|a| a.0.is_some()) {
            let names: Vec<_> = all.iter().filter_map(|a| a.0.clone()).map(|n| (n.clone(), n)).collect();
            if let Some(n) = combo(ui, ("compare-schema", i), 130.0, p.schema.as_deref().unwrap_or_default(), &names) {
                p.schema = Some(n);
            }
        }
        if data {
            let tables = all.into_iter().find(|a| a.0 == p.schema).map(|a| a.1).unwrap_or_default();
            let names: Vec<_> = tables.into_iter().map(|n| (n.clone(), n)).collect();
            if let Some(n) = combo(ui, ("compare-table", i), 150.0, &p.table, &names) {
                p.table = n;
            }
        }
    });
    *p != before
}

/// Returns whether the dialog stays open.
pub fn show(ctx: &egui::Context, s: &mut AppState, f: &mut CompareForm, t: &Tokens) -> bool {
    let (mut keep, mut go, mut open) = (true, false, None);
    let resp = egui::Modal::new(egui::Id::new("compare")).frame(modal_frame(ctx, t)).show(ctx, |ui| {
        ui.set_width(620.0);
        let title = if f.data { "Compare data" } else { "Compare schemas" };
        if header(ui, t, title, "What has to change in the target to make it like the source") {
            keep = false;
        }
        ui.add_space(12.0);
        for i in 0..2 {
            if picker(ui, s, t, i, &mut f.sides[i], f.data) {
                f.outcome = None;
                f.running = false;
            }
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let ready = !f.running && (!f.data || f.sides.iter().all(|p| !p.table.is_empty()));
            go = ui.add_enabled(ready, egui::Button::new("Compare").min_size(Vec2::new(84.0, 28.0))).clicked();
            if f.running {
                ui.spinner();
            }
        });
        ui.add_space(8.0);
        match &mut f.outcome {
            Some(Err(e)) => {
                ui.label(RichText::new(e.as_str()).color(t.danger));
            }
            Some(Ok(Outcome::Schema(changes))) if changes.is_empty() => {
                ui.label("No differences in tables, columns, indexes and foreign keys.");
            }
            Some(Ok(Outcome::Schema(changes))) => {
                ScrollArea::vertical().max_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
                    let mut table = "";
                    for (on, c) in changes.iter_mut() {
                        if c.table != table {
                            table = &c.table;
                            ui.label(RichText::new(table).font(fonts::semibold(12.5)).color(t.text));
                        }
                        let color = if c.risky { t.danger } else { t.text };
                        let tick = egui::Checkbox::new(on, RichText::new(&c.what).size(12.5).color(color));
                        ui.add_enabled(!c.sql.is_empty(), tick);
                    }
                });
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Red: can lose data, or fail because of existing rows. Checks, triggers and views aren't compared.")
                        .size(11.5)
                        .color(t.text_muted),
                );
            }
            Some(Ok(Outcome::Data { diff, hidden, delete })) => {
                ui.label(format!(
                    "{} to add, {} to change, {} only in the target, {} equal.",
                    diff.added, diff.changed, diff.removed, diff.same
                ));
                if diff.removed > 0 {
                    ui.checkbox(delete, "Delete the rows that are only in the target");
                }
                if !hidden.is_empty() {
                    let note = format!("Not compared, because sensitive columns are hidden: {}", hidden.join(", "));
                    ui.label(RichText::new(note).size(11.5).color(t.text_muted));
                }
            }
            None => {}
        }
        ui.add_space(12.0);
        hairline(ui, t.border);
        ui.add_space(12.0);
        // the row keeps its own height when the dialog gets shorter
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let sql = if f.running { None } else { script(s, f) };
                let ok = egui::Button::new(RichText::new("Open script").color(t.on_accent).font(fonts::semibold(12.5)))
                    .fill(t.accent)
                    .stroke(egui::Stroke::NONE)
                    .min_size(Vec2::new(92.0, 28.0));
                if ui.add_enabled(sql.is_some(), ok).clicked() {
                    open = sql;
                }
                if ui.add(egui::Button::new("Cancel").min_size(Vec2::new(76.0, 28.0))).clicked() {
                    keep = false;
                }
            });
        });
    });
    if go {
        start(s, f);
    }
    if let Some(sql) = open {
        let title = if f.data { "Compare data" } else { "Compare schemas" };
        s.actions.push(Action::OpenEditor { conn: Some(f.sides[1].conn.clone()), title: title.into(), sql, run: false });
        keep = false;
    }
    keep && !resp.should_close()
}
