//! Changing the structure in the ER diagram. Changes are only collected here; "Generate SQL" opens their script in an SQL
//! editor, and once it was run and the tables are read again, the changes it made are forgotten.

use egui::{RichText, Stroke, Vec2};
use rbeaver_core::complete::{Catalog, CatalogTable};
use rbeaver_core::ddl::{self, Change, NewColumn};
use rbeaver_core::{Engine, ForeignKey};
use rbeaver_ui::fonts;
use rbeaver_ui::theme::Tokens;

use crate::dialogs::{hairline, header, modal_frame};
use crate::state::AppState;

/// "Create New Table", "… Column" and "… Foreign Key" of the diagram.
pub struct ErForm {
    /// The diagram.
    tab: u64,
    pub what: New,
    error: Option<String>,
}

pub enum New {
    Table { name: String, columns: Vec<NewColumn> },
    Column { table: String, column: NewColumn },
    Key { table: String, column: String, ref_table: String, ref_column: String },
}

/// The diagram's tables and relations with the pending changes, and the names of the tables they touch.
pub fn edited(
    mut tables: Vec<CatalogTable>,
    mut fks: Vec<ForeignKey>,
    edits: &[Change],
) -> (Vec<CatalogTable>, Vec<ForeignKey>, Vec<String>) {
    let shown = |c: &NewColumn| (c.name.clone(), format!("{}{}", c.type_name, if c.pk { " · PK" } else { "" }));
    for e in edits {
        match e {
            Change::CreateTable { table, columns } => {
                tables.push(CatalogTable { name: table.clone(), columns: columns.iter().map(shown).collect(), ..Default::default() });
            }
            Change::DropTable(table) => {
                tables.retain(|t| t.name != *table);
                fks.retain(|k| k.table != *table && k.ref_table != *table);
            }
            Change::AddColumn { table, column } => {
                tables.iter_mut().filter(|t| t.name == *table).for_each(|t| t.columns.push(shown(column)));
            }
            Change::DropColumn { table, column } => {
                tables.iter_mut().filter(|t| t.name == *table).for_each(|t| t.columns.retain(|c| c.0 != *column));
                fks.retain(|k| !(k.table == *table && k.columns.contains(column)));
            }
            Change::AddKey(k) => fks.push(k.clone()),
            Change::DropKey { table, name } => fks.retain(|k| !(k.table == *table && k.name == *name)),
        }
    }
    (tables, fks, edits.iter().map(|e| e.table().to_string()).collect())
}

/// Whether the database already looks the way `change` wants it, because its script was run.
fn satisfied(change: &Change, tables: &[CatalogTable], fks: &[ForeignKey]) -> bool {
    let find = |name: &str| tables.iter().find(|t| t.name == name);
    let has = |table: &str, column: &str| find(table).is_some_and(|t| t.columns.iter().any(|c| c.0 == column));
    match change {
        Change::CreateTable { table, .. } => find(table).is_some(),
        Change::DropTable(table) => find(table).is_none(),
        Change::AddColumn { table, column } => has(table, &column.name),
        Change::DropColumn { table, column } => !has(table, column),
        Change::AddKey(k) => fks.iter().any(|f| f.table == k.table && f.columns == k.columns && f.ref_table == k.ref_table),
        Change::DropKey { table, name } => !fks.iter().any(|f| f.table == *table && f.name == *name),
    }
}

/// The tables of the diagram as the database has them.
pub fn tables_of(s: &AppState, conn: &str, schema: &Option<String>) -> Vec<CatalogTable> {
    let all = Catalog::from_tree(s.tree_of(conn)).tables;
    all.into_iter().filter(|tb| !tb.is_view && (schema.is_none() || tb.schema == *schema)).collect()
}

