//! Preferences, laid out like DBeaver's: a tree of pages at the left, "Restore Defaults" and "Apply" on each page. What is
//! changed stays in a draft until it is applied; Cancel drops it.

use egui::{Align, Layout, RichText, ScrollArea, Sense, Stroke, Vec2, pos2};
use egui_extras::{Column, TableBuilder};
use rbeaver_core::config::Settings;
use rbeaver_core::mask::MaskMode;
use rbeaver_ui::icons::{self, Icon};
use rbeaver_ui::theme::Tokens;
use rbeaver_ui::{Theme, fonts, widgets};

use crate::dialogs::{Dialog, SHORTCUTS, modal_frame};
use crate::state::AppState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    General,
    Ai,
    Connections,
    ResultSets,
    SqlEditor,
    Appearance,
    Confirmations,
    Keys,
}

/// The tree: a branch (or none, for pages at the top), the page, and words the filter also finds it by.
const PAGES: &[(&str, Page, &str, &str)] = &[
    ("", Page::General, "General", "updates check splash startup"),
    ("", Page::Ai, "AI", "assistant model key"),
    ("", Page::Connections, "Connections", "team shared file"),
    ("Editors", Page::ResultSets, "Data Editor", "result set fetch size rows sensitive mask hide columns"),
    ("Editors", Page::SqlEditor, "SQL Editor", "font size"),
    ("User Interface", Page::Appearance, "Appearance", "theme light dark sand ember midnight forest font size"),
    ("User Interface", Page::Confirmations, "Confirmations", "dangerous delete update drop"),
    ("User Interface", Page::Keys, "Keys", "shortcuts bindings keyboard"),
];

pub struct PrefsForm {
    pub page: Page,
    pub draft: Settings,
    filter: String,
    keys_filter: String,
}

impl PrefsForm {
    pub fn new(s: &AppState) -> Self {
        let draft = Settings { theme: s.theme.key().into(), ..s.settings.clone() };
        Self { page: Page::General, draft, filter: String::new(), keys_filter: String::new() }
    }

    fn restore_defaults(&mut self) {
        let (d, new) = (&mut self.draft, Settings::default());
        match self.page {
            Page::General => (d.check_updates, d.show_splash) = (new.check_updates, new.show_splash),
            Page::Connections => d.team_file = new.team_file,
            Page::ResultSets => (d.fetch_size, d.mask_sensitive) = (new.fetch_size, new.mask_sensitive),
            Page::SqlEditor => d.editor_font_size = new.editor_font_size,
            Page::Appearance => (d.theme, d.ui_font_size) = (new.theme, new.ui_font_size),
            Page::Confirmations => d.confirm_dangerous = new.confirm_dangerous,
            Page::Ai | Page::Keys => {}
        }
    }

    /// Only what the pages show: the app may have changed the rest of the settings meanwhile.
    fn apply(&self, s: &mut AppState) {
        let d = &self.draft;
        let new_team = s.settings.team_file.trim() != d.team_file.trim();
        let new_mask = s.settings.mask_sensitive != d.mask_sensitive;
        let to = &mut s.settings;
        to.check_updates = d.check_updates;
        to.show_splash = d.show_splash;
        to.team_file = d.team_file.trim().into();
        to.fetch_size = d.fetch_size;
        to.mask_sensitive = d.mask_sensitive;
        to.editor_font_size = d.editor_font_size;
        to.ui_font_size = d.ui_font_size;
        to.confirm_dangerous = d.confirm_dangerous;
        s.set_theme(Theme::from_key(&d.theme));
        if new_mask {
            s.refresh_masks();
        }
        if new_team {
            s.load_team();
        }
    }
}

