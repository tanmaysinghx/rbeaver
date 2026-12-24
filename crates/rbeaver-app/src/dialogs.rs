//! Modal dialogs: new/edit connection wizard, preferences, shortcuts, about.

use egui::{Align, Layout, RichText, Sense, Vec2};
use rbeaver_core::mask::MaskMode;
use rbeaver_core::{ConnectionConfig, ConnectionType, DriverError, Engine, HostKeyPrompt, SshQuestion};
use rbeaver_ui::icons::{self, Icon};
use rbeaver_ui::{Theme, Tokens, fonts, theme};

use crate::state::{AppState, DangerQuestion, RowEstimate};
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
    ("Data", "Edit cell", "Double-click"),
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum SettingsPage {
    #[default]
    Main,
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
    /// A new release: what changed, and the button that installs it.
    Update,
    /// Statements that can destroy data, held back until confirmed.
    ConfirmDangerous(DangerQuestion),
    Preferences,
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
            test: None,
            testing: None,
            browsing: None,
            browse_target: BrowseTarget::DatabaseFile,
            page: SettingsPage::Main,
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
        Dialog::ConfirmDangerous(q) => confirm_dangerous(ctx, s, q, t),
        Dialog::Update => update_dialog(ctx, s, t),
        Dialog::Preferences => preferences(ctx, s, t),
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

/// Lines for "Copy details" in About ▸ System (also handy in bug reports).
pub fn system_info(s: &AppState) -> Vec<(&'static str, String)> {
    let dir = |p: Option<&std::path::PathBuf>| p.map(|p| p.display().to_string()).unwrap_or_else(|| "unavailable".into());
    vec![
        ("Version", format!("{} ({})", env!("CARGO_PKG_VERSION"), if cfg!(debug_assertions) { "debug" } else { "release" })),
        ("Platform", format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)),
        ("Renderer", "wgpu (GPU accelerated)".into()),
        ("Theme", s.theme.label().to_string()),
        (
            "Drivers",
            rbeaver_core::Engine::ALL
                .into_iter()
                .filter(|e| rbeaver_drivers::is_supported(*e))
                .map(|e| e.label())
                .collect::<Vec<_>>()
                .join(", "),
        ),
        ("Connections", s.connections.len().to_string()),
        ("Query history", format!("{} statements", s.history.entries.len())),
        ("Passwords", s.secrets.label().to_string()),
        ("Config folder", dir(s.paths.as_ref().map(|p| &p.config_dir))),
        ("Data folder", dir(s.paths.as_ref().map(|p| &p.data_dir))),
    ]
}

pub fn modal_frame(ctx: &egui::Context, t: &Tokens) -> egui::Frame {
    egui::Frame::window(ctx.global_style().as_ref())
        .fill(t.panel)
        .stroke(egui::Stroke::new(1.0, t.border))
        .corner_radius(egui::CornerRadius::same(t.radius.saturating_mul(2)))
        .inner_margin(egui::Margin::same(20))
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
                        ui.label(RichText::new("SQLite, PostgreSQL, MySQL, MariaDB, Oracle").size(12.5).color(t.text));
                    });
                    kv_row(ui, t, 110.0, "Themes", |ui| {
                        ui.label(RichText::new("Pro (dark), Studio (light), Classic").size(12.5).color(t.text));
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

        ui.add_space(12.0);
        hairline(ui, t.border);
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("© 2026 ArtCraft contributors").size(11.5).color(t.text_muted));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if ui.add(egui::Button::new("Close").min_size(Vec2::new(76.0, 28.0))).clicked() {
                    keep = false;
                }
                if *tab == AboutTab::System
                    && ui
                        .add(egui::Button::new("Copy details").min_size(Vec2::new(100.0, 28.0)))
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
        ui.add_space(12.0);
        hairline(ui, t.border);
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Press Esc to close").size(11.5).color(t.text_muted));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(egui::Button::new("Close").min_size(Vec2::new(76.0, 28.0))).clicked() {
                    keep = false;
                }
            });
        });
    });
    keep && !resp.should_close()
}

