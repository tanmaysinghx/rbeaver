//! Modal dialogs: new/edit connection wizard, preferences, shortcuts, about.

use egui::{Align, Layout, RichText, Sense, Vec2};
use rbeaver_core::properties;
use rbeaver_core::{ConnectionConfig, ConnectionType, DriverError, Engine, HostKeyPrompt, SshQuestion};
use rbeaver_ui::icons::{self, Icon};
use rbeaver_ui::{Theme, Tokens, fonts, theme, widgets};

use crate::state::{AppState, Closing, DangerQuestion, RowEstimate};
use crate::update::{Method, Status};

/// DBeaver-compatible shortcuts: (category, command, keys).
pub const SHORTCUTS: &[(&str, &str, &str)] = &[
    ("SQL Editor", "Execute SQL statement", "Ctrl+Enter"),
    ("SQL Editor", "Execute SQL script", "Alt+X"),
    ("SQL Editor", "Explain execution plan", "Ctrl+Shift+E"),
    ("SQL Editor", "Cancel running query", "Ctrl+Shift+Backspace"),
    ("SQL Editor", "New SQL script", "Ctrl+]"),
    ("SQL Editor", "Toggle line comment", "Ctrl+/"),
    ("SQL Editor", "Content assist (autocomplete)", "Ctrl+Space"),
    ("SQL Editor", "Format SQL", "Ctrl+Shift+F"),
    ("SQL Editor", "Save SP / routine", "Ctrl+S"),
    ("Data", "Edit cell", "F2"),
    ("Data", "Commit transaction", "Ctrl+Alt+C"),
    ("Data", "Rollback transaction", "Ctrl+Alt+R"),
    ("Navigator", "New connection", "Ctrl+Shift+N"),
    ("Navigator", "Search objects", "Ctrl+Shift+O"),
    ("Navigator", "Open data / edit connection", "F4"),
    ("Navigator", "Refresh", "F5"),
    ("Window", "Find actions, tables and scripts", "Ctrl+3"),
    ("Window", "AI assistant", "Ctrl+I"),
    ("Window", "Close tab", "Ctrl+W"),
    ("Window", "Exit", "Ctrl+Q"),
];