/// The modal of [`ErForm`]. Returns false once it is closed.
pub fn show(ctx: &egui::Context, s: &mut AppState, f: &mut ErForm, t: &Tokens) -> bool {
    let Some(d) = s.diagrams.get(&f.tab) else { return false };
    let engine = s.engine_of(&d.conn);
    let place = s.connection(&d.conn).map(|c| c.name.clone()).unwrap_or_default();
    let relations = d.fks.as_ref().and_then(|k| k.as_ref().ok()).cloned().unwrap_or_default();
    let existing = tables_of(s, &d.conn, &d.schema);
    let (tables, keys, _) = edited(existing.clone(), relations, &d.edits);
    let columns_of = |name: &str| tables.iter().find(|x| x.name == name).map(|x| x.columns.clone()).unwrap_or_default();
    let (mut keep, mut go) = (true, false);
    let resp = egui::Modal::new(egui::Id::new("er-form")).frame(modal_frame(ctx, t)).show(ctx, |ui| {
        ui.set_width(600.0);
        let (title, about) = match &f.what {
            New::Table { .. } => ("Create New Table", place.clone()),
            New::Column { table, .. } => ("Create New Column", format!("{table} · {place}")),
            New::Key { table, .. } => ("Create New Foreign Key", format!("{table} · {place}")),
        };
        if header(ui, t, title, &about) {
            keep = false;
        }
        ui.add_space(12.0);
        let caption = |ui: &mut egui::Ui, text: &str| {
            ui.label(RichText::new(text).size(11.5).color(t.text_secondary));
        };
        match &mut f.what {
            New::Table { name, columns } => {
                caption(ui, "Table name");
                ui.add(egui::TextEdit::singleline(name).desired_width(260.0));
                ui.add_space(8.0);
                caption(ui, "Columns");
                let mut gone = None;
                egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    for (i, c) in columns.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            column_row(ui, engine, i, c);
                            if ui.button("Delete").clicked() {
                                gone = Some(i);
                            }
                        });
                    }
                });
                if let Some(i) = gone {
                    columns.remove(i);
                }
                if ui.button("Add column").clicked() {
                    columns.push(new_column(engine));
                }
            }
            New::Column { column, .. } => {
                ui.horizontal(|ui| column_row(ui, engine, 0, column));
            }
            New::Key { table, column, ref_table, ref_column } => {
                let pick = |ui: &mut egui::Ui, id: &str, now: &mut String, all: Vec<String>| {
                    let before = now.clone();
                    egui::ComboBox::from_id_salt(id).width(230.0).selected_text(now.as_str()).show_ui(ui, |ui| {
                        for name in all {
                            ui.selectable_value(now, name.clone(), name);
                        }
                    });
                    *now != before
                };
                let names = |cols: Vec<(String, String)>| cols.into_iter().map(|c| c.0).collect::<Vec<_>>();
                egui::Grid::new("er-key").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
                    caption(ui, "Column");
                    pick(ui, "er-key-column", column, names(columns_of(table)));
                    ui.end_row();
                    caption(ui, "Reference table");
                    if pick(ui, "er-key-table", ref_table, tables.iter().map(|x| x.name.clone()).collect()) {
                        *ref_column = key_column(&columns_of(ref_table));
                    }
                    ui.end_row();
                    caption(ui, "Reference column");
                    pick(ui, "er-key-ref", ref_column, names(columns_of(ref_table)));
                    ui.end_row();
                });
            }
        }
        if let Some(e) = &f.error {
            ui.add_space(6.0);
            ui.label(RichText::new(e).size(12.0).color(t.danger));
        }
        ui.add_space(12.0);
        hairline(ui, t.border);
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("The database changes only when you run the generated SQL.").size(11.5).color(t.text_muted));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let ok = egui::Button::new(RichText::new("OK").color(t.on_accent).font(fonts::semibold(12.5)))
                    .fill(t.accent)
                    .stroke(Stroke::NONE)
                    .min_size(Vec2::new(76.0, 28.0));
                go = ui.add(ok).clicked();
                if ui.add(egui::Button::new("Cancel").min_size(Vec2::new(76.0, 28.0))).clicked() {
                    keep = false;
                }
            });
        });
    });
    if go {
        // names that are still to be dropped count as taken: the script couldn't tell the two apart
        let taken: Vec<CatalogTable> = tables.iter().chain(&existing).cloned().collect();
        match f.what.change(&taken, &keys) {
            Ok(change) => {
                if let Some(d) = s.diagrams.get_mut(&f.tab) {
                    if let Change::CreateTable { table, .. } = &change {
                        d.pos.insert(table.clone(), d.new_at);
                    }
                    ddl::add(&mut d.edits, change);
                }
                keep = false;
            }
            Err(e) => f.error = Some(e),
        }
    }
    keep && !resp.should_close()
}

