//! Table editor, laid out like DBeaver's: Properties (a list of sections at the left), Data and Diagram. New and deleted
//! columns and keys are collected with those of the schema's diagram; "Save" opens their script, it doesn't run it.

use egui::{Align, Layout, Margin, Rect, RichText, Sense, Stroke, Vec2, pos2};
use egui_extras::{Column, TableBuilder};
use rbeaver_core::ddl::{self, Change};
use rbeaver_core::{ForeignKey, TableInfo};
use rbeaver_ui::icons::{self, Icon};
use rbeaver_ui::{Tokens, fonts, grid, highlight, theme, widgets};

use crate::dialogs::{Dialog, section_tab};
use crate::er_edit::ErForm;
use crate::state::{AppState, TablePage, TableView};

const SECTION_W: f32 = 130.0;

pub fn ui(ui: &mut egui::Ui, s: &mut AppState, id: u64) {
    let t = theme::tokens(ui.ctx());
    let Some(tab) = s.tables.get(&id) else {
        ui.label("This table was closed.");
        return;
    };
    let (conn, schema, page) = (tab.conn.clone(), tab.schema.clone(), tab.page);
    // the diagram holds the pending changes and knows the other tables' keys
    let diagram = s.new_er_tab(conn.clone(), schema.clone());

    egui::Panel::top(egui::Id::new(("table-pages", id))).exact_size(33.0).resizable(false).frame(egui::Frame::new().fill(t.app_bg)).show(
        ui,
        |ui| {
            let r = ui.max_rect();
            ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, t.border));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for (p, icon, label) in [
                    (TablePage::Properties, Icon::Table, "Properties"),
                    (TablePage::Data, Icon::Grid, "Data"),
                    (TablePage::Diagram, Icon::Diagram, "Diagram"),
                ] {
                    if page_tab(ui, t, icon, label, page == p) {
                        open_page(ui.ctx(), s, id, diagram, p);
                    }
                }
            });
        },
    );
    match page {
        TablePage::Properties => properties(ui, s, id, diagram, t),
        TablePage::Data => match s.tables.get(&id).and_then(|tab| tab.data) {
            Some(doc) => crate::editor::data_ui(ui, s, doc),
            None => message(ui, t, "Not connected", "Connect to see this table's rows."),
        },
        TablePage::Diagram => crate::er::ui(ui, s, diagram),
    }
}

fn page_tab(ui: &mut egui::Ui, t: &Tokens, icon: Icon, label: &str, active: bool) -> bool {
    let font = egui::FontId::proportional(fonts::UI_SIZE);
    let text = ui.painter().layout_no_wrap(label.into(), font, t.text);
    let (r, resp) = ui.allocate_exact_size(Vec2::new(text.size().x + 34.0, 32.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, active, label));
    let p = ui.painter();
    if !active && resp.hovered() {
        p.rect_filled(r, 0.0, t.hover);
    }
    if active {
        p.rect_filled(r, 0.0, t.tab_active);
        p.hline(r.x_range(), r.top() + 1.0, Stroke::new(2.0, t.tab_highlight_inactive));
    }
    p.vline(r.right() - 0.5, r.y_range(), Stroke::new(1.0, t.border));
    icons::paint(p, Rect::from_min_size(pos2(r.left() + 6.0, r.center().y - 8.0), Vec2::splat(16.0)), icon, t.accent);
    p.galley(pos2(r.left() + 26.0, r.center().y - text.size().y / 2.0), text, t.text);
    resp.clicked()
}

