//! Stored procedure / function / trigger editor & viewer tab.

use egui::text::{CCursor, CCursorRange};
use egui::{Align, Layout, Margin, Rect, RichText, TextBuffer, Vec2, pos2};
use egui_extras::{Column, TableBuilder};
use rbeaver_core::{RoutineInfo, format, sql};
use rbeaver_ui::icons::{self, Icon};
use rbeaver_ui::{Tokens, fonts, highlight, theme};

use crate::state::{Action, AppState, RoutineView};

const GUTTER: i8 = 56;

fn byte_of_char(s: &str, ci: usize) -> usize {
    s.char_indices().nth(ci).map(|(b, _)| b).unwrap_or(s.len())
}

fn char_of_byte(s: &str, byte: usize) -> usize {
    s[..byte.min(s.len())].chars().count()
}

pub fn ui(ui: &mut egui::Ui, s: &mut AppState, id: u64) {
    let ctx = ui.ctx().clone();
    let t = theme::tokens(&ctx);
    let th = s.theme;
    let size = s.settings.editor_font_size;
    let Some(tab) = s.routines.get(&id) else {
        ui.label("This routine was closed.");
        return;
    };
    let conn = tab.conn.clone();
    let schema = tab.schema.clone();
    let name = tab.name.clone();
    let conn_name = s.connection(&conn).map(|c| c.name.clone()).unwrap_or_default();
    let engine = s.engine_of(&conn);
    let connected = s.is_connected(&conn);

    let mut do_save = false;
    let mut do_reload = false;
    let mut do_open_sql = false;
    let mut do_call: Option<String> = None;

    let Some(tab) = s.routines.get_mut(&id) else { return };
    let dirty = tab.is_dirty();
    let kind_label = tab.info.as_ref().and_then(|i| i.as_ref().ok()).map(|i| i.kind.as_str()).unwrap_or("routine");
    let lang_label = tab.info.as_ref().and_then(|i| i.as_ref().ok()).map(|i| i.language.clone()).unwrap_or_default();
    let call_snippet = tab.info.as_ref().and_then(|i| i.as_ref().ok()).and_then(|i| i.call_snippet(engine));

    // Header bar
    egui::Frame::new().fill(t.panel).inner_margin(Margin { left: 12, right: 12, top: 10, bottom: 8 }).show(ui, |ui| {
        ui.horizontal(|ui| {
            icons::icon(ui, Icon::Function, t.icon_function, 18.0);
            let full = match &schema {
                Some(sch) => format!("{sch}.{name}"),
                None => name.clone(),
            };
            ui.label(RichText::new(full).font(fonts::semibold(15.0)).color(t.text));
            if dirty {
                // drawn, not a glyph: the UI font (Noto Sans) has no U+25CF
                let (r, resp) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 3.5, t.warning);
                resp.on_hover_text("Unsaved changes");
            }
            ui.add_space(4.0);
            badge(ui, t, &kind_label.to_ascii_uppercase(), t.accent);
            if !lang_label.is_empty() {
                badge(ui, t, &lang_label, t.text_secondary);
            }
            ui.label(RichText::new(format!("·  {conn_name}")).size(12.0).color(t.text_secondary));

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let save_label = if tab.saving { "Saving…" } else { "Save" };
                let save_enabled = connected && dirty && !tab.saving;
                let save_fill = if save_enabled { t.accent } else { t.elevated };
                let save_fg = if save_enabled { t.on_accent } else { t.text_muted };
                let save_stroke = if save_enabled { egui::Stroke::NONE } else { egui::Stroke::new(1.0, t.border) };
                if ui
                    .add_enabled(
                        save_enabled,
                        egui::Button::new(RichText::new(save_label).color(save_fg).font(fonts::semibold(12.0)))
                            .fill(save_fill)
                            .stroke(save_stroke),
                    )
                    .on_hover_text("Compile and apply definition to database (Ctrl+S)")
                    .clicked()
                {
                    do_save = true;
                }
                if tab.saving {
                    ui.add(egui::Spinner::new().size(14.0).color(t.accent));
                }
                if ui.add_enabled(dirty && !tab.saving, egui::Button::new("Revert")).on_hover_text("Discard local edits").clicked() {
                    tab.sql = tab.original_sql.clone();
                    tab.error = None;
                }
                if icons::tool_button(ui, Icon::Refresh, t.icon, None, "Reload from database (F5)", connected && !tab.saving).clicked() {
                    do_reload = true;
                }
                if ui.button("Copy DDL").clicked() {
                    ctx.copy_text(tab.sql.clone());
                }
                if ui.button("Open in SQL").on_hover_text("Copy definition into a new SQL editor tab").clicked() {
                    do_open_sql = true;
                }
                if let Some(snippet) = &call_snippet
                    && ui
                        .button(if kind_label == "procedure" { "Call…" } else { "Run…" })
                        .on_hover_text("Open a ready-to-run CALL / SELECT script")
                        .clicked()
                {
                    do_call = Some(snippet.clone());
                }
            });
        });
    });

    // Sub-tabs (Definition / Parameters)
    egui::Frame::new().fill(t.panel).inner_margin(Margin { left: 12, right: 8, top: 0, bottom: 0 }).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            let param_count = tab.info.as_ref().and_then(|i| i.as_ref().ok()).map(|i| i.parameters.len());
            for (view, label) in [
                (RoutineView::Definition, "Definition".to_string()),
                (
                    RoutineView::Parameters,
                    match param_count {
                        Some(n) if n > 0 => format!("Parameters  {n}"),
                        _ => "Parameters".to_string(),
                    },
                ),
            ] {
                let active = tab.view == view;
                let rich = if active {
                    RichText::new(label).font(fonts::semibold(12.0)).color(t.text)
                } else {
                    RichText::new(label).size(12.0).color(t.text_secondary)
                };
                let resp = ui.add(egui::Button::new(rich).frame(false).min_size(Vec2::new(0.0, 28.0)));
                if active {
                    ui.painter().hline(resp.rect.x_range(), resp.rect.bottom(), egui::Stroke::new(2.0, t.focus));
                }
                if resp.clicked() {
                    tab.view = view;
                }
            }
        });
    });
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(r.x_range(), r.top(), egui::Stroke::new(1.0, t.border));

    // Body
    egui::Frame::new().fill(t.editor_bg).show(ui, |ui| {
        ui.set_min_size(ui.available_size());
        if let Some(err) = tab.error.clone() {
            egui::Frame::new().fill(t.pending).inner_margin(Margin::symmetric(12, 6)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    icons::icon(ui, Icon::Close, t.danger, 14.0);
                    ui.label(RichText::new(err).color(t.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Dismiss").clicked() {
                            tab.error = None;
                        }
                    });
                });
            });
        }
        match &tab.info {
            None if !connected => message(ui, t, "Not connected", "Connect to load this routine's definition."),
            None => {
                ui.add_space(28.0);
                ui.vertical_centered(|ui| {
                    ui.add(egui::Spinner::new().size(18.0).color(t.accent));
                    ui.add_space(6.0);
                    ui.label(RichText::new("Loading routine definition…").color(t.text_secondary));
                });
            }
            Some(Err(e)) => message(ui, t, "Couldn't load routine", e),
            Some(Ok(info)) => match tab.view {
                RoutineView::Definition => definition_editor(ui, tab, th, size, t, id),
                RoutineView::Parameters => parameters_view(ui, t, info),
            },
        }
    });

    if do_save {
        s.save_routine(id);
    }
    if do_reload {
        s.reload_routine(id);
    }
    if do_open_sql {
        let sql = s.routines.get(&id).map(|r| r.sql.clone()).unwrap_or_default();
        s.actions.push(Action::OpenEditor { conn: Some(conn), title: format!("{name}.sql"), sql, run: false });
    } else if let Some(snippet) = do_call {
        let base = name.split('(').next().unwrap_or(&name).trim();
        s.actions.push(Action::OpenEditor { conn: Some(conn), title: format!("call_{base}.sql"), sql: snippet, run: false });
    }
}