fn new_column(engine: Engine) -> NewColumn {
    NewColumn { type_name: ddl::common_types(engine)[0].into(), nullable: true, ..Default::default() }
}

/// The column other tables refer to: the primary key.
fn key_column(columns: &[(String, String)]) -> String {
    columns.iter().find(|c| c.1.contains("PK")).or(columns.first()).map(|c| c.0.clone()).unwrap_or_default()
}

/// Name, type (any can be typed, the usual ones picked), primary key and NOT NULL.
fn column_row(ui: &mut egui::Ui, engine: Engine, i: usize, c: &mut NewColumn) {
    ui.spacing_mut().item_spacing.x = 8.0;
    ui.add(egui::TextEdit::singleline(&mut c.name).hint_text("Column name").desired_width(150.0));
    ui.add(egui::TextEdit::singleline(&mut c.type_name).hint_text("Data type").font(fonts::mono(12.0)).desired_width(130.0));
    egui::ComboBox::from_id_salt(("er-type", i)).width(20.0).selected_text("").show_ui(ui, |ui| {
        for ty in ddl::common_types(engine) {
            if ui.selectable_label(c.type_name == *ty, *ty).clicked() {
                c.type_name = ty.to_string();
            }
        }
    });
    ui.checkbox(&mut c.pk, "Key");
    let mut not_null = !c.nullable || c.pk;
    if ui.add_enabled(!c.pk, egui::Checkbox::new(&mut not_null, "Not Null")).changed() {
        c.nullable = !not_null;
    }
}

impl New {
    fn change(&self, tables: &[CatalogTable], keys: &[ForeignKey]) -> Result<Change, String> {
        let clean = |c: &NewColumn| {
            let c = NewColumn { name: c.name.trim().into(), type_name: c.type_name.trim().into(), ..c.clone() };
            if c.name.is_empty() || c.type_name.is_empty() { Err("Every column needs a name and a type.".to_string()) } else { Ok(c) }
        };
        let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
        match self {
            New::Table { name, columns } => {
                let name = name.trim();
                if name.is_empty() {
                    return Err("Enter a table name.".into());
                }
                if tables.iter().any(|x| same(&x.name, name)) {
                    return Err(format!("There is already a table named {name}."));
                }
                let columns = columns.iter().map(clean).collect::<Result<Vec<_>, _>>()?;
                if columns.is_empty() {
                    return Err("Add at least one column.".into());
                }
                for (i, c) in columns.iter().enumerate() {
                    if columns[..i].iter().any(|o| same(&o.name, &c.name)) {
                        return Err(format!("There are two columns named {}.", c.name));
                    }
                }
                Ok(Change::CreateTable { table: name.into(), columns })
            }
            New::Column { table, column } => {
                let column = clean(column)?;
                if tables.iter().any(|x| x.name == *table && x.columns.iter().any(|c| same(&c.0, &column.name))) {
                    return Err(format!("{table} already has a column named {}.", column.name));
                }
                Ok(Change::AddColumn { table: table.clone(), column })
            }
            New::Key { table, column, ref_table, ref_column } => {
                if [column, ref_table, ref_column].iter().any(|x| x.is_empty()) {
                    return Err("Choose the column and what it refers to.".into());
                }
                let name = format!("fk_{table}_{column}");
                if keys.iter().any(|k| k.table == *table && (k.name == name || k.columns == [column.clone()])) {
                    return Err(format!("{column} already has a foreign key."));
                }
                Ok(Change::AddKey(ForeignKey {
                    name,
                    table: table.clone(),
                    columns: vec![column.clone()],
                    ref_table: ref_table.clone(),
                    ref_columns: vec![ref_column.clone()],
                }))
            }
        }
    }
}

