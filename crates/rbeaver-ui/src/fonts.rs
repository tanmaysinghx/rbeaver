//! Bundled fonts (SIL OFL 1.1): Noto Sans for the UI and the grid, Noto Sans Mono for SQL. These are the faces
//! DBeaver renders with on a default Linux desktop (GTK "Sans 10" / "Monospace 10" → Noto via fontconfig), so
//! RBeaver matches the reference screenshots exactly and renders the same everywhere.
//!
//! Noto Sans Mono has no italic. DBeaver's italic aliases come from GTK synthesising an oblique face, which egui
//! can't do, so `mono_italic` falls back to the upright face.

use std::sync::Arc;

use egui::{FontData, FontDefinitions, FontFamily};

/// Bold UI face (DBeaver uses bold, not semi-bold: dialog titles, section headers).
pub const UI_SEMIBOLD: &str = "noto-sans-bold";
pub const MONO_MEDIUM: &str = "noto-mono-medium";
/// SQL keywords (DBeaver default: bold).
pub const MONO_BOLD: &str = "noto-mono-bold";
pub const MONO_ITALIC: &str = "noto-mono-italic";

/// GTK "Sans 10" / "Monospace 10" at 96 dpi.
pub const UI_SIZE: f32 = 13.33;
/// The result grid uses a slightly smaller face than the rest of the UI.
pub const GRID_SIZE: f32 = 12.0;

macro_rules! font {
    ($file:literal) => {
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/fonts/", $file))
    };
}

pub fn definitions() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    };
    add("noto-sans", font!("NotoSans-Regular.ttf"));
    add(UI_SEMIBOLD, font!("NotoSans-Bold.ttf"));
    add("noto-mono", font!("NotoSansMono-Regular.ttf"));
    add(MONO_BOLD, font!("NotoSansMono-Bold.ttf"));

    // keep egui's defaults as fallbacks (emoji, symbols)
    let prop = fonts.families.entry(FontFamily::Proportional).or_default();
    prop.insert(0, "noto-sans".to_owned());
    let mono = fonts.families.entry(FontFamily::Monospace).or_default();
    mono.insert(0, "noto-mono".to_owned());
    let fallbacks: Vec<String> = fonts.families[&FontFamily::Proportional][1..].to_vec();
    // no medium or italic mono faces exist: those families use the regular face
    for (family, face) in [(UI_SEMIBOLD, UI_SEMIBOLD), (MONO_MEDIUM, "noto-mono"), (MONO_BOLD, MONO_BOLD), (MONO_ITALIC, "noto-mono")] {
        let mut list = vec![face.to_owned()];
        list.extend(fallbacks.iter().cloned());
        fonts.families.insert(FontFamily::Name(family.into()), list);
    }
    fonts
}

pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(definitions());
}

/// Bold UI text (section headers, dialog titles).
pub fn semibold(size: f32) -> egui::FontId {
    egui::FontId::new(size, FontFamily::Name(UI_SEMIBOLD.into()))
}

pub fn mono(size: f32) -> egui::FontId {
    egui::FontId::monospace(size)
}

pub fn mono_italic(size: f32) -> egui::FontId {
    egui::FontId::new(size, FontFamily::Name(MONO_ITALIC.into()))
}

/// The proportional face the result grid uses.
pub fn grid(size: f32) -> egui::FontId {
    egui::FontId::proportional(size)
}
