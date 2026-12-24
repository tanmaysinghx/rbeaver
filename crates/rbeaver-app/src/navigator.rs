//! Database Navigator: connections → folders → objects → columns, with filter,
//! engine badges, context menus and double-click to open data.

use egui::{Color32, Rect, RichText, Sense, Vec2, pos2};
use rbeaver_core::{ConnectionConfig, ConnectionType, Engine, ObjectKind, ObjectNode};
use rbeaver_ui::icons::{self, Icon};
use rbeaver_ui::{Tokens, fonts, theme};

use crate::compare::{CompareForm, Place};
use crate::dialogs::Dialog;
use crate::fit::elided;
use crate::mock_data::MockForm;
use crate::state::{Action, AppState, ConnState};

/// DBeaver's tree metrics (measured from the 26.3 reference).
const ROW_H: f32 = 25.0;
const INDENT: f32 = 18.0;

enum NavAction {
    Toggle(String),
    Select(String),
    Connect(String),
    Disconnect(String),
    Refresh(String),
    Edit(String),
    Delete(String),
    Share(String),
    NewScript(String),
    OpenData {
        conn: String,
        schema: Option<String>,
        table: String,
    },
    OpenTable {
        conn: String,
        schema: Option<String>,
        table: String,
    },
    OpenRoutine {
        conn: String,
        schema: Option<String>,
        name: String,
    },
    OpenEr {
        conn: String,
        schema: Option<String>,
    },
    MockData {
        conn: String,
        schema: Option<String>,
        table: String,
    },
    /// Schemas, or the data of `table` when it is named.
    Compare(Place),
}

