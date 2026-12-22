//! Table editor tab: Columns / Keys / Indexes / DDL of one table (read-only for now).

use egui::{Align, Layout, Margin, RichText};
use egui_extras::{Column, TableBuilder};
use rbeaver_core::TableInfo;
use rbeaver_ui::icons::{self, Icon};
use rbeaver_ui::{Tokens, fonts, highlight, theme};

use crate::state::{Action, AppState, TableView};

pub fn ui(ui: &mut egui::Ui, s: &mut AppState, id: u64) {
    let t = theme::tokens(ui.ctx());
    let th = s.theme;
    let Some(tab) = s.tables.get(&id) else {
        ui.label("This table was closed.");
        return;
    };
    let (conn, schema, table) = (tab.conn.clone(), tab.schema.clone(), tab.table.clone());
    let conn_name = s.connection(&conn).map(|c| c.name.clone()).unwrap_or_default();
    let engine = s.engine_of(&conn);
    let connected = s.is_connected(&conn);
    let mut reload = false;
    let mut open_data = false;

    // header
    egui::Frame::new().fill(t.panel).inner_margin(Margin { left: 12, right: 12, top: 10, bottom: 8 }).show(ui, |ui| {
        ui.horizontal(|ui| {
            icons::icon(ui, Icon::Table, t.icon_table, 18.0);
            let full = match &schema {
                Some(sch) => format!("{sch}.{table}"),
                None => table.clone(),
            };
            ui.label(RichText::new(full).font(fonts::semibold(15.0)));
            ui.label(RichText::new(format!("·  {conn_name}")).color(t.text_secondary));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icons::tool_button(ui, Icon::Refresh, t.icon, None, "Reload (F5)", connected).clicked() {
                    reload = true;
                }
                if ui.button("Open data").on_hover_text("SELECT * in a new SQL tab").clicked() {
                    open_data = true;
                }
            });
        });
    });

    // sub-tabs
    let Some(tab) = s.tables.get_mut(&id) else { return };
    egui::Frame::new().fill(t.panel).inner_margin(Margin { left: 4, right: 8, top: 0, bottom: 0 }).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let counts = tab.info.as_ref().and_then(|i| i.as_ref().ok()).map(|i| (i.columns.len(), i.foreign_keys.len(), i.indexes.len()));
            for (view, label, n) in [
                (TableView::Columns, "Columns", counts.map(|c| c.0)),
                (TableView::Keys, "Keys", counts.map(|c| c.1 + i_pk(tab.info.as_ref()))),
                (TableView::Indexes, "Indexes", counts.map(|c| c.2)),
                (TableView::Ddl, "DDL", None),
            ] {
                let text = match n {
                    Some(n) => format!("{label}  {n}"),
                    None => label.to_string(),
                };
                let active = tab.view == view;
                let rich = if active {
                    RichText::new(text).font(fonts::semibold(12.0)).color(t.text)
                } else {
                    RichText::new(text).size(12.0).color(t.text_secondary)
                };
                let resp = ui.add(egui::Button::new(rich).frame(false).min_size(egui::vec2(0.0, 28.0)));
                if active {
                    let r = resp.rect;
                    ui.painter().hline(r.x_range(), r.bottom(), egui::Stroke::new(2.0, t.focus));
                }
                if resp.clicked() {
                    tab.view = view;
                }
                ui.add_space(14.0);
            }
        });
    });
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(r.x_range(), r.top(), egui::Stroke::new(1.0, t.border));

    egui::Frame::new().fill(t.editor_bg).show(ui, |ui| {
        ui.set_min_size(ui.available_size());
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
            Some(Ok(info)) => match tab.view {
                TableView::Columns => columns(ui, t, info),
                TableView::Keys => keys(ui, t, info),
                TableView::Indexes => indexes(ui, t, info),
                TableView::Ddl => ddl(ui, t, th, info),
            },
        }
    });

    if reload {
        s.reload_table(id);
    }
    if open_data {
        let q = match &schema {
            Some(sch) => format!("{}.{}", engine.quote_ident(sch), engine.quote_ident(&table)),
            None => engine.quote_ident(&table),
        };
        s.actions.push(Action::OpenEditor { conn: Some(conn), title: table, sql: format!("SELECT * FROM {q};\n"), run: true });
    }
}

fn i_pk(info: Option<&Result<TableInfo, String>>) -> usize {
    info.and_then(|i| i.as_ref().ok()).map_or(0, |i| usize::from(i.columns.iter().any(|c| c.pk)))
}

fn message(ui: &mut egui::Ui, t: &Tokens, title: &str, body: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(32.0);
        ui.label(RichText::new(title).font(fonts::semibold(13.0)));
        ui.add_space(4.0);
        ui.label(RichText::new(body).size(12.0).color(t.text_secondary));
    });
}

fn header_cell(ui: &mut egui::Ui, t: &Tokens, text: &str) {
    ui.painter().rect_filled(ui.max_rect(), 0.0, t.grid_header);
    ui.add_space(8.0);
    ui.label(RichText::new(text).font(fonts::semibold(12.0)));
}

fn cell(ui: &mut egui::Ui, text: impl Into<String>, color: egui::Color32, mono: bool) {
    ui.add_space(8.0);
    let rich = RichText::new(text).color(color);
    ui.add(egui::Label::new(if mono { rich.font(fonts::mono(12.0)) } else { rich.size(12.0) }).truncate());
}