/// Open-source building blocks credited in the About dialog: (name, what for, licence).
pub const CREDITS: &[(&str, &str, &str)] = &[
    ("egui / eframe", "Immediate-mode GUI and native window (wgpu)", "MIT OR Apache-2.0"),
    ("SQLite · rusqlite", "Bundled SQLite engine and driver", "Public domain · MIT"),
    ("rust-postgres", "PostgreSQL wire protocol", "MIT OR Apache-2.0"),
    ("rust-mysql-simple", "MySQL / MariaDB wire protocol", "MIT OR Apache-2.0"),
    ("rust-oracledb", "Oracle Database wire protocol (Oracle)", "UPL-1.0 OR Apache-2.0"),
    ("russh", "SSH tunnels", "Apache-2.0"),
    ("anthropic-sdk-rust", "AI assistant (Anthropic)", "Apache-2.0"),
    ("keyring", "OS keychain access for passwords", "MIT OR Apache-2.0"),
    ("rust_xlsxwriter", "Excel export", "MIT OR Apache-2.0"),
    ("rfd", "Native file dialogs", "MIT"),
    ("Noto Sans", "UI and grid typeface (The Noto Project Authors)", "SIL OFL 1.1"),
    ("Noto Sans Mono", "SQL editor typeface (The Noto Project Authors)", "SIL OFL 1.1"),
    ("Devicon · Simple Icons", "Database engine logos (trademarks owned by vendors)", "MIT · CC0"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AboutTab {
    #[default]
    About,
    Credits,
    System,
}

pub struct ConnForm {
    step: u8,
    cfg: ConnectionConfig,
    editing: bool,
    port: String,
    engine_filter: String,
    /// The filter takes the keyboard when its page appears.
    focus_filter: bool,
    /// Which of `CATEGORIES` the databases are from.
    category: &'static str,
    test: Option<Result<String, String>>,
    testing: Option<std::sync::mpsc::Receiver<Result<String, DriverError>>>,
    /// What the running (or last) test covers.
    testing_what: Tested,
    /// The test met an unknown SSH server; waiting for the user's answer.
    host_key: Option<HostKeyPrompt>,
    /// The SSH server asked something during the test; with what is typed so far.
    question: Option<(SshQuestion, String)>,
    ssh_port: String,
    browsing: Option<std::sync::mpsc::Receiver<Option<std::path::PathBuf>>>,
    /// Which field the open file picker fills.
    browse_target: BrowseTarget,
    /// Settings page (DBeaver: Main, then handler tabs such as SSL).
    page: SettingsPage,
    /// "Connect by: URL": the server is typed as `url`, which fills the fields below it.
    by_url: bool,
    url: String,
    /// The parameters of `url` that RBeaver doesn't use, or what is wrong with it.
    url_read: Result<Vec<String>, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum SettingsPage {
    #[default]
    Main,
    Properties,
    Ssh,
    Ssl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Tested {
    #[default]
    Connection,
    /// Only the SSH sign-in ("Test tunnel configuration").
    Tunnel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum BrowseTarget {
    #[default]
    DatabaseFile,
    CaCert,
    ClientCert,
    ClientKey,
    SshKey,
    /// The private key of a jump server.
    JumpKey(usize),
    /// A folder, not a file.
    TnsPath,
}

pub enum Dialog {
    Connection(Box<ConnForm>),
    ConfirmDelete(String),
    /// Something with changes that aren't in the database yet is about to be closed.
    ConfirmClose(Closing),
    /// A new release: what changed, and the button that installs it.
    Update,
    /// Statements that can destroy data, held back until confirmed.
    ConfirmDangerous(DangerQuestion),
    Preferences(Box<crate::prefs::PrefsForm>),
    AiSettings(AiForm),
    MockData(crate::mock_data::MockForm),
    Compare(Box<crate::compare::CompareForm>),
    Git(crate::git::GitForm),
    ErForm(crate::er_edit::ErForm),
    Shortcuts,
    About(AboutTab),
}

impl Dialog {
    pub fn new_connection() -> Self {
        Self::connection_form(ConnectionConfig::new("", Engine::Postgres), false)
    }

    pub fn preferences(s: &AppState) -> Self {
        Dialog::Preferences(Box::new(crate::prefs::PrefsForm::new(s)))
    }

    pub fn ai_settings(s: &AppState) -> Self {
        Dialog::AiSettings(AiForm {
            key: String::new(),
            has_key: s.secrets.get(crate::ai::KEY_ENTRY).is_some(),
            model: s.settings.ai_model.clone(),
            send_schema: s.settings.ai_send_schema,
        })
    }

    pub fn edit_connection(cfg: ConnectionConfig) -> Self {
        Self::connection_form(cfg, true)
    }

    fn connection_form(cfg: ConnectionConfig, editing: bool) -> Self {
        Dialog::Connection(Box::new(ConnForm {
            step: if editing { 1 } else { 0 },
            port: cfg.port.map(|p| p.to_string()).unwrap_or_default(),
            ssh_port: cfg.ssh.port.to_string(),
            cfg,
            editing,
            testing_what: Tested::Connection,
            host_key: None,
            question: None,
            engine_filter: String::new(),
            focus_filter: true,
            category: CATEGORIES[0],
            test: None,
            testing: None,
            browsing: None,
            browse_target: BrowseTarget::DatabaseFile,
            page: SettingsPage::Main,
            by_url: false,
            url: String::new(),
            url_read: Ok(Vec::new()),
        }))
    }
}

pub fn show(ctx: &egui::Context, s: &mut AppState) {
    let t = theme::tokens(ctx);
    if let Some((_, key)) = s.host_keys.first()
        && let Some(trust) = host_key_question(ctx, key, t)
    {
        s.answer_host_key(trust, ctx);
    }
    if s.host_keys.is_empty()
        && let Some((_, q, input)) = s.ssh_questions.first_mut()
        && let Some(answer) = ssh_question(ctx, q, input, t)
    {
        s.answer_ssh_question(answer, ctx);
    }
    let Some(mut dialog) = s.dialog.take() else { return };
    let keep = match &mut dialog {
        Dialog::Connection(form) => connection(ctx, s, form, t),
        Dialog::ConfirmDelete(id) => confirm_delete(ctx, s, id.clone(), t),
        Dialog::ConfirmClose(what) => confirm_close(ctx, s, *what, t),
        Dialog::ConfirmDangerous(q) => confirm_dangerous(ctx, s, q, t),
        Dialog::Update => update_dialog(ctx, s, t),
        Dialog::Preferences(f) => crate::prefs::show(ctx, s, f, t),
        Dialog::AiSettings(f) => ai_settings(ctx, s, f, t),
        Dialog::MockData(f) => crate::mock_data::show(ctx, s, f, t),
        Dialog::Compare(f) => crate::compare::show(ctx, s, f, t),
        Dialog::Git(f) => crate::git::show(ctx, s, f, t),
        Dialog::ErForm(f) => crate::er_edit::show(ctx, s, f, t),
        Dialog::Shortcuts => shortcuts_dialog(ctx, t),
        Dialog::About(tab) => about(ctx, s, tab, t),
    };
    if keep && s.dialog.is_none() {
        s.dialog = Some(dialog);
    }
}

/// The databases RBeaver can connect to.
fn engines() -> Vec<&'static str> {
    Engine::ALL.into_iter().filter(|e| rbeaver_drivers::is_supported(*e)).map(Engine::label).collect()
}

/// Lines for "Copy details" in About ▸ System (also handy in bug reports).
pub fn system_info(s: &AppState) -> Vec<(&'static str, String)> {
    let dir = |p: Option<&std::path::PathBuf>| p.map(|p| p.display().to_string()).unwrap_or_else(|| "unavailable".into());
    vec![
        ("Version", format!("{} ({})", env!("CARGO_PKG_VERSION"), if cfg!(debug_assertions) { "debug" } else { "release" })),
        ("Platform", format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)),
        ("Renderer", "wgpu (GPU accelerated)".into()),
        ("Theme", s.theme.label().to_string()),
        ("Drivers", engines().join(", ")),
        ("Connections", s.connections.len().to_string()),
        ("Query history", format!("{} statements", s.history.entries.len())),
        ("Passwords", s.secrets.label().to_string()),
        ("Config folder", dir(s.paths.as_ref().map(|p| &p.config_dir))),
        ("Data folder", dir(s.paths.as_ref().map(|p| &p.data_dir))),
    ]
}

/// Space between a dialog's edge and its content.
const MARGIN: f32 = 20.0;

pub fn modal_frame(ctx: &egui::Context, t: &Tokens) -> egui::Frame {
    egui::Frame::window(ctx.global_style().as_ref())
        .fill(t.elevated)
        .stroke(egui::Stroke::new(1.0, t.section_border))
        .corner_radius(egui::CornerRadius::same(t.radius.saturating_mul(2)))
        .inner_margin(egui::Margin::same(MARGIN as i8))
}

pub fn hairline(ui: &mut egui::Ui, color: egui::Color32) {
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(r.x_range(), r.top(), egui::Stroke::new(1.0, color));
}

fn kv_row(ui: &mut egui::Ui, t: &Tokens, label_w: f32, key: &str, value_ui: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 26.0), Layout::left_to_right(Align::Center), |ui| {
        ui.allocate_ui_with_layout(Vec2::new(label_w, 20.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_width(label_w);
            ui.label(RichText::new(key).size(12.0).color(t.text_secondary));
        });
        ui.add_space(12.0);
        value_ui(ui);
    });
    hairline(ui, t.grid_line);
}

fn keycaps(ui: &mut egui::Ui, keys: &str, t: &Tokens) {
    // Caller is right-to-left: emit parts in reverse so they read left-to-right (e.g. Ctrl + Shift + E).
    ui.spacing_mut().item_spacing.x = 4.0;
    let parts: Vec<&str> = keys.split('+').collect();
    for (i, part) in parts.iter().rev().enumerate() {
        if i > 0 {
            ui.label(RichText::new("+").size(10.5).color(t.text_muted));
        }
        egui::Frame::new()
            .fill(t.elevated)
            .stroke(egui::Stroke::new(1.0, t.border))
            .corner_radius(3)
            .inner_margin(egui::Margin::symmetric(6, 2))
            .show(ui, |ui| {
                ui.label(RichText::new(*part).font(fonts::mono(11.0)).color(t.text));
            });
    }
}

fn about(ctx: &egui::Context, s: &mut AppState, tab: &mut AboutTab, t: &Tokens) -> bool {
    let mut keep = true;
    let resp = egui::Modal::new(egui::Id::new("about")).frame(modal_frame(ctx, t)).show(ctx, |ui| {
        ui.set_width(660.0);
        // Hero header
        ui.horizontal(|ui| {
            crate::splash::logo(ui, s.logo.as_ref(), 68.0);
            ui.add_space(10.0);
            ui.vertical(|ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("RBeaver").font(fonts::semibold(24.0)).color(t.text));
                    ui.add_space(4.0);
                    egui::Frame::new()
                        .fill(t.elevated)
                        .stroke(egui::Stroke::new(1.0, t.border))
                        .corner_radius(10)
                        .inner_margin(egui::Margin::symmetric(8, 2))
                        .show(ui, |ui| {
                            ui.label(RichText::new(format!("v{}", env!("CARGO_PKG_VERSION"))).font(fonts::mono(11.0)).color(t.accent));
                        });
                });
                ui.add_space(2.0);
                ui.label(RichText::new("Open-source native database client, written in pure Rust.").size(12.5).color(t.text_secondary));
            });
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                if icons::tool_button(ui, Icon::Close, t.text_muted, None, "Close (Esc)", true).clicked() {
                    keep = false;
                }
            });
        });

        ui.add_space(14.0);
        // Underline tab bar
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 20.0;
            for (which, label) in [(AboutTab::About, "About"), (AboutTab::Credits, "Credits"), (AboutTab::System, "System")] {
                let active = *tab == which;
                let rich = if active {
                    RichText::new(label).font(fonts::semibold(12.5)).color(t.text)
                } else {
                    RichText::new(label).size(12.5).color(t.text_secondary)
                };
                let r = ui.add(egui::Button::new(rich).frame(false).min_size(Vec2::new(0.0, 28.0)));
                if active {
                    ui.painter().hline(r.rect.x_range(), r.rect.bottom(), egui::Stroke::new(2.0, t.focus));
                }
                if r.clicked() {
                    *tab = which;
                }
            }
        });
        hairline(ui, t.border);
        ui.add_space(14.0);

        ui.allocate_ui(Vec2::new(660.0, 316.0), |ui| {
            ui.set_min_height(316.0);
            match tab {
                AboutTab::About => {
                    ui.label(
                        RichText::new(
                            "RBeaver is a fast, GPU-rendered replacement for DBeaver. It keeps the layout and shortcuts you already \
                             know (Ctrl+Enter, Alt+X, F4…) and drops the JVM: instant start, low memory, smooth scrolling over large results.",
                        )
                        .size(12.5)
                        .color(t.text),
                    );
                    ui.add_space(16.0);
                    kv_row(ui, t, 110.0, "Engines", |ui| {
                        ui.label(RichText::new(engines().join(", ")).size(12.5).color(t.text));
                    });
                    kv_row(ui, t, 110.0, "Themes", |ui| {
                        ui.label(RichText::new(Theme::ALL.map(Theme::label).join(", ")).size(12.5).color(t.text));
                    });
                    kv_row(ui, t, 110.0, "Licence", |ui| {
                        ui.label(RichText::new("MIT OR Apache-2.0").size(12.5).color(t.text));
                    });
                    kv_row(ui, t, 110.0, "Family", |ui| {
                        ui.label(RichText::new("ArtCraft “Crafting Apps”").size(12.5).color(t.text));
                    });
                    kv_row(ui, t, 110.0, "Source", |ui| {
                        ui.hyperlink_to(env!("CARGO_PKG_REPOSITORY"), env!("CARGO_PKG_REPOSITORY"));
                    });
                    ui.add_space(16.0);
                    ui.label(
                        RichText::new("No telemetry. Passwords stay in your OS keychain; everything else is plain TOML on your disk.")
                            .size(11.5)
                            .color(t.text_muted),
                    );
                }
                AboutTab::Credits => {
                    ui.label(RichText::new("RBeaver builds on these open-source projects:").size(12.0).color(t.text_secondary));
                    ui.add_space(8.0);
                    egui::ScrollArea::vertical().id_salt("about-credits-scroll").auto_shrink([false, false]).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let content_w = ui.available_width();
                        for (name, what, licence) in CREDITS {
                            ui.allocate_ui_with_layout(Vec2::new(content_w, 27.0), Layout::left_to_right(Align::Center), |ui| {
                                ui.allocate_ui_with_layout(Vec2::new(172.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                                    ui.set_width(172.0);
                                    ui.add(egui::Label::new(RichText::new(*name).font(fonts::semibold(12.0)).color(t.text)).truncate());
                                });
                                ui.add_space(10.0);
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.add_space(8.0);
                                    ui.label(RichText::new(*licence).font(fonts::mono(10.5)).color(t.text_muted));
                                    ui.add_space(12.0);
                                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                        ui.add(
                                            egui::Label::new(RichText::new(*what).size(12.0).color(t.text_secondary)).truncate(),
                                        );
                                    });
                                });
                            });
                            hairline(ui, t.grid_line);
                        }
                    });
                }
                AboutTab::System => {
                    let info = system_info(s);
                    egui::ScrollArea::vertical().id_salt("about-sys-scroll").auto_shrink([false, false]).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for (k, v) in &info {
                            kv_row(ui, t, 128.0, k, |ui| {
                                ui.add(egui::Label::new(RichText::new(v).font(fonts::mono(12.0)).color(t.text)).truncate());
                            });
                        }
                    });
                }
            }
        });

        footer(ui, t);
        ui.horizontal(|ui| {
            ui.label(RichText::new("© 2026 ArtCraft contributors").size(11.5).color(t.text_muted));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if ui.add(widgets::plain("Close")).clicked() {
                    keep = false;
                }
                if *tab == AboutTab::System
                    && ui
                        .add(widgets::plain("Copy details"))
                        .on_hover_text("Copy system details for bug reports")
                        .clicked()
                {
                    let text = system_info(s).iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join("\n");
                    ctx.copy_text(format!("RBeaver\n{text}"));
                    s.toast = Some(("System details copied".into(), true));
                }
            });
        });
    });
    keep && !resp.should_close()
}

fn shortcuts_dialog(ctx: &egui::Context, t: &Tokens) -> bool {
    let mut keep = true;
    let resp = egui::Modal::new(egui::Id::new("shortcuts")).frame(modal_frame(ctx, t)).show(ctx, |ui| {
        ui.set_width(620.0);
        if header(ui, t, "Keyboard shortcuts", "DBeaver-compatible keymap") {
            keep = false;
        }
        ui.add_space(8.0);
        let categories = ["SQL Editor", "Data", "Navigator", "Window"];
        egui::ScrollArea::vertical().id_salt("shortcuts-scroll").max_height(520.0).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (ci, cat) in categories.iter().enumerate() {
                if ci > 0 {
                    ui.add_space(16.0);
                }
                ui.label(RichText::new(cat.to_ascii_uppercase()).font(fonts::semibold(10.5)).color(t.accent));
                ui.add_space(6.0);
                hairline(ui, t.border);
                let w = ui.available_width();
                for (_, cmd, keys) in SHORTCUTS.iter().filter(|(c, _, _)| c == cat) {
                    ui.allocate_ui_with_layout(Vec2::new(w, 30.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.label(RichText::new(*cmd).size(12.5).color(t.text));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(12.0);
                            keycaps(ui, keys, t);
                        });
                    });
                    hairline(ui, t.grid_line);
                }
            }
        });
        footer(ui, t);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Press Esc to close").size(11.5).color(t.text_muted));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(widgets::plain("Close")).clicked() {
                    keep = false;
                }
            });
        });
    });
    keep && !resp.should_close()
}