pub fn ui(ui: &mut egui::Ui, s: &mut AppState) {
    let ctx = ui.ctx().clone();
    let t = theme::tokens(&ctx);
    let mut actions = Vec::new();

    // DBeaver's filter row: "Filter connections by name", then the connected-only and filter-settings buttons
    egui::Frame::new().fill(t.panel).inner_margin(egui::Margin { left: 2, right: 4, top: 2, bottom: 2 }).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                icons::icon(ui, Icon::ChevronDown, t.text, 12.0);
                let connected_only = s.expanded.contains("nav:connected-only");
                let fresp = icons::tool_button(ui, Icon::Filter, t.accent, None, "Filter settings", true);
                if fresp.clicked() {
                    s.nav_filter.clear();
                }
                if icons::tool_button(ui, Icon::Plug, if connected_only { t.success } else { t.accent }, None, "Show connected only", true)
                    .clicked()
                {
                    if connected_only {
                        s.expanded.remove("nav:connected-only");
                    } else {
                        s.expanded.insert("nav:connected-only".into());
                    }
                }
                let filter = egui::TextEdit::singleline(&mut s.nav_filter)
                    .id(egui::Id::new("nav-filter"))
                    .hint_text("Filter connections by name")
                    .margin(egui::Margin::symmetric(8, 5))
                    .desired_width(f32::INFINITY);
                ui.add(filter);
            });
        });
    });

    if s.connections.is_empty() {
        ui.vertical_centered(|ui| {
            ui.add_space(40.0);
            icons::icon(ui, Icon::Database, t.text_muted, 28.0);
            ui.add_space(6.0);
            ui.label(RichText::new("No connections yet").font(fonts::semibold(13.0)));
            ui.label(RichText::new("Create one, or open the demo database.").size(12.0).color(t.text_secondary));
            ui.add_space(8.0);
            if ui.button("New connection…").clicked() {
                s.dialog = Some(Dialog::new_connection());
            }
            if ui.button("Open demo database").clicked() {
                s.open_demo(&ctx, false);
            }
        });
        return;
    }

    let filter = s.nav_filter.trim().to_lowercase();
    egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let connected_only = s.expanded.contains("nav:connected-only");
        for c in s.connections.clone() {
            let key = c.id.clone();
            let state = s.conn_state.get(&key);
            if connected_only && !matches!(state, Some(ConnState::Connected { .. })) {
                continue;
            }
            let open = s.expanded.contains(&key);
            let meta = match state {
                Some(ConnState::Connecting) => "connecting…".to_string(),
                Some(ConnState::Failed(_)) => "failed".to_string(),
                None => c.summary(),
                Some(ConnState::Connected { version, .. }) => version.clone(),
            };
            let resp = row(
                ui,
                t,
                &s.engine_icons,
                0,
                Some(open),
                Lead::Engine(c.engine, matches!(state, Some(ConnState::Connected { .. }))),
                &c.name,
                &meta,
                true,
                s.nav_selected.as_deref() == Some(&key),
            );
            if let Some(ConnState::Failed(e)) = state {
                resp.clone().on_hover_text(e);
            }
            handle_row(&resp, &key, 0, true, &mut actions);
            if resp.double_clicked() && state.is_none() {
                actions.push(NavAction::Connect(key.clone()));
            }
            conn_menu(&resp, &c, state.is_some(), !s.settings.team_file.is_empty(), &mut actions);
            if !open {
                continue;
            }
            match state {
                Some(ConnState::Connected { tree, .. }) => {
                    for node in tree {
                        node_rows(ui, t, s, &c, node, &key, None, 1, &filter, &mut actions);
                    }
                }
                Some(ConnState::Connecting) => {
                    row(ui, t, &s.engine_icons, 1, None, Lead::None, "Loading…", "", false, false);
                }
                Some(ConnState::Failed(e)) => {
                    row(ui, t, &s.engine_icons, 1, None, Lead::Icon(Icon::Close, t.danger), e, "", false, false);
                }
                None => {
                    if row(ui, t, &s.engine_icons, 1, None, Lead::Icon(Icon::Plus, t.text_muted), "Connect…", "", false, false).clicked()
                    {
                        actions.push(NavAction::Connect(key.clone()));
                    }
                }
            }
        }
    });

    for a in actions {
        match a {
            NavAction::Toggle(k) => {
                let is_conn = !k.contains('/');
                if is_conn && !s.sessions.contains_key(&k) && !s.expanded.contains(&k) {
                    s.connect(&k, &ctx);
                } else if !s.expanded.remove(&k) {
                    s.expanded.insert(k);
                }
            }
            NavAction::Select(k) => s.nav_selected = Some(k),
            NavAction::Connect(k) => s.connect(&k, &ctx),
            NavAction::Disconnect(k) => s.disconnect(&k),
            NavAction::Refresh(k) => s.refresh(&k),
            NavAction::Edit(k) => {
                if let Some(c) = s.connection(&k).cloned() {
                    s.dialog = Some(Dialog::edit_connection(c));
                }
            }
            NavAction::Delete(k) => s.dialog = Some(Dialog::ConfirmDelete(k)),
            NavAction::NewScript(k) => s.new_script(Some(k), "", false),
            NavAction::OpenData { conn, schema, table } => {
                let engine = s.engine_of(&conn);
                let q = match &schema {
                    Some(sch) => format!("{}.{}", engine.quote_ident(sch), engine.quote_ident(&table)),
                    None => engine.quote_ident(&table),
                };
                s.actions.push(Action::OpenEditor { conn: Some(conn), title: table, sql: format!("SELECT * FROM {q};\n"), run: true });
            }
            NavAction::OpenTable { conn, schema, table } => s.actions.push(Action::OpenTable { conn, schema, table }),
            NavAction::OpenRoutine { conn, schema, name } => s.actions.push(Action::OpenRoutine { conn, schema, name }),
            NavAction::OpenEr { conn, schema } => s.actions.push(Action::OpenEr { conn, schema }),
            NavAction::Share(id) => s.share_with_team(&id),
            NavAction::Compare(p) => s.dialog = Some(Dialog::Compare(Box::new(CompareForm::new(!p.table.is_empty(), p)))),
            NavAction::MockData { conn, schema, table } => {
                s.dialog = Some(Dialog::MockData(MockForm { conn, schema, table, rows: 100 }));
            }
        }
    }
}

/// Select on click; toggle on the chevron, or on double-click when `dbl_toggles`.
fn handle_row(resp: &egui::Response, key: &str, depth: usize, dbl_toggles: bool, actions: &mut Vec<NavAction>) {
    let chevron = on_chevron(resp, depth);
    if resp.clicked() {
        actions.push(NavAction::Select(key.to_string()));
        if chevron {
            actions.push(NavAction::Toggle(key.to_string()));
        }
    }
    if dbl_toggles && resp.double_clicked() && !chevron {
        actions.push(NavAction::Toggle(key.to_string()));
    }
}

