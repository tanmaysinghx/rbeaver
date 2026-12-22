//! SQL syntax highlighting for `egui::TextEdit` via a layouter, with DBeaver's semantic colours: names that
//! resolve against the connection's schema are coloured as tables (and their aliases) or columns, and derived
//! column aliases (`AS revenue`) take the column colour too. Functions are bold, keywords bold, comments plain.

use std::collections::HashSet;
use std::ops::Range;

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId};
use rbeaver_core::complete::Catalog;
use rbeaver_core::sql::{Token, TokenKind, tokenize};

use crate::fonts;
use crate::theme::Theme;

/// What the schema knows, lower-cased, for semantic colouring.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Semantics {
    pub tables: HashSet<String>,
    pub columns: HashSet<String>,
    pub schemas: HashSet<String>,
}

impl Semantics {
    pub fn from_catalog(c: &Catalog) -> Self {
        Self {
            tables: c.tables.iter().map(|t| t.name.to_lowercase()).collect(),
            columns: c.tables.iter().flat_map(|t| t.columns.iter().map(|(n, _)| n.to_lowercase())).collect(),
            schemas: c.schemas.iter().map(|s| s.to_lowercase()).collect(),
        }
    }
}

/// Semantic role of an identifier token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Table,
    /// Table alias (`o` in `orders o`), wherever it is used.
    Alias,
    Column,
    /// Column alias introduced by `AS` (`revenue`), wherever it is used.
    Derived,
    Schema,
}

fn ident_name(src: &str, tok: &Token) -> String {
    src[tok.range.clone()].trim_matches(['"', '`', '[', ']']).to_lowercase()
}

/// Classify identifier tokens against `sem`. Returns (token range, role) for the identifiers that resolve.
pub fn classify(src: &str, tokens: &[Token], sem: &Semantics) -> Vec<(Range<usize>, Role)> {
    let sig: Vec<usize> =
        tokens.iter().enumerate().filter(|(_, t)| !matches!(t.kind, TokenKind::Whitespace | TokenKind::Comment)).map(|(i, _)| i).collect();
    let text = |k: usize| -> &str { sig.get(k).map_or("", |&i| &src[tokens[i].range.clone()]) };
    let kind = |k: usize| sig.get(k).map(|&i| tokens[i].kind);
    let is_ident = |k: usize| matches!(kind(k), Some(TokenKind::Ident | TokenKind::QuotedIdent));
    let name = |k: usize| sig.get(k).map(|&i| ident_name(src, &tokens[i])).unwrap_or_default();
    let is_kw = |k: usize, w: &str| kind(k) == Some(TokenKind::Keyword) && text(k).eq_ignore_ascii_case(w);

    // pass 1: aliases of tables, and derived column names
    let mut aliases: HashSet<String> = HashSet::new();
    let mut derived: HashSet<String> = HashSet::new();
    // positions right after `AS` that name a derived column, even when the name is also a table's
    let mut derived_at: HashSet<usize> = HashSet::new();
    for k in 0..sig.len() {
        if !is_ident(k) {
            continue;
        }
        let n = name(k);
        let qualified = k > 0 && text(k - 1) == ".";
        let after_as = k > 0 && is_kw(k - 1, "AS");
        let as_of_table = k >= 2 && is_ident(k - 2) && sem.tables.contains(&name(k - 2)) && !derived_at.contains(&(k - 2));
        if after_as && !as_of_table {
            derived.insert(n);
            derived_at.insert(k);
        } else if sem.tables.contains(&n) && (!qualified || (k >= 2 && sem.schemas.contains(&name(k - 2)))) {
            let a = if is_kw(k + 1, "AS") { k + 2 } else { k + 1 };
            if is_ident(a) && !sem.tables.contains(&name(a)) {
                aliases.insert(name(a));
            }
        }
    }
    // pass 2: roles
    let mut out = Vec::new();
    for k in 0..sig.len() {
        if !is_ident(k) {
            continue;
        }
        let n = name(k);
        let after_dot = k > 0 && text(k - 1) == ".";
        let before_dot = text(k + 1) == ".";
        let role = if derived_at.contains(&k) {
            Some(Role::Derived)
        } else if before_dot && aliases.contains(&n) {
            Some(Role::Alias)
        } else if before_dot && sem.tables.contains(&n) {
            Some(Role::Table)
        } else if before_dot && sem.schemas.contains(&n) {
            Some(Role::Schema)
        } else if after_dot && k >= 2 && (aliases.contains(&name(k - 2)) || sem.tables.contains(&name(k - 2))) {
            Some(Role::Column)
        } else if sem.tables.contains(&n) {
            Some(Role::Table)
        } else if aliases.contains(&n) {
            Some(Role::Alias)
        } else if derived.contains(&n) && !sem.columns.contains(&n) {
            Some(Role::Derived)
        } else if sem.columns.contains(&n) {
            Some(Role::Column)
        } else {
            None
        };
        if let Some(r) = role {
            out.push((tokens[sig[k]].range.clone(), r));
        }
    }
    out
}

