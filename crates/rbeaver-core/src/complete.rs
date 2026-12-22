//! Schema-aware autocomplete (Ctrl+Space): tables, columns of the tables in the
//! current statement (alias-aware), schemas, functions and keywords.

use std::ops::Range;

use crate::driver::{ObjectKind, ObjectNode};
use crate::sql::{self, TokenKind, tokenize};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CatalogTable {
    pub schema: Option<String>,
    pub name: String,
    /// (name, type)
    pub columns: Vec<(String, String)>,
    pub is_view: bool,
}

/// What autocomplete knows about one connection, built from the navigator tree.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Catalog {
    pub tables: Vec<CatalogTable>,
    pub schemas: Vec<String>,
    pub functions: Vec<String>,
}

impl Catalog {
    pub fn from_tree(tree: &[ObjectNode]) -> Self {
        fn walk(nodes: &[ObjectNode], schema: Option<&str>, out: &mut Catalog) {
            for n in nodes {
                match n.kind {
                    ObjectKind::Table | ObjectKind::View => out.tables.push(CatalogTable {
                        schema: schema.map(str::to_string),
                        name: n.name.clone(),
                        columns: n.children.iter().flatten().map(|c| (c.name.clone(), c.meta.clone())).collect(),
                        is_view: n.kind == ObjectKind::View,
                    }),
                    ObjectKind::Function => {
                        let name = n.name.split('(').next().unwrap_or(&n.name).to_string();
                        if !out.functions.contains(&name) {
                            out.functions.push(name);
                        }
                    }
                    ObjectKind::Schema => {
                        out.schemas.push(n.name.clone());
                        walk(n.children.as_deref().unwrap_or(&[]), Some(&n.name), out);
                    }
                    _ => walk(n.children.as_deref().unwrap_or(&[]), schema, out),
                }
            }
        }
        let mut c = Catalog::default();
        walk(tree, None, &mut c);
        c
    }