pub fn header(ui: &mut egui::Ui, t: &Tokens, title: &str, subtitle: &str) -> bool {
    let mut close = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(title).font(fonts::semibold(17.0)).color(t.text));
            if !subtitle.is_empty() {
                ui.label(RichText::new(subtitle).size(12.0).color(t.text_secondary));
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icons::tool_button(ui, Icon::Close, t.text_muted, None, "Close (Esc)", true).clicked() {
                close = true;
            }
        });
    });
    ui.add_space(10.0);
    hairline(ui, t.border);
    close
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
        ui.add_space(16.0);
        hairline(ui, t.border);
        ui.add_space(12.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if ui
                .add(
                    egui::Button::new(RichText::new("Delete").color(t.on_accent).font(fonts::semibold(12.5)))
                        .fill(t.danger)
                        .stroke(egui::Stroke::NONE)
                        .min_size(Vec2::new(80.0, 28.0)),
                )
                .clicked()
            {
                s.delete_connection(&id);
                keep = false;
            }
            if ui.add(egui::Button::new("Cancel").min_size(Vec2::new(76.0, 28.0))).clicked() {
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
        ui.add_space(16.0);
        hairline(ui, t.border);
        ui.add_space(12.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let yes = egui::Button::new(RichText::new("Yes").color(t.on_accent).font(fonts::semibold(12.5)))
                .fill(t.danger)
                .stroke(egui::Stroke::NONE)
                .min_size(Vec2::new(76.0, 28.0));
            if ui.add(yes).clicked() {
                answer = Some(true);
            }
            if ui.add(egui::Button::new("No").min_size(Vec2::new(76.0, 28.0))).clicked() {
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
        ui.add_space(12.0);
        hairline(ui, t.border);
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(!downloading, egui::Button::new("Skip this version").min_size(Vec2::new(124.0, 28.0))).clicked() {
                skip = true;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let go = egui::Button::new(RichText::new(method.button()).color(t.on_accent).font(fonts::semibold(12.5)))
                    .fill(t.accent)
                    .stroke(egui::Stroke::NONE)
                    .min_size(Vec2::new(140.0, 28.0));
                install = ui.add_enabled(!downloading, go).clicked();
                if ui.add(egui::Button::new("Later").min_size(Vec2::new(76.0, 28.0))).clicked() {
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
        ui.add(egui::TextEdit::singleline(&mut f.key).password(true).hint_text(hint).font(fonts::mono(12.5)).desired_width(f32::INFINITY));
        ui.label(
            RichText::new("Without a key, RBeaver uses your “ant auth login” sign-in or the ANTHROPIC_API_KEY variable.")
                .size(11.5)
                .color(t.text_muted),
        );
        ui.add_space(8.0);
        ui.label(RichText::new("Model").size(11.5).color(t.text_secondary));
        let models = &crate::ai::MODELS;
        let name = models.iter().find(|(id, _)| *id == f.model).map_or(f.model.clone(), |(_, n)| n.to_string());
        egui::ComboBox::from_id_salt("ai-model").width(220.0).selected_text(name).show_ui(ui, |ui| {
            for (id, name) in models {
                ui.selectable_value(&mut f.model, id.to_string(), *name);
            }
        });
        ui.add_space(8.0);
        ui.checkbox(&mut f.send_schema, "Send table and column names with new conversations");
        ui.add_space(8.0);
        ui.label(
            RichText::new(
                "Your questions, and any query you attach with its error message, go to Anthropic and are billed to your account. \
                 Rows and passwords are never sent. SQL from the assistant is never run by itself.",
            )
            .size(12.0)
            .color(t.text_secondary),
        );
        ui.add_space(12.0);
        hairline(ui, t.border);
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if s.settings.ai_enabled && ui.add(egui::Button::new("Turn off AI").min_size(Vec2::new(96.0, 28.0))).clicked() {
                remove = true;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let ok = egui::Button::new(RichText::new("Save").color(t.on_accent).font(fonts::semibold(12.5)))
                    .fill(t.accent)
                    .stroke(egui::Stroke::NONE)
                    .min_size(Vec2::new(80.0, 28.0));
                save = ui.add(ok).clicked();
                if ui.add(egui::Button::new("Cancel").min_size(Vec2::new(76.0, 28.0))).clicked() {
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
        ui.add_space(16.0);
        hairline(ui, t.border);
        ui.add_space(12.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let yes = egui::Button::new(RichText::new("Yes").color(t.on_accent).font(fonts::semibold(12.5)))
                .fill(t.accent)
                .stroke(egui::Stroke::NONE)
                .min_size(Vec2::new(76.0, 28.0));
            if ui.add(yes).clicked() {
                answer = Some(true);
            }
            if ui.add(egui::Button::new("No").min_size(Vec2::new(76.0, 28.0))).clicked() {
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
    let frame = egui::Frame::window(ctx.global_style().as_ref())
        .fill(t.panel)
        .stroke(egui::Stroke::new(1.0, t.border))
        .corner_radius(egui::CornerRadius::same(t.radius.saturating_mul(2)))
        .inner_margin(egui::Margin::same(20));
    let resp = egui::Modal::new(egui::Id::new("connection-dialog")).frame(frame).show(ctx, |ui| {
        ui.set_width(780.0);
        // Header with optional engine icon (step 1) and step indicator
        ui.horizontal(|ui| {
            if f.step == 1 {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                crate::splash::paint_engine_icon(ui.painter(), rect, f.cfg.engine, &s.engine_icons, t);
                ui.add_space(6.0);
            }
            ui.vertical(|ui| {
                let (title, sub) = if f.step == 0 {
                    ("Connect to a database", "Select the database engine for your new connection")
                } else if f.editing {
                    ("Edit connection", f.cfg.engine.label())
                } else {
                    ("Connection settings", f.cfg.engine.label())
                };
                ui.label(RichText::new(title).font(fonts::semibold(17.0)).color(t.text));
                ui.label(RichText::new(sub).size(12.0).color(t.text_secondary));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icons::tool_button(ui, Icon::Close, t.text_muted, None, "Close (Esc)", true).clicked() {
                    keep = false;
                }
                if !f.editing {
                    ui.add_space(12.0);
                    ui.allocate_ui_with_layout(Vec2::new(156.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                        step_indicator(ui, f.step, t);
                    });
                }
            });
        });
        ui.add_space(10.0);
        let r = ui.available_rect_before_wrap();
        ui.painter().hline(r.x_range(), r.top(), egui::Stroke::new(1.0, t.border));
        ui.add_space(12.0);

        if f.step == 0 {
            engine_picker(ui, f, &s.engine_icons, t);
        } else {
            run_test = settings_form(ui, f, t, s.secrets.label(), ctx);
        }

        ui.add_space(12.0);
        let r = ui.available_rect_before_wrap();
        ui.painter().hline(r.x_range(), r.top(), egui::Stroke::new(1.0, t.border));
        ui.add_space(12.0);

        ui.horizontal(|ui| {
            let testing = f.testing.is_some();
            if f.step == 0 {
                ui.label(RichText::new("Double-click an engine to continue").size(11.5).color(t.text_muted));
            } else {
                let label = if testing { "Testing…" } else { "Test Connection…" };
                if ui.add_enabled(!testing && ssh_port_valid, egui::Button::new(label).min_size(Vec2::new(124.0, 30.0))).clicked() {
                    run_test = Some(Tested::Connection);
                }
                if testing {
                    ui.add(egui::Spinner::new().size(14.0).color(t.accent));
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if f.step == 0 {
                    let next = egui::Button::new(RichText::new("Next  ›").color(t.on_accent).font(fonts::semibold(13.0)))
                        .fill(t.accent)
                        .stroke(egui::Stroke::NONE)
                        .min_size(Vec2::new(92.0, 30.0));
                    if ui.add(next).clicked() {
                        f.step = 1;
                    }
                    if ui.add(egui::Button::new("Cancel").min_size(Vec2::new(76.0, 30.0))).clicked() {
                        keep = false;
                    }
                } else {
                    let port_valid = !f.cfg.has_host() || f.port.trim().is_empty() || f.port.trim().parse::<u16>().is_ok();
                    let can_finish = !f.cfg.name.trim().is_empty() && port_valid && ssh_port_valid;
                    let finish_fill = if can_finish { t.accent } else { t.elevated };
                    let finish_fg = if can_finish { t.on_accent } else { t.text_muted };
                    let finish_stroke = if can_finish { egui::Stroke::NONE } else { egui::Stroke::new(1.0, t.border) };
                    let finish = egui::Button::new(
                        RichText::new(if f.editing { "Save" } else { "Finish" }).color(finish_fg).font(fonts::semibold(13.0)),
                    )
                    .fill(finish_fill)
                    .stroke(finish_stroke)
                    .min_size(Vec2::new(92.0, 30.0));
                    if ui.add_enabled(can_finish, finish).clicked() {
                        f.cfg.port = if !f.cfg.has_host() || f.port.trim().is_empty() {
                            f.cfg.engine.default_port()
                        } else {
                            f.port.trim().parse().ok()
                        };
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
                    if ui.add(egui::Button::new("Cancel").min_size(Vec2::new(76.0, 30.0))).clicked() {
                        keep = false;
                    }
                    if !f.editing && ui.add(egui::Button::new("‹  Back").min_size(Vec2::new(76.0, 30.0))).clicked() {
                        f.step = 0;
                        f.testing = None;
                    }
                }
            });
        });
    });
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

fn step_indicator(ui: &mut egui::Ui, step: u8, t: &Tokens) {
    let pill = |ui: &mut egui::Ui, num: &str, label: &str, active: bool, done: bool| {
        let (dot_bg, dot_fg, text_color) = if active {
            (t.accent, t.on_accent, t.text)
        } else if done {
            (t.success, t.on_accent, t.text_secondary)
        } else {
            (t.elevated, t.text_muted, t.text_muted)
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 9.0, dot_bg);
            if !active && !done {
                ui.painter().circle_stroke(r.center(), 9.0, egui::Stroke::new(1.0, t.border));
            }
            if done {
                icons::paint(ui.painter(), r.shrink(3.5), Icon::Check, dot_fg);
            } else {
                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, num, fonts::semibold(10.5), dot_fg);
            }
            ui.label(RichText::new(label).size(11.5).color(text_color));
        });
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        pill(ui, "1", "Engine", step == 0, step > 0);
        ui.label(RichText::new("—").size(11.0).color(t.border));
        pill(ui, "2", "Settings", step == 1, false);
    });
}

fn engine_subtitle(e: Engine) -> &'static str {
    match e {
        Engine::Postgres => "Port 5432",
        Engine::MySql => "Port 3306",
        Engine::MariaDb => "Port 3306",
        Engine::Sqlite => "Local file",
        Engine::ClickHouse => "Port 8123",
        Engine::SqlServer => "Port 1433",
        Engine::DuckDb => "Local file",
        Engine::Oracle => "Port 1521",
    }
}

fn engine_picker(ui: &mut egui::Ui, f: &mut ConnForm, engine_icons: &std::collections::HashMap<Engine, egui::TextureHandle>, t: &Tokens) {
    // Filter bar
    egui::Frame::new()
        .fill(t.input_bg)
        .stroke(egui::Stroke::new(1.0, t.border))
        .corner_radius(t.radius)
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                icons::icon(ui, Icon::Search, t.text_muted, 15.0);
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::singleline(&mut f.engine_filter)
                        .frame(egui::Frame::NONE)
                        .hint_text("Filter engines (PostgreSQL, SQLite, MySQL…)")
                        .desired_width(f32::INFINITY),
                );
            });
        });
    ui.add_space(14.0);

    let needle = f.engine_filter.trim().to_lowercase();
    let matches = |e: &Engine| {
        needle.is_empty() || e.label().to_lowercase().contains(&needle) || engine_subtitle(*e).to_lowercase().contains(&needle)
    };
    let ready: Vec<Engine> = Engine::ALL.into_iter().filter(|e| rbeaver_drivers::is_supported(*e) && matches(e)).collect();
    let planned: Vec<Engine> = Engine::ALL.into_iter().filter(|e| !rbeaver_drivers::is_supported(*e) && matches(e)).collect();

    if ready.is_empty() && planned.is_empty() {
        ui.vertical_centered(|ui| {
            ui.add_space(40.0);
            ui.label(RichText::new("No matching database engines").color(t.text_secondary));
            ui.add_space(40.0);
        });
        return;
    }

    if !ready.is_empty() {
        ui.label(RichText::new("READY TO USE").font(fonts::semibold(10.5)).color(t.text_muted));
        ui.add_space(6.0);
        engine_row(ui, f, &ready, true, engine_icons, t);
    }
    if !ready.is_empty() && !planned.is_empty() {
        ui.add_space(16.0);
    }
    if !planned.is_empty() {
        ui.label(RichText::new("COMING SOON").font(fonts::semibold(10.5)).color(t.text_muted));
        ui.add_space(6.0);
        engine_row(ui, f, &planned, false, engine_icons, t);
    }
}

fn engine_row(
    ui: &mut egui::Ui,
    f: &mut ConnForm,
    engines: &[Engine],
    supported: bool,
    engine_icons: &std::collections::HashMap<Engine, egui::TextureHandle>,
    t: &Tokens,
) {
    let gap = 12.0;
    let card_w = ((ui.available_width() - gap * 3.0) / 4.0).floor().max(150.0);
    let card_h = 124.0;
    for chunk in engines.chunks(4) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for &e in chunk {
                let selected = f.cfg.engine == e;
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::click());
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                let p = ui.painter();
                let (fill, stroke, sw) = if selected {
                    (t.selection, t.focus, 1.5)
                } else if resp.hovered() {
                    (t.elevated, t.focus, 1.0)
                } else {
                    (t.elevated, t.border, 1.0)
                };
                p.rect(rect, 8.0, fill, egui::Stroke::new(sw, stroke), egui::StrokeKind::Inside);

                // Selection checkmark badge in top-right corner
                if selected {
                    let badge = egui::Rect::from_center_size(egui::pos2(rect.right() - 14.0, rect.top() + 14.0), Vec2::splat(16.0));
                    p.circle_filled(badge.center(), 8.0, t.accent);
                    icons::paint(p, badge.shrink(3.0), Icon::Check, t.on_accent);
                }

                // Official database engine logo
                let icon_rect = egui::Rect::from_center_size(egui::pos2(rect.center().x, rect.top() + 36.0), Vec2::splat(46.0));
                crate::splash::paint_engine_icon(p, icon_rect, e, engine_icons, t);

                // Name + subtitle
                p.text(
                    egui::pos2(rect.center().x, rect.top() + 74.0),
                    egui::Align2::CENTER_CENTER,
                    e.label(),
                    fonts::semibold(13.0),
                    if supported { t.text } else { t.text_secondary },
                );
                p.text(
                    egui::pos2(rect.center().x, rect.top() + 91.0),
                    egui::Align2::CENTER_CENTER,
                    engine_subtitle(e),
                    egui::FontId::proportional(11.0),
                    t.text_muted,
                );

                // Status pill
                let (pill_text, pill_color, dot_color) =
                    if supported { ("Bundled", t.success, t.success) } else { ("Planned", t.text_muted, t.text_muted) };
                let g = p.layout_no_wrap(pill_text.to_owned(), egui::FontId::proportional(10.0), pill_color);
                let pw = g.size().x + 20.0;
                let pill_rect = egui::Rect::from_center_size(egui::pos2(rect.center().x, rect.top() + 109.0), Vec2::new(pw, 16.0));
                p.rect_filled(pill_rect, 8.0, if supported { t.success.gamma_multiply(0.14) } else { t.panel });
                p.circle_filled(egui::pos2(pill_rect.left() + 7.5, pill_rect.center().y), 2.5, dot_color);
                p.galley(egui::pos2(pill_rect.left() + 14.0, pill_rect.center().y - g.size().y / 2.0), g, pill_color);

                if resp.clicked() {
                    pick(f, e);
                }
                if resp.double_clicked() {
                    pick(f, e);
                    f.step = 1;
                }
            }
        });
    }
}

