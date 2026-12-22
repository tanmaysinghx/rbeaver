//! The splash screen shown while the workspace comes up, and the app logo texture
//! it shares with the About dialog and the Welcome tab.

use std::collections::HashMap;

use egui::{Align2, Color32, Rect, Sense, Vec2, pos2};
use rbeaver_core::Engine;
use rbeaver_ui::{Tokens, fonts, icons, theme};

use crate::state::AppState;

/// How long the splash stays fully visible, and how long it takes to fade out (seconds).
pub const HOLD: f64 = 1.1;
pub const FADE: f64 = 0.35;

const STEPS: &[&str] = &["Loading themes and fonts…", "Reading connections…", "Restoring SQL scripts…", "Ready"];

/// Decode a bundled PNG once and upload it as an egui texture.
fn load_png(ctx: &egui::Context, name: &str, bytes: &[u8]) -> Option<egui::TextureHandle> {
    let icon = eframe::icon_data::from_png_bytes(bytes).ok()?;
    let image = egui::ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba);
    Some(ctx.load_texture(name, image, egui::TextureOptions::LINEAR))
}

/// Decode the bundled app icon once and upload it as a texture.
pub fn load_logo(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    load_png(ctx, "rbeaver-logo", include_bytes!("../../../assets/icon/png/rbeaver-256.png"))
}

/// Decode the bundled official database engine logos once into GPU textures.
pub fn load_engine_icons(ctx: &egui::Context) -> HashMap<Engine, egui::TextureHandle> {
    let entries: [(Engine, &str, &[u8]); 7] = [
        (Engine::Postgres, "engine-pg", include_bytes!("../../../assets/engines/postgresql.png")),
        (Engine::MySql, "engine-mysql", include_bytes!("../../../assets/engines/mysql.png")),
        (Engine::MariaDb, "engine-maria", include_bytes!("../../../assets/engines/mariadb.png")),
        (Engine::Sqlite, "engine-sqlite", include_bytes!("../../../assets/engines/sqlite.png")),
        (Engine::ClickHouse, "engine-ch", include_bytes!("../../../assets/engines/clickhouse.png")),
        (Engine::SqlServer, "engine-mssql", include_bytes!("../../../assets/engines/sqlserver.png")),
        (Engine::DuckDb, "engine-duckdb", include_bytes!("../../../assets/engines/duckdb.png")),
    ];
    let mut map = HashMap::new();
    for (engine, name, bytes) in entries {
        if let Some(tex) = load_png(ctx, name, bytes) {
            map.insert(engine, tex);
        }
    }
    map
}

/// Paint a real official engine icon (falling back to the painter-drawn badge if missing).
/// Transparent icons with dark strokes sit on a crisp white rounded tile (`t.engine_fg`)
/// so they remain sharp across Pro (dark), Studio (light) and Classic themes.
pub fn paint_engine_icon(p: &egui::Painter, rect: Rect, engine: Engine, textures: &HashMap<Engine, egui::TextureHandle>, t: &Tokens) {
    let Some(tex) = textures.get(&engine) else {
        icons::engine_badge(p, rect, engine, t);
        return;
    };
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    match engine {
        Engine::ClickHouse => {
            p.image(tex.id(), rect, uv, Color32::WHITE);
        }
        Engine::DuckDb => {
            let rim = (rect.width() * 0.5).max(3.0);
            p.image(tex.id(), rect, uv, Color32::WHITE);
            p.circle_stroke(rect.center(), rim, egui::Stroke::new(1.0, t.border));
        }
        _ => {
            let radius = (rect.width() * 0.22).max(3.0);
            p.rect_filled(rect, radius, t.engine_fg);
            p.rect_stroke(rect, radius, egui::Stroke::new(1.0, t.border.gamma_multiply(0.5)), egui::StrokeKind::Inside);
            let pad = (rect.width() * 0.12).max(1.5);
            p.image(tex.id(), rect.shrink(pad), uv, Color32::WHITE);
        }
    }
}

/// Draw the logo (falls back to an accent tile if the texture is missing).
pub fn logo(ui: &mut egui::Ui, texture: Option<&egui::TextureHandle>, size: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_logo(ui.painter(), rect, texture, 1.0, theme::tokens(ui.ctx()).accent);
    resp
}