/// A dialog's title area, in a band from edge to edge like DBeaver's wizards.
pub fn header(ui: &mut egui::Ui, t: &Tokens, title: &str, subtitle: &str) -> bool {
    header_with(ui, t, title, subtitle, |_| {})
}

/// `extra` is drawn at the right, before the close button. True = close.
fn header_with(ui: &mut egui::Ui, t: &Tokens, title: &str, subtitle: &str, extra: impl FnOnce(&mut egui::Ui)) -> bool {
    band(ui, t, |ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(title).font(fonts::semibold(15.0)).color(t.text));
            if !subtitle.is_empty() {
                ui.label(RichText::new(subtitle).size(13.0).color(t.text_secondary));
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let close = icons::tool_button(ui, Icon::Close, t.text_muted, None, "Close (Esc)", true).clicked();
            extra(ui);
            close
        })
        .inner
    })
}

/// The band behind a dialog's title. Must come first in the dialog.
fn band<R>(ui: &mut egui::Ui, t: &Tokens, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let behind = ui.painter().add(egui::Shape::Noop);
    let top = ui.cursor().top() - MARGIN;
    let out = ui.horizontal(add).inner;
    let bottom = ui.min_rect().bottom() + 12.0;
    let r = egui::Rect::from_x_y_ranges(ui.max_rect().x_range().expand(MARGIN), top..=bottom);
    let round = t.radius.saturating_mul(2);
    let corners = egui::CornerRadius { nw: round, ne: round, sw: 0, se: 0 };
    ui.painter().set(behind, egui::Shape::rect_filled(r, corners, t.dialog_header));
    ui.painter().hline(r.x_range(), bottom, egui::Stroke::new(1.0, t.border));
    ui.add_space(12.0);
    out
}

/// The line from edge to edge above a dialog's buttons.
pub fn footer(ui: &mut egui::Ui, t: &Tokens) {
    ui.add_space(16.0);
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(r.x_range().expand(MARGIN), r.top(), egui::Stroke::new(1.0, t.section_border));
    ui.add_space(12.0);
}

fn confirm_delete(ctx: &egui::Context, s: &mut AppState, id: String, t: &Tokens) -> bool {
    let name = s.connection(&id).map(|c| c.name.clone()).unwrap_or_default();
    let mut keep = true;
    let resp = egui::Modal::new(egui::Id::new("confirm-delete")).frame(modal_frame(ctx, t)).show(ctx, |ui| {
        ui.set_width(440.0);
        if header(ui, t, "Delete connection", "") {
            keep = false;
        }
        ui.add_space(12.0);
        ui.label(format!("Delete “{name}”? Its scripts stay open but lose their connection."));
        footer(ui, t);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if ui.add(widgets::danger("Delete")).clicked() {
                s.delete_connection(&id);
                keep = false;
            }
            if ui.add(widgets::plain("Cancel")).clicked() {
                keep = false;
            }
        });
    });
    keep && !resp.should_close()
}

/// Ask before closing what holds unsaved changes. Cancel (also Esc) keeps it open.
fn confirm_close(ctx: &egui::Context, s: &mut AppState, what: Closing, t: &Tokens) -> bool {
    let name = match what {
        Closing::Tab(tab) => crate::app::tab_title(s, tab).1,
        Closing::Result(id, i) => s.editors.get(&id).map(|d| d.result_name(i)).unwrap_or_default(),
    };
    let mut keep = true;
    let resp = egui::Modal::new(egui::Id::new("confirm-close")).frame(modal_frame(ctx, t)).show(ctx, |ui| {
        ui.set_width(440.0);
        if header(ui, t, "Unsaved changes", "") {
            keep = false;
        }
        ui.add_space(12.0);
        ui.label(format!("“{name}” has changes that aren't in the database yet. If you close it, they are lost."));
        footer(ui, t);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let close = widgets::danger("Close without saving");
            if ui.add(close).clicked() {
                s.actions.push(crate::state::Action::Close(what));
                keep = false;
            }
            if ui.add(widgets::plain("Cancel")).clicked() {
                keep = false;
            }
        });
    });
    keep && !resp.should_close()
}

/// Ask before statements that can destroy data in one go. "No" (also Esc) runs nothing at all.
fn confirm_dangerous(ctx: &egui::Context, s: &mut AppState, q: &DangerQuestion, t: &Tokens) -> bool {
    /// More than this many statements are summed up.
    const SHOWN: usize = 5;
    let mut answer = None;
    let (name, prod) = s.connection(&q.conn).map(|c| (c.name.clone(), c.conn_type == ConnectionType::Prod)).unwrap_or_default();
    let resp = egui::Modal::new(egui::Id::new("confirm-dangerous")).frame(modal_frame(ctx, t)).show(ctx, |ui| {
        ui.set_width(520.0);
        if header(ui, t, "Confirm query execution", &name) {
            answer = Some(false);
        }
        ui.add_space(12.0);
        if prod {
            egui::Frame::new().fill(t.conn_prod).corner_radius(t.radius).inner_margin(8).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("This is a production connection.").color(t.text));
            });
            ui.add_space(8.0);
        }
        for (danger, rows) in q.items.iter().take(SHOWN) {
            ui.label(danger.describe());
            let note = match rows {
                RowEstimate::Pending => "Estimating the number of rows…".to_string(),
                RowEstimate::Rows(1) => "About 1 row.".into(),
                RowEstimate::Rows(n) => format!("About {} rows.", group_thousands(*n)),
                RowEstimate::Unknown => String::new(),
            };
            if !note.is_empty() {
                ui.label(RichText::new(note).size(11.5).color(t.text_muted));
            }
            ui.add_space(4.0);
        }
        if q.items.len() > SHOWN {
            ui.label(format!("… and {} more dangerous statements.", q.items.len() - SHOWN));
        }
        if q.statements.len() > 1 {
            ui.label(format!("The script has {} statements; none of them has run yet.", q.statements.len()));
        }
        ui.add_space(4.0);
        ui.label("Are you sure you want to continue?");
        footer(ui, t);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let yes = widgets::danger("Yes");
            if ui.add(yes).clicked() {
                answer = Some(true);
            }
            if ui.add(widgets::plain("No")).clicked() {
                answer = Some(false);
            }
        });
    });
    if answer == Some(true) {
        // the script may have been moved to another connection behind the question
        if s.editors.get(&q.editor).is_some_and(|d| d.conn.as_deref() == Some(q.conn.as_str())) {
            s.run_statements(q.editor, q.statements.clone(), ctx);
        }
    }
    answer.is_none() && !resp.should_close()
}

fn update_dialog(ctx: &egui::Context, s: &mut AppState, t: &Tokens) -> bool {
    let Some(release) = s.update.clone() else { return false };
    let method = Method::detect();
    let (mut keep, mut install, mut skip) = (true, false, false);
    let resp = egui::Modal::new(egui::Id::new("update")).frame(modal_frame(ctx, t)).show(ctx, |ui| {
        ui.set_width(600.0);
        if header(ui, t, "Update available", &format!("RBeaver {} · you have {}", release.version, crate::update::VERSION)) {
            keep = false;
        }
        ui.add_space(12.0);
        egui::ScrollArea::vertical().max_height(280.0).auto_shrink([false, true]).show(ui, |ui| {
            ui.label(if release.notes.trim().is_empty() { "No release notes." } else { release.notes.trim() });
        });
        ui.add_space(10.0);
        let downloading = match &s.update_status {
            Status::Downloading(got, total) => {
                let part = if *total > 0 { *got as f32 / *total as f32 } else { 0.0 };
                ui.add(egui::ProgressBar::new(part).fill(t.accent).text(format!("{:.1} MB", *got as f64 / 1e6)));
                true
            }
            Status::Failed(e) => {
                ui.label(RichText::new(format!("Update failed: {e}")).color(t.danger));
                false
            }
            _ => false,
        };
        let open: usize = s.tx.values().map(|x| x.pending).sum();
        if open > 0 && method != Method::Page {
            ui.label(RichText::new(format!("{open} uncommitted statements will be rolled back when RBeaver restarts.")).color(t.warning));
        }
        footer(ui, t);
        ui.horizontal(|ui| {
            if ui.add_enabled(!downloading, widgets::plain("Skip this version")).clicked() {
                skip = true;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let go = widgets::primary(method.button());
                install = ui.add_enabled(!downloading, go).clicked();
                if ui.add(widgets::plain("Later")).clicked() {
                    keep = false;
                }
            });
        });
    });
    if install {
        s.install_update(ctx);
    }
    if skip {
        s.skip_update();
        keep = false;
    }
    keep && !resp.should_close()
}

/// Fields of the "AI settings" dialog.
pub struct AiForm {
    key: String,
    has_key: bool,
    model: String,
    send_schema: bool,
}