/// Switch to a page; the rows are read when "Data" is opened for the first time.
pub fn open_page(ctx: &egui::Context, s: &mut AppState, id: u64, diagram: u64, page: TablePage) {
    let Some(tab) = s.tables.get_mut(&id) else { return };
    tab.page = page;
    let (conn, schema, table, data) = (tab.conn.clone(), tab.schema.clone(), tab.table.clone(), tab.data);
    if page == TablePage::Data && data.is_none() && s.is_connected(&conn) {
        let engine = s.engine_of(&conn);
        let name = match &schema {
            Some(sch) => format!("{}.{}", engine.quote_ident(sch), engine.quote_ident(&table)),
            None => engine.quote_ident(&table),
        };
        let sql = format!("SELECT * FROM {name}");
        let doc = s.new_editor(Some(conn), table.clone(), sql.clone());
        if let Some(tab) = s.tables.get_mut(&id) {
            tab.data = Some(doc);
        }
        s.run_statements(doc, vec![sql], ctx);
    }
    if page == TablePage::Diagram
        && let Some(d) = s.diagrams.get_mut(&diagram)
    {
        d.selected = Some(table);
    }
}

fn properties(ui: &mut egui::Ui, s: &mut AppState, id: u64, diagram: u64, t: &Tokens) {
    let Some(tab) = s.tables.get(&id) else { return };
    let (conn, schema, table, view) = (tab.conn.clone(), tab.schema.clone(), tab.table.clone(), tab.view);
    let engine = s.engine_of(&conn);
    let connected = s.is_connected(&conn);
    let can_edit = connected && s.connection(&conn).is_some_and(|c| !c.read_only);
    let (all, relations) = s
        .diagrams
        .get(&diagram)
        .map(|d| (d.edits.clone(), d.fks.as_ref().and_then(|f| f.as_ref().ok()).cloned().unwrap_or_default()))
        .unwrap_or_default();
    let mine: Vec<Change> = all.iter().filter(|c| c.table() == table).cloned().collect();
    let th = s.theme;

    // name and type
    egui::Panel::top(egui::Id::new(("table-props", id)))
        .exact_size(40.0)
        .resizable(false)
        .frame(egui::Frame::new().fill(t.app_bg).inner_margin(Margin::symmetric(6, 6)))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let is_view = matches!(&s.tables[&id].info, Some(Ok(i)) if i.ddl.trim_start().to_uppercase().starts_with("CREATE VIEW"));
                let kind = if is_view { "VIEW" } else { "TABLE" };
                let mut field = |label: &str, value: &str, w: f32| {
                    // as high as the box, so that the two are level
                    ui.allocate_ui_with_layout(Vec2::new(0.0, 28.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.label(RichText::new(label).size(13.0));
                    });
                    let mut text = value;
                    widgets::text_edit(ui, egui::TextEdit::singleline(&mut text).desired_width(w));
                    ui.add_space(6.0);
                };
                field("Table Name:", &table, 220.0);
                if let Some(sch) = &schema {
                    field("Schema:", sch, 140.0);
                }
                field("Table Type:", kind, 100.0);
            });
        });

    // toolbar
    let mut reload = false;
    let mut form = None;
    let mut delete = false;
    let (mut save, mut revert) = (false, false);
    let selected = s.tables[&id].selected.clone();
    let count = match &s.tables[&id].info {
        Some(Ok(i)) => items(view, i, &table, &relations, &mine),
        _ => None,
    };
    let is_new = |name: &str| mine.iter().any(|c| matches!(c, Change::AddKey(k) if k.name == name));
    let keys_later = ddl::has_foreign_keys(engine) && !ddl::keys_with_table(engine);
    let can_create = can_edit && (view == TableView::Columns || view == TableView::ForeignKeys && keys_later);
    let can_delete = can_edit
        && selected.as_ref().is_some_and(|n| view == TableView::Columns || view == TableView::ForeignKeys && (keys_later || is_new(n)));
    egui::Panel::bottom(egui::Id::new(("table-tools", id)))
        .exact_size(33.0)
        .resizable(false)
        .frame(egui::Frame::new().fill(t.app_bg).inner_margin(Margin::symmetric(4, 3)))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                reload =
                    icons::tool_button(ui, Icon::Refresh, t.accent, Some("Refresh"), "Read the definition again (F5)", connected).clicked();
                ui.separator();
                let changed = !all.is_empty();
                let tip = "Open the script of the changes in an SQL editor";
                save = icons::tool_button(ui, Icon::Save, t.accent, Some("Save"), tip, changed).clicked();
                revert = icons::tool_button(ui, Icon::Undo, t.accent, Some("Revert"), "Forget the changes to this table", !mine.is_empty())
                    .clicked();
                ui.separator();
                let new = if view == TableView::ForeignKeys { "Create New Foreign Key" } else { "Create New Column" };
                if icons::tool_button(ui, Icon::RowAdd, t.accent, None, new, can_create).clicked() {
                    form = Some(match view {
                        TableView::ForeignKeys => ErForm::key(diagram, &table),
                        _ => ErForm::column(diagram, engine, &table),
                    });
                }
                delete = icons::tool_button(ui, Icon::Trash, t.accent, None, "Delete", can_delete).clicked();
                ui.separator();
                if let Some(n) = count {
                    ui.label(format!("{n} item{}", if n == 1 { "" } else { "s" }));
                }
                if changed {
                    let n = all.len();
                    ui.label(RichText::new(format!("{n} unsaved change{}", if n == 1 { "" } else { "s" })).color(t.text_secondary));
                }
            });
        });

    egui::Panel::left(egui::Id::new(("table-sections", id)))
        .exact_size(SECTION_W)
        .resizable(false)
        .frame(egui::Frame::new().fill(t.editor_bg))
        .show(ui, |ui| {
            ui.add_space(16.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            for (v, icon, label) in [
                (TableView::Columns, Icon::Column, "Columns"),
                (TableView::Keys, Icon::Key, "Keys"),
                (TableView::ForeignKeys, Icon::FolderFilled, "Foreign Keys"),
                (TableView::Indexes, Icon::FolderFilled, "Indexes"),
                (TableView::References, Icon::FolderFilled, "References"),
                (TableView::Ddl, Icon::TextView, "DDL"),
            ] {
                if section(ui, t, icon, label, v == view)
                    && let Some(tab) = s.tables.get_mut(&id)
                {
                    tab.view = v;
                    tab.selected = None;
                }
            }
        });

    egui::CentralPanel::default().frame(egui::Frame::new().fill(t.editor_bg)).show(ui, |ui| {
        let Some(tab) = s.tables.get_mut(&id) else { return };
        let picked = &mut tab.selected;
        match &tab.info {
            None if !connected => message(ui, t, "Not connected", "Connect to load this table's definition."),
            None => {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.add(egui::Spinner::new().size(18.0).color(t.accent));
                    ui.label(RichText::new("Loading table definition…").color(t.text_secondary));
                });
            }
            Some(Err(e)) => message(ui, t, "Couldn't load this table", e),
            Some(Ok(info)) => match view {
                TableView::Columns => columns(ui, t, info, &mine, picked),
                TableView::Keys => keys(ui, t, info),
                TableView::ForeignKeys => foreign_keys(ui, t, &table_keys(info, &table, &mine), &mine, picked),
                TableView::Indexes => indexes(ui, t, info, &table),
                TableView::References => references(ui, t, &table, &relations),
                TableView::Ddl => ddl_view(ui, th, info),
            },
        }
    });

    if reload {
        s.reload_table(id);
    }
    if let Some(f) = form {
        s.dialog = Some(Dialog::ErForm(f));
    }
    if save {
        let title = format!("Changes to {}", schema.as_deref().unwrap_or(&table));
        let sql = ddl::script(&all, engine, schema.as_deref(), &title);
        s.new_script(Some(conn), &sql, false);
    }
    if let Some(d) = s.diagrams.get_mut(&diagram) {
        if revert {
            d.edits.retain(|c| c.table() != table);
        }
        if delete && let Some(name) = selected {
            ddl::add(
                &mut d.edits,
                match view {
                    TableView::ForeignKeys => Change::DropKey { table, name },
                    _ => Change::DropColumn { table, column: name },
                },
            );
            if let Some(tab) = s.tables.get_mut(&id) {
                tab.selected = None;
            }
        }
    }
}

