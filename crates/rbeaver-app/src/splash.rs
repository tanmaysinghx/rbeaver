//! The splash screen, and the app logo texture it shares with the About dialog and the Welcome tab.
//!
//! Like DBeaver's, it is a small borderless window that comes up before the main one. It is the same OS window: it opens
//! as the splash (see [`as_splash`]) and turns into the main window when the splash is done, so nothing flashes first.
//! Layout from DBeaver 25's splash (600×300; `startupMessageRect` 60,273,340,21; `startupProgressRect` 0,294,600,6;
//! version at 170,55). The artwork is RBeaver's own.

use std::collections::HashMap;
use std::sync::OnceLock;

use egui::{Align2, Color32, Rect, Sense, Vec2, pos2};
use rbeaver_core::Engine;
use rbeaver_ui::{Tokens, fonts, icons, theme};

use crate::state::AppState;

/// How long the splash stays up (seconds).
pub const HOLD: f64 = 1.6;
const SIZE: Vec2 = Vec2::new(600.0, 300.0);

/// The main window's geometry, put back when the splash is done. Set only when the window opened as the splash.
static MAIN_WINDOW: OnceLock<egui::ViewportBuilder> = OnceLock::new();

/// Make the first window the splash, centred on where the main window (`main`, with its saved geometry) belongs.
pub fn as_splash(main: egui::ViewportBuilder) -> egui::ViewportBuilder {
    let splash = splash_builder(&main);
    let _ = MAIN_WINDOW.set(main);
    splash
}

fn splash_builder(main: &egui::ViewportBuilder) -> egui::ViewportBuilder {
    let mut b =
        main.clone().with_inner_size(SIZE).with_decorations(false).with_resizable(false).with_maximized(false).with_fullscreen(false);
    b.min_inner_size = None;
    if let (Some(pos), Some(size)) = (main.position, main.inner_size) {
        b = b.with_position(pos + (size - SIZE) / 2.0);
    }
    b
}

/// Whether the window opened as the splash (so it must be turned back into the main window).
pub fn has_window() -> bool {
    MAIN_WINDOW.get().is_some()
}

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

/// The same icon at 64 px, for small sizes (shrinking the 256 px one that far looks ragged).
pub fn load_small_logo(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    load_png(ctx, "rbeaver-logo-small", include_bytes!("../../../assets/icon/png/rbeaver-64.png"))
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

/// 0.0 → 1.0 progress at `elapsed` seconds.
pub fn progress(elapsed: f64) -> f32 {
    (elapsed / HOLD).clamp(0.0, 1.0) as f32
}

/// Advance the splash clock. Returns the progress, or `None` once the time is up or the user dismissed it.
fn tick(ctx: &egui::Context, s: &mut AppState) -> Option<f32> {
    let now = ctx.input(|i| i.time);
    let elapsed = now - *s.splash_started.get_or_insert(now);
    let dismissed = ctx.input(|i| i.pointer.any_click() || i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::Enter));
    ctx.request_repaint();
    (elapsed < HOLD && !dismissed).then(|| progress(elapsed))
}

/// The splash as the app's window. Call first thing every frame; while it returns true there is nothing else to draw.
pub fn show_window(ui: &egui::Ui, s: &mut AppState) -> bool {
    use egui::ViewportCommand as Cmd;
    let Some(main) = MAIN_WINDOW.get().filter(|_| s.show_splash) else { return false };
    let ctx = ui.ctx();
    if let Some(frames) = &mut s.splash_closing {
        // hidden and resizing: once the new size has arrived, draw the workspace and show it
        *frames += 1;
        if (ctx.content_rect().size() - SIZE).length() < 2.0 && *frames < 10 {
            ctx.request_repaint();
            return true;
        }
        ctx.send_viewport_cmd(Cmd::Visible(true));
        ctx.send_viewport_cmd(Cmd::Focus);
        s.show_splash = false;
        return false;
    }
    let closing = ctx.input(|i| i.viewport().close_requested());
    if closing {
        // closing the splash only skips it; quitting here would save the splash's size as the main window's
        ctx.send_viewport_cmd(Cmd::CancelClose);
    }
    let now = tick(ctx, s).filter(|_| !closing);
    paint(ui.painter(), ctx.content_rect(), now.unwrap_or(1.0), s.logo_small.as_ref(), theme::tokens(ctx));
    if now.is_none() {
        s.splash_closing = Some(0);
        ctx.send_viewport_cmd(Cmd::Visible(false));
        ctx.send_viewport_cmd(Cmd::Decorations(true));
        ctx.send_viewport_cmd(Cmd::Resizable(true));
        if let Some(min) = main.min_inner_size {
            ctx.send_viewport_cmd(Cmd::MinInnerSize(min));
        }
        if let Some(size) = main.inner_size {
            ctx.send_viewport_cmd(Cmd::InnerSize(size));
        }
        if let Some(pos) = main.position {
            ctx.send_viewport_cmd(Cmd::OuterPosition(pos));
        }
        if main.maximized == Some(true) {
            ctx.send_viewport_cmd(Cmd::Maximized(true));
        }
        if main.fullscreen == Some(true) {
            ctx.send_viewport_cmd(Cmd::Fullscreen(true));
        }
    }
    true
}

/// The splash over an already open main window (tests, which have no OS window).
pub fn show_overlay(ctx: &egui::Context, s: &mut AppState) {
    if !s.show_splash {
        return;
    }
    let Some(progress) = tick(ctx, s) else {
        s.show_splash = false;
        return;
    };
    let t = theme::tokens(ctx);
    let screen = ctx.content_rect();
    egui::Area::new(egui::Id::new("splash")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
        let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::click());
        ui.painter().rect_filled(rect, 0.0, t.app_bg);
        paint(ui.painter(), Rect::from_center_size(rect.center(), SIZE), progress, s.logo_small.as_ref(), t);
    });
}