/// Whether the pointer interacting with the row is on its expand chevron (see `row` for the metrics).
fn on_chevron(resp: &egui::Response, depth: usize) -> bool {
    let x0 = resp.rect.left() + 3.0 + depth as f32 * INDENT;
    resp.interact_pointer_pos().is_some_and(|p| (x0..x0 + 18.0).contains(&p.x))
}

fn conn_menu(resp: &egui::Response, c: &ConnectionConfig, connected: bool, has_team: bool, actions: &mut Vec<NavAction>) {
    resp.context_menu(|ui| {
        if connected {
            if ui.button("Disconnect").clicked() {
                actions.push(NavAction::Disconnect(c.id.clone()));
            }
            if ui.add(egui::Button::new("Refresh").shortcut_text("F5")).clicked() {
                actions.push(NavAction::Refresh(c.id.clone()));
            }
        } else if ui.button("Connect").clicked() {
            actions.push(NavAction::Connect(c.id.clone()));
        }
        if ui.add(egui::Button::new("New SQL script").shortcut_text("Ctrl+]")).clicked() {
            actions.push(NavAction::NewScript(c.id.clone()));
        }
        if connected && c.engine.is_file_based() && ui.button("ER diagram").clicked() {
            actions.push(NavAction::OpenEr { conn: c.id.clone(), schema: None });
        }
        if connected && c.engine.is_file_based() && ui.button("Compare schemas…").clicked() {
            actions.push(NavAction::Compare(Place { conn: c.id.clone(), ..Default::default() }));
        }
        ui.separator();
        if ui.add(egui::Button::new("Edit connection…").shortcut_text("F4")).clicked() {
            actions.push(NavAction::Edit(c.id.clone()));
        }
        if has_team && !c.team && ui.button("Share with team").clicked() {
            actions.push(NavAction::Share(c.id.clone()));
        }
        if ui.button("Delete").clicked() {
            actions.push(NavAction::Delete(c.id.clone()));
        }
    });
}

fn matches_filter(node: &ObjectNode, filter: &str) -> bool {
    filter.is_empty()
        || node.name.to_lowercase().contains(filter)
        || (matches!(node.kind, ObjectKind::Database | ObjectKind::Schema | ObjectKind::Folder)
            && node.children.iter().flatten().any(|c| matches_filter(c, filter)))
}