fn ai_settings(ctx: &egui::Context, s: &mut AppState, f: &mut AiForm, t: &Tokens) -> bool {
    let (mut keep, mut save, mut remove) = (true, false, false);
    let resp = egui::Modal::new(egui::Id::new("ai-settings")).frame(modal_frame(ctx, t)).show(ctx, |ui| {
        ui.set_width(520.0);
        if header(ui, t, "AI settings", "Claude, by Anthropic") {
            keep = false;
        }
        ui.add_space(12.0);
        ui.label(RichText::new("API key").size(11.5).color(t.text_secondary));
        let hint = if f.has_key { s.secrets.label() } else { "Optional" };
        widgets::text_edit(ui, egui::TextEdit::singleline(&mut f.key).password(true).hint_text(hint).desired_width(f32::INFINITY));
        ui.label(
            RichText::new("Without a key, RBeaver uses your “ant auth login” sign-in or the ANTHROPIC_API_KEY variable.")
                .size(11.5)
                .color(t.text_muted),
        );
        ui.add_space(8.0);
        ui.label(RichText::new("Model").size(11.5).color(t.text_secondary));
        let models = &crate::ai::MODELS;
        let name = models.iter().find(|(id, _)| *id == f.model).map_or(f.model.clone(), |(_, n)| n.to_string());
        widgets::combo("ai-model").width(220.0).selected_text(name).show_ui(ui, |ui| {
            for (id, name) in models {
                ui.selectable_value(&mut f.model, id.to_string(), *name);
            }
        });
        ui.add_space(8.0);
        widgets::checkbox(ui, &mut f.send_schema, "Send table and column names with new conversations");
        ui.add_space(8.0);
        ui.label(
            RichText::new(
                "Your questions, and any query you attach with its error message, go to Anthropic and are billed to your account. \
                 Rows and passwords are never sent. SQL from the assistant is never run by itself.",
            )
            .size(12.0)
            .color(t.text_secondary),
        );
        footer(ui, t);
        ui.horizontal(|ui| {
            if s.settings.ai_enabled && ui.add(widgets::plain("Turn off AI")).clicked() {
                remove = true;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let ok = widgets::primary("Save");
                save = ui.add(ok).clicked();
                if ui.add(widgets::plain("Cancel")).clicked() {
                    keep = false;
                }
            });
        });
    });
    if save {
        keep = false;
        let key = f.key.trim();
        if !key.is_empty()
            && let Err(e) = s.secrets.set(crate::ai::KEY_ENTRY, key)
        {
            s.toast = Some((format!("Couldn't save the key: {e}"), false));
            return true;
        }
        s.settings.ai_enabled = true;
        s.settings.ai_model = f.model.clone();
        s.settings.ai_send_schema = f.send_schema;
        s.save_settings();
        s.ai.focus_input = true;
    }
    if remove {
        keep = false;
        s.secrets.delete(crate::ai::KEY_ENTRY);
        s.settings.ai_enabled = false;
        s.save_settings();
    }
    keep && !resp.should_close()
}

/// 1234567 → "1,234,567"
fn group_thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Ask whether to trust an SSH server seen for the first time, in ssh's own words. `None` while undecided.
fn host_key_question(ctx: &egui::Context, key: &HostKeyPrompt, t: &Tokens) -> Option<bool> {
    let mut answer = None;
    let resp = egui::Modal::new(egui::Id::new("ssh-host-key")).frame(modal_frame(ctx, t)).show(ctx, |ui| {
        ui.set_width(520.0);
        if header(ui, t, "Unknown SSH host key", &format!("{}:{}", key.host, key.port)) {
            answer = Some(false);
        }
        ui.add_space(12.0);
        ui.label(format!("The authenticity of host '{}:{}' can't be established.", key.host, key.port));
        ui.label(format!("{} key fingerprint is", key.algorithm));
        ui.label(RichText::new(&key.fingerprint).font(fonts::mono(12.0)).color(t.text));
        ui.add_space(4.0);
        ui.label("Are you sure you want to continue connecting?");
        footer(ui, t);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let yes = widgets::primary("Yes");
            if ui.add(yes).clicked() {
                answer = Some(true);
            }
            if ui.add(widgets::plain("No")).clicked() {
                answer = Some(false);
            }
        });
    });
    answer.or_else(|| resp.should_close().then_some(false))
}

/// Test the form's settings on a background thread; the result arrives in `connection`.
fn start_test(ctx: &egui::Context, s: &AppState, f: &mut ConnForm, what: Tested) {
    let mut cfg = f.cfg.clone();
    if cfg.password.is_empty() {
        cfg.password = s.secrets.get(&cfg.id).unwrap_or_default();
    }
    s.fill_ssh_password(&mut cfg);
    let port = f.port.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    let repaint = ctx.clone();
    f.test = None;
    f.testing = Some(rx);
    f.testing_what = what;
    std::thread::Builder::new()
        .name("rbeaver-test-conn".into())
        .spawn(move || {
            let _ = tx.send(match what {
                Tested::Connection => test(&cfg, &port),
                Tested::Tunnel => rbeaver_drivers::test_tunnel(&cfg),
            });
            repaint.request_repaint();
        })
        .ok();
}