/// How many rows a section has.
fn items(view: TableView, info: &TableInfo, table: &str, relations: &[ForeignKey], mine: &[Change]) -> Option<usize> {
    Some(match view {
        TableView::Columns => info.columns.len() + mine.iter().filter(|c| matches!(c, Change::AddColumn { .. })).count(),
        TableView::Keys => usize::from(info.columns.iter().any(|c| c.pk)),
        TableView::ForeignKeys => table_keys(info, table, mine).len(),
        TableView::Indexes => info.indexes.len(),
        TableView::References => relations.iter().filter(|k| k.ref_table == table).count(),
        TableView::Ddl => return None,
    })
}

/// The table's foreign keys, those not saved yet last.
fn table_keys(info: &TableInfo, table: &str, mine: &[Change]) -> Vec<ForeignKey> {
    let new = mine.iter().filter_map(|c| if let Change::AddKey(k) = c { Some(k.clone()) } else { None });
    info.foreign_keys.iter().cloned().map(|k| ForeignKey { table: table.into(), ..k }).chain(new).collect()
}

fn section(ui: &mut egui::Ui, t: &Tokens, icon: Icon, label: &str, active: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, active, label));
    section_tab(ui, t, r, &resp, icon, label, active);
    resp.clicked()
}

fn message(ui: &mut egui::Ui, t: &Tokens, title: &str, body: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(32.0);
        ui.label(RichText::new(title).font(fonts::semibold(13.0)));
        ui.add_space(4.0);
        ui.label(RichText::new(body).size(12.0).color(t.text_secondary));
    });
}

