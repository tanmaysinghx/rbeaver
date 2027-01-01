//! DBeaver's "AI Chat" view: same position, controls and layout as DBeaver 26.3 (reference:
//! `design/reference/dbeaver-26.3-linux/light-01-sql-editor.png`, right side). The conversation itself is in [`crate::ai`].

use egui::{Align2, Rect, RichText, Sense, Stroke, Vec2, pos2};
use rbeaver_ui::icons::{self, Icon};
use rbeaver_ui::{Tokens, highlight, theme, widgets};

use crate::ai::{self, Piece, Role};
use crate::dialogs::Dialog;
use crate::fit::elided;
use crate::state::AppState;

/// A DBeaver-style combo: leading icon, text, ▾ at the right edge.
fn combo(ui: &mut egui::Ui, t: &Tokens, rect: Rect, icon: Option<Icon>, text: &str) -> egui::Response {
    let resp = ui.interact(rect, ui.id().with(("ai-combo", rect.top() as i32)), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, t.radius, t.hover);
    }
    let mut x = rect.left() + 6.0;
    if let Some(ic) = icon {
        icons::paint(p, Rect::from_center_size(pos2(x + 8.0, rect.center().y), Vec2::splat(16.0)), ic, t.accent);
        x += 24.0;
    }
    let ax = rect.right() - 10.0;
    let g = elided(p, text, egui::FontId::proportional(12.0), t.text, ax - 9.0 - x);
    p.galley(pos2(x, rect.center().y - g.size().y / 2.0), g, t.text);
    p.add(egui::Shape::convex_polygon(
        vec![pos2(ax - 5.0, rect.center().y - 2.5), pos2(ax + 5.0, rect.center().y - 2.5), pos2(ax, rect.center().y + 2.5)],
        t.text_secondary,
        Stroke::NONE,
    ));
    resp
}

fn square_button(ui: &mut egui::Ui, t: &Tokens, rect: Rect, icon: Icon, color: egui::Color32, tip: &str, enabled: bool) -> egui::Response {
    let resp = ui.interact(rect, ui.id().with(("ai-btn", tip)), if enabled { Sense::click() } else { Sense::hover() }).on_hover_text(tip);
    let p = ui.painter();
    p.rect(rect, t.radius, t.button_bg, Stroke::new(1.0, t.input_border), egui::StrokeKind::Inside);
    if resp.hovered() && enabled {
        p.rect_filled(rect, t.radius, t.hover);
    }
    icons::paint(p, Rect::from_center_size(rect.center(), Vec2::splat(14.0)), icon, if enabled { color } else { t.icon_secondary });
    resp
}

/// The prompt box; Ctrl+Enter sends while it has the focus.
pub fn prompt_id() -> egui::Id {
    egui::Id::new("ai-prompt")
}

fn popup_choice(resp: &egui::Response, choices: &[(String, bool)]) -> Option<usize> {
    let mut picked = None;
    egui::Popup::menu(resp).show(|ui| {
        widgets::menu(ui);
        ui.set_min_width(180.0);
        for (i, (label, on)) in choices.iter().enumerate() {
            if ui.selectable_label(*on, label).clicked() {
                picked = Some(i);
                ui.close();
            }
        }
    });
    picked
}

/// The connection the next message is about: the conversation's own, else the active editor's.
fn chat_conn(s: &AppState) -> Option<String> {
    let own = s.ai.chat().conn.clone().filter(|c| s.connection(c).is_some());
    own.or_else(|| s.active_editor.and_then(|id| s.editors.get(&id)).and_then(|d| d.conn.clone()))
}

/// The editor's current statement as shown to the assistant, with the error it last gave.
fn attachment(s: &AppState) -> Option<String> {
    let id = s.active_editor?;
    let mut text = format!("```sql\n{}\n```", s.current_sql(id)?);
    if let Some(e) = &s.editors.get(&id)?.error {
        text.push_str(&format!("\nError: {e}"));
    }
    Some(text)
}

/// Send what is in the prompt box (Ctrl+Enter or the button).
pub fn send(s: &mut AppState, ctx: &egui::Context) {
    let prompt = s.ai.input.trim().to_string();
    if prompt.is_empty() || s.ai.chat().is_running() {
        return;
    }
    let attach = s.ai.attach;
    if ask(s, ctx, prompt, attach) {
        s.ai.input.clear();
        s.ai.attach = false;
    }
}

