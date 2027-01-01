//! DBeaver's (GTK) controls: dialog buttons, check boxes, radio buttons and text boxes.
//! They report themselves to assistive technology like egui's own ones.

use egui::{Color32, CornerRadius, Margin, Rect, Response, RichText, Sense, Stroke, TextEdit, TextStyle, Ui, Vec2, WidgetInfo, WidgetType};
use egui::{pos2, vec2};

use crate::icons::{self, Icon};
use crate::{Tokens, fonts, theme};

/// Height of a dialog button.
pub const BUTTON_H: f32 = 30.0;
const BOX: f32 = 16.0;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Plain,
    Primary,
    Danger,
}

/// A dialog button: `ui.add(widgets::primary("OK"))`.
pub struct DialogButton<'a> {
    text: &'a str,
    kind: Kind,
}

/// The button that Enter stands for: filled with the accent colour.
pub fn primary(text: &str) -> DialogButton<'_> {
    DialogButton { text, kind: Kind::Primary }
}

/// The button for something that can't be undone.
pub fn danger(text: &str) -> DialogButton<'_> {
    DialogButton { text, kind: Kind::Danger }
}

/// An ordinary dialog button ("Cancel", "Test Connection ...").
pub fn plain(text: &str) -> DialogButton<'_> {
    DialogButton { text, kind: Kind::Plain }
}

impl egui::Widget for DialogButton<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let t = theme::tokens(ui.ctx());
        let old = ui.style().clone();
        ui.spacing_mut().button_padding.x = 14.0;
        let fill = match self.kind {
            Kind::Danger if theme::current(ui.ctx()).is_dark() => t.conn_prod,
            Kind::Danger => t.danger,
            _ => t.control_accent,
        };
        // a button that can't be pressed looks the same whatever it is for
        let filled = self.kind != Kind::Plain && ui.is_enabled();
        let mut label = RichText::new(self.text);
        if filled {
            let w = &mut ui.visuals_mut().widgets;
            for (state, shade) in [(&mut w.inactive, 0.0), (&mut w.hovered, 0.12), (&mut w.active, 0.24)] {
                state.weak_bg_fill = fill.lerp_to_gamma(t.er_head, shade);
                state.bg_stroke = Stroke::NONE;
            }
            label = label.color(t.on_accent).font(fonts::semibold(13.0));
        }
        let r = ui.add(egui::Button::new(label).min_size(vec2(84.0, BUTTON_H)));
        ui.set_style(old);
        if r.has_focus() {
            let edge = if filled { t.text } else { t.control_accent };
            ui.painter().rect_stroke(r.rect, CornerRadius::same(t.radius), Stroke::new(2.0, edge), egui::StrokeKind::Outside);
        }
        r
    }
}

/// Room for a mark and its text; returns the response and where the mark goes.
fn marked(ui: &mut Ui, text: impl Into<egui::WidgetText>) -> (Response, Rect) {
    let t = theme::tokens(ui.ctx());
    let text: egui::WidgetText = text.into();
    let gap = if text.is_empty() { 0.0 } else { 7.0 };
    let g = text.into_galley(ui, None, ui.available_width() - BOX - gap, TextStyle::Body);
    let size = vec2(BOX + gap + g.size().x, g.size().y.max(ui.spacing().interact_size.y));
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let mark = Rect::from_center_size(pos2(rect.left() + BOX / 2.0, rect.center().y), Vec2::splat(BOX));
    ui.painter().galley(pos2(mark.right() + gap, rect.center().y - g.size().y / 2.0), g, t.text);
    (resp, mark)
}

fn mark_colors(r: &Response, on: bool, t: &Tokens) -> (Color32, Stroke) {
    let edge = if on || r.hovered() || r.has_focus() { t.control_accent } else { t.icon_secondary };
    (if on { t.control_accent } else { t.input_bg }, Stroke::new(if r.has_focus() { 2.0 } else { 1.0 }, edge))
}

/// A check box: white with an edge, or filled with a white tick.
pub fn checkbox(ui: &mut Ui, on: &mut bool, text: impl Into<egui::WidgetText>) -> Response {
    let t = theme::tokens(ui.ctx());
    let text: egui::WidgetText = text.into();
    let label = text.text().to_owned();
    let (mut r, mark) = marked(ui, text);
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), *on, label.as_str()));
    let (fill, edge) = mark_colors(&r, *on, t);
    let p = ui.painter();
    p.rect(mark, CornerRadius::same(t.radius), fill, edge, egui::StrokeKind::Inside);
    if *on {
        let at = |x: f32, y: f32| mark.min + vec2(x, y);
        p.line(vec![at(3.8, 8.2), at(6.8, 11.2), at(12.2, 5.2)], Stroke::new(2.0, t.on_accent));
    }
    r
}