pub fn show(ctx: &egui::Context, s: &mut AppState, f: &mut PrefsForm, t: &Tokens) -> bool {
    let mut keep = true;
    let resp = egui::Modal::new(egui::Id::new("preferences")).frame(modal_frame(ctx, t).inner_margin(0)).show(ctx, |ui| {
        let size = Vec2::new(900.0, 600.0).min(ctx.content_rect().size() - Vec2::splat(40.0));
        ui.set_width(size.x);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let body_h = size.y - 56.0;
        ui.allocate_ui_with_layout(Vec2::new(size.x, body_h), Layout::left_to_right(Align::Min), |ui| {
            let left = 190.0;
            ui.allocate_ui_with_layout(Vec2::new(left, body_h), Layout::top_down(Align::Min), |ui| tree(ui, f, t));
            let r = ui.max_rect();
            ui.painter().vline(r.left() + left, r.y_range(), Stroke::new(1.0, t.border));
            ui.add_space(1.0);
            ui.allocate_ui_with_layout(Vec2::new(size.x - left - 1.0, body_h), Layout::top_down(Align::Min), |ui| {
                ui.set_min_size(ui.available_size());
                egui::Frame::new().inner_margin(14).show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                    let title = PAGES.iter().find(|p| p.1 == f.page).map_or("", |p| p.2);
                    ui.label(RichText::new(title).font(fonts::semibold(14.0)));
                    ui.separator();
                    let h = body_h - 110.0;
                    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), h), Layout::top_down(Align::Min), |ui| {
                        ui.set_min_height(h);
                        keep &= page(ui, s, f, t);
                    });
                    if !matches!(f.page, Page::Ai | Page::Keys) {
                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                            if ui.add(widgets::plain("Apply")).clicked() {
                                f.apply(s);
                            }
                            if ui.add(widgets::plain("Restore Defaults")).clicked() {
                                f.restore_defaults();
                            }
                        });
                    }
                });
            });
        });
        let r = ui.max_rect();
        ui.painter().hline(r.x_range(), ui.cursor().top(), Stroke::new(1.0, t.border));
        ui.allocate_ui_with_layout(Vec2::new(size.x, 55.0), Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.add_space(6.0);
            let ok = widgets::primary("Apply and Close");
            if ui.add(ok).clicked() {
                f.apply(s);
                keep = false;
            }
            if ui.add(widgets::plain("Cancel")).clicked() {
                keep = false;
            }
        });
    });
    keep && !resp.should_close()
}

fn tree(ui: &mut egui::Ui, f: &mut PrefsForm, t: &Tokens) {
    ui.painter().rect_filled(ui.max_rect(), 0.0, t.panel);
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        widgets::text_edit(ui, egui::TextEdit::singleline(&mut f.filter).hint_text("type filter text").desired_width(166.0));
    });
    ui.add_space(6.0);
    let wanted = f.filter.trim().to_lowercase();
    let mut branch = "";
    for (parent, page, name, words) in PAGES {
        if ![parent, name, words].iter().any(|x| x.to_lowercase().contains(&wanted)) {
            continue;
        }
        if *parent != branch {
            branch = parent;
            row(ui, t, parent, 8.0, false, true);
        }
        if row(ui, t, name, if parent.is_empty() { 22.0 } else { 38.0 }, f.page == *page, false) {
            f.page = *page;
        }
    }
}

fn row(ui: &mut egui::Ui, t: &Tokens, name: &str, indent: f32, active: bool, branch: bool) -> bool {
    let sense = if branch { Sense::hover() } else { Sense::click() };
    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 25.0), sense);
    if !branch {
        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, active, name));
    }
    let p = ui.painter();
    if active {
        p.rect_filled(r, 0.0, t.selection);
    }
    let mut x = r.left() + indent;
    if branch {
        icons::paint(p, egui::Rect::from_center_size(pos2(x + 5.0, r.center().y), Vec2::splat(12.0)), Icon::ChevronDown, t.text);
        x += 14.0;
    }
    p.text(pos2(x, r.center().y), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(fonts::UI_SIZE), t.text);
    resp.clicked()
}