fn ask(s: &mut AppState, ctx: &egui::Context, prompt: String, attach: bool) -> bool {
    if !s.settings.ai_enabled {
        s.dialog = Some(Dialog::ai_settings(s));
        return false;
    }
    let conn = chat_conn(s);
    let engine = conn.as_deref().map(|c| s.engine_of(c));
    let tree = conn.as_deref().filter(|c| s.settings.ai_send_schema && s.is_connected(c)).map(|c| s.tree_of(c));
    let ask = ai::Ask {
        model: s.settings.ai_model.clone(),
        key: s.secrets.get(ai::KEY_ENTRY),
        prompt,
        system: ai::system_prompt(engine, tree),
        attachment: if attach { attachment(s) } else { None },
    };
    let events = s.events_tx.clone();
    s.ai.ask(ask, conn, events, ctx.clone());
    true
}

/// Put `sql` into the active editor (over its selection) if it uses the conversation's connection, else into a new script.
fn insert(s: &mut AppState, sql: &str) {
    let conn = chat_conn(s);
    match s.active_editor.and_then(|id| s.editors.get_mut(&id)).filter(|d| d.conn == conn) {
        Some(doc) => {
            let len = doc.sql.len();
            let (a, b) = (doc.selection.start.min(doc.selection.end).min(len), doc.selection.start.max(doc.selection.end).min(len));
            if doc.sql.get(a..b).is_none() {
                return;
            }
            let before = if a == b && a > 0 && !doc.sql[..a].ends_with('\n') { "\n" } else { "" };
            let text = format!("{before}{sql}");
            doc.sql.replace_range(a..b, &text);
            doc.set_cursor = Some(a + text.len());
            doc.completion = None;
        }
        None => s.new_script(conn, sql, false),
    }
}

enum Do {
    Insert(String),
    Ask(&'static str),
    Settings,
}

/// The conversation: questions in a box, answers as text with their SQL in frames of its own.
fn messages(ui: &mut egui::Ui, s: &AppState, t: &Tokens, out: &mut Option<Do>) {
    let chat = s.ai.chat();
    if chat.is_empty() {
        ui.add_space(ui.available_height() * 0.38);
        ui.vertical_centered(|ui| {
            if !s.settings.ai_enabled {
                ui.label(RichText::new("No AI profile configured").color(t.text_muted));
                ui.add_space(6.0);
                if ui.add(widgets::plain("Set up AI assistant…")).clicked() {
                    *out = Some(Do::Settings);
                }
                return;
            }
            ui.label(RichText::new("Ask about your database, or start from the current query:").color(t.text_muted));
            ui.add_space(6.0);
            let has_sql = s.active_editor.is_some_and(|id| s.current_sql(id).is_some());
            for q in ["Explain this query", "Fix this query", "Make this query faster"] {
                if ui.add_enabled(has_sql, widgets::plain(q)).clicked() {
                    *out = Some(Do::Ask(q));
                }
            }
        });
        return;
    }
    let last = chat.turns.len() - 1;
    for (n, turn) in chat.turns.iter().enumerate() {
        ui.add_space(8.0);
        match turn.role {
            Role::Problem => {
                ui.label(RichText::new(&turn.text).color(t.danger));
            }
            Role::User => {
                egui::Frame::new().fill(t.elevated).corner_radius(t.radius).inner_margin(8).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    answer(ui, &turn.text, s.theme, t, None);
                });
            }
            Role::Assistant => {
                answer(ui, &turn.text, s.theme, t, (!(chat.is_running() && n == last)).then_some(&mut *out));
                if chat.is_running() && n == last {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(12.0));
                        ui.label(RichText::new(if turn.text.is_empty() { "Thinking…" } else { "Writing…" }).color(t.text_muted));
                    });
                }
            }
        }
    }
    ui.add_space(8.0);
}

fn answer(ui: &mut egui::Ui, text: &str, theme: rbeaver_ui::Theme, t: &Tokens, mut out: Option<&mut Option<Do>>) {
    for (i, piece) in ai::pieces(text).into_iter().enumerate() {
        match piece {
            Piece::Text(s) => {
                ui.add(egui::Label::new(s).wrap());
            }
            Piece::Sql(sql) => {
                egui::Frame::new().fill(t.input_bg).stroke(Stroke::new(1.0, t.border)).inner_margin(6).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::horizontal().id_salt(("ai-sql", i, sql.as_ptr() as usize)).show(ui, |ui| {
                        ui.add(egui::Label::new(highlight::layout_job(sql, theme, 12.0, f32::INFINITY)).extend());
                    });
                    if let Some(out) = out.as_deref_mut() {
                        ui.horizontal(|ui| {
                            if ui.small_button("Insert into editor").clicked() {
                                *out = Some(Do::Insert(sql.to_string()));
                            }
                            if ui.small_button("Copy").clicked() {
                                ui.ctx().copy_text(sql.to_string());
                            }
                        });
                    }
                });
            }
        }
    }
}