fn pick(f: &mut ConnForm, e: Engine) {
    let fresh = ConnectionConfig::new(f.cfg.name.clone(), e);
    f.port = fresh.port.map(|p| p.to_string()).unwrap_or_default();
    f.cfg = ConnectionConfig { id: f.cfg.id.clone(), ..fresh };
    f.ssh_port = f.cfg.ssh.port.to_string();
    f.page = SettingsPage::Main;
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
    egui::Grid::new("conn-form").num_columns(2).striped(false).spacing([16.0, 12.0]).min_col_width(130.0).show(ui, |ui| {
        ui.label(RichText::new("Connection name").color(t.text_secondary));
        ui.add(
            egui::TextEdit::singleline(&mut f.cfg.name)
                .hint_text(if e.is_file_based() { "local.sqlite" } else { "prod-postgres" })
                .desired_width(f32::INFINITY),
        );
        ui.end_row();
        if e.is_file_based() {
            ui.label(RichText::new("Database file").color(t.text_secondary));
            // DuckDB also opens data files and folders of them
            let path_hint = if e == Engine::DuckDb { "~/dev/app.duckdb, or CSV / Parquet / JSON files: ~/data" } else { "~/dev/app.db" };
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut f.cfg.path).font(fonts::mono(12.5)).hint_text(path_hint).desired_width(470.0));
                let browsing = f.browsing.is_some();
                if ui.add_enabled(!browsing, egui::Button::new("Browse…")).clicked() {
                    browse(f, ctx, BrowseTarget::DatabaseFile, format!("Select {} database file", e.label()));
                }
            });
            ui.end_row();
        } else {
            if e == Engine::Oracle {
                oracle_type_row(ui, f, t);
            }
            if f.cfg.has_host() {
                ui.label(RichText::new("Host").color(t.text_secondary));
                ui.horizontal(|ui| {
                    let port_w = 78.0;
                    let host_w = (ui.available_width() - port_w - 42.0).max(200.0);
                    ui.add(egui::TextEdit::singleline(&mut f.cfg.host).font(fonts::mono(12.5)).desired_width(host_w));
                    ui.add_space(6.0);
                    ui.label(RichText::new("Port").color(if port_invalid { t.danger } else { t.text_secondary }));
                    ui.add(egui::TextEdit::singleline(&mut f.port).font(fonts::mono(12.5)).desired_width(port_w));
                });
                ui.end_row();
                if port_invalid {
                    ui.label("");
                    ui.label(RichText::new("Port must be a number between 1 and 65535.").size(11.5).color(t.danger));
                    ui.end_row();
                }
            }
            if e == Engine::Oracle {
                oracle_database_rows(ui, f, t, ctx);
            } else {
                ui.label(RichText::new("Database").color(t.text_secondary));
                ui.add(egui::TextEdit::singleline(&mut f.cfg.database).font(fonts::mono(12.5)).desired_width(f32::INFINITY));
                ui.end_row();
            }
            ui.label(RichText::new("Username").color(t.text_secondary));
            ui.add(egui::TextEdit::singleline(&mut f.cfg.user).font(fonts::mono(12.5)).desired_width(f32::INFINITY));
            ui.end_row();
            if e == Engine::Oracle {
                ui.label(RichText::new("Role").color(t.text_secondary));
                let role = &mut f.cfg.oracle.role;
                egui::ComboBox::from_id_salt("oracle-role").width(120.0).selected_text(role.label()).show_ui(ui, |ui| {
                    for r in rbeaver_core::OracleRole::ALL {
                        ui.selectable_value(role, r, r.label());
                    }
                });
                ui.end_row();
            }
            ui.label(RichText::new("Password").color(t.text_secondary));
            ui.add(egui::TextEdit::singleline(&mut f.cfg.password).password(true).font(fonts::mono(12.5)).desired_width(f32::INFINITY));
            ui.end_row();
            ui.label("");
            ui.label(RichText::new(format!("{secrets_label} · never written to connections.toml")).size(11.0).color(t.text_muted));
            ui.end_row();
        }
        ui.label(RichText::new("Connection type").color(t.text_secondary));
        ui.horizontal(|ui| {
            let kind = &mut f.cfg.conn_type;
            let before = *kind;
            egui::ComboBox::from_id_salt("connection-type").width(140.0).selected_text(kind.label()).show_ui(ui, |ui| {
                for k in ConnectionType::ALL {
                    ui.selectable_value(kind, k, k.label());
                }
            });
            if *kind == ConnectionType::Prod && before != *kind {
                f.cfg.read_only = true; // safe by default; can be unticked
            }
            ui.add_space(8.0);
            ui.checkbox(&mut f.cfg.read_only, "Read-only connection");
        });
        ui.end_row();
    });
    test_result(ui, f, t);
    None
}