#[allow(clippy::too_many_arguments)]
fn node_rows(
    ui: &mut egui::Ui,
    t: &Tokens,
    s: &AppState,
    c: &ConnectionConfig,
    node: &ObjectNode,
    parent: &str,
    schema: Option<&str>,
    depth: usize,
    filter: &str,
    actions: &mut Vec<NavAction>,
) {
    if !matches_filter(node, filter) {
        return;
    }
    let key = format!("{parent}/{}", node.name);
    let has_children = node.children.as_ref().is_none_or(|c| !c.is_empty());
    // a filter auto-expands containers so matches inside databases/schemas are visible
    let is_container = matches!(node.kind, ObjectKind::Database | ObjectKind::Schema | ObjectKind::Folder);
    let open = s.expanded.contains(&key) || (!filter.is_empty() && is_container);
    let (ic, color) = match node.kind {
        ObjectKind::Folder => (Icon::FolderFilled, t.icon_folder),
        ObjectKind::Database => (Icon::Database, t.icon_table),
        ObjectKind::Schema => (Icon::Schema, t.icon_index),
        ObjectKind::Table => (Icon::Table, t.icon_table),
        ObjectKind::View => (Icon::View, t.icon_view),
        ObjectKind::Index => (Icon::Index, t.icon_index),
        ObjectKind::Trigger | ObjectKind::Function => (Icon::Function, t.icon_function),
        ObjectKind::Sequence => (Icon::Index, t.icon_function),
        ObjectKind::Column => (
            if node.meta.contains("PK") { Icon::Key } else { Icon::Column },
            if node.meta.contains("PK") { t.accent } else { t.text_muted },
        ),
    };
    let selected = s.nav_selected.as_deref() == Some(&key);
    let resp =
        row(ui, t, &s.engine_icons, depth, has_children.then_some(open), Lead::Icon(ic, color), &node.name, &node.meta, false, selected);
    // tables and routines open on double-click; only the chevron expands them (DBeaver)
    let opens = matches!(node.kind, ObjectKind::Table | ObjectKind::View | ObjectKind::Function | ObjectKind::Trigger);
    let opened = opens && resp.double_clicked() && !on_chevron(&resp, depth);
    handle_row(&resp, &key, depth, !opens, actions);
    if matches!(node.kind, ObjectKind::Table | ObjectKind::View) {
        let open_data = || NavAction::OpenData { conn: c.id.clone(), schema: schema.map(str::to_string), table: node.name.clone() };
        if opened {
            actions.push(open_data());
        }
        resp.context_menu(|ui| {
            if ui.add(egui::Button::new("Read data").shortcut_text("F4")).clicked() {
                actions.push(open_data());
            }
            if node.kind == ObjectKind::Table && ui.button("Open table (columns, keys, DDL)").clicked() {
                actions.push(NavAction::OpenTable { conn: c.id.clone(), schema: schema.map(str::to_string), table: node.name.clone() });
            }
            if ui.button("ER diagram").clicked() {
                actions.push(NavAction::OpenEr { conn: c.id.clone(), schema: schema.map(str::to_string) });
            }
            if node.kind == ObjectKind::Table {
                if ui.button("Compare data…").clicked() {
                    actions.push(NavAction::Compare(Place {
                        conn: c.id.clone(),
                        schema: schema.map(str::to_string),
                        table: node.name.clone(),
                    }));
                }
                // made-up rows have no business in production
                let allowed = !c.read_only && c.conn_type != ConnectionType::Prod;
                let button = ui.add_enabled(allowed, egui::Button::new("Generate mock data…"));
                if button.on_disabled_hover_text("Not on read-only and production connections").clicked() {
                    actions.push(NavAction::MockData { conn: c.id.clone(), schema: schema.map(str::to_string), table: node.name.clone() });
                }
            }
            ui.separator();
            if ui.button("Copy name").clicked() {
                ui.ctx().copy_text(node.name.clone());
            }
        });
    }
    if matches!(node.kind, ObjectKind::Function | ObjectKind::Trigger) {
        let open_routine = || NavAction::OpenRoutine { conn: c.id.clone(), schema: schema.map(str::to_string), name: node.name.clone() };
        if opened {
            actions.push(open_routine());
        }
        resp.context_menu(|ui| {
            let label = if node.kind == ObjectKind::Trigger { "Open trigger editor" } else { "Open SP / function editor" };
            if ui.add(egui::Button::new(label).shortcut_text("F4")).clicked() {
                actions.push(open_routine());
            }
            ui.separator();
            if ui.button("Copy name").clicked() {
                ui.ctx().copy_text(node.name.clone());
            }
        });
    }
    if node.kind == ObjectKind::Schema {
        resp.context_menu(|ui| {
            if ui.button("ER diagram").clicked() {
                actions.push(NavAction::OpenEr { conn: c.id.clone(), schema: Some(node.name.clone()) });
            }
            if ui.button("Compare schemas…").clicked() {
                actions.push(NavAction::Compare(Place { conn: c.id.clone(), schema: Some(node.name.clone()), ..Default::default() }));
            }
            if ui.button("Copy name").clicked() {
                ui.ctx().copy_text(node.name.clone());
            }
        });
    }
    if open && let Some(children) = &node.children {
        let schema = if node.kind == ObjectKind::Schema { Some(node.name.as_str()) } else { schema };
        for child in children {
            node_rows(ui, t, s, c, child, &key, schema, depth + 1, filter, actions);
        }
    }
}

enum Lead {
    None,
    /// Engine icon; `true` adds DBeaver's green "connected" check.
    Engine(Engine, bool),
    Icon(Icon, Color32),
}