impl ErForm {
    pub fn table(tab: u64, engine: Engine) -> Self {
        let id = NewColumn { name: "id".into(), type_name: ddl::common_types(engine)[0].into(), nullable: false, pk: true };
        ErForm { tab, what: New::Table { name: String::new(), columns: vec![id] }, error: None }
    }

    pub fn column(tab: u64, engine: Engine, table: &str) -> Self {
        ErForm { tab, what: New::Column { table: table.into(), column: new_column(engine) }, error: None }
    }

    pub fn key(tab: u64, table: &str) -> Self {
        let what = New::Key { table: table.into(), column: String::new(), ref_table: String::new(), ref_column: String::new() };
        ErForm { tab, what, error: None }
    }
}

pub fn is_new(edits: &[Change], name: &str) -> bool {
    edits.iter().any(|c| matches!(c, Change::CreateTable { table, .. } if table == name))
}

/// Forget the changes that are in the database by now.
pub fn forget_done(s: &mut AppState, tab: u64) {
    let Some(d) = s.diagrams.get(&tab) else { return };
    let Some(Ok(fks)) = &d.fks else { return };
    if d.edits.is_empty() {
        return;
    }
    let tables = tables_of(s, &d.conn, &d.schema);
    let left: Vec<Change> = d.edits.iter().filter(|e| !satisfied(e, &tables, fks)).cloned().collect();
    if let Some(d) = s.diagrams.get_mut(&tab) {
        d.edits = left;
    }
}

/// The part of a table's context menu that changes it.
pub fn table_menu(
    ui: &mut egui::Ui,
    tab: u64,
    engine: Engine,
    tb: &CatalogTable,
    fks: &[ForeignKey],
    edits: &mut Vec<Change>,
    form: &mut Option<ErForm>,
) {
    let table = tb.name.clone();
    if ui.button("Create New Column").clicked() {
        *form = Some(ErForm::column(tab, engine, &table));
        ui.close();
    }
    let can_have_key = ddl::has_foreign_keys(engine) && (is_new(edits, &table) || !ddl::keys_with_table(engine));
    if ui.add_enabled(can_have_key, egui::Button::new("Create New Foreign Key")).clicked() {
        *form = Some(ErForm::key(tab, &table));
        ui.close();
    }
    ui.separator();
    ui.add_enabled_ui(tb.columns.len() > 1, |ui| {
        ui.menu_button("Delete Column", |ui| {
            for (column, _) in &tb.columns {
                if ui.button(column).clicked() {
                    ddl::add(edits, Change::DropColumn { table: table.clone(), column: column.clone() });
                    ui.close();
                }
            }
        });
    });
    let new = is_new(edits, &table);
    let keys: Vec<&ForeignKey> =
        fks.iter().filter(|k| k.table == table && !k.name.is_empty() && (new || !ddl::keys_with_table(engine))).collect();
    ui.add_enabled_ui(!keys.is_empty(), |ui| {
        ui.menu_button("Delete Foreign Key", |ui| {
            for k in keys {
                if ui.button(format!("{} → {}", k.columns.join(", "), k.ref_table)).clicked() {
                    ddl::add(edits, Change::DropKey { table: table.clone(), name: k.name.clone() });
                    ui.close();
                }
            }
        });
    });
    if ui.button("Delete Table").clicked() {
        ddl::add(edits, Change::DropTable(table.clone()));
        ui.close();
    }
}