pub fn ui(ui: &mut egui::Ui, s: &mut AppState) {
    let t = theme::tokens(ui.ctx());
    let ctx = ui.ctx().clone();
    let r = ui.available_rect_before_wrap();
    ui.painter().rect_filled(r, 0.0, t.panel);
    let inner = r.shrink2(Vec2::new(6.0, 0.0));
    let running = s.ai.chat().is_running();

    // connection row
    let conn = chat_conn(s);
    let conn_name = conn.as_deref().and_then(|c| s.connection(c)).map_or("No connection".into(), |c| c.name.clone());
    let row1 = Rect::from_min_size(pos2(inner.left(), r.top() + 10.0), Vec2::new(inner.width(), 28.0));
    let combo_w = row1.width() - 2.0 * 32.0;
    let resp = combo(ui, t, Rect::from_min_size(row1.min, Vec2::new(combo_w, 26.0)), Some(Icon::Database), &conn_name);
    let choices: Vec<_> = s.connections.iter().map(|c| (c.name.clone(), Some(&c.id) == conn.as_ref())).collect();
    if let Some(i) = popup_choice(&resp, &choices) {
        // a conversation keeps its connection: another one starts a new conversation
        let id = s.connections[i].id.clone();
        s.ai.new_chat(Some(id));
    }
    let context = Rect::from_min_size(pos2(row1.left() + combo_w + 4.0, row1.top()), Vec2::splat(26.0));
    let resp = square_button(ui, t, context, Icon::Kebab, t.accent, "Edit context", true);
    let mut schema = s.settings.ai_send_schema;
    egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        widgets::menu(ui);
        widgets::checkbox(ui, &mut schema, "Send table and column names")
            .on_hover_text("Applies to new conversations. Rows are never sent.");
    });
    if schema != s.settings.ai_send_schema {
        s.settings.ai_send_schema = schema;
        s.save_settings();
    }
    let gear = Rect::from_min_size(pos2(row1.left() + combo_w + 34.0, row1.top()), Vec2::splat(26.0));
    if square_button(ui, t, gear, Icon::Gear, t.accent, "AI settings", true).clicked() {
        s.dialog = Some(Dialog::ai_settings(s));
    }

    // conversation row
    let row2 = Rect::from_min_size(pos2(inner.left(), row1.bottom() + 8.0), Vec2::new(inner.width(), 28.0));
    let combo2_w = combo_w;
    let title = s.ai.chat().title().to_string();
    let resp = combo(ui, t, Rect::from_min_size(row2.min, Vec2::new(combo2_w, 26.0)), Some(Icon::NewConversation), &title);
    let choices: Vec<_> = s.ai.chats.iter().enumerate().map(|(i, c)| (c.title().chars().take(60).collect(), i == s.ai.active)).collect();
    if let Some(i) = popup_choice(&resp, &choices) {
        s.ai.active = i;
    }
    let plus = Rect::from_min_size(pos2(row2.left() + combo2_w + 34.0, row2.top()), Vec2::splat(26.0));
    if square_button(ui, t, plus, Icon::Plus, t.success, "New conversation", true).clicked() {
        s.ai.new_chat(None);
        s.ai.focus_input = true;
    }
    let sep_y = row2.bottom() + 6.0;
    ui.painter().hline(inner.x_range(), sep_y, Stroke::new(1.0, t.border));

    // bottom: prompt box, then profile / model selectors
    let sel_row = Rect::from_min_size(pos2(inner.left(), r.bottom() - 26.0), Vec2::new(inner.width(), 22.0));
    let small = egui::FontId::proportional(12.0);
    let on = s.settings.ai_enabled;
    let model = ai::MODELS.iter().find(|(id, _)| *id == s.settings.ai_model).map_or(s.settings.ai_model.as_str(), |(_, n)| n);
    let labels = if on { ["Claude", model] } else { ["Select AI profile", "Select model"] };
    let mut x = sel_row.left();
    let mut selectors = Vec::new();
    for (label, enabled) in [(labels[0], true), (labels[1], on)] {
        let room = sel_row.width() / 2.0 - 22.0;
        let g = elided(ui.painter(), label, small.clone(), if enabled { t.text } else { t.text_muted }, room);
        let hit = Rect::from_min_size(pos2(x, sel_row.top()), Vec2::new(g.size().x + 16.0, sel_row.height()));
        ui.painter().galley(pos2(x, sel_row.center().y - g.size().y / 2.0), g.clone(), t.text);
        let ax = x + g.size().x + 8.0;
        ui.painter().add(egui::Shape::convex_polygon(
            vec![pos2(ax - 4.0, sel_row.center().y - 2.0), pos2(ax + 4.0, sel_row.center().y - 2.0), pos2(ax, sel_row.center().y + 2.5)],
            t.text_secondary,
            Stroke::NONE,
        ));
        x = ax + 14.0;
        selectors.push(ui.interact(
            hit,
            ui.id().with(("ai-selector", selectors.len())),
            if enabled { Sense::click() } else { Sense::hover() },
        ));
    }
    if selectors[0].clicked() {
        s.dialog = Some(Dialog::ai_settings(s));
    }
    if on {
        let choices: Vec<_> = ai::MODELS.iter().map(|(id, n)| (n.to_string(), *id == s.settings.ai_model)).collect();
        if let Some(i) = popup_choice(&selectors[1], &choices) {
            s.settings.ai_model = ai::MODELS[i].0.into();
            s.save_settings();
        }
    }

    // the box grows with the text, up to six lines
    let lines = s.ai.input.split('\n').count().clamp(1, 6) as f32;
    let prompt =
        Rect::from_min_max(pos2(inner.left(), sel_row.top() - 40.0 - (lines - 1.0) * 16.0), pos2(inner.right(), sel_row.top() - 4.0));
    let attached = s.ai.attach;
    let clip = Rect::from_min_size(pos2(prompt.left(), prompt.bottom() - 32.0), Vec2::new(26.0, 30.0));
    let can_attach = s.active_editor.is_some_and(|id| s.current_sql(id).is_some());
    let tip = if attached { "The current query will be sent along" } else { "Attach the current query" };
    if square_button(ui, t, clip, Icon::Attach, if attached { t.success } else { t.accent }, tip, can_attach).clicked() {
        s.ai.attach = !attached;
    }
    let button = Rect::from_min_size(pos2(prompt.right() - 26.0, prompt.bottom() - 32.0), Vec2::new(26.0, 30.0));
    if running {
        if square_button(ui, t, button, Icon::Stop, t.danger, "Stop", true).clicked() {
            s.ai.stop();
        }
    } else if square_button(ui, t, button, Icon::Send, t.accent, "Send (Ctrl+Enter)", !s.ai.input.trim().is_empty()).clicked() {
        send(s, &ctx);
    }
    let input = Rect::from_min_max(pos2(prompt.left() + 32.0, prompt.top() + 2.0), pos2(prompt.right() - 32.0, prompt.bottom()));
    let edge = if ui.memory(|m| m.has_focus(prompt_id())) { Stroke::new(2.0, t.control_accent) } else { Stroke::new(1.0, t.input_border) };
    ui.painter().rect(input, f32::from(t.radius), t.input_bg, edge, egui::StrokeKind::Inside);
    let field = input.shrink2(Vec2::new(2.0, 1.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(field));
    child.set_clip_rect(field.intersect(ui.clip_rect()));
    egui::ScrollArea::vertical().id_salt("ai-prompt-scroll").show(&mut child, |ui| {
        ui.add(
            egui::TextEdit::multiline(&mut s.ai.input)
                .id(prompt_id())
                .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(6, 7)))
                .font(small.clone())
                .desired_rows(1)
                .desired_width(f32::INFINITY),
        );
    });
    if s.ai.input.is_empty() {
        // DBeaver cuts the hint at the edge of the box
        ui.painter().with_clip_rect(field.intersect(ui.clip_rect())).text(
            pos2(input.left() + 8.0, input.center().y),
            Align2::LEFT_CENTER,
            "Press Ctrl+Enter to submit your query, press Enter to insert a new line",
            small,
            t.text_muted,
        );
    }
    if std::mem::take(&mut s.ai.focus_input) {
        ctx.memory_mut(|m| m.request_focus(prompt_id()));
    }
    ui.painter().hline(inner.x_range(), prompt.top() - 4.0, Stroke::new(1.0, t.border));

    // messages
    let body = Rect::from_min_max(pos2(inner.left(), sep_y + 1.0), pos2(inner.right(), prompt.top() - 5.0));
    let mut out = None;
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
    child.set_clip_rect(body.intersect(ui.clip_rect()));
    egui::ScrollArea::vertical().id_salt(("ai-messages", s.ai.chat().id)).auto_shrink(false).stick_to_bottom(true).show(&mut child, |ui| {
        messages(ui, s, t, &mut out);
    });
    match out {
        Some(Do::Insert(sql)) => insert(s, &sql),
        Some(Do::Ask(q)) => {
            ask(s, &ctx, q.into(), true);
        }
        Some(Do::Settings) => s.dialog = Some(Dialog::ai_settings(s)),
        None => {}
    }
    ui.allocate_rect(r, Sense::hover());
}