fn paint_logo(p: &egui::Painter, rect: Rect, texture: Option<&egui::TextureHandle>, alpha: f32, fallback: Color32) {
    match texture {
        Some(tex) => {
            p.image(tex.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE.gamma_multiply(alpha));
        }
        None => {
            p.rect_filled(rect, rect.width() * 0.22, fallback.gamma_multiply(alpha));
        }
    }
}

/// 0.0 → 1.0 progress and opacity of the splash at `elapsed` seconds.
pub fn phase(elapsed: f64) -> (f32, f32) {
    let progress = (elapsed / HOLD).clamp(0.0, 1.0) as f32;
    let alpha = if elapsed <= HOLD { 1.0 } else { (1.0 - (elapsed - HOLD) / FADE).clamp(0.0, 1.0) as f32 };
    (progress, alpha)
}

/// Paint the splash over the whole window. Returns false once it has finished.
pub fn show(ctx: &egui::Context, s: &mut AppState) -> bool {
    if !s.show_splash {
        return false;
    }
    let now = ctx.input(|i| i.time);
    let started = *s.splash_started.get_or_insert(now);
    let elapsed = now - started;
    let (progress, alpha) = phase(elapsed);
    let skip = ctx.input(|i| i.pointer.any_click() || i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::Enter));
    if alpha <= 0.0 || (skip && elapsed > 0.15) {
        s.show_splash = false;
        s.splash_started = None;
        return false;
    }
    let t = theme::tokens(ctx);
    let screen = ctx.content_rect();
    egui::Area::new(egui::Id::new("splash")).order(egui::Order::Foreground).fixed_pos(screen.min).interactable(true).show(ctx, |ui| {
        let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::click());
        let p = ui.painter();
        let fade = |c: Color32| c.gamma_multiply(alpha);
        p.rect_filled(rect, 0.0, fade(t.app_bg));

        // card
        let card = Rect::from_center_size(rect.center(), Vec2::new(460.0, 300.0));
        p.rect(card, 12.0, fade(t.panel), egui::Stroke::new(1.0, fade(t.border)), egui::StrokeKind::Inside);
        let cx = card.center().x;
        let logo = Rect::from_center_size(pos2(cx, card.top() + 84.0), Vec2::splat(104.0));
        paint_logo(p, logo, s.logo.as_ref(), alpha, t.accent);
        p.text(pos2(cx, card.top() + 168.0), Align2::CENTER_CENTER, "RBeaver", fonts::semibold(30.0), fade(t.text));
        p.text(
            pos2(cx, card.top() + 198.0),
            Align2::CENTER_CENTER,
            "Fast, native database client",
            egui::FontId::proportional(13.0),
            fade(t.text_secondary),
        );

        // progress bar + step
        let bar = Rect::from_center_size(pos2(cx, card.bottom() - 54.0), Vec2::new(300.0, 3.0));
        p.rect_filled(bar, 1.5, fade(t.grid_line));
        let done = Rect::from_min_size(bar.min, Vec2::new(bar.width() * ease(progress), bar.height()));
        p.rect_filled(done, 1.5, fade(t.accent));
        let step = STEPS[((progress * STEPS.len() as f32) as usize).min(STEPS.len() - 1)];
        p.text(pos2(cx, card.bottom() - 34.0), Align2::CENTER_CENTER, step, egui::FontId::proportional(11.5), fade(t.text_muted));
        p.text(
            pos2(card.right() - 14.0, card.bottom() - 14.0),
            Align2::RIGHT_CENTER,
            format!("v{}", env!("CARGO_PKG_VERSION")),
            fonts::mono(10.5),
            fade(t.text_muted),
        );
        p.text(
            pos2(card.left() + 14.0, card.bottom() - 14.0),
            Align2::LEFT_CENTER,
            "ArtCraft · MIT OR Apache-2.0",
            egui::FontId::proportional(10.5),
            fade(t.text_muted),
        );
    });
    ctx.request_repaint();
    true
}

fn ease(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splash_holds_then_fades() {
        assert_eq!(phase(0.0), (0.0, 1.0));
        assert_eq!(phase(HOLD), (1.0, 1.0));
        let (p, a) = phase(HOLD + FADE / 2.0);
        assert_eq!(p, 1.0);
        assert!((a - 0.5).abs() < 0.01);
        assert_eq!(phase(HOLD + FADE + 0.1).1, 0.0);
    }
}