fn paint(p: &egui::Painter, r: Rect, progress: f32, logo: Option<&egui::TextureHandle>, t: &Tokens) {
    let p = p.with_clip_rect(r.intersect(p.clip_rect()));
    let at = |x: f32, y: f32| r.min + Vec2::new(x, y);
    let mut bg = egui::Mesh::default();
    for (corner, c) in
        [(r.left_top(), t.splash_from), (r.right_top(), t.splash_to), (r.right_bottom(), t.splash_to), (r.left_bottom(), t.splash_from)]
    {
        bg.colored_vertex(corner, c);
    }
    bg.add_triangle(0, 1, 2);
    bg.add_triangle(0, 2, 3);
    p.add(bg);
    art(&p, r.min, t);

    // logo, name and version
    paint_logo(&p, Rect::from_min_size(at(57.0, 30.0), Vec2::splat(46.0)), logo, 1.0, t.splash_title);
    let name = p.text(at(112.0, 53.0), Align2::LEFT_CENTER, "RBeaver", fonts::semibold(20.0), t.splash_text);
    p.text(
        pos2(name.right() + 8.0, name.bottom() - 5.0),
        Align2::LEFT_BOTTOM,
        env!("CARGO_PKG_VERSION"),
        egui::FontId::proportional(11.0),
        t.splash_text,
    );
    p.text(at(56.0, 197.0), Align2::LEFT_CENTER, "RBEAVER", fonts::semibold(68.0), t.splash_title);
    p.text(at(59.0, 247.0), Align2::LEFT_CENTER, "Universal Database Manager", egui::FontId::proportional(16.0), t.splash_text);

    // status message and the progress bar along the bottom edge
    let step = STEPS[((progress * STEPS.len() as f32) as usize).min(STEPS.len() - 1)];
    p.text(at(60.0, 280.0), Align2::LEFT_CENTER, step, egui::FontId::proportional(11.0), t.splash_text);
    let bar = Rect::from_min_size(at(0.0, 294.0), Vec2::new(SIZE.x, 6.0));
    p.rect_filled(bar, 0.0, t.splash_line);
    p.rect_filled(Rect::from_min_size(bar.min, Vec2::new(bar.width() * progress, bar.height())), 0.0, t.splash_title);
}

/// The picture on the right: three related tables lying on a plane, seen from above at an angle.
fn art(p: &egui::Painter, origin: egui::Pos2, t: &Tokens) {
    // plane coordinates → screen (z lifts off the plane)
    let iso = |x: f32, y: f32, z: f32| origin + Vec2::new(430.0 + (x - y) * 0.87, 30.0 + (x + y) * 0.5 - z);
    let quad = |x: f32, y: f32, w: f32, h: f32, z: f32, c: Color32| {
        let pts = vec![iso(x, y, z), iso(x + w, y, z), iso(x + w, y + h, z), iso(x, y + h, z)];
        p.add(egui::Shape::convex_polygon(pts, c, egui::Stroke::NONE));
    };
    // relations, with a dot at each end
    let line = egui::Stroke::new(1.5, t.splash_line);
    for path in [[(70.0, 45.0), (125.0, 45.0), (125.0, 20.0)], [(35.0, 80.0), (35.0, 150.0), (60.0, 150.0)]] {
        p.add(egui::Shape::line(path.iter().map(|(x, y)| iso(*x, *y, 0.0)).collect(), line));
    }
    const THICK: f32 = 7.0;
    for (x, y, rows, head) in [(0.0, 0.0, 4, t.splash_title), (120.0, -25.0, 3, t.splash_line), (60.0, 110.0, 4, t.splash_title)] {
        let (w, row) = (84.0, 16.0);
        let h = row * (rows + 1) as f32;
        // the two sides facing the viewer, then the top
        for side in [
            [iso(x, y + h, 0.0), iso(x + w, y + h, 0.0), iso(x + w, y + h, THICK), iso(x, y + h, THICK)],
            [iso(x + w, y, 0.0), iso(x + w, y + h, 0.0), iso(x + w, y + h, THICK), iso(x + w, y, THICK)],
        ] {
            p.add(egui::Shape::convex_polygon(side.to_vec(), t.splash_line, egui::Stroke::NONE));
        }
        quad(x, y, w, h, THICK, t.splash_card);
        quad(x, y, w, row, THICK, head);
        for k in 1..=rows {
            let ry = y + k as f32 * row;
            quad(x + 7.0, ry + 6.0, 5.0, 5.0, THICK, if k == 1 { t.splash_title } else { t.splash_line });
            quad(x + 19.0, ry + 6.5, [44.0, 56.0, 36.0, 50.0][k % 4], 3.5, THICK, t.splash_to);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splash_fills_up() {
        assert_eq!(progress(0.0), 0.0);
        assert_eq!(progress(HOLD / 2.0), 0.5);
        assert_eq!(progress(HOLD + 1.0), 1.0);
    }

    #[test]
    fn window_opens_as_the_splash_centred_on_the_main_window() {
        let main = egui::ViewportBuilder::default()
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([900.0, 560.0])
            .with_position([100.0, 50.0])
            .with_maximized(true);
        let b = splash_builder(&main);
        assert_eq!((b.inner_size, b.min_inner_size), (Some(SIZE), None));
        assert_eq!(b.position, Some(pos2(520.0, 350.0)), "centred on the main window");
        assert_eq!((b.decorations, b.maximized), (Some(false), Some(false)));
    }
}