fn connection(ctx: &egui::Context, s: &mut AppState, f: &mut ConnForm, t: &Tokens) -> bool {
    if let Some(rx) = &f.testing {
        match rx.try_recv() {
            Ok(res) => {
                f.testing = None;
                match res {
                    Err(DriverError::HostKey(key)) => f.host_key = Some(*key),
                    Err(DriverError::SshQuestion(q)) => f.question = Some((*q, String::new())),
                    res => {
                        f.cfg.ssh.answers.clear();
                        f.test = Some(res.map_err(|e| e.to_string()));
                    }
                }
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                f.test = Some(Err("Connection test terminated unexpectedly.".into()));
                f.testing = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
    }
    if let Some(rx) = &f.browsing {
        match rx.try_recv() {
            Ok(Some(path)) => {
                let text = path.to_string_lossy().into_owned();
                match f.browse_target {
                    BrowseTarget::DatabaseFile => {
                        f.cfg.path = text;
                        if f.cfg.name.trim().is_empty()
                            && let Some(name) = path.file_name().and_then(|n| n.to_str())
                        {
                            f.cfg.name = name.to_string();
                        }
                    }
                    BrowseTarget::CaCert => f.cfg.ssl.ca_cert = text,
                    BrowseTarget::ClientCert => f.cfg.ssl.client_cert = text,
                    BrowseTarget::ClientKey => f.cfg.ssl.client_key = text,
                    BrowseTarget::SshKey => f.cfg.ssh.key_file = text,
                    BrowseTarget::JumpKey(i) => {
                        if let Some(jump) = f.cfg.ssh.jumps.get_mut(i) {
                            jump.key_file = text;
                        }
                    }
                    BrowseTarget::TnsPath => f.cfg.oracle.tns_path = text,
                }
                f.browsing = None;
            }
            Ok(None) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                f.browsing = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
    }
    let mut keep = true;
    let mut run_test = None;
    let ssh_port_valid = !f.cfg.ssh.enabled || !f.cfg.has_host() || f.ssh_port.trim().parse::<u16>().is_ok_and(|p| p > 0);
    let asking = f.host_key.is_some() || f.question.is_some();
    let settings_valid = ssh_port_valid && f.cfg.check_properties().is_ok() && (!f.by_url || f.url_read.is_ok());
    let (mut go_on, mut finish) = (false, false);
    let resp = egui::Modal::new(egui::Id::new("connection-dialog")).frame(modal_frame(ctx, t)).show(ctx, |ui| {
        ui.set_width(820.0);
        let engine = f.cfg.engine;
        let (title, sub) = match f.step {
            0 => ("Select your database", "Create a new database connection. Select your database from the list below.".to_string()),
            _ if f.editing => (engine.label(), format!("Settings of “{}”", f.cfg.name)),
            _ => (engine.label(), "Connection settings".into()),
        };
        keep = !header_with(ui, t, title, &sub, |ui| {
            if f.step == 1 {
                ui.add_space(8.0);
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                crate::splash::paint_engine_icon(ui.painter(), rect, engine, &s.engine_icons, t);
            }
        });
        ui.add_space(12.0);
        // both steps and every settings tab keep the dialog's size
        let top = ui.cursor().top();
        if f.step == 0 {
            go_on = engine_picker(ui, f, &s.engine_icons, t, PAGE_H);
        } else {
            run_test = settings_form(ui, f, t, s.secrets.label(), ctx);
            name_row(ui, f, t, top);
        }
        footer(ui, t);

        ui.horizontal(|ui| {
            let testing = f.testing.is_some();
            if f.step == 1 {
                let label = if testing { "Testing …" } else { "Test Connection ..." };
                if ui.add_enabled(!testing && settings_valid, widgets::plain(label)).clicked() {
                    run_test = Some(Tested::Connection);
                }
                if testing {
                    ui.add(egui::Spinner::new().size(14.0).color(t.accent));
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let port_valid = !f.cfg.has_host() || f.port.trim().is_empty() || f.port.trim().parse::<u16>().is_ok_and(|p| p > 0);
                let can_finish = f.step == 1 && port_valid && settings_valid;
                finish = ui.add_enabled(can_finish, widgets::primary(if f.editing { "Save" } else { "Finish" })).clicked();
                if ui.add(widgets::plain("Cancel")).clicked() {
                    keep = false;
                }
                if !f.editing {
                    go_on |= ui.add_enabled(f.step == 0, widgets::primary("Next >")).clicked();
                    if ui.add_enabled(f.step == 1, widgets::plain("< Back")).clicked() {
                        f.step = 0;
                        f.focus_filter = true;
                        f.testing = None;
                    }
                }
            });
        });
    });
    if go_on && !asking {
        f.step = 1;
    }
    if finish {
        f.cfg.port = if !f.cfg.has_host() || f.port.trim().is_empty() { f.cfg.engine.default_port() } else { f.port.trim().parse().ok() };
        if f.cfg.name.trim().is_empty() {
            f.cfg.name = free_name(&default_name(&f.cfg), &s.connections);
        }
        let id = f.cfg.id.clone();
        let reconnect = s.sessions.contains_key(&id);
        s.add_connection(f.cfg.clone());
        if reconnect {
            s.disconnect(&id);
        }
        if rbeaver_drivers::is_supported(f.cfg.engine) {
            s.connect(&id, ctx);
        }
        keep = false;
    }
    let mut close = resp.should_close();
    if let Some(key) = &f.host_key {
        close = false; // Esc answers the question on top, not the form
        if let Some(trust) = host_key_question(ctx, key, t) {
            let outcome = if trust { rbeaver_drivers::trust_host_key(key) } else { Err(key.to_string()) };
            f.host_key = None;
            match outcome {
                Ok(()) => run_test = Some(f.testing_what),
                Err(e) => f.test = Some(Err(e)),
            }
        }
    }
    if let Some((q, input)) = &mut f.question {
        close = false;
        if let Some(answer) = ssh_question(ctx, q, input, t) {
            match answer {
                Some(text) => {
                    f.cfg.ssh.answers.retain(|(key, _)| *key != q.key());
                    f.cfg.ssh.answers.push((q.key(), text));
                    run_test = Some(f.testing_what);
                }
                None => {
                    f.cfg.ssh.answers.clear();
                    f.test = Some(Err(q.to_string()));
                }
            }
            f.question = None;
        }
    }
    if let Some(what) = run_test {
        start_test(ctx, s, f, what);
    }
    keep && !close
}

/// Height of the wizard's pages.
const PAGE_H: f32 = 480.0;

/// What DBeaver calls a connection that isn't given a name: "PostgreSQL@localhost", or the name of the file.
fn default_name(cfg: &ConnectionConfig) -> String {
    let (engine, host) = (cfg.engine.label(), cfg.host.trim());
    if cfg.engine.is_file_based() {
        let file = std::path::Path::new(cfg.path.trim()).file_name().and_then(|n| n.to_str());
        return file.filter(|n| !n.is_empty()).unwrap_or(engine).to_string();
    }
    if cfg.has_host() && !host.is_empty() { format!("{engine}@{host}") } else { engine.to_string() }
}

/// `name`, or "name 2", "name 3" … when a connection has it already.
fn free_name(name: &str, taken: &[ConnectionConfig]) -> String {
    let free = |n: &str| !taken.iter().any(|c| c.name == n);
    if free(name) {
        return name.to_string();
    }
    (2..).map(|i| format!("{name} {i}")).find(|n| free(n)).unwrap_or_default()
}

/// DBeaver's "Connection name" line at the bottom of the settings.
fn name_row(ui: &mut egui::Ui, f: &mut ConnForm, t: &Tokens, top: f32) {
    let used = ui.cursor().top() - top;
    ui.add_space((PAGE_H - 34.0 - used).max(8.0));
    ui.horizontal(|ui| {
        label_cell(ui, t, "Connection name:");
        let hint = default_name(&f.cfg);
        widgets::text_edit(ui, egui::TextEdit::singleline(&mut f.cfg.name).hint_text(hint).desired_width(f32::INFINITY));
    });
}

const LABEL_W: f32 = 150.0;

/// A field's label in a column of its own.
fn label_cell(ui: &mut egui::Ui, t: &Tokens, text: &str) {
    ui.allocate_ui_with_layout(Vec2::new(LABEL_W, 30.0), Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_width(LABEL_W);
        ui.label(RichText::new(text).color(t.text));
    });
}

/// The bold name of a group of fields ("Server", "Authentication").
fn group_title(ui: &mut egui::Ui, t: &Tokens, text: &str) {
    ui.label(RichText::new(text).font(fonts::semibold(12.0)).color(t.text));
    ui.add_space(4.0);
}

/// DBeaver's driver categories, as far as RBeaver has engines for them.
const CATEGORIES: [&str; 5] = ["All", "Popular", "SQL", "Analytical", "Embedded"];

fn in_category(e: Engine, category: &str) -> bool {
    match category {
        "Popular" => matches!(e, Engine::Postgres | Engine::MySql | Engine::MariaDb | Engine::Sqlite | Engine::SqlServer | Engine::Oracle),
        "SQL" => !matches!(e, Engine::ClickHouse),
        "Analytical" => matches!(e, Engine::ClickHouse | Engine::DuckDb),
        "Embedded" => e.is_file_based(),
        _ => true,
    }
}

/// DBeaver's first wizard page: categories at the left, a filter and the databases at the right. True = go on.
fn engine_picker(
    ui: &mut egui::Ui,
    f: &mut ConnForm,
    engine_icons: &std::collections::HashMap<Engine, egui::TextureHandle>,
    t: &Tokens,
    height: f32,
) -> bool {
    const SIDE_W: f32 = 163.0;
    const FILTER_H: f32 = 40.0;
    const TILE: Vec2 = Vec2::new(104.0, 112.0);
    let (area, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let list = egui::Rect::from_min_max(area.min + Vec2::new(SIDE_W, FILTER_H), area.max);
    let per_row = ((list.width() - 20.0) / TILE.x).floor().max(1.0) as usize;

    // Enter goes on and the arrow keys move the selection, also while the filter has the keyboard
    let typing = !f.engine_filter.is_empty();
    let (mut step, go) = ui.input_mut(|i| {
        let mut key = |k| i.consume_key(egui::Modifiers::NONE, k);
        let down = key(egui::Key::ArrowDown) as isize - key(egui::Key::ArrowUp) as isize;
        let right = if typing { 0 } else { key(egui::Key::ArrowRight) as isize - key(egui::Key::ArrowLeft) as isize };
        (down * per_row as isize + right, key(egui::Key::Enter))
    });

    let filter = egui::Rect::from_min_size(egui::pos2(list.left() + 4.0, area.top()), Vec2::new(list.width() - 40.0, 30.0));
    let edit = egui::TextEdit::singleline(&mut f.engine_filter).hint_text("Type part of database/driver name to filter");
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(filter));
    let edit = widgets::text_edit(&mut child, edit.desired_width(f32::INFINITY));
    if std::mem::take(&mut f.focus_filter) {
        edit.request_focus();
    }
    let clear = egui::Rect::from_center_size(egui::pos2(area.right() - 16.0, filter.center().y), Vec2::splat(24.0));
    if typing && crate::editor::icon_button(ui, clear, Icon::Close, t.accent, "Clear", true).clicked() {
        f.engine_filter.clear();
    }

    for (i, name) in CATEGORIES.into_iter().enumerate() {
        let r = egui::Rect::from_min_size(egui::pos2(area.left(), list.top() + 16.0 + i as f32 * 26.0), Vec2::new(SIDE_W, 26.0));
        let resp = ui.interact(r, ui.id().with(("category", name)), Sense::click());
        let on = f.category == name;
        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, on, name));
        let icon = if i < 2 { Icon::Database } else { Icon::FolderFilled };
        section_tab(ui, t, r, &resp, icon, name, on);
        if resp.clicked() {
            f.category = name;
        }
    }

    ui.painter().rect_filled(list, 0.0, t.panel);
    ui.painter().vline(list.left(), list.y_range(), egui::Stroke::new(1.0, t.section_border));
    let needle = f.engine_filter.trim().to_lowercase();
    let shown: Vec<Engine> =
        Engine::ALL.into_iter().filter(|e| in_category(*e, f.category) && e.label().to_lowercase().contains(&needle)).collect();
    // what Next opens is always one of the databases on screen
    if let Some(first) = shown.first()
        && !shown.contains(&f.cfg.engine)
    {
        pick(f, *first);
        step = 0;
    }
    if let Some(at) = shown.iter().position(|e| *e == f.cfg.engine)
        && let Some(e) = at.checked_add_signed(step).and_then(|i| shown.get(i))
        && step != 0
    {
        pick(f, *e);
    }
    if shown.is_empty() {
        let font = egui::FontId::proportional(13.0);
        ui.painter().text(list.center(), egui::Align2::CENTER_CENTER, "No matching databases", font, t.text_secondary);
        return false;
    }
    let mut chosen = go;
    for (i, e) in shown.into_iter().enumerate() {
        let at = Vec2::new((i % per_row) as f32 * TILE.x, (i / per_row) as f32 * TILE.y);
        let r = egui::Rect::from_min_size(list.min + Vec2::new(8.0, 8.0) + at, TILE).shrink(3.0);
        let resp = ui.interact(r, ui.id().with(("engine", e)), Sense::click());
        let on = f.cfg.engine == e;
        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, on, e.label()));
        let p = ui.painter();
        if on {
            p.rect_filled(r, f32::from(t.radius), t.tree_selection);
        } else if resp.hovered() {
            p.rect_filled(r, f32::from(t.radius), t.hover);
        }
        let logo = egui::Rect::from_center_size(egui::pos2(r.center().x, r.top() + 40.0), Vec2::splat(56.0));
        crate::splash::paint_engine_icon(p, logo, e, engine_icons, t);
        let color = if on { t.tree_selection_text } else { t.text };
        p.text(
            egui::pos2(r.center().x, r.bottom() - 18.0),
            egui::Align2::CENTER_CENTER,
            e.label(),
            egui::FontId::proportional(12.0),
            color,
        );
        if resp.clicked() && !on {
            pick(f, e);
        }
        chosen |= resp.double_clicked();
    }
    chosen
}

/// One entry of DBeaver's vertical tabs (the table editor's sections, the wizard's categories).
pub fn section_tab(ui: &egui::Ui, t: &Tokens, r: egui::Rect, resp: &egui::Response, icon: Icon, name: &str, on: bool) {
    let p = ui.painter();
    p.rect_filled(r, 0.0, if on { t.panel } else { t.section_bg });
    if !on && resp.hovered() {
        p.rect_filled(r, 0.0, t.hover);
    }
    let edge = egui::Stroke::new(1.0, t.section_border);
    p.hline(r.x_range(), r.bottom() - 0.5, edge);
    if on {
        p.hline(r.x_range(), r.top() - 0.5, edge);
    } else {
        p.vline(r.right() - 0.5, r.y_range(), edge);
    }
    let color = if on { t.accent } else { t.icon };
    icons::paint(p, egui::Rect::from_center_size(egui::pos2(r.left() + 13.0, r.center().y), Vec2::splat(15.0)), icon, color);
    let font = if on { fonts::semibold(fonts::UI_SIZE) } else { egui::FontId::proportional(fonts::UI_SIZE) };
    p.text(egui::pos2(r.left() + 26.0, r.center().y), egui::Align2::LEFT_CENTER, name, font, t.text);
}

