use egui::{Color32, CornerRadius, Stroke, Vec2};
use serde::{Deserialize, Serialize};

include!(concat!(env!("OUT_DIR"), "/tokens.rs"));

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// DBeaver Light (DBeaver's default).
    #[default]
    Light,
    /// DBeaver Dark (Eclipse dark base).
    Dark,
}

impl Theme {
    pub const ALL: [Theme; 2] = [Theme::Light, Theme::Dark];

    pub fn tokens(self) -> &'static Tokens {
        match self {
            Theme::Light => &LIGHT,
            Theme::Dark => &DARK,
        }
    }

    /// The names DBeaver uses in Window ▸ Preferences ▸ User Interface ▸ Appearance.
    pub fn label(self) -> &'static str {
        match self {
            Theme::Light => "Light",
            Theme::Dark => "Dark",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Theme::Light => "light",
            Theme::Dark => "dark",
        }
    }

    /// Also maps the pre-RBeaver theme keys: "pro" was dark, "studio" / "classic" were light.
    pub fn from_key(key: &str) -> Theme {
        match key {
            "dark" | "pro" => Theme::Dark,
            _ => Theme::Light,
        }
    }

    pub fn is_dark(self) -> bool {
        self == Theme::Dark
    }

    /// SQL keywords are bold in DBeaver (both themes).
    pub fn keyword_family(self) -> egui::FontFamily {
        egui::FontFamily::Name(crate::fonts::MONO_BOLD.into())
    }
}

/// Store the active theme in egui's memory so any widget can read its tokens.
pub fn current(ctx: &egui::Context) -> Theme {
    ctx.data(|d| d.get_temp::<Theme>(egui::Id::new("rbeaver-theme"))).unwrap_or_default()
}

pub fn tokens(ctx: &egui::Context) -> &'static Tokens {
    current(ctx).tokens()
}

/// Apply a theme: egui visuals + DBeaver-like density.
pub fn apply(ctx: &egui::Context, theme: Theme, ui_font_size: f32) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("rbeaver-theme"), theme));
    let t = theme.tokens();
    let r = CornerRadius::same(t.radius);
    let hair = |c: Color32| Stroke::new(1.0, c);

    let mut v = if theme.is_dark() { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.override_text_color = Some(t.text);
    v.weak_text_color = Some(t.text_muted);
    v.hyperlink_color = t.accent;
    v.faint_bg_color = t.grid_alt;
    v.extreme_bg_color = t.input_bg;
    v.text_edit_bg_color = Some(t.input_bg);
    v.code_bg_color = t.editor_bg;
    v.warn_fg_color = t.warning;
    v.error_fg_color = t.danger;
    v.panel_fill = t.panel;
    v.window_fill = t.elevated;
    v.window_stroke = hair(t.border);
    v.window_corner_radius = CornerRadius::same(t.radius.saturating_mul(2));
    v.menu_corner_radius = r;
    v.window_shadow = egui::epaint::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(90) };
    v.popup_shadow = egui::epaint::Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(60) };
    v.selection.bg_fill = t.selection;
    v.selection.stroke = hair(t.text);
    v.text_cursor.stroke = Stroke::new(2.0, t.accent);
    v.striped = true;
    v.indent_has_left_vline = false;

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = t.panel;
    w.noninteractive.weak_bg_fill = t.panel;
    w.noninteractive.bg_stroke = hair(t.border);
    w.noninteractive.fg_stroke = hair(t.text);
    w.inactive.bg_fill = t.button_bg;
    w.inactive.weak_bg_fill = t.button_bg;
    w.inactive.bg_stroke = hair(t.border);
    w.inactive.fg_stroke = hair(t.text);
    w.hovered.bg_fill = t.elevated;
    w.hovered.weak_bg_fill = t.elevated;
    w.hovered.bg_stroke = hair(t.focus);
    w.hovered.fg_stroke = hair(t.text);
    w.active.bg_fill = t.selection;
    w.active.weak_bg_fill = t.selection;
    w.active.bg_stroke = hair(t.focus);
    w.active.fg_stroke = hair(t.text);
    w.open.bg_fill = t.elevated;
    w.open.weak_bg_fill = t.elevated;
    w.open.bg_stroke = hair(t.border);
    w.open.fg_stroke = hair(t.text);
    for wv in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        wv.corner_radius = r;
        wv.expansion = 0.0;
    }

    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        use egui::{FontFamily, FontId, TextStyle};
        s.spacing.item_spacing = Vec2::new(6.0, 4.0);
        s.spacing.button_padding = Vec2::new(8.0, 3.0);
        s.spacing.interact_size = Vec2::new(24.0, 22.0);
        s.spacing.menu_margin = egui::Margin::same(4);
        s.spacing.indent = 16.0;
        s.text_styles = [
            (TextStyle::Small, FontId::new(ui_font_size - 1.5, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(ui_font_size, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(ui_font_size, FontFamily::Proportional)),
            (TextStyle::Heading, FontId::new(ui_font_size + 3.0, FontFamily::Name(crate::fonts::UI_SEMIBOLD.into()))),
            (TextStyle::Monospace, FontId::new(ui_font_size, FontFamily::Monospace)),
        ]
        .into();
        s.interaction.tooltip_delay = 0.4;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_come_from_vision_md() {
        // DBeaver's own values: resultset selection 175,215,255 / dark #466b91, SQL keyword COLOR_DARK_RED
        assert_eq!(LIGHT.selection, Color32::from_rgb(175, 215, 255));
        assert_eq!(DARK.selection, Color32::from_rgb(0x46, 0x6B, 0x91));
        assert_eq!(LIGHT.syn_keyword, Color32::from_rgb(128, 0, 0));
        assert_eq!(DARK.app_bg, Color32::from_rgb(0x48, 0x48, 0x4C));
    }

    #[test]
    fn theme_keys_round_trip_and_old_keys_map() {
        for t in Theme::ALL {
            assert_eq!(Theme::from_key(t.key()), t);
        }
        assert_eq!(Theme::from_key("pro"), Theme::Dark);
        assert_eq!(Theme::from_key("classic"), Theme::Light);
        assert_eq!(Theme::from_key("nope"), Theme::Light);
    }
}