    fn table(&self, name: &str) -> Option<&CatalogTable> {
        self.tables.iter().find(|t| t.name.eq_ignore_ascii_case(name))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuggestKind {
    Column,
    Table,
    View,
    Schema,
    Function,
    Keyword,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub label: String,
    pub kind: SuggestKind,
    pub detail: String,
}

const FUNCTIONS: &[&str] = &[
    "count", "sum", "avg", "min", "max", "coalesce", "nullif", "lower", "upper", "length", "round", "abs", "substr", "trim", "replace",
    "now", "date", "cast",
];

const KEYWORDS: &[&str] = &[
    "SELECT",
    "FROM",
    "WHERE",
    "GROUP BY",
    "ORDER BY",
    "HAVING",
    "LIMIT",
    "OFFSET",
    "JOIN",
    "LEFT JOIN",
    "INNER JOIN",
    "ON",
    "AS",
    "AND",
    "OR",
    "NOT",
    "IN",
    "IS NULL",
    "IS NOT NULL",
    "LIKE",
    "BETWEEN",
    "DISTINCT",
    "INSERT INTO",
    "VALUES",
    "UPDATE",
    "SET",
    "DELETE FROM",
    "CREATE TABLE",
    "ALTER TABLE",
    "DROP TABLE",
    "CASE",
    "WHEN",
    "THEN",
    "ELSE",
    "END",
    "UNION ALL",
    "EXISTS",
    "DESC",
    "ASC",
    "BEGIN",
    "COMMIT",
    "ROLLBACK",
    "EXPLAIN",
    "WITH",
    "RETURNING",
];

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

/// `(alias-or-name, table)` pairs for the tables named in `stmt`.
fn referenced_tables(stmt: &str) -> Vec<(String, String)> {
    let toks: Vec<_> = tokenize(stmt).into_iter().filter(|t| !matches!(t.kind, TokenKind::Whitespace | TokenKind::Comment)).collect();
    let text = |i: usize| toks.get(i).map(|t| stmt[t.range.clone()].trim_matches(|c| c == '"' || c == '`').to_string());
    let is_name = |i: usize| toks.get(i).is_some_and(|t| matches!(t.kind, TokenKind::Ident | TokenKind::QuotedIdent | TokenKind::Function));
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let kw = stmt[toks[i].range.clone()].to_ascii_uppercase();
        i += 1;
        if !matches!(kw.as_str(), "FROM" | "JOIN" | "UPDATE" | "INTO") {
            continue;
        }
        // one or more comma-separated table references
        loop {
            if !is_name(i) {
                break;
            }
            let mut table = text(i).unwrap_or_default();
            i += 1;
            if text(i).as_deref() == Some(".") && is_name(i + 1) {
                table = text(i + 1).unwrap_or_default();
                i += 2;
            }
            if text(i).is_some_and(|t| t.eq_ignore_ascii_case("AS")) {
                i += 1;
            }
            let alias = if toks.get(i).is_some_and(|t| t.kind == TokenKind::Ident) {
                i += 1;
                text(i - 1).unwrap_or_default()
            } else {
                table.clone()
            };
            out.push((alias, table));
            if text(i).as_deref() == Some(",") {
                i += 1;
            } else {
                break;
            }
        }
    }
    out
}

/// Suggestions for the caret at byte `cursor`, and the byte range they replace.
pub fn complete(src: &str, cursor: usize, catalog: &Catalog) -> (Range<usize>, Vec<Suggestion>) {
    let cursor = cursor.min(src.len());
    let b = src.as_bytes();
    let mut start = cursor;
    while start > 0 && is_ident_byte(b[start - 1]) {
        start -= 1;
    }
    let prefix = src[start..cursor].to_lowercase();
    let stmt = sql::statement_at(src, cursor).map(|r| &src[r]).unwrap_or("");
    let refs = referenced_tables(stmt);
    let column = |t: &CatalogTable, (n, ty): &(String, String)| Suggestion {
        label: n.clone(),
        kind: SuggestKind::Column,
        detail: format!("{} · {ty}", t.name),
    };
    let table = |t: &CatalogTable| Suggestion {
        label: t.name.clone(),
        kind: if t.is_view { SuggestKind::View } else { SuggestKind::Table },
        detail: t.schema.clone().unwrap_or_default(),
    };

    let mut items: Vec<Suggestion> = Vec::new();
    if start > 0 && b[start - 1] == b'.' {
        // qualified: alias.column, table.column or schema.table
        let mut q = start - 1;
        while q > 0 && (is_ident_byte(b[q - 1]) || b[q - 1] == b'"') {
            q -= 1;
        }
        let qual = src[q..start - 1].trim_matches('"');
        let target = refs.iter().find(|(a, _)| a.eq_ignore_ascii_case(qual)).map(|(_, t)| t.as_str()).unwrap_or(qual);
        if let Some(t) = catalog.table(target) {
            items.extend(t.columns.iter().map(|c| column(t, c)));
        } else {
            items.extend(catalog.tables.iter().filter(|t| t.schema.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(qual))).map(table));
        }
    } else {
        let before = src[..start].trim_end();
        let prev_word = before.rsplit(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or("").to_ascii_uppercase();
        let wants_table =
            matches!(prev_word.as_str(), "FROM" | "JOIN" | "INTO" | "UPDATE" | "TABLE") || before.ends_with(',') && refs.is_empty();
        let mut cols: Vec<Suggestion> = Vec::new();
        for (_, name) in &refs {
            if let Some(t) = catalog.table(name) {
                for c in &t.columns {
                    if !cols.iter().any(|s| s.label == c.0) {
                        cols.push(column(t, c));
                    }
                }
            }
        }
        let tables: Vec<Suggestion> = catalog.tables.iter().map(table).collect();
        if wants_table {
            items.extend(tables);
            items.extend(catalog.schemas.iter().map(|s| Suggestion { label: s.clone(), kind: SuggestKind::Schema, detail: String::new() }));
        } else {
            items.extend(cols);
            items.extend(tables);
            let funcs = catalog.functions.iter().map(String::as_str).chain(FUNCTIONS.iter().copied());
            items.extend(funcs.map(|f| Suggestion { label: format!("{f}()"), kind: SuggestKind::Function, detail: String::new() }));
            items.extend(KEYWORDS.iter().map(|k| Suggestion { label: k.to_string(), kind: SuggestKind::Keyword, detail: String::new() }));
        }
    }

    // prefix matches first, then substring matches; stable within each group
    let mut starts: Vec<Suggestion> = Vec::new();
    let mut contains: Vec<Suggestion> = Vec::new();
    for s in items {
        let l = s.label.to_lowercase();
        if l.starts_with(&prefix) {
            starts.push(s);
        } else if prefix.len() >= 2 && l.contains(&prefix) {
            contains.push(s);
        }
    }
    starts.extend(contains);
    starts.truncate(60);
    (start..cursor, starts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Catalog {
        let t = |name: &str, cols: &[&str]| ObjectNode {
            kind: ObjectKind::Table,
            name: name.into(),
            meta: String::new(),
            children: Some(cols.iter().map(|c| ObjectNode::leaf(ObjectKind::Column, *c, "text")).collect()),
        };
        Catalog::from_tree(&[ObjectNode {
            kind: ObjectKind::Schema,
            name: "public".into(),
            meta: String::new(),
            children: Some(vec![ObjectNode::folder(
                "Tables",
                vec![t("orders", &["id", "customer_id", "status"]), t("customers", &["id", "email"])],
            )]),
        }])
    }

    fn labels(src: &str) -> Vec<String> {
        complete(src, src.len(), &catalog()).1.into_iter().map(|s| s.label).collect()
    }

    #[test]
    fn suggests_tables_after_from() {
        assert_eq!(labels("select * from cu"), ["customers"]);
        let all = labels("select * from ");
        assert_eq!(&all[..3], ["orders", "customers", "public"]);
    }

    #[test]
    fn suggests_columns_of_alias() {
        let src = "select o.st from orders o";
        let (range, items) = complete(src, 11, &catalog());
        assert_eq!(&src[range], "st");
        assert_eq!(items.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(), ["status", "customer_id"]);
        let (_, items) = complete("select public. from x", 14, &catalog());
        assert_eq!(items.len(), 2);
    }

    #[test]
    fn columns_of_statement_tables_come_first() {
        let src = "select  from orders o join customers c on c.id = o.customer_id";
        let (_, items) = complete(src, 7, &catalog());
        assert_eq!(items.iter().take(4).map(|s| s.label.as_str()).collect::<Vec<_>>(), ["id", "customer_id", "status", "email"]);
        assert!(items.iter().any(|s| s.kind == SuggestKind::Keyword));
        assert_eq!(labels("sel"), ["SELECT"]);
    }
}