fn pick(f: &mut ConnForm, e: Engine) {
    let fresh = ConnectionConfig::new(f.cfg.name.clone(), e);
    f.port = fresh.port.map(|p| p.to_string()).unwrap_or_default();
    f.cfg = ConnectionConfig { id: f.cfg.id.clone(), ..fresh };
    f.ssh_port = f.cfg.ssh.port.to_string();
    f.page = SettingsPage::Main;
    f.by_url = false;
    f.test = None;
    f.testing = None;
    f.browsing = None;
}

/// Returns the test to run when one of the page's own buttons asks for it.
fn settings_form(ui: &mut egui::Ui, f: &mut ConnForm, t: &Tokens, secrets_label: &str, ctx: &egui::Context) -> Option<Tested> {
    let e = f.cfg.engine;
    if !rbeaver_drivers::is_supported(e) {
        egui::Frame::new()
            .fill(t.pending)
            .stroke(egui::Stroke::new(1.0, t.warning.gamma_multiply(0.45)))
            .corner_radius(t.radius)
            .inner_margin(10)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    icons::icon(ui, Icon::Info, t.warning, 16.0);
                    ui.label(format!(
                        "The {} driver isn't bundled yet. You can save the connection now; it will connect once the driver ships.",
                        e.label()
                    ));
                });
            });
        ui.add_space(10.0);
    }
    if !e.is_file_based() {
        settings_tabs(ui, f, t);
        if f.page == SettingsPage::Properties {
            properties_page(ui, f, t);
            test_result(ui, f, t);
            return None;
        }
        if f.page == SettingsPage::Ssl {
            ssl_page(ui, f, t, ctx);
            test_result(ui, f, t);
            return None;
        }
        if f.page == SettingsPage::Ssh {
            let run = ssh_page(ui, f, t, secrets_label, ctx);
            test_result(ui, f, t);
            return run.then_some(Tested::Tunnel);
        }
    }
    let port_invalid = f.cfg.has_host() && !f.port.trim().is_empty() && f.port.trim().parse::<u16>().is_err();
    let row = |ui: &mut egui::Ui, label: &str, add: &mut dyn FnMut(&mut egui::Ui)| {
        ui.horizontal(|ui| {
            label_cell(ui, t, label);
            add(ui);
        });
        ui.add_space(3.0);
    };
    if e.is_file_based() {
        group_title(ui, t, "General");
        // DuckDB also opens data files and folders of them
        let hint = if e == Engine::DuckDb { "~/dev/app.duckdb, or CSV / Parquet / JSON files: ~/data" } else { "~/dev/app.db" };
        let browsing = f.browsing.is_some();
        let mut pick = false;
        row(ui, "Path:", &mut |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                pick = ui.add_enabled(!browsing, widgets::plain("Open ...")).clicked();
                widgets::text_edit(ui, wide_edit(&mut f.cfg.path).hint_text(hint));
            });
        });
        if pick {
            browse(f, ctx, BrowseTarget::DatabaseFile, format!("Select {} database file", e.label()));
        }
    } else {
        group_title(ui, t, "Server");
        if e == Engine::Oracle {
            oracle_type_row(ui, f, t);
        }
        url_rows(ui, f, t);
        if f.cfg.has_host() {
            row(ui, "Host:", &mut |ui| {
                if f.by_url {
                    ui.disable();
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    widgets::text_edit(ui, egui::TextEdit::singleline(&mut f.port).desired_width(96.0));
                    ui.label(RichText::new("Port:").color(if port_invalid { t.danger } else { t.text }));
                    widgets::text_edit(ui, wide_edit(&mut f.cfg.host));
                });
            });
            if port_invalid {
                row(ui, "", &mut |ui| {
                    ui.label(RichText::new("Port must be a number between 1 and 65535.").color(t.danger));
                });
            }
        }
        if e == Engine::Oracle {
            oracle_database_rows(ui, f, t, ctx);
        } else {
            row(ui, "Database:", &mut |ui| {
                if f.by_url {
                    ui.disable();
                }
                widgets::text_edit(ui, wide_edit(&mut f.cfg.database));
            });
        }
        ui.add_space(8.0);
        group_title(ui, t, "Authentication");
        row(ui, "Username:", &mut |ui| {
            widgets::text_edit(ui, wide_edit(&mut f.cfg.user).desired_width(FIELD_W));
            if e == Engine::Oracle {
                ui.label("Role:");
                let role = &mut f.cfg.oracle.role;
                widgets::combo("oracle-role").width(120.0).selected_text(role.label()).show_ui(ui, |ui| {
                    for r in rbeaver_core::OracleRole::ALL {
                        ui.selectable_value(role, r, r.label());
                    }
                });
            }
        });
        row(ui, "Password:", &mut |ui| {
            widgets::text_edit(ui, wide_edit(&mut f.cfg.password).password(true).desired_width(FIELD_W));
            ui.label(RichText::new(format!("{secrets_label} · never written to connections.toml")).size(12.0).color(t.text_muted));
        });
    }
    ui.add_space(8.0);
    group_title(ui, t, "Connection details");
    row(ui, "Connection type:", &mut |ui| {
        let kind = &mut f.cfg.conn_type;
        let before = *kind;
        widgets::combo("connection-type").width(160.0).selected_text(kind.label()).show_ui(ui, |ui| {
            for k in ConnectionType::ALL {
                ui.selectable_value(kind, k, k.label());
            }
        });
        if *kind == ConnectionType::Prod && before != *kind {
            f.cfg.read_only = true; // safe by default; can be unticked
        }
        ui.add_space(8.0);
        widgets::checkbox(ui, &mut f.cfg.read_only, "Read-only connection");
    });
    test_result(ui, f, t);
    None
}

/// "Connect by" and the URL (reference: `light-08-connect-wizard-postgres-main.png`). Only the fields are saved: a URL is
/// taken apart as it is typed.
fn url_rows(ui: &mut egui::Ui, f: &mut ConnForm, t: &Tokens) {
    let typed = ConnectionConfig { port: f.port.trim().parse().ok(), ..f.cfg.clone() };
    let Some(mut shown) = properties::url(&typed) else { return };
    ui.horizontal(|ui| {
        label_cell(ui, t, "Connect by:");
        if widgets::radio(ui, !f.by_url, "Host").clicked() {
            f.by_url = false;
        }
        if widgets::radio(ui, f.by_url, "URL").clicked() && !f.by_url {
            (f.by_url, f.url, f.url_read) = (true, shown.clone(), Ok(Vec::new()));
        }
    });
    ui.add_space(3.0);
    ui.horizontal(|ui| {
        label_cell(ui, t, "URL:");
        if !f.by_url {
            ui.disable();
        }
        let text = if f.by_url { &mut f.url } else { &mut shown };
        if widgets::text_edit(ui, wide_edit(text)).changed() && f.by_url {
            f.url_read = properties::apply_url(&mut f.cfg, &f.url);
            if f.url_read.is_ok() {
                f.port = f.cfg.port.map(|p| p.to_string()).unwrap_or_default();
            }
        }
    });
    ui.add_space(3.0);
    let (message, color) = match &f.url_read {
        _ if !f.by_url => return,
        Ok(unused) if unused.is_empty() => return,
        Ok(unused) => (format!("Not used by RBeaver: {}", unused.join(", ")), t.warning),
        Err(e) => (e.clone(), t.danger),
    };
    ui.horizontal(|ui| {
        label_cell(ui, t, "");
        ui.label(RichText::new(message).color(color));
    });
}

/// DBeaver's "Driver properties": names and values; the description is the tooltip. An empty value is the default, shown grey.
fn properties_page(ui: &mut egui::Ui, f: &mut ConnForm, t: &Tokens) {
    const NAME_W: f32 = 220.0;
    let (head, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::hover());
    let p = ui.painter();
    p.rect(head, 0.0, t.grid_header, egui::Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
    p.vline(head.left() + NAME_W, head.y_range(), egui::Stroke::new(1.0, t.border));
    for (text, x) in [("Name", 8.0), ("Value", NAME_W + 8.0)] {
        let at = egui::pos2(head.left() + x, head.center().y);
        p.text(at, egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(fonts::UI_SIZE), t.text);
    }
    ui.add_space(4.0);
    for prop in properties::of(f.cfg.engine) {
        let mut value = f.cfg.properties.get(prop.name).cloned().unwrap_or_default();
        let before = value.clone();
        ui.horizontal(|ui| {
            let name = ui.allocate_ui_with_layout(Vec2::new(NAME_W, 30.0), Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_width(NAME_W);
                ui.add_space(8.0);
                ui.label(RichText::new(prop.name).color(t.text)).on_hover_text(prop.help)
            });
            let choices: &[&str] = match prop.kind {
                properties::Kind::Bool => &["true", "false"],
                properties::Kind::Choice(all) => all,
                _ => &[],
            };
            if choices.is_empty() {
                let edit = wide_edit(&mut value).hint_text(prop.default);
                widgets::text_edit(ui, edit).labelled_by(name.inner.id).on_hover_text(prop.help);
            } else {
                let now = if value.is_empty() { prop.default } else { value.as_str() }.to_string();
                let list = widgets::combo(("property", prop.name)).width(160.0).selected_text(&now).show_ui(ui, |ui| {
                    for c in choices {
                        if ui.selectable_label(*c == now, *c).clicked() {
                            value = if *c == prop.default { String::new() } else { c.to_string() };
                        }
                    }
                });
                list.response.labelled_by(name.inner.id).on_hover_text(prop.help);
            }
        });
        if value != before {
            if value.trim().is_empty() {
                f.cfg.properties.remove(prop.name);
            } else {
                f.cfg.properties.insert(prop.name.into(), value);
            }
        }
    }
    if let Err(e) = f.cfg.check_properties() {
        ui.add_space(4.0);
        ui.label(RichText::new(e).color(t.danger));
    }
}

/// A text box as wide as the space that is left.
fn wide_edit(text: &mut String) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(text).desired_width(f32::INFINITY)
}

/// Width of the user name and password boxes.
const FIELD_W: f32 = 280.0;

