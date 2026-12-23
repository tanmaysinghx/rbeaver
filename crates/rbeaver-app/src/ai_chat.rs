//! DBeaver's "AI Chat" view, as a shell: same position, controls and layout as DBeaver 26.3 (reference:
//! `design/reference/dbeaver-26.3-linux/light-01-sql-editor.png`, right side). No AI integration yet: the prompt
//! can't be sent and the view says so.

use egui::{Align2, Rect, Sense, Stroke, Vec2, pos2};
use rbeaver_ui::icons::{self, Icon};
use rbeaver_ui::{Tokens, fonts, theme};

use crate::fit::elided;
use crate::state::AppState;

/// A DBeaver-style combo: leading icon, text, ▾ at the right edge.
fn combo(ui: &mut egui::Ui, t: &Tokens, rect: Rect, icon: Option<Icon>, text: &str) -> egui::Response {
    let resp = ui.interact(rect, ui.id().with(("ai-combo", text)), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, t.radius, t.elevated);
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
    p.rect(
        rect,
        t.radius,
        if resp.hovered() && enabled { t.elevated } else { t.button_bg },
        Stroke::new(1.0, t.input_border),
        egui::StrokeKind::Inside,
    );
    icons::paint(p, Rect::from_center_size(rect.center(), Vec2::splat(14.0)), icon, if enabled { color } else { t.icon_secondary });
    resp
}

pub fn ui(ui: &mut egui::Ui, s: &mut AppState) {
    let t = theme::tokens(ui.ctx());
    let r = ui.available_rect_before_wrap();
    ui.painter().rect_filled(r, 0.0, t.panel);
    let pad = 6.0;
    let inner = r.shrink2(Vec2::new(pad, 0.0));

    // connection row
    let conn = s.active_editor.and_then(|id| s.editors.get(&id)).and_then(|d| d.conn.as_deref()).and_then(|c| s.connection(c));
    let conn_name = conn.map(|c| c.name.clone()).unwrap_or_else(|| "No connection".into());
    let row1 = Rect::from_min_size(pos2(inner.left(), r.top() + 10.0), Vec2::new(inner.width(), 28.0));
    let combo_w = row1.width() - 2.0 * 32.0;
    combo(ui, t, Rect::from_min_size(row1.min, Vec2::new(combo_w, 22.0)), Some(Icon::Database), &conn_name);
    square_button(
        ui,
        t,
        Rect::from_min_size(pos2(row1.left() + combo_w + 6.0, row1.top()), Vec2::splat(24.0)),
        Icon::Kebab,
        t.accent,
        "Edit context",
        false,
    );
    square_button(
        ui,
        t,
        Rect::from_min_size(pos2(row1.left() + combo_w + 34.0, row1.top()), Vec2::splat(24.0)),
        Icon::Gear,
        t.accent,
        "AI settings",
        false,
    );

    // conversation row
    let row2 = Rect::from_min_size(pos2(inner.left(), row1.bottom() + 8.0), Vec2::new(inner.width(), 28.0));
    let combo2_w = row2.width() - 36.0;
    combo(ui, t, Rect::from_min_size(row2.min, Vec2::new(combo2_w, 22.0)), Some(Icon::NewConversation), "New conversation");
    square_button(
        ui,
        t,
        Rect::from_min_size(pos2(row2.left() + combo2_w + 8.0, row2.top()), Vec2::splat(26.0)),
        Icon::Plus,
        t.success,
        "New conversation",
        false,
    );
    let sep_y = row2.bottom() + 6.0;
    ui.painter().hline(inner.x_range(), sep_y, Stroke::new(1.0, t.border));

    // bottom: prompt box, then profile / model selectors
    let sel_row = Rect::from_min_size(pos2(inner.left(), r.bottom() - 26.0), Vec2::new(inner.width(), 22.0));
    let small = egui::FontId::proportional(12.0);
    let mut x = sel_row.left();
    for (label, enabled) in [("Select AI profile", true), ("Select model", false)] {
        let room = sel_row.width() / 2.0 - 22.0;
        let g = elided(ui.painter(), label, small.clone(), if enabled { t.text } else { t.text_muted }, room);
        ui.painter().galley(pos2(x, sel_row.center().y - g.size().y / 2.0), g.clone(), t.text);
        let ax = x + g.size().x + 8.0;
        ui.painter().add(egui::Shape::convex_polygon(
            vec![pos2(ax - 4.0, sel_row.center().y - 2.0), pos2(ax + 4.0, sel_row.center().y - 2.0), pos2(ax, sel_row.center().y + 2.5)],
            t.text_secondary,
            Stroke::NONE,
        ));
        x = ax + 14.0;
    }
    let prompt = Rect::from_min_max(pos2(inner.left(), sel_row.top() - 40.0), pos2(inner.right(), sel_row.top() - 4.0));
    square_button(
        ui,
        t,
        Rect::from_min_size(pos2(prompt.left(), prompt.top() + 4.0), Vec2::new(26.0, 30.0)),
        Icon::Attach,
        t.accent,
        "Attach",
        false,
    );
    square_button(
        ui,
        t,
        Rect::from_min_size(pos2(prompt.right() - 26.0, prompt.top() + 4.0), Vec2::new(26.0, 30.0)),
        Icon::Send,
        t.accent,
        "Send (Ctrl+Enter)",
        false,
    );
    let input = Rect::from_min_max(pos2(prompt.left() + 32.0, prompt.top() + 2.0), pos2(prompt.right() - 32.0, prompt.bottom()));
    ui.painter().rect(input, 0.0, t.input_bg, Stroke::new(1.0, t.input_border), egui::StrokeKind::Inside);
    // DBeaver cuts the hint at the edge of the box
    ui.painter().with_clip_rect(input.shrink(2.0).intersect(ui.clip_rect())).text(
        pos2(input.left() + 8.0, input.center().y),
        Align2::LEFT_CENTER,
        "Press Ctrl+Enter to submit your query, press Enter to insert a new line",
        small.clone(),
        t.text_muted,
    );
    ui.painter().hline(inner.x_range(), prompt.top() - 4.0, Stroke::new(1.0, t.border));

    // message area: nothing to show without an AI profile
    let body = Rect::from_min_max(pos2(inner.left(), sep_y + 1.0), pos2(inner.right(), prompt.top() - 5.0));
    let g = elided(ui.painter(), "No AI profile configured", egui::FontId::proportional(fonts::UI_SIZE), t.text_muted, body.width());
    ui.painter().galley(body.center() - g.size() / 2.0, g, t.text_muted);
    ui.allocate_rect(r, Sense::hover());
}