fn badge(ui: &mut egui::Ui, t: &Tokens, text: &str, color: egui::Color32) {
    egui::Frame::new()
        .fill(t.elevated)
        .stroke(egui::Stroke::new(1.0, t.border))
        .corner_radius(4)
        .inner_margin(Margin::symmetric(6, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(text).font(fonts::semibold(10.0)).color(color));
        });
}

fn message(ui: &mut egui::Ui, t: &Tokens, title: &str, body: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(36.0);
        ui.label(RichText::new(title).font(fonts::semibold(13.0)).color(t.text));
        ui.add_space(4.0);
        ui.label(RichText::new(body).size(12.0).color(t.text_secondary));
    });
}

fn definition_editor(ui: &mut egui::Ui, tab: &mut crate::state::RoutineTab, th: rbeaver_ui::Theme, size: f32, t: &Tokens, id: u64) {
    egui::ScrollArea::both().id_salt(("routine-scroll", id)).auto_shrink([false, false]).show(ui, |ui| {
        let top = ui.cursor().min;
        let full_w = ui.available_width().max(ui.clip_rect().width());
        if let Some((y0, y1)) = tab.cursor_line_y {
            let r = Rect::from_x_y_ranges(top.x..=top.x + full_w, top.y + y0..=top.y + y1);
            ui.painter().rect_filled(r, 0.0, t.current_line);
            ui.painter().rect_filled(Rect::from_min_size(r.min, Vec2::new(2.0, r.height())), 0.0, t.accent);
        }
        let mut layouter = |ui: &egui::Ui, buf: &dyn TextBuffer, _wrap: f32| {
            let job = highlight::layout_job(buf.as_str(), th, size, f32::INFINITY);
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let out = egui::TextEdit::multiline(&mut tab.sql)
            .id(egui::Id::new(("routine-sql", id)))
            .font(fonts::mono(size))
            .code_editor()
            .frame(egui::Frame::NONE.inner_margin(Margin { left: GUTTER, right: 8, top: 8, bottom: 8 }))
            .desired_width(f32::INFINITY)
            .desired_rows(28)
            .lock_focus(true)
            .layouter(&mut layouter)
            .show(ui);

        let mut cursor_range = out.cursor_range;
        if let Some(byte) = tab.set_cursor.take() {
            let mut state = out.state.clone();
            let c = CCursor::new(char_of_byte(&tab.sql, byte));
            state.cursor.set_char_range(Some(CCursorRange::one(c)));
            state.store(ui.ctx(), out.response.id);
            cursor_range = Some(CCursorRange::one(c));
        }

        if let Some(range) = cursor_range {
            let a = byte_of_char(&tab.sql, range.secondary.index.0);
            let b = byte_of_char(&tab.sql, range.primary.index.0);
            tab.selection = a..b;
            let r = out.galley.pos_from_cursor(range.primary);
            let gy = out.galley_pos.y - top.y;
            tab.cursor_line_y = Some((gy + r.top() - 1.0, gy + r.bottom() + 1.0));
        }

        if out.response.has_focus()
            && tab.selection.is_empty()
            && let Some((a, b)) = format::matching_bracket(&tab.sql, tab.cursor())
        {
            for byte in [a, b] {
                let ci = char_of_byte(&tab.sql, byte);
                let r0 = out.galley.pos_from_cursor(CCursor::new(ci));
                let r1 = out.galley.pos_from_cursor(CCursor::new(ci + 1));
                let rect = Rect::from_min_max(r0.left_top(), pos2(r1.left(), r0.bottom())).translate(out.galley_pos.to_vec2());
                if rect.width() > 0.0 {
                    ui.painter().rect(rect.expand(1.0), 2.0, t.selection, egui::Stroke::new(1.0, t.focus), egui::StrokeKind::Outside);
                }
            }
        }

        // Line-number gutter
        let painter = ui.painter();
        let cur_line = sql::line_col(&tab.sql, tab.cursor()).0;
        let mut line = 1;
        for (i, row) in out.galley.rows.iter().enumerate() {
            let starts_line = i == 0 || out.galley.rows[i - 1].ends_with_newline;
            if !starts_line {
                continue;
            }
            let rr = row.rect().translate(out.galley_pos.to_vec2());
            let color = if line == cur_line { t.text } else { t.gutter };
            painter.text(
                pos2(out.galley_pos.x - 14.0, rr.center().y),
                egui::Align2::RIGHT_CENTER,
                line.to_string(),
                fonts::mono(size - 1.0),
                color,
            );
            line += 1;
        }
    });
}

fn parameters_view(ui: &mut egui::Ui, t: &Tokens, info: &RoutineInfo) {
    if !info.returns.is_empty() {
        egui::Frame::new().fill(t.panel).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("RETURNS").font(fonts::semibold(10.5)).color(t.text_muted));
                ui.add_space(6.0);
                ui.label(RichText::new(&info.returns).font(fonts::mono(12.5)).color(t.syn_function));
            });
        });
        let r = ui.available_rect_before_wrap();
        ui.painter().hline(r.x_range(), r.top(), egui::Stroke::new(1.0, t.border));
    }
    if info.parameters.is_empty() {
        return message(ui, t, "No parameters", "This routine takes no arguments.");
    }
    ui.push_id("routine-params", |ui| {
        ui.style_mut().spacing.item_spacing = egui::vec2(0.0, 0.0);
        TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .cell_layout(Layout::left_to_right(Align::Center))
            .auto_shrink([false, false])
            .column(Column::exact(48.0))
            .column(Column::initial(96.0).at_least(64.0).clip(true))
            .column(Column::initial(220.0).at_least(80.0).clip(true))
            .column(Column::remainder().at_least(120.0).clip(true))
            .header(28.0, |mut h| {
                for title in ["#", "Mode", "Parameter", "Data type"] {
                    h.col(|ui| {
                        ui.painter().rect_filled(ui.max_rect(), 0.0, t.grid_header);
                        ui.add_space(8.0);
                        ui.label(RichText::new(title).font(fonts::semibold(12.0)).color(t.text));
                    });
                }
            })
            .body(|body| {
                body.rows(25.0, info.parameters.len(), |mut row| {
                    let i = row.index();
                    let p = &info.parameters[i];
                    row.col(|ui| {
                        ui.add_space(8.0);
                        ui.label(RichText::new((i + 1).to_string()).size(11.5).color(t.text_muted));
                    });
                    row.col(|ui| {
                        ui.add_space(8.0);
                        let color = match p.mode.to_ascii_uppercase().as_str() {
                            "OUT" => t.warning,
                            "INOUT" => t.accent,
                            _ => t.text_secondary,
                        };
                        ui.label(RichText::new(if p.mode.is_empty() { "IN" } else { &p.mode }).font(fonts::semibold(11.0)).color(color));
                    });
                    row.col(|ui| {
                        ui.add_space(8.0);
                        let label = if p.name.is_empty() { "(unnamed)" } else { &p.name };
                        ui.add(egui::Label::new(RichText::new(label).font(fonts::mono(12.0)).color(t.text)).truncate());
                    });
                    row.col(|ui| {
                        ui.add_space(8.0);
                        ui.add(egui::Label::new(RichText::new(&p.type_name).font(fonts::mono(12.0)).color(t.syn_function)).truncate());
                    });
                });
            });
    });
}