/// DBeaver's "Connection Type" of an Oracle connection: Basic, TNS or Custom.
fn oracle_type_row(ui: &mut egui::Ui, f: &mut ConnForm, t: &Tokens) {
    ui.horizontal(|ui| {
        label_cell(ui, t, "Connection Type:");
        let connect = &mut f.cfg.oracle.connect;
        widgets::combo("oracle-connect").width(140.0).selected_text(connect.label()).show_ui(ui, |ui| {
            for c in rbeaver_core::OracleConnect::ALL {
                ui.selectable_value(connect, c, c.label());
            }
        });
    });
    ui.add_space(3.0);
}

/// What names the Oracle database: a service name or SID, a TNS alias and its folder, or a whole connect string.
fn oracle_database_rows(ui: &mut egui::Ui, f: &mut ConnForm, t: &Tokens, ctx: &egui::Context) {
    use rbeaver_core::OracleConnect;
    match f.cfg.oracle.connect {
        OracleConnect::Basic => {
            ui.horizontal(|ui| {
                label_cell(ui, t, "Database:");
                let sid = &mut f.cfg.oracle.sid;
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let text = if *sid { "SID" } else { "Service Name" };
                    widgets::combo("oracle-sid").width(130.0).selected_text(text).show_ui(ui, |ui| {
                        ui.selectable_value(sid, true, "SID");
                        ui.selectable_value(sid, false, "Service Name");
                    });
                    widgets::text_edit(ui, wide_edit(&mut f.cfg.database).hint_text("FREEPDB1"));
                });
            });
        }
        OracleConnect::Tns => {
            ui.horizontal(|ui| {
                label_cell(ui, t, "Network Alias:");
                widgets::text_edit(ui, wide_edit(&mut f.cfg.database));
            });
            ui.add_space(3.0);
            let mut pick = false;
            ui.horizontal(|ui| {
                label_cell(ui, t, "TNS Path:");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    pick = icons::tool_button(ui, Icon::Folder, t.accent, None, "Browse…", f.browsing.is_none()).clicked();
                    widgets::text_edit(ui, wide_edit(&mut f.cfg.oracle.tns_path).hint_text("Folder with tnsnames.ora (empty: TNS_ADMIN)"));
                });
            });
            if pick {
                browse(f, ctx, BrowseTarget::TnsPath, "Select the folder with tnsnames.ora".into());
            }
        }
        OracleConnect::Custom => {
            ui.horizontal(|ui| {
                label_cell(ui, t, "Connect string:");
                widgets::text_edit(ui, wide_edit(&mut f.cfg.database).hint_text("tcps://db.example.com:2484/service"));
            });
        }
    }
    ui.add_space(3.0);
}

fn test_result(ui: &mut egui::Ui, f: &ConnForm, t: &Tokens) {
    if let Some(res) = &f.test {
        ui.add_space(10.0);
        let (ok, msg) = match res {
            Ok(v) => (true, format!("Connected · {v}")),
            Err(e) => (false, e.clone()),
        };
        let border = if ok { t.success.gamma_multiply(0.5) } else { t.danger.gamma_multiply(0.5) };
        egui::Frame::new()
            .fill(if ok { t.selection } else { t.pending })
            .stroke(egui::Stroke::new(1.0, border))
            .corner_radius(t.radius)
            .inner_margin(10)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    icons::icon(ui, if ok { Icon::Check } else { Icon::Close }, if ok { t.success } else { t.danger }, 16.0);
                    ui.add(egui::Label::new(msg).wrap());
                });
            });
    }
}

/// Open a native file picker on a worker thread; the result lands in `target` (see `connection`).
fn browse(f: &mut ConnForm, ctx: &egui::Context, target: BrowseTarget, title: String) {
    let (tx, rx) = std::sync::mpsc::channel();
    let repaint = ctx.clone();
    f.browsing = Some(rx);
    f.browse_target = target;
    std::thread::Builder::new()
        .name("rbeaver-browse".into())
        .spawn(move || {
            let dialog = rfd::FileDialog::new().set_title(title);
            let picked = if target == BrowseTarget::TnsPath { dialog.pick_folder() } else { dialog.pick_file() };
            let _ = tx.send(picked);
            repaint.request_repaint();
        })
        .ok();
}

/// DBeaver's tab row above the connection settings: Main, then the network handlers. SSH is added with "+ SSH" at the
/// right and removed with the × on its tab.
fn settings_tabs(ui: &mut egui::Ui, f: &mut ConnForm, t: &Tokens) {
    let font = egui::FontId::proportional(fonts::UI_SIZE);
    let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::hover());
    let p = ui.painter().clone();
    p.hline(row.x_range(), row.bottom() - 0.5, egui::Stroke::new(1.0, t.border));
    let mut x = row.left();
    let has_ssh = f.cfg.ssh.enabled && f.cfg.has_host();
    let pages = [
        (SettingsPage::Main, "Main"),
        (SettingsPage::Properties, "Driver properties"),
        (SettingsPage::Ssh, "SSH"),
        (SettingsPage::Ssl, "SSL"),
    ];
    for (page, label) in pages {
        if page == SettingsPage::Properties && properties::of(f.cfg.engine).is_empty() {
            continue;
        }
        // Oracle has no SSL modes: TLS is chosen in the TNS entry or the connect string
        if page == SettingsPage::Ssh && !has_ssh || page == SettingsPage::Ssl && f.cfg.engine == Engine::Oracle {
            continue;
        }
        let closable = page == SettingsPage::Ssh && f.page == page;
        let g = p.layout_no_wrap(label.to_owned(), font.clone(), t.text);
        let width = g.size().x + if closable { 38.0 } else { 16.0 };
        let r = egui::Rect::from_min_size(egui::pos2(x, row.top()), Vec2::new(width, 30.0));
        let resp = ui.interact(r, ui.id().with(("conn-page", label)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, f.page == page, label));
        if f.page == page {
            p.rect_filled(r, 0.0, t.tab_active);
            p.rect_stroke(r, 0.0, egui::Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
            p.rect_filled(egui::Rect::from_min_size(r.min, Vec2::new(r.width(), 2.0)), 0.0, t.focus);
        }
        p.galley(egui::pos2(r.left() + 8.0, r.center().y - g.size().y / 2.0), g, t.text);
        if resp.clicked() {
            f.page = page;
        }
        if closable {
            let x_rect = egui::Rect::from_center_size(egui::pos2(r.right() - 13.0, r.center().y), Vec2::splat(16.0));
            let close = ui.interact(x_rect, ui.id().with("remove-ssh"), Sense::click()).on_hover_text("Remove");
            close.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Remove SSH"));
            if close.hovered() {
                p.rect_filled(x_rect, 2.0, t.hover);
            }
            icons::paint(&p, x_rect.shrink(2.0), Icon::Close, t.text);
            if close.clicked() {
                f.cfg.ssh.enabled = false;
                f.page = SettingsPage::Main;
            }
        }
        x = r.right();
    }
    if !f.cfg.ssh.enabled && f.cfg.has_host() {
        let g = p.layout_no_wrap("SSH".to_owned(), font, t.text);
        let r = egui::Rect::from_min_max(egui::pos2(row.right() - g.size().x - 34.0, row.top() + 2.0), row.max - Vec2::new(0.0, 3.0));
        let add = ui.interact(r, ui.id().with("add-ssh"), Sense::click()).on_hover_text("Add an SSH tunnel");
        add.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Add SSH"));
        if add.hovered() {
            p.rect_filled(r, 2.0, t.hover);
        }
        let plus = egui::Rect::from_center_size(egui::pos2(r.left() + 13.0, r.center().y), Vec2::splat(14.0));
        icons::paint(&p, plus, Icon::Plus, t.success);
        p.galley(egui::pos2(r.left() + 26.0, r.center().y - g.size().y / 2.0), g, t.text);
        if add.clicked() {
            f.cfg.ssh.enabled = true;
            f.page = SettingsPage::Ssh;
        }
    }
    ui.add_space(8.0);
}

/// DBeaver's SSH tab (references: `light-17-connect-ssh-tab.png`, `light-18-connect-ssh-auth-methods.png`). The advanced
/// settings and variables aren't supported yet and are left out. True = test the tunnel.
fn ssh_page(ui: &mut egui::Ui, f: &mut ConnForm, t: &Tokens, secrets_label: &str, ctx: &egui::Context) -> bool {
    ui.label(RichText::new("Settings").font(fonts::semibold(11.5)).color(t.text));
    ui.add_space(4.0);
    let browsing = f.browsing.is_some();
    let testing = f.testing.is_some();
    let port = f.ssh_port.trim().parse::<u16>().ok().filter(|p| *p > 0);
    let mut pick = None;
    if ssh_server(ui, "ssh-form", &mut f.cfg.ssh, Some(&mut f.ssh_port), t, browsing) {
        pick = Some(BrowseTarget::SshKey);
    }
    ui.add_space(6.0);
    let jumps = &mut f.cfg.ssh.jumps;
    egui::CollapsingHeader::new("Jump servers").id_salt(("ssh-jumps", !jumps.is_empty())).default_open(!jumps.is_empty()).show(ui, |ui| {
        let mut gone = None;
        for (i, jump) in jumps.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("Jump server {}", i + 1)).font(fonts::semibold(11.5)).color(t.text));
                if ui.small_button("Delete").clicked() {
                    gone = Some(i);
                }
            });
            if ssh_server(ui, &format!("ssh-jump-{i}"), jump, None, t, browsing) {
                pick = Some(BrowseTarget::JumpKey(i));
            }
            ui.add_space(6.0);
        }
        if let Some(i) = gone {
            jumps.remove(i);
        }
        if ui.button("Add jump server").clicked() {
            jumps.push(rbeaver_core::SshConfig::default());
        }
    });
    if let Some(target) = pick {
        browse(f, ctx, target, "Select private key".into());
    }
    ui.add_space(6.0);
    let note = if f.cfg.ssh.save_credentials { secrets_label } else { "Kept for this session only" };
    ui.label(RichText::new(format!("{note} · never written to connections.toml")).size(11.0).color(t.text_muted));
    ui.add_space(8.0);
    ui.add_enabled(!testing && port.is_some(), widgets::plain("Test tunnel configuration")).clicked()
}

