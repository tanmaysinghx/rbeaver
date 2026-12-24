//! DBeaver's "Files" view (under the navigator) and "Projects" view (tabbed with Connections).
//! Scripts are real files (see `rbeaver_core::scripts`); Bookmarks, Dashboards and Diagrams are empty folders for
//! now. Reference: `design/reference/dbeaver-26.3-linux/light-01-sql-editor.png` (Files view, bottom left).

use egui::{Align2, Rect, Sense, Stroke, Vec2, pos2};
use rbeaver_ui::icons::{self, Icon};
use rbeaver_ui::{Tokens, fonts, theme};

use crate::dialogs::Dialog;
use crate::git::GitForm;
use crate::state::{Action, AppState};

const ROW_H: f32 = 25.0;
const HEADER_H: f32 = 32.0;
const INDENT: f32 = 18.0;

/// Name | DataSource column header, as in DBeaver's resource views.
fn columns_header(ui: &mut egui::Ui, t: &Tokens) -> f32 {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), HEADER_H), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 0.0, t.panel);
    p.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, t.border));
    let split = r.left() + (r.width() * 0.44).max(160.0);
    p.vline(split, r.y_range(), Stroke::new(1.0, t.border));
    let font = egui::FontId::proportional(fonts::UI_SIZE);
    p.text(pos2(r.left() + 4.0, r.center().y), Align2::LEFT_CENTER, "Name", font.clone(), t.text_secondary);
    p.text(pos2(split + 5.0, r.center().y), Align2::LEFT_CENTER, "DataSource", font, t.text_secondary);
    split - r.left()
}

/// One tree row: chevron (when `open` is Some), icon, name and an optional DataSource cell.
#[allow(clippy::too_many_arguments)]
fn tree_row(
    ui: &mut egui::Ui,
    t: &Tokens,
    depth: usize,
    open: Option<bool>,
    icon: Icon,
    color: egui::Color32,
    name: &str,
    source: &str,
    split: f32,
    selected: bool,
) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::click());
    let p = ui.painter_at(r);
    let font = egui::FontId::proportional(fonts::UI_SIZE);
    let fg = if selected { t.tree_selection_text } else { t.text };
    let mut x = r.left() + 3.0 + depth as f32 * INDENT;
    let g = p.layout_no_wrap(name.to_owned(), font.clone(), fg);
    if selected {
        p.rect_filled(r, 0.0, t.tree_selection);
    }
    if let Some(o) = open {
        icons::paint(
            &p,
            Rect::from_center_size(pos2(x + 8.0, r.center().y), Vec2::splat(12.0)),
            if o { Icon::ChevronDown } else { Icon::ChevronRight },
            fg,
        );
    }
    x += 18.0;
    icons::paint(&p, Rect::from_min_size(pos2(x, r.center().y - 8.0), Vec2::splat(16.0)), icon, color);
    p.galley(pos2(x + 18.0, r.center().y - g.size().y / 2.0), g, fg);
    if !source.is_empty() {
        p.text(pos2(r.left() + split + 5.0, r.center().y), Align2::LEFT_CENTER, source, font, t.text);
    }
    resp
}

/// The four resource folders DBeaver shows in Files / Projects.
const FOLDERS: [(&str, Icon); 4] =
    [("Bookmarks", Icon::Bookmark), ("Dashboards", Icon::Gauge), ("Diagrams", Icon::Diagram), ("Scripts", Icon::SqlScroll)];

fn resource_folders(ui: &mut egui::Ui, s: &mut AppState, t: &Tokens, prefix: &str, depth: usize, split: f32) {
    for (name, _badge) in FOLDERS {
        let key = format!("{prefix}/{name}");
        let open = s.expanded.contains(&key);
        let selected = s.nav_selected.as_deref() == Some(key.as_str());
        let resp = tree_row(ui, t, depth, Some(open), Icon::FolderFilled, t.icon_folder, name, "", split, selected);
        if resp.clicked() {
            s.nav_selected = Some(key.clone());
        }
        if resp.double_clicked()
            || (resp.clicked()
                && ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| p.x < resp.rect.left() + 21.0 + depth as f32 * INDENT))
        {
            if open {
                s.expanded.remove(&key);
            } else {
                s.expanded.insert(key.clone());
            }
        }
        if name == "Scripts" {
            resp.context_menu(|ui| {
                if ui.button("Commit…").clicked() {
                    git(s, false, None);
                }
                if ui.button("Show in History").clicked() {
                    git(s, true, None);
                }
            });
        }
        if !open {
            continue;
        }
        if name == "Scripts" {
            let files = s.scripts().map(|st| st.list()).unwrap_or_default();
            let store = s.scripts();
            for f in files {
                let conn = store.as_ref().and_then(|st| st.connection_of(&f.path));
                let source = conn.as_deref().and_then(|c| s.connection(c)).map(|c| c.name.clone()).unwrap_or_default();
                let fkey = format!("{key}/{}", f.name);
                let selected = s.nav_selected.as_deref() == Some(fkey.as_str());
                let resp =
                    tree_row(ui, t, depth + 1, None, Icon::SqlScroll, t.accent, &format!("{}.sql", f.name), &source, split, selected);
                if resp.clicked() {
                    s.nav_selected = Some(fkey.clone());
                }
                if resp.double_clicked() {
                    open_script(s, f.path.clone(), conn.clone());
                }
                resp.context_menu(|ui| {
                    if ui.button("Open").clicked() {
                        open_script(s, f.path.clone(), conn.clone());
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Show in History").clicked() {
                        git(s, true, Some(format!("{}.sql", f.name)));
                    }
                });
            }
        }
    }
}

/// Open the dialog for committing the scripts, or for their history.
fn git(s: &mut AppState, history: bool, file: Option<String>) {
    // what is on screen is what gets committed
    s.save_all_scripts();
    if let Some(store) = s.scripts() {
        s.dialog = Some(Dialog::Git(GitForm::new(store.dir(), history, file)));
    }
}

/// Focus the script if it's already open, otherwise open it.
fn open_script(s: &mut AppState, path: std::path::PathBuf, conn: Option<String>) {
    if let Some((id, _)) = s.editors.iter().find(|(_, d)| d.script.as_deref() == Some(path.as_path())) {
        s.focus_editor = Some(*id);
        return;
    }
    s.actions.push(Action::OpenScript { conn, path, run: false });
}

/// The "Files" view.
pub fn files(ui: &mut egui::Ui, s: &mut AppState) {
    let t = theme::tokens(ui.ctx());
    let split = columns_header(ui, t);
    egui::ScrollArea::vertical().id_salt("files-view").auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        resource_folders(ui, s, t, "files", 0, split);
    });
}

/// The "Projects" view: the General project with its resource folders.
pub fn projects(ui: &mut egui::Ui, s: &mut AppState) {
    let t = theme::tokens(ui.ctx());
    let split = columns_header(ui, t);
    egui::ScrollArea::vertical().id_salt("projects-view").auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let key = "projects/General".to_string();
        let open = !s.expanded.contains("projects/General:collapsed");
        let resp = tree_row(ui, t, 0, Some(open), Icon::Panels, t.accent, "General", "", split, false);
        if resp.clicked() {
            if open {
                s.expanded.insert("projects/General:collapsed".into());
            } else {
                s.expanded.remove("projects/General:collapsed");
            }
        }
        if open {
            resource_folders(ui, s, t, &key, 1, split);
        }
    });
}