fn cell(ui: &mut egui::Ui, text: impl Into<String>, color: egui::Color32) {
    ui.add_space(5.0);
    ui.add(egui::Label::new(RichText::new(text).color(color)).selectable(false).truncate());
}

/// DBeaver writes yes and no as [v] and [ ].
fn flag(ui: &mut egui::Ui, t: &Tokens, on: bool) {
    ui.centered_and_justified(|ui| {
        ui.add(egui::Label::new(RichText::new(if on { "[v]" } else { "[ ]" }).color(t.text)).selectable(false));
    });
}

/// A number, at the right of its cell.
fn number(ui: &mut egui::Ui, t: &Tokens, n: usize) {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| cell(ui, n.to_string(), t.text));
}

/// A column's name after the small mark of its type, as in the grid's header.
fn column_name(ui: &mut egui::Ui, t: &Tokens, name: &str, type_name: &str, pk: bool) {
    ui.add_space(14.0);
    let (r, _) = ui.allocate_exact_size(Vec2::new(20.0, 16.0), Sense::hover());
    grid::type_mark(ui.painter(), r, type_name, t.accent);
    if pk {
        icons::paint(
            ui.painter(),
            Rect::from_min_size(r.right_bottom() - Vec2::new(9.0, 9.0), Vec2::splat(9.0)),
            Icon::Key,
            t.icon_function,
        );
    }
    cell(ui, name, t.text);
}

fn named(ui: &mut egui::Ui, icon: Icon, color: egui::Color32, name: &str, text: egui::Color32) {
    ui.add_space(16.0);
    icons::icon(ui, icon, color, 14.0);
    cell(ui, name, text);
}

#[derive(Clone, Copy, PartialEq)]
enum Mark {
    None,
    New,
    Deleted,
}

