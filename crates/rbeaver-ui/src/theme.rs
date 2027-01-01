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
    /// Our own, warm and light.
    Sand,
    /// Our own, dark with the orange of the app icon.
    Ember,
    /// Our own, dark blue.
    Midnight,
    /// Our own, dark green.
    Forest,
}

impl Theme {
    /// DBeaver's two, then our own.
    pub const ALL: [Theme; 6] = [Theme::Light, Theme::Dark, Theme::Sand, Theme::Ember, Theme::Midnight, Theme::Forest];
    /// The first of our own in `ALL`: lists draw a line before it.
    pub const FIRST_OWN: Theme = Theme::Sand;

    pub fn tokens(self) -> &'static Tokens {
        match self {
            Theme::Light => &LIGHT,
            Theme::Dark => &DARK,
            Theme::Sand => &SAND,
            Theme::Ember => &EMBER,
            Theme::Midnight => &MIDNIGHT,
            Theme::Forest => &FOREST,
        }
    }

    /// The names shown in Window ▸ Preferences ▸ User Interface ▸ Appearance.
    pub fn label(self) -> &'static str {
        match self {
            Theme::Light => "Light",
            Theme::Dark => "Dark",
            Theme::Sand => "Sand",
            Theme::Ember => "Ember",
            Theme::Midnight => "Midnight",
            Theme::Forest => "Forest",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Theme::Light => "light",
            Theme::Dark => "dark",
            Theme::Sand => "sand",
            Theme::Ember => "ember",
            Theme::Midnight => "midnight",
            Theme::Forest => "forest",
        }
    }

    /// Also maps the pre-RBeaver theme keys: "pro" was dark, "studio" / "classic" were light.
    pub fn from_key(key: &str) -> Theme {
        match key {
            "dark" | "pro" => Theme::Dark,
            "sand" => Theme::Sand,
            "ember" => Theme::Ember,
            "midnight" => Theme::Midnight,
            "forest" => Theme::Forest,
            _ => Theme::Light,
        }
    }

    pub fn is_dark(self) -> bool {
        !matches!(self, Theme::Light | Theme::Sand)
    }

    /// SQL keywords are bold in DBeaver, and in our own themes.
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
    // the track of scroll bars and progress bars (text boxes have their own background below)
    v.extreme_bg_color = t.scroll_track;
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
    // `bg_fill` paints scroll bar thumbs and sliders; buttons and menus use `weak_bg_fill`
    w.inactive.bg_fill = t.scroll_thumb;
    w.inactive.weak_bg_fill = t.button_bg;
    w.inactive.bg_stroke = hair(t.input_border);
    w.inactive.fg_stroke = hair(t.text);
    w.hovered.bg_fill = t.scroll_thumb;
    w.hovered.weak_bg_fill = t.hover;
    w.hovered.bg_stroke = hair(t.control_accent);
    w.hovered.fg_stroke = hair(t.text);
    w.active.bg_fill = t.scroll_thumb;
    w.active.weak_bg_fill = t.selection;
    w.active.bg_stroke = hair(t.control_accent);
    w.active.fg_stroke = hair(t.text);
    w.open.bg_fill = t.elevated;
    w.open.weak_bg_fill = t.hover;
    w.open.bg_stroke = hair(t.input_border);
    w.open.fg_stroke = hair(t.text);
    for wv in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        wv.corner_radius = r;
        wv.expansion = 0.0;
    }

    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        use egui::{FontFamily, FontId, TextStyle};
        s.spacing.item_spacing = Vec2::new(6.0, 4.0);
        s.spacing.button_padding = Vec2::new(10.0, 4.0);
        s.spacing.interact_size = Vec2::new(24.0, 26.0);
        s.spacing.menu_margin = egui::Margin::same(4);
        s.spacing.indent = 16.0;
        // GTK scroll bars: always there, beside the content, and the content does not fade at the edges
        s.spacing.scroll = egui::style::ScrollStyle {
            bar_width: 8.0,
            bar_inner_margin: 2.0,
            bar_outer_margin: 2.0,
            handle_min_length: 28.0,
            fade: egui::style::ScrollFadeStyle { strength: 0.0, size: 0.0 },
            ..egui::style::ScrollStyle::solid()
        };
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

    fn contrast(a: Color32, b: Color32) -> f32 {
        let light = |c: Color32| {
            let c = egui::Rgba::from(c);
            0.2126 * c.r() + 0.7152 * c.g() + 0.0722 * c.b() + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    /// WCAG: 4.5 for text, 3 for what is meant to stand back. DBeaver's own colours are copied as they are.
    #[test]
    fn our_own_themes_are_readable() {
        let mut bad = Vec::new();
        for theme in Theme::ALL.into_iter().skip_while(|t| *t != Theme::FIRST_OWN) {
            let t = theme.tokens();
            let mut check = |what: &str, text: Color32, back: Color32, least: f32| {
                let c = contrast(text, back);
                if c < least {
                    bad.push(format!("{} {what}: {c:.2} < {least}", theme.label()));
                }
            };
            for back in [t.app_bg, t.panel, t.elevated, t.menu_bg, t.button_bg, t.input_bg, t.section_bg, t.er_body, t.filter_bg] {
                check("text", t.text, back, 4.5);
                check("secondary text", t.text_secondary, back, 4.5);
            }
            for back in [t.app_bg, t.panel, t.elevated, t.input_bg] {
                check("muted text", t.text_muted, back, 4.5);
            }
            for back in [t.pending, t.cell_new, t.cell_deleted, t.grid_cell_selected, t.grid_header_selected, t.conn_test, t.conn_prod] {
                check("text on a coloured cell", t.text, back, 4.5);
            }
            check("selection", t.selection_text, t.selection, 4.5);
            check("tree selection", t.tree_selection_text, t.tree_selection, 4.5);
            check("default button", t.on_accent, t.control_accent, 4.5);
            check("diagram title", t.er_head_text, t.er_head_main, 4.5);
            check("status", t.status_text, t.status_bg, 4.5);
            check("error", t.danger, t.panel, 4.5);
            for (what, c) in [
                ("keyword", t.syn_keyword),
                ("data type", t.syn_datatype),
                ("function", t.syn_function),
                ("string", t.syn_string),
                ("number", t.syn_number),
                ("name", t.syn_ident),
                ("delimiter", t.syn_delimiter),
                ("table", t.syn_table),
                ("column", t.syn_column),
                ("schema", t.syn_schema),
                ("parameter", t.syn_parameter),
            ] {
                check(what, c, t.editor_bg, 4.5);
                check(what, c, t.current_line, 4.5);
            }
            for c in [t.value_number, t.value_datetime, t.value_bool, t.value_binary] {
                check("value", c, t.panel, 4.5);
            }
            check("comment", t.syn_comment, t.editor_bg, 3.0);
            check("line number", t.gutter, t.editor_bg, 3.0);
            check("icon", t.icon, t.app_bg, 3.0);
            check("focus", t.control_accent, t.panel, 3.0);
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }
}
