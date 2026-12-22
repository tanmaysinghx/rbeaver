//! SQL syntax highlighting for `egui::TextEdit` via a layouter.

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId};
use rbeaver_core::sql::{TokenKind, tokenize};

use crate::fonts;
use crate::theme::Theme;

/// Lay out `src` with token colours from `theme`. `wrap_width` is passed through from the layouter.
pub fn layout_job(src: &str, theme: Theme, size: f32, wrap_width: f32) -> LayoutJob {
    let t = theme.tokens();
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;
    let regular = fonts::mono(size);
    let keyword = FontId::new(size, theme.keyword_family());
    let italic = fonts::mono_italic(size);
    for tok in tokenize(src) {
        let (font, color): (&FontId, Color32) = match tok.kind {
            TokenKind::Keyword => (&keyword, t.syn_keyword),
            TokenKind::Function => (&regular, t.syn_function),
            TokenKind::String => (&regular, t.syn_string),
            TokenKind::Number => (&regular, t.syn_number),
            TokenKind::Comment => (&italic, t.syn_comment),
            TokenKind::Operator => (&regular, t.syn_operator),
            TokenKind::Ident | TokenKind::QuotedIdent | TokenKind::Whitespace => (&regular, t.syn_ident),
        };
        let format = TextFormat { font_id: font.clone(), color, line_height: Some(size * 1.55), ..Default::default() };
        job.append(&src[tok.range], 0.0, format);
    }
    job
}