/// Address and sign-in of one SSH server. `port_text` is the text of the port field, where it is checked by the dialog.
/// True = pick the private key.
fn ssh_server(
    ui: &mut egui::Ui,
    id: &str,
    ssh: &mut rbeaver_core::SshConfig,
    port_text: Option<&mut String>,
    t: &Tokens,
    browsing: bool,
) -> bool {
    use rbeaver_core::SshAuth;
    let mut pick = false;
    egui::Grid::new(id.to_string()).num_columns(2).striped(false).spacing([16.0, 8.0]).min_row_height(30.0).min_col_width(LABEL_W).show(
        ui,
        |ui| {
            ui.label("Host/IP:");
            ui.horizontal(|ui| {
                let port_w = 78.0;
                widgets::text_edit(ui, egui::TextEdit::singleline(&mut ssh.host).desired_width(ui.available_width() - port_w - 42.0));
                match port_text {
                    Some(text) => {
                        let valid = text.trim().parse::<u16>().is_ok_and(|p| p > 0);
                        ui.label(RichText::new("Port:").color(if valid { t.text } else { t.danger }));
                        if widgets::text_edit(ui, egui::TextEdit::singleline(text).desired_width(port_w)).changed()
                            && let Ok(p) = text.trim().parse()
                        {
                            ssh.port = p;
                        }
                    }
                    None => {
                        ui.label("Port:");
                        widgets::number(ui, Vec2::new(port_w, 28.0), egui::DragValue::new(&mut ssh.port).range(1..=u16::MAX));
                    }
                }
            });
            ui.end_row();
            ui.label("User Name:");
            widgets::text_edit(ui, egui::TextEdit::singleline(&mut ssh.user).desired_width(f32::INFINITY));
            ui.end_row();
            ui.label("Authentication Method:");
            widgets::combo((id, "auth")).width(120.0).selected_text(ssh.auth.label()).show_ui(ui, |ui| {
                for a in SshAuth::ALL {
                    ui.selectable_value(&mut ssh.auth, a, a.label());
                }
            });
            ui.end_row();
            if ssh.auth == SshAuth::PublicKey {
                ui.label("Private Key:");
                ui.horizontal(|ui| {
                    let w = ui.available_width() - 40.0;
                    widgets::text_edit(ui, egui::TextEdit::singleline(&mut ssh.key_file).hint_text("~/.ssh/id_ed25519").desired_width(w));
                    pick = icons::tool_button(ui, Icon::Folder, t.accent, None, "Browse…", !browsing).clicked();
                });
                ui.end_row();
            }
            if ssh.auth != SshAuth::Agent {
                ui.label(if ssh.auth == SshAuth::PublicKey { "Passphrase:" } else { "Password:" });
                ui.horizontal(|ui| {
                    let w = ui.available_width() - 140.0;
                    widgets::text_edit(ui, egui::TextEdit::singleline(&mut ssh.password).password(true).desired_width(w));
                    widgets::checkbox(ui, &mut ssh.save_credentials, "Save credentials");
                });
                ui.end_row();
            }
        },
    );
    pick
}

/// A question of an SSH server, such as "Verification code:". `Some(None)` = cancelled.
fn ssh_question(ctx: &egui::Context, q: &SshQuestion, input: &mut String, t: &Tokens) -> Option<Option<String>> {
    let mut answer = None;
    let resp = egui::Modal::new(egui::Id::new("ssh-question")).frame(modal_frame(ctx, t)).show(ctx, |ui| {
        ui.set_width(420.0);
        if header(ui, t, "SSH sign-in", &format!("{}@{}:{}", q.user, q.host, q.port)) {
            answer = Some(None);
        }
        ui.add_space(12.0);
        if q.rejected {
            ui.label(RichText::new("The server didn't accept the answer. Try again.").color(t.danger));
        }
        ui.label(&q.prompt);
        let field = widgets::text_edit(ui, egui::TextEdit::singleline(input).password(!q.echo).desired_width(f32::INFINITY));
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if !enter {
            field.request_focus();
        }
        footer(ui, t);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let ok = widgets::primary("OK");
            if (ui.add_enabled(!input.trim().is_empty(), ok).clicked() || enter) && !input.trim().is_empty() {
                answer = Some(Some(input.trim().to_string()));
            }
            if ui.add(widgets::plain("Cancel")).clicked() {
                answer = Some(None);
            }
        });
    });
    answer.or_else(|| resp.should_close().then_some(None))
}

/// DBeaver's SSL tab (reference: `design/reference/dbeaver-26.3-linux/light-15-connect-ssl-tab.png`): Parameters
/// (CA certificate, client certificate, client private key) and Advanced (SSL mode). DBeaver's "SSL Factory" is a
/// Java class name with no meaning here, so it is left out.
fn ssl_page(ui: &mut egui::Ui, f: &mut ConnForm, t: &Tokens, ctx: &egui::Context) {
    let section = |ui: &mut egui::Ui, title: &str| {
        ui.label(RichText::new(title).font(fonts::semibold(11.5)).color(t.text));
        ui.add_space(4.0);
    };
    section(ui, "Parameters");
    let browsing = f.browsing.is_some();
    let mut pick = None;
    egui::Grid::new("ssl-form").num_columns(2).striped(false).spacing([16.0, 8.0]).min_row_height(30.0).min_col_width(LABEL_W).show(
        ui,
        |ui| {
            for (label, target) in [
                ("CA Certificate:", BrowseTarget::CaCert),
                ("Client Certificate:", BrowseTarget::ClientCert),
                ("Client Private Key:", BrowseTarget::ClientKey),
            ] {
                ui.label(label);
                ui.horizontal(|ui| {
                    let field = match target {
                        BrowseTarget::CaCert => &mut f.cfg.ssl.ca_cert,
                        BrowseTarget::ClientCert => &mut f.cfg.ssl.client_cert,
                        _ => &mut f.cfg.ssl.client_key,
                    };
                    widgets::text_edit(
                        ui,
                        egui::TextEdit::singleline(field).hint_text("PEM file").desired_width(ui.available_width() - 40.0),
                    );
                    if icons::tool_button(ui, Icon::Folder, t.accent, None, "Browse…", !browsing).clicked() {
                        pick = Some((target, label.trim_end_matches(':').to_string()));
                    }
                });
                ui.end_row();
            }
        },
    );
    if let Some((target, what)) = pick {
        browse(f, ctx, target, format!("Select {what}"));
    }
    ui.add_space(6.0);
    ui.label(RichText::new("All SSL parameters are optional.").color(t.text));
    ui.label(RichText::new("You must specify SSL certificates if they are required by your server configuration.").color(t.text));
    ui.label(RichText::new("Without a CA certificate, the operating system's trusted certificates are used.").color(t.text));
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        icons::icon(ui, Icon::Info, t.accent, 14.0);
        ui.vertical(|ui| {
            ui.label("RBeaver checks certificates according to the SSL mode: verify-ca checks the certificate chain,");
            ui.label("verify-full also the host name; prefer and require only encrypt (require with a CA file acts as verify-ca).");
        });
    });
    ui.add_space(10.0);
    section(ui, "Advanced");
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(Vec2::new(LABEL_W + 10.0, 30.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_width(LABEL_W + 10.0);
            ui.label("SSL mode:");
        });
        let current = f.cfg.ssl.mode;
        widgets::combo("ssl-mode")
            .width(140.0)
            .selected_text(if current == rbeaver_core::SslMode::Default { "(driver default: prefer)" } else { current.label() })
            .show_ui(ui, |ui| {
                for m in rbeaver_core::SslMode::ALL {
                    let text = if m == rbeaver_core::SslMode::Default { "\u{00a0}" } else { m.label() };
                    ui.selectable_value(&mut f.cfg.ssl.mode, m, text);
                }
            });
    });
}

fn test(cfg: &ConnectionConfig, port: &str) -> Result<String, DriverError> {
    let mut cfg = cfg.clone();
    let trimmed = port.trim();
    if cfg.has_host() && !trimmed.is_empty() {
        cfg.port = Some(trimmed.parse::<u16>().map_err(|_| DriverError::Connect(format!("Invalid port “{trimmed}” (expected 1–65535)")))?);
    } else if !cfg.engine.is_file_based() {
        cfg.port = cfg.engine.default_port();
    }
    let path = cfg.path.trim();
    if cfg.engine.is_file_based()
        && path != ":memory:"
        && !path.starts_with("file:")
        && !path.starts_with("~/")
        && !std::path::Path::new(path).exists()
    {
        return Err(DriverError::Connect(format!("{path} does not exist yet (it will be created on Finish)")));
    }
    rbeaver_drivers::connect(&cfg)?.server_version()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connections_get_a_name_of_their_own() {
        let mut pg = ConnectionConfig::new("", Engine::Postgres);
        pg.host = "db.internal".into();
        assert_eq!(default_name(&pg), "PostgreSQL@db.internal");
        let mut file = ConnectionConfig::new("", Engine::Sqlite);
        assert_eq!(default_name(&file), "SQLite");
        file.path = "/data/shop.db".into();
        assert_eq!(default_name(&file), "shop.db");
        let taken = [ConnectionConfig::new("shop.db", Engine::Sqlite), ConnectionConfig::new("shop.db 2", Engine::Sqlite)];
        assert_eq!(free_name("shop.db", &taken), "shop.db 3");
        assert_eq!(free_name("other.db", &taken), "other.db");
    }

    #[test]
    fn every_engine_has_a_category() {
        for e in Engine::ALL {
            assert!(CATEGORIES[1..].iter().any(|c| in_category(e, c)), "{}", e.label());
        }
    }
}