/// Lay out `src` with token colours from `theme` (no schema: keywords, literals, comments only).
pub fn layout_job(src: &str, theme: Theme, size: f32, wrap_width: f32) -> LayoutJob {
    layout_job_with(src, theme, size, wrap_width, None)
}

/// Lay out `src` with DBeaver's colours, resolving identifiers against `sem` when given.
pub fn layout_job_with(src: &str, theme: Theme, size: f32, wrap_width: f32, sem: Option<&Semantics>) -> LayoutJob {
    let t = theme.tokens();
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;
    let regular = fonts::mono(size);
    let bold = FontId::new(size, theme.keyword_family());
    let italic = fonts::mono_italic(size);
    let tokens = tokenize(src);
    let roles = sem.map(|s| classify(src, &tokens, s)).unwrap_or_default();
    let mut ri = 0;
    for tok in &tokens {
        while ri < roles.len() && roles[ri].0.start < tok.range.start {
            ri += 1;
        }
        let role = roles.get(ri).filter(|(r, _)| *r == tok.range).map(|(_, role)| *role);
        let (font, color): (&FontId, Color32) = match (tok.kind, role) {
            (_, Some(Role::Table)) => (&regular, t.syn_table),
            (_, Some(Role::Alias)) => (&italic, t.syn_table),
            (_, Some(Role::Column)) => (&regular, t.syn_column),
            (_, Some(Role::Derived)) => (&italic, t.syn_column),
            (_, Some(Role::Schema)) => (&regular, t.syn_schema),
            (TokenKind::Keyword, None) => (&bold, t.syn_keyword),
            (TokenKind::Function, None) => (&bold, t.syn_function),
            (TokenKind::String, None) => (&regular, t.syn_string),
            (TokenKind::Number, None) => (&regular, t.syn_number),
            (TokenKind::Comment, None) => (&regular, t.syn_comment),
            (TokenKind::Operator, None) => (&regular, t.syn_operator),
            (TokenKind::Ident | TokenKind::QuotedIdent | TokenKind::Whitespace, None) => (&regular, t.syn_ident),
        };
        // aliases and derived names are italic in DBeaver; egui slants the glyphs (GTK synthesises it the same way)
        let italics = matches!(role, Some(Role::Alias | Role::Derived));
        let format = TextFormat { font_id: font.clone(), color, italics, line_height: Some(size * 1.42), ..Default::default() };
        job.append(&src[tok.range.clone()], 0.0, format);
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sem() -> Semantics {
        Semantics {
            tables: ["orders", "customers"].map(String::from).into(),
            columns: ["id", "customer_id", "email", "status", "total", "created_at"].map(String::from).into(),
            schemas: ["main"].map(String::from).into(),
        }
    }

    fn roles(src: &str) -> Vec<(String, Role)> {
        classify(src, &tokenize(src), &sem()).into_iter().map(|(r, role)| (src[r].to_string(), role)).collect()
    }

    #[test]
    fn resolves_tables_aliases_columns_and_derived_names_like_dbeaver() {
        let r = roles(
            "SELECT o.customer_id, c.email, count(*) AS orders_n, 1 AS orders FROM orders o JOIN customers AS c ON c.id = o.customer_id ORDER BY orders_n",
        );
        let get = |s: &str| r.iter().filter(|(t, _)| t == s).map(|(_, role)| *role).collect::<Vec<_>>();
        assert_eq!(get("o"), vec![Role::Alias, Role::Alias, Role::Alias]);
        assert_eq!(get("c"), vec![Role::Alias, Role::Alias, Role::Alias]);
        // `AS orders` names a derived column even though `orders` is also a table
        assert_eq!(get("orders"), vec![Role::Derived, Role::Table]);
        assert_eq!(get("customers"), vec![Role::Table]);
        assert_eq!(get("customer_id"), vec![Role::Column, Role::Column]);
        assert_eq!(get("email"), vec![Role::Column]);
        assert_eq!(get("orders_n"), vec![Role::Derived, Role::Derived]);
    }

    #[test]
    fn unknown_names_stay_plain_and_schema_qualified_tables_resolve() {
        let r = roles("SELECT x FROM main.orders WHERE status = 'a'");
        assert!(!r.iter().any(|(t, _)| t == "x"));
        assert!(r.contains(&("main".into(), Role::Schema)));
        assert!(r.contains(&("orders".into(), Role::Table)));
        assert!(r.contains(&("status".into(), Role::Column)));
    }
}