/// A list like DBeaver's: grey column names, no stripes. `look` says how a row is marked, `draw` fills one cell. Returns
/// the row that was clicked.
fn list(
    ui: &mut egui::Ui,
    t: &Tokens,
    id: &str,
    heads: &[(&str, f32)],
    rows: usize,
    look: impl Fn(usize) -> (bool, Mark),
    mut draw: impl FnMut(&mut egui::Ui, usize, usize),
) -> Option<usize> {
    let mut clicked = None;
    // the row under the pointer, as of the last frame: a row's cells are drawn before it is known for this one
    let (hover_id, mut under) = (ui.id().with((id, "hover")), None::<usize>);
    let hovered = ui.data(|d| d.get_temp::<Option<usize>>(hover_id)).flatten();
    ui.push_id(id, |ui| {
        ui.style_mut().spacing.item_spacing = Vec2::ZERO;
        let mut b = TableBuilder::new(ui)
            .striped(false)
            .resizable(true)
            .sense(Sense::click())
            .cell_layout(Layout::left_to_right(Align::Center))
            .auto_shrink([false, false]);
        for (i, (_, w)) in heads.iter().enumerate() {
            b = b.column(if i + 1 == heads.len() {
                Column::remainder().at_least(80.0).clip(true)
            } else {
                Column::initial(*w).at_least(40.0).clip(true)
            });
        }
        b.header(32.0, |mut h| {
            for (name, _) in heads {
                h.col(|ui| cell(ui, *name, t.text_secondary));
            }
        })
        .body(|body| {
            body.rows(25.0, rows, |mut row| {
                let i = row.index();
                let hovered = hovered == Some(i);
                let (selected, mark) = look(i);
                let fill = match mark {
                    _ if selected => Some(t.selection),
                    Mark::New => Some(t.pending),
                    Mark::Deleted => Some(t.cell_deleted),
                    Mark::None if hovered => Some(t.hover),
                    Mark::None => None,
                };
                for c in 0..heads.len() {
                    row.col(|ui| {
                        if let Some(fill) = fill {
                            ui.painter().rect_filled(ui.max_rect(), 0.0, fill);
                        }
                        draw(ui, i, c);
                    });
                }
                if row.response().clicked() {
                    clicked = Some(i);
                }
                if row.response().hovered() {
                    under = Some(i);
                }
            });
        });
    });
    if under != hovered {
        ui.data_mut(|d| d.insert_temp(hover_id, under));
        ui.ctx().request_repaint();
    }
    clicked
}

fn columns(ui: &mut egui::Ui, t: &Tokens, info: &TableInfo, mine: &[Change], picked: &mut Option<String>) {
    struct Line<'a> {
        name: &'a str,
        type_name: &'a str,
        nullable: bool,
        pk: bool,
        default: &'a str,
        mark: Mark,
    }
    let dropped = |name: &str| mine.iter().any(|c| matches!(c, Change::DropColumn { column, .. } if column == name));
    let mut lines: Vec<Line> = Vec::new();
    for c in &info.columns {
        let mark = if dropped(&c.name) { Mark::Deleted } else { Mark::None };
        lines.push(Line { name: &c.name, type_name: &c.type_name, nullable: c.nullable, pk: c.pk, default: &c.default, mark });
    }
    for c in mine {
        if let Change::AddColumn { column: c, .. } = c {
            let nullable = c.nullable && !c.pk;
            lines.push(Line { name: &c.name, type_name: &c.type_name, nullable, pk: c.pk, default: "", mark: Mark::New });
        }
    }
    let heads = [("Column Name", 190.0), ("#", 44.0), ("Data Type", 160.0), ("Not Null", 80.0), ("Default", 200.0)];
    let look = |i: usize| (picked.as_deref() == Some(lines[i].name), lines[i].mark);
    let clicked = list(ui, t, "cols", &heads, lines.len(), look, |ui, i, c| {
        let l = &lines[i];
        match c {
            0 => column_name(ui, t, l.name, l.type_name, l.pk),
            1 => number(ui, t, i + 1),
            2 => cell(ui, l.type_name, t.text),
            3 => flag(ui, t, !l.nullable),
            _ => cell(ui, l.default, t.text),
        }
    });
    if let Some(i) = clicked {
        *picked = Some(lines[i].name.to_string());
    }
}