fn simple_table(
    ui: &mut egui::Ui,
    t: &Tokens,
    id: &str,
    heads: &[(&str, f32)],
    rows: usize,
    mut row_ui: impl FnMut(usize, &mut egui_extras::TableRow<'_, '_>),
) {
    ui.push_id(id, |ui| {
        ui.style_mut().spacing.item_spacing = egui::vec2(0.0, 0.0);
        let mut b = TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .cell_layout(Layout::left_to_right(Align::Center))
            .auto_shrink([false, false]);
        for (i, (_, w)) in heads.iter().enumerate() {
            b = b.column(if i + 1 == heads.len() {
                Column::remainder().at_least(80.0).clip(true)
            } else {
                Column::initial(*w).at_least(40.0).clip(true)
            });
        }
        b.header(28.0, |mut h| {
            for (name, _) in heads {
                h.col(|ui| header_cell(ui, t, name));
            }
        })
        .body(|body| {
            body.rows(25.0, rows, |mut row| {
                let i = row.index();
                row_ui(i, &mut row);
            });
        });
    });
}

fn columns(ui: &mut egui::Ui, t: &Tokens, info: &TableInfo) {
    let heads = [("#", 44.0), ("Column", 220.0), ("Data type", 180.0), ("Not null", 80.0), ("Key", 60.0), ("Default", 200.0)];
    simple_table(ui, t, "cols", &heads, info.columns.len(), |i, row| {
        let c = &info.columns[i];
        row.col(|ui| cell(ui, (i + 1).to_string(), t.text_muted, false));
        row.col(|ui| {
            ui.add_space(8.0);
            icons::icon(ui, if c.pk { Icon::Key } else { Icon::Column }, if c.pk { t.accent } else { t.text_muted }, 14.0);
            cell(ui, &c.name, t.text, true);
        });
        row.col(|ui| cell(ui, &c.type_name, t.syn_function, true));
        row.col(|ui| {
            if !c.nullable {
                ui.add_space(8.0);
                icons::icon(ui, Icon::Check, t.success, 14.0);
            }
        });
        row.col(|ui| cell(ui, if c.pk { "PK" } else { "" }, t.accent, false));
        row.col(|ui| cell(ui, &c.default, t.text_secondary, true));
    });
}

fn keys(ui: &mut egui::Ui, t: &Tokens, info: &TableInfo) {
    let pk: Vec<&str> = info.columns.iter().filter(|c| c.pk).map(|c| c.name.as_str()).collect();
    let mut rows: Vec<(String, &str, String, String)> = Vec::new();
    if !pk.is_empty() {
        rows.push(("PRIMARY KEY".into(), "Primary", pk.join(", "), String::new()));
    }
    for fk in &info.foreign_keys {
        rows.push((fk.name.clone(), "Foreign", fk.columns.join(", "), format!("{} ({})", fk.ref_table, fk.ref_columns.join(", "))));
    }
    if rows.is_empty() {
        return message(ui, t, "No keys", "This table has no primary or foreign keys.");
    }
    let heads = [("Name", 240.0), ("Type", 90.0), ("Columns", 220.0), ("References", 240.0)];
    simple_table(ui, t, "keys", &heads, rows.len(), |i, row| {
        let (name, kind, cols, refs) = &rows[i];
        row.col(|ui| {
            ui.add_space(8.0);
            icons::icon(ui, Icon::Key, if *kind == "Primary" { t.accent } else { t.icon_index }, 14.0);
            cell(ui, name, t.text, true);
        });
        row.col(|ui| cell(ui, *kind, t.text_secondary, false));
        row.col(|ui| cell(ui, cols, t.text, true));
        row.col(|ui| cell(ui, refs, t.syn_function, true));
    });
}

fn indexes(ui: &mut egui::Ui, t: &Tokens, info: &TableInfo) {
    if info.indexes.is_empty() {
        return message(ui, t, "No indexes", "This table has no indexes.");
    }
    let heads = [("Index", 280.0), ("Columns", 260.0), ("Unique", 70.0), ("Primary", 70.0)];
    simple_table(ui, t, "idx", &heads, info.indexes.len(), |i, row| {
        let ix = &info.indexes[i];
        row.col(|ui| {
            ui.add_space(8.0);
            icons::icon(ui, Icon::Index, t.icon_index, 14.0);
            cell(ui, &ix.name, t.text, true);
        });
        row.col(|ui| cell(ui, ix.columns.join(", "), t.text, true));
        for flag in [ix.unique, ix.primary] {
            row.col(|ui| {
                if flag {
                    ui.add_space(8.0);
                    icons::icon(ui, Icon::Check, t.success, 14.0);
                }
            });
        }
    });
}

fn ddl(ui: &mut egui::Ui, t: &Tokens, th: rbeaver_ui::Theme, info: &TableInfo) {
    egui::Frame::new().inner_margin(Margin::symmetric(12, 6)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Generated from the live schema · read-only").size(11.5).color(t.text_muted));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Copy DDL").clicked() {
                    ui.ctx().copy_text(info.ddl.clone());
                }
            });
        });
    });
    egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
        egui::Frame::new().inner_margin(Margin::symmetric(12, 4)).show(ui, |ui| {
            ui.add(egui::Label::new(highlight::layout_job(&info.ddl, th, 12.5, f32::INFINITY)).selectable(true));
        });
    });
}