/// One DBeaver tree row (25 px). `open`: None = leaf, Some(expanded?). The tree shows names only, like
/// DBeaver; `meta` (version, row estimate, column type) is the row's tooltip.
#[allow(clippy::too_many_arguments)]
fn row(
    ui: &mut egui::Ui,
    t: &Tokens,
    engine_icons: &std::collections::HashMap<Engine, egui::TextureHandle>,
    depth: usize,
    open: Option<bool>,
    lead: Lead,
    label: &str,
    meta: &str,
    _strong: bool,
    selected: bool,
) -> egui::Response {
    let w = ui.available_width().max(200.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::click());
    let p = ui.painter_at(rect);
    let fg = if selected { t.tree_selection_text } else { t.text };
    let mut x = rect.left() + 3.0 + depth as f32 * INDENT;
    let cy = rect.center().y;
    let font = egui::FontId::proportional(fonts::UI_SIZE);
    let label_g = elided(&p, label, font, fg, rect.right() - x - 46.0);
    if selected {
        // DBeaver (GTK) selects the whole row
        p.rect_filled(rect, 0.0, t.tree_selection);
    }
    if let Some(o) = open {
        icons::paint(
            &p,
            Rect::from_center_size(pos2(x + 8.0, cy), Vec2::splat(12.0)),
            if o { Icon::ChevronDown } else { Icon::ChevronRight },
            fg,
        );
    }
    x += 18.0;
    match lead {
        Lead::None => {}
        Lead::Engine(e, connected) => {
            crate::splash::paint_engine_icon(&p, Rect::from_min_size(pos2(x, cy - 8.0), Vec2::splat(16.0)), e, engine_icons, t);
            if connected {
                icons::paint(&p, Rect::from_min_size(pos2(x + 7.0, cy - 1.0), Vec2::splat(10.0)), Icon::Check, t.success);
            }
            x += 18.0;
        }
        Lead::Icon(ic, c) => {
            icons::paint(&p, Rect::from_min_size(pos2(x, cy - 8.0), Vec2::splat(16.0)), ic, c);
            x += 18.0;
        }
    }
    p.galley(pos2(x, cy - label_g.size().y / 2.0), label_g, fg);
    if meta.is_empty() { resp } else { resp.on_hover_text(meta) }
}

pub fn open_selected(s: &mut AppState) {
    let Some(key) = s.nav_selected.clone() else { return };
    if !key.contains('/') {
        if let Some(c) = s.connection(&key).cloned() {
            s.dialog = Some(Dialog::edit_connection(c));
        }
        return;
    }
    let mut parts = key.split('/');
    let Some(conn_id) = parts.next() else { return };
    let path: Vec<&str> = parts.collect();
    let mut schema: Option<String> = None;
    let mut nodes = s.tree_of(conn_id);
    let mut found: Option<&ObjectNode> = None;
    for (i, seg) in path.iter().enumerate() {
        let Some(node) = nodes.iter().find(|n| n.name == *seg) else { return };
        if node.kind == ObjectKind::Schema {
            schema = Some(node.name.clone());
        }
        if i + 1 == path.len() {
            found = Some(node);
        } else {
            nodes = node.children.as_deref().unwrap_or(&[]);
        }
    }
    if let Some(node) = found {
        match node.kind {
            ObjectKind::Table | ObjectKind::View => {
                let engine = s.engine_of(conn_id);
                let q = match &schema {
                    Some(sch) => format!("{}.{}", engine.quote_ident(sch), engine.quote_ident(&node.name)),
                    None => engine.quote_ident(&node.name),
                };
                s.actions.push(Action::OpenEditor {
                    conn: Some(conn_id.to_string()),
                    title: node.name.clone(),
                    sql: format!("SELECT * FROM {q};\n"),
                    run: true,
                });
            }
            ObjectKind::Function | ObjectKind::Trigger => {
                s.actions.push(Action::OpenRoutine { conn: conn_id.to_string(), schema, name: node.name.clone() });
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_recurses_through_database_and_schema() {
        let tree = ObjectNode {
            kind: ObjectKind::Database,
            name: "shop".into(),
            meta: "1".into(),
            children: Some(vec![ObjectNode {
                kind: ObjectKind::Schema,
                name: "public".into(),
                meta: String::new(),
                children: Some(vec![ObjectNode::folder(
                    "Tables",
                    vec![ObjectNode {
                        kind: ObjectKind::Table,
                        name: "orders".into(),
                        meta: String::new(),
                        children: Some(vec![ObjectNode::leaf(ObjectKind::Column, "total", "numeric")]),
                    }],
                )]),
            }]),
        };
        assert!(matches_filter(&tree, "orders"));
        assert!(matches_filter(&tree, "public"));
        assert!(!matches_filter(&tree, "invoices"));
        assert!(!matches_filter(&tree, "total"));
    }
}