/// The page's settings. False = the dialog gives way to another one.
fn page(ui: &mut egui::Ui, s: &mut AppState, f: &mut PrefsForm, t: &Tokens) -> bool {
    let d = &mut f.draft;
    let note = |ui: &mut egui::Ui, text: &str| ui.label(RichText::new(text).size(12.0).color(t.text_secondary));
    let field = |ui: &mut egui::Ui, label: &str, add: &mut dyn FnMut(&mut egui::Ui)| {
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(Vec2::new(190.0, 24.0), Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_width(190.0);
                ui.label(label);
            });
            add(ui);
        });
    };
    match f.page {
        Page::General => {
            widgets::checkbox(ui, &mut d.check_updates, "Automatic updates check");
            note(ui, "Asks GitHub once a day whether there is a newer release. Nothing about you or your databases is sent.");
            widgets::checkbox(ui, &mut d.show_splash, "Show splash screen");
        }
        Page::Ai => {
            note(ui, "The assistant writes, explains and fixes queries. It is off until you set it up.");
            if ui.add(widgets::plain("AI settings…")).clicked() {
                s.dialog = Some(Dialog::ai_settings(s));
                return false;
            }
        }
        Page::Connections => {
            field(ui, "Team connections:", &mut |ui| {
                widgets::text_edit(
                    ui,
                    egui::TextEdit::singleline(&mut d.team_file).hint_text("File shared with your team").desired_width(380.0),
                );
            });
            note(ui, "A connections.toml that your team keeps together, for example in Git. It never holds passwords.");
        }
        Page::ResultSets => {
            field(ui, "ResultSet fetch size:", &mut |ui| {
                widgets::number(ui, egui::vec2(96.0, 28.0), egui::DragValue::new(&mut d.fetch_size).range(10..=100_000).speed(10));
            });
            field(ui, "Hide sensitive columns:", &mut |ui| {
                let mask = &mut d.mask_sensitive;
                widgets::combo("mask-sensitive").width(220.0).selected_text(mask.label()).show_ui(ui, |ui| {
                    for m in MaskMode::ALL {
                        ui.selectable_value(mask, m, m.label());
                    }
                });
            });
            note(ui, "Email addresses, passwords and card numbers are hidden in the grid and in exports.");
        }
        Page::SqlEditor => field(ui, "Editor and grid font size:", &mut |ui| {
            ui.add(egui::Slider::new(&mut d.editor_font_size, 11.0..=18.0).step_by(0.5).suffix(" px"));
        }),
        Page::Appearance => {
            field(ui, "Theme:", &mut |ui| {
                let now = Theme::from_key(&d.theme);
                widgets::combo("theme").width(220.0).selected_text(now.label()).show_ui(ui, |ui| {
                    for th in Theme::ALL {
                        if th == Theme::FIRST_OWN {
                            ui.separator();
                        }
                        if ui.selectable_label(th == now, th.label()).clicked() {
                            d.theme = th.key().into();
                        }
                    }
                });
            });
            field(ui, "UI font size:", &mut |ui| {
                ui.add(egui::Slider::new(&mut d.ui_font_size, 11.0..=16.0).step_by(0.5).suffix(" px"));
            });
        }
        Page::Confirmations => {
            widgets::checkbox(ui, &mut d.confirm_dangerous, "Confirm dangerous queries");
            note(ui, "DELETE and UPDATE without WHERE, TRUNCATE and DROP. Production connections always ask.");
        }
        Page::Keys => keys(ui, &mut f.keys_filter, t),
    }
    true
}

fn keys(ui: &mut egui::Ui, filter: &mut String, t: &Tokens) {
    ui.label("Scheme: DBeaver");
    widgets::text_edit(ui, egui::TextEdit::singleline(filter).hint_text("type filter text").desired_width(f32::INFINITY));
    let wanted = filter.trim().to_lowercase();
    let found: Vec<_> =
        SHORTCUTS.iter().filter(|(cat, cmd, keys)| [cat, cmd, keys].iter().any(|x| x.to_lowercase().contains(&wanted))).collect();
    ScrollArea::horizontal().id_salt("keys").show(ui, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        TableBuilder::new(ui)
            .striped(false)
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::exact(300.0).clip(true))
            .column(Column::exact(200.0).clip(true))
            .column(Column::remainder().clip(true))
            .header(26.0, |mut h| {
                for name in ["Command", "Binding", "Category"] {
                    h.col(|ui| {
                        ui.label(RichText::new(name).color(t.text_secondary));
                    });
                }
            })
            .body(|body| {
                body.rows(25.0, found.len(), |mut row| {
                    let (cat, cmd, keys) = found[row.index()];
                    for text in [cmd, keys, cat] {
                        row.col(|ui| {
                            ui.label(*text);
                        });
                    }
                });
            });
    });
}