/// DBeaver's "Connection Type" of an Oracle connection: Basic, TNS or Custom.
fn oracle_type_row(ui: &mut egui::Ui, f: &mut ConnForm, t: &Tokens) {
    ui.label(RichText::new("Connection Type").color(t.text_secondary));
    let connect = &mut f.cfg.oracle.connect;
    egui::ComboBox::from_id_salt("oracle-connect").width(120.0).selected_text(connect.label()).show_ui(ui, |ui| {
        for c in rbeaver_core::OracleConnect::ALL {
            ui.selectable_value(connect, c, c.label());
        }
    });
    ui.end_row();
}

/// What names the Oracle database: a service name or SID, a TNS alias and its folder, or a whole connect string.
fn oracle_database_rows(ui: &mut egui::Ui, f: &mut ConnForm, t: &Tokens, ctx: &egui::Context) {
    use rbeaver_core::OracleConnect;
    let label = |ui: &mut egui::Ui, text: &str| ui.label(RichText::new(text).color(t.text_secondary));
    let edit = |value| egui::TextEdit::singleline(value).font(fonts::mono(12.5));
    match f.cfg.oracle.connect {
        OracleConnect::Basic => {
            label(ui, "Database");
            ui.horizontal(|ui| {
                ui.add(edit(&mut f.cfg.database).hint_text("FREEPDB1").desired_width(ui.available_width() - 150.0));
                let sid = &mut f.cfg.oracle.sid;
                egui::ComboBox::from_id_salt("oracle-sid").width(120.0).selected_text(if *sid { "SID" } else { "Service Name" }).show_ui(
                    ui,
                    |ui| {
                        ui.selectable_value(sid, true, "SID");
                        ui.selectable_value(sid, false, "Service Name");
                    },
                );
            });
            ui.end_row();
        }
        OracleConnect::Tns => {
            label(ui, "Network Alias");
            ui.add(edit(&mut f.cfg.database).desired_width(f32::INFINITY));
            ui.end_row();
            label(ui, "TNS Path");
            let mut pick = false;
            ui.horizontal(|ui| {
                let w = ui.available_width() - 40.0;
                ui.add(edit(&mut f.cfg.oracle.tns_path).hint_text("Folder with tnsnames.ora (empty: TNS_ADMIN)").desired_width(w));
                pick = icons::tool_button(ui, Icon::Folder, t.accent, None, "Browse…", f.browsing.is_none()).clicked();
            });
            ui.end_row();
            if pick {
                browse(f, ctx, BrowseTarget::TnsPath, "Select the folder with tnsnames.ora".into());
            }
        }
        OracleConnect::Custom => {
            label(ui, "Connect string");
            ui.add(edit(&mut f.cfg.database).hint_text("tcps://db.example.com:2484/service").desired_width(f32::INFINITY));
            ui.end_row();
        }
    }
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
    for (page, label) in [(SettingsPage::Main, "Main"), (SettingsPage::Ssh, "SSH"), (SettingsPage::Ssl, "SSL")] {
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
                p.rect_filled(x_rect, 2.0, t.elevated);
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
            p.rect_filled(r, 2.0, t.elevated);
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
    ui.add_enabled(!testing && port.is_some(), egui::Button::new("Test tunnel configuration").min_size(Vec2::new(0.0, 28.0))).clicked()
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
    egui::Grid::new(id.to_string()).num_columns(2).striped(false).spacing([16.0, 10.0]).min_col_width(130.0).show(ui, |ui| {
        ui.label("Host/IP:");
        ui.horizontal(|ui| {
            let port_w = 78.0;
            ui.add(egui::TextEdit::singleline(&mut ssh.host).font(fonts::mono(12.5)).desired_width(ui.available_width() - port_w - 42.0));
            match port_text {
                Some(text) => {
                    let valid = text.trim().parse::<u16>().is_ok_and(|p| p > 0);
                    ui.label(RichText::new("Port:").color(if valid { t.text } else { t.danger }));
                    if ui.add(egui::TextEdit::singleline(text).font(fonts::mono(12.5)).desired_width(port_w)).changed()
                        && let Ok(p) = text.trim().parse()
                    {
                        ssh.port = p;
                    }
                }
                None => {
                    ui.label("Port:");
                    ui.add_sized([port_w, 24.0], egui::DragValue::new(&mut ssh.port).range(1..=u16::MAX));
                }
            }
        });
        ui.end_row();
        ui.label("User Name:");
        ui.add(egui::TextEdit::singleline(&mut ssh.user).font(fonts::mono(12.5)).desired_width(f32::INFINITY));
        ui.end_row();
        ui.label("Authentication Method:");
        egui::ComboBox::from_id_salt((id, "auth")).width(120.0).selected_text(ssh.auth.label()).show_ui(ui, |ui| {
            for a in SshAuth::ALL {
                ui.selectable_value(&mut ssh.auth, a, a.label());
            }
        });
        ui.end_row();
        if ssh.auth == SshAuth::PublicKey {
            ui.label("Private Key:");
            ui.horizontal(|ui| {
                let w = ui.available_width() - 40.0;
                ui.add(
                    egui::TextEdit::singleline(&mut ssh.key_file).font(fonts::mono(12.5)).hint_text("~/.ssh/id_ed25519").desired_width(w),
                );
                pick = icons::tool_button(ui, Icon::Folder, t.accent, None, "Browse…", !browsing).clicked();
            });
            ui.end_row();
        }
        if ssh.auth != SshAuth::Agent {
            ui.label(if ssh.auth == SshAuth::PublicKey { "Passphrase:" } else { "Password:" });
            ui.horizontal(|ui| {
                let w = ui.available_width() - 140.0;
                ui.add(egui::TextEdit::singleline(&mut ssh.password).password(true).font(fonts::mono(12.5)).desired_width(w));
                ui.checkbox(&mut ssh.save_credentials, "Save credentials");
            });
            ui.end_row();
        }
    });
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
        let field = ui.add(egui::TextEdit::singleline(input).password(!q.echo).font(fonts::mono(12.5)).desired_width(f32::INFINITY));
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if !enter {
            field.request_focus();
        }
        ui.add_space(16.0);
        hairline(ui, t.border);
        ui.add_space(12.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let ok = egui::Button::new(RichText::new("OK").color(t.on_accent).font(fonts::semibold(12.5)))
                .fill(t.accent)
                .stroke(egui::Stroke::NONE)
                .min_size(Vec2::new(76.0, 28.0));
            if (ui.add_enabled(!input.trim().is_empty(), ok).clicked() || enter) && !input.trim().is_empty() {
                answer = Some(Some(input.trim().to_string()));
            }
            if ui.add(egui::Button::new("Cancel").min_size(Vec2::new(76.0, 28.0))).clicked() {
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
    egui::Grid::new("ssl-form").num_columns(2).striped(false).spacing([16.0, 10.0]).min_col_width(130.0).show(ui, |ui| {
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
                ui.add(
                    egui::TextEdit::singleline(field)
                        .font(fonts::mono(12.5))
                        .hint_text("PEM file")
                        .desired_width(ui.available_width() - 40.0),
                );
                if icons::tool_button(ui, Icon::Folder, t.accent, None, "Browse…", !browsing).clicked() {
                    pick = Some((target, label.trim_end_matches(':').to_string()));
                }
            });
            ui.end_row();
        }
    });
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
        ui.add_sized([130.0, 20.0], egui::Label::new("SSL mode:"));
        let current = f.cfg.ssl.mode;
        egui::ComboBox::from_id_salt("ssl-mode")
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

fn preferences(ctx: &egui::Context, s: &mut AppState, t: &Tokens) -> bool {
    let mut keep = true;
    let resp = egui::Modal::new(egui::Id::new("preferences")).frame(modal_frame(ctx, t)).show(ctx, |ui| {
        ui.set_width(760.0);
        if header(ui, t, "Preferences", "Appearance · Editors · Data grid") {
            keep = false;
        }
        ui.add_space(12.0);
        ui.label(RichText::new("THEME").font(fonts::semibold(10.5)).color(t.accent));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            for th in Theme::ALL {
                if theme_card(ui, th, s.theme == th).clicked() {
                    s.set_theme(th);
                }
            }
        });
        ui.add_space(16.0);
        ui.label(RichText::new("FONTS & DATA").font(fonts::semibold(10.5)).color(t.accent));
        ui.add_space(6.0);
        let mut changed = false;
        egui::Grid::new("prefs").num_columns(2).striped(false).spacing([18.0, 10.0]).show(ui, |ui| {
            ui.label(RichText::new("UI font size").color(t.text_secondary));
            changed |= ui.add(egui::Slider::new(&mut s.settings.ui_font_size, 11.0..=16.0).step_by(0.5).suffix(" px")).changed();
            ui.end_row();
            ui.label(RichText::new("Editor & grid font size").color(t.text_secondary));
            changed |= ui.add(egui::Slider::new(&mut s.settings.editor_font_size, 11.0..=18.0).step_by(0.5).suffix(" px")).changed();
            ui.end_row();
            ui.label(RichText::new("Result fetch size").color(t.text_secondary));
            changed |= ui.add(egui::DragValue::new(&mut s.settings.fetch_size).range(10..=100_000).speed(10)).changed();
            ui.end_row();
            ui.label(RichText::new("Startup").color(t.text_secondary));
            changed |= ui.checkbox(&mut s.settings.show_splash, "Show splash screen").changed();
            ui.end_row();
            ui.label(RichText::new("Hide sensitive columns").color(t.text_secondary));
            let mask = &mut s.settings.mask_sensitive;
            let before = *mask;
            egui::ComboBox::from_id_salt("mask-sensitive").width(200.0).selected_text(mask.label()).show_ui(ui, |ui| {
                for m in MaskMode::ALL {
                    ui.selectable_value(mask, m, m.label());
                }
            });
            if *mask != before {
                changed = true;
                s.refresh_masks();
            }
            ui.end_row();
            ui.label(RichText::new("Team connections").color(t.text_secondary));
            let team =
                ui.add(egui::TextEdit::singleline(&mut s.settings.team_file).hint_text("File shared with your team").desired_width(420.0));
            if team
                .on_hover_text("A connections.toml that your team keeps together, for example in Git. It never holds passwords.")
                .lost_focus()
            {
                changed = true;
                s.load_team();
            }
            ui.end_row();
            ui.label(RichText::new("Updates").color(t.text_secondary));
            changed |= ui
                .checkbox(&mut s.settings.check_updates, "Check for updates automatically")
                .on_hover_text("Asks GitHub once a day whether there is a newer release. Nothing about you or your databases is sent.")
                .changed();
            ui.end_row();
            ui.label(RichText::new("SQL execution").color(t.text_secondary));
            changed |= ui
                .checkbox(&mut s.settings.confirm_dangerous, "Confirm dangerous queries")
                .on_hover_text("DELETE / UPDATE without WHERE, TRUNCATE and DROP. Production connections always ask.")
                .changed();
            ui.end_row();
        });
        if changed {
            s.theme_dirty = true;
            s.save_settings();
        }
        ui.add_space(14.0);
        hairline(ui, t.border);
        ui.add_space(12.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add(
                    egui::Button::new(RichText::new("Apply and Close").color(t.on_accent).font(fonts::semibold(12.5)))
                        .fill(t.accent)
                        .stroke(egui::Stroke::NONE)
                        .min_size(Vec2::new(124.0, 30.0)),
                )
                .clicked()
            {
                keep = false;
            }
        });
    });
    keep && !resp.should_close()
}