/// A radio button: a round check box with a dot.
pub fn radio(ui: &mut Ui, on: bool, text: &str) -> Response {
    let t = theme::tokens(ui.ctx());
    let (r, mark) = marked(ui, text);
    r.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, ui.is_enabled(), on, text));
    let (fill, edge) = mark_colors(&r, on, t);
    let p = ui.painter();
    p.circle(mark.center(), BOX / 2.0 - 0.5, fill, edge);
    if on {
        p.circle_filled(mark.center(), 3.0, t.on_accent);
    }
    r
}

/// A drop-down list with DBeaver's thin arrow.
pub fn combo(id: impl std::hash::Hash + std::fmt::Debug) -> egui::ComboBox {
    egui::ComboBox::from_id_salt(id).icon(|ui, r, look, _| {
        let at = Rect::from_center_size(r.center(), Vec2::splat(13.0));
        icons::paint(ui.painter(), at, Icon::ChevronDown, look.fg_stroke.color);
    })
}

/// Call first in a context or drop-down menu: rows with room around the text.
pub fn menu(ui: &mut Ui) {
    ui.spacing_mut().button_padding = vec2(10.0, 4.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.set_min_width(160.0);
}

/// A number that can be typed or dragged, looking like the text boxes around it.
pub fn number(ui: &mut Ui, size: egui::Vec2, value: egui::DragValue<'_>) -> Response {
    let t = theme::tokens(ui.ctx());
    ui.scope(|ui| {
        let look = &mut ui.visuals_mut().widgets;
        for w in [&mut look.inactive, &mut look.hovered, &mut look.active] {
            w.weak_bg_fill = t.input_bg;
            w.bg_stroke = Stroke::new(1.0, t.input_border);
        }
        ui.add_sized(size, value)
    })
    .inner
}

/// A text box with DBeaver's height and its blue ring while it has the keyboard.
pub fn text_edit(ui: &mut Ui, edit: TextEdit<'_>) -> Response {
    text_edit_with(ui, edit, Margin::symmetric(8, 5))
}

pub fn text_edit_with(ui: &mut Ui, edit: TextEdit<'_>, margin: Margin) -> Response {
    let t = theme::tokens(ui.ctx());
    let radius = CornerRadius::same(t.radius);
    let frame = egui::Frame::new().fill(t.input_bg).stroke(Stroke::new(1.0, t.input_border)).corner_radius(radius).inner_margin(margin);
    let r = ui.add(edit.frame(frame));
    if r.has_focus() {
        ui.painter().rect_stroke(r.rect, radius, Stroke::new(2.0, t.control_accent), egui::StrokeKind::Inside);
    }
    r
}

/// A vertical scroll bar in `track`, for content `total` high that is scrolled by `offset`. Returns where it is dragged to.
pub fn scroll_bar(ui: &Ui, id: egui::Id, track: Rect, offset: f32, total: f32) -> Option<f32> {
    let t = theme::tokens(ui.ctx());
    let view = track.height();
    let most = total - view;
    if most <= 0.0 || view <= 0.0 {
        return None;
    }
    let resp = ui.interact(track, id, Sense::click_and_drag());
    let handle_h = (view * view / total).max(ui.spacing().scroll.handle_min_length).min(view);
    let free = (view - handle_h).max(1.0);
    let top = track.top() + free * (offset / most).clamp(0.0, 1.0);
    let handle = Rect::from_min_size(pos2(track.left() + 2.0, top), vec2(track.width() - 4.0, handle_h));
    ui.painter().rect_filled(track, 0.0, t.scroll_track);
    ui.painter().rect_filled(handle, f32::from(t.radius), t.scroll_thumb);
    let at = resp.interact_pointer_pos()?;
    // keep hold of the thumb where it was taken; a press beside it brings it there
    let hold = if resp.drag_started() || resp.clicked() || ui.data(|d| d.get_temp::<f32>(id)).is_none() {
        let hold = if handle.contains(at) { at.y - handle.top() } else { handle_h / 2.0 };
        ui.data_mut(|d| d.insert_temp(id, hold));
        hold
    } else {
        ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(handle_h / 2.0)
    };
    if resp.drag_stopped() || resp.clicked() {
        ui.data_mut(|d| d.remove_temp::<f32>(id));
    }
    Some(((at.y - hold - track.top()) / free).clamp(0.0, 1.0) * most)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_filled_marks_are_accented() {
        let t = crate::Theme::Light.tokens();
        egui::__run_test_ui(|ui| {
            let r = ui.label("x");
            assert_eq!(mark_colors(&r, false, t).0, t.input_bg);
            assert_eq!(mark_colors(&r, true, t).0, t.control_accent);
        });
    }
}