fn keys(ui: &mut egui::Ui, t: &Tokens, info: &TableInfo) {
    let pk: Vec<&str> = info.columns.iter().filter(|c| c.pk).map(|c| c.name.as_str()).collect();
    let name = info.indexes.iter().find(|i| i.primary).map_or("PRIMARY KEY", |i| i.name.as_str());
    let heads = [("Key Name", 240.0), ("Columns", 220.0), ("Constraint Type", 160.0)];
    list(
        ui,
        t,
        "keys",
        &heads,
        usize::from(!pk.is_empty()),
        |_| (false, Mark::None),
        |ui, _, c| match c {
            0 => named(ui, Icon::Key, t.accent, name, t.text),
            1 => cell(ui, pk.join(", "), t.text),
            _ => cell(ui, "PRIMARY KEY", t.text),
        },
    );
}

fn foreign_keys(ui: &mut egui::Ui, t: &Tokens, all: &[ForeignKey], mine: &[Change], picked: &mut Option<String>) {
    let mark = |k: &ForeignKey| {
        let is = |c: &Change| match c {
            Change::AddKey(n) => (n == k).then_some(Mark::New),
            Change::DropKey { name, .. } => (*name == k.name).then_some(Mark::Deleted),
            _ => None,
        };
        mine.iter().find_map(is).unwrap_or(Mark::None)
    };
    let heads = [("Foreign Key Name", 240.0), ("Columns", 160.0), ("Ref Table", 160.0), ("Ref Columns", 160.0)];
    let look = |i: usize| (!all[i].name.is_empty() && picked.as_deref() == Some(all[i].name.as_str()), mark(&all[i]));
    let clicked = list(ui, t, "fks", &heads, all.len(), look, |ui, i, c| {
        let k = &all[i];
        match c {
            0 => named(ui, Icon::Link, t.accent, &k.name, t.text),
            1 => cell(ui, k.columns.join(", "), t.text),
            2 => cell(ui, &k.ref_table, t.text),
            _ => cell(ui, k.ref_columns.join(", "), t.text),
        }
    });
    if let Some(i) = clicked.filter(|i| !all[*i].name.is_empty()) {
        *picked = Some(all[i].name.clone());
    }
}

fn indexes(ui: &mut egui::Ui, t: &Tokens, info: &TableInfo, table: &str) {
    let heads = [("Index Name", 240.0), ("Column", 200.0), ("Table", 140.0), ("Unique", 80.0)];
    list(
        ui,
        t,
        "idx",
        &heads,
        info.indexes.len(),
        |_| (false, Mark::None),
        |ui, i, c| {
            let ix = &info.indexes[i];
            match c {
                0 => named(ui, Icon::Index, t.accent, &ix.name, t.text),
                1 => cell(ui, ix.columns.join(", "), t.text),
                2 => cell(ui, table, t.text),
                _ => flag(ui, t, ix.unique),
            }
        },
    );
}

/// The keys of other tables that point to this one.
fn references(ui: &mut egui::Ui, t: &Tokens, table: &str, relations: &[ForeignKey]) {
    let to: Vec<&ForeignKey> = relations.iter().filter(|k| k.ref_table == table).collect();
    let heads = [("Name", 240.0), ("Table", 160.0), ("Columns", 160.0), ("Ref Columns", 160.0)];
    list(
        ui,
        t,
        "refs",
        &heads,
        to.len(),
        |_| (false, Mark::None),
        |ui, i, c| match c {
            0 => named(ui, Icon::Link, t.accent, &to[i].name, t.text),
            1 => cell(ui, &to[i].table, t.text),
            2 => cell(ui, to[i].columns.join(", "), t.text),
            _ => cell(ui, to[i].ref_columns.join(", "), t.text),
        },
    );
}

fn ddl_view(ui: &mut egui::Ui, th: rbeaver_ui::Theme, info: &TableInfo) {
    egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
        egui::Frame::new().inner_margin(Margin::symmetric(12, 6)).show(ui, |ui| {
            let resp = ui.add(egui::Label::new(highlight::layout_job(&info.ddl, th, 12.5, f32::INFINITY)).selectable(true));
            resp.context_menu(|ui| {
                widgets::menu(ui);
                if ui.button("Copy DDL").clicked() {
                    ui.ctx().copy_text(info.ddl.clone());
                    ui.close();
                }
            });
        });
    });
}