/// Miniature of the workspace drawn with the *previewed* theme's tokens.
fn theme_card(ui: &mut egui::Ui, th: Theme, selected: bool) -> egui::Response {
    let cur = theme::tokens(ui.ctx());
    let p_t = th.tokens();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(236.0, 160.0), Sense::click());
    let p = ui.painter();
    let stroke = if selected { egui::Stroke::new(2.0, cur.focus) } else { egui::Stroke::new(1.0, cur.border) };
    p.rect(rect, 6.0, cur.elevated, stroke, egui::StrokeKind::Inside);
    let prev = egui::Rect::from_min_size(rect.min + Vec2::splat(10.0), Vec2::new(216.0, 112.0));
    p.rect(prev, p_t.radius, p_t.app_bg, egui::Stroke::new(1.0, p_t.border), egui::StrokeKind::Inside);
    p.rect_filled(egui::Rect::from_min_size(prev.min, Vec2::new(216.0, 12.0)), 0.0, p_t.menu_bg);
    let nav = egui::Rect::from_min_max(prev.min + Vec2::new(0.0, 12.0), egui::pos2(prev.left() + 56.0, prev.bottom()));
    p.rect_filled(nav, 0.0, p_t.panel);
    for i in 0..5 {
        p.rect_filled(egui::Rect::from_min_size(nav.min + Vec2::new(6.0, 8.0 + i as f32 * 9.0), Vec2::new(40.0, 4.0)), 2.0, p_t.text_muted);
    }
    let ed = egui::Rect::from_min_max(egui::pos2(nav.right(), nav.top()), prev.max);
    p.rect_filled(ed, 0.0, p_t.editor_bg);
    for (i, (c, w)) in
        [(p_t.syn_keyword, 50.0), (p_t.syn_ident, 90.0), (p_t.syn_string, 70.0), (p_t.syn_function, 60.0)].into_iter().enumerate()
    {
        p.rect_filled(egui::Rect::from_min_size(ed.min + Vec2::new(8.0, 8.0 + i as f32 * 11.0), Vec2::new(w, 5.0)), 2.0, c);
    }
    p.rect_filled(egui::Rect::from_min_size(ed.min + Vec2::new(8.0, 56.0), Vec2::new(130.0, 14.0)), 2.0, p_t.selection);
    p.text(egui::pos2(rect.left() + 12.0, rect.bottom() - 18.0), egui::Align2::LEFT_CENTER, th.label(), fonts::semibold(13.0), cur.text);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}
