//! Lightweight SQL lexing: enough for syntax highlighting and for finding statement
//! boundaries the way DBeaver does (`;` or a blank line ends a statement).

use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Keyword,
    Function,
    Ident,
    QuotedIdent,
    String,
    Number,
    Comment,
    Operator,
    Whitespace,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub range: Range<usize>,
}

/// Common keywords across Postgres / MySQL / SQLite. Sorted for binary search.
const KEYWORDS: &[&str] = &[
    "ADD",
    "ALL",
    "ALTER",
    "ANALYZE",
    "AND",
    "ANY",
    "AS",
    "ASC",
    "AUTOINCREMENT",
    "BEGIN",
    "BETWEEN",
    "BIGINT",
    "BOOLEAN",
    "BY",
    "CASCADE",
    "CASE",
    "CAST",
    "CHECK",
    "COLLATE",
    "COLUMN",
    "COMMIT",
    "CONFLICT",
    "CONSTRAINT",
    "CREATE",
    "CROSS",
    "CURRENT_DATE",
    "CURRENT_TIMESTAMP",
    "DATABASE",
    "DEFAULT",
    "DELETE",
    "DESC",
    "DISTINCT",
    "DO",
    "DROP",
    "ELSE",
    "END",
    "EXCEPT",
    "EXISTS",
    "EXPLAIN",
    "FALSE",
    "FETCH",
    "FILTER",
    "FIRST",
    "FOREIGN",
    "FROM",
    "FULL",
    "GRANT",
    "GROUP",
    "HAVING",
    "IF",
    "ILIKE",
    "IN",
    "INDEX",
    "INNER",
    "INSERT",
    "INT",
    "INTEGER",
    "INTERSECT",
    "INTERVAL",
    "INTO",
    "IS",
    "JOIN",
    "KEY",
    "LAST",
    "LATERAL",
    "LEFT",
    "LIKE",
    "LIMIT",
    "NATURAL",
    "NOT",
    "NOTHING",
    "NULL",
    "NULLS",
    "NUMERIC",
    "OFFSET",
    "ON",
    "OR",
    "ORDER",
    "OUTER",
    "OVER",
    "PARTITION",
    "PRAGMA",
    "PRIMARY",
    "REAL",
    "RECURSIVE",
    "REFERENCES",
    "RENAME",
    "REPLACE",
    "RETURNING",
    "REVOKE",
    "RIGHT",
    "ROLLBACK",
    "ROW",
    "ROWS",
    "SAVEPOINT",
    "SCHEMA",
    "SELECT",
    "SET",
    "TABLE",
    "TEMP",
    "TEMPORARY",
    "TEXT",
    "THEN",
    "TO",
    "TRANSACTION",
    "TRIGGER",
    "TRUE",
    "TRUNCATE",
    "UNION",
    "UNIQUE",
    "UPDATE",
    "USING",
    "VACUUM",
    "VALUES",
    "VARCHAR",
    "VIEW",
    "WHEN",
    "WHERE",
    "WINDOW",
    "WITH",
    "WITHOUT",
];

pub fn is_keyword(word: &str) -> bool {
    let upper = word.to_ascii_uppercase();
    KEYWORDS.binary_search(&upper.as_str()).is_ok()
}

/// Split `src` into tokens covering every byte.
pub fn tokenize(src: &str) -> Vec<Token> {
    let b = src.as_bytes();
    let mut out: Vec<Token> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let start = i;
        let c = b[i];
        let kind = if c == b'-' && b.get(i + 1) == Some(&b'-') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            TokenKind::Comment
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            while i < b.len() && !(b[i] == b'*' && b.get(i + 1) == Some(&b'/')) {
                i += 1;
            }
            i = (i + 2).min(b.len());
            TokenKind::Comment
        } else if c == b'\'' || c == b'"' || c == b'`' {
            i += 1;
            loop {
                if i >= b.len() {
                    break;
                }
                if b[i] == c {
                    if b.get(i + 1) == Some(&c) {
                        i += 2; // doubled quote escape
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            if c == b'\'' { TokenKind::String } else { TokenKind::QuotedIdent }
        } else if let Some(tag_len) = dollar_tag(&b[i..]) {
            // Postgres dollar quoting: $tag$ … $tag$ (function bodies, DO blocks)
            let tag = &src[i..i + tag_len];
            i += tag_len;
            i = match src[i..].find(tag) {
                Some(p) => i + p + tag_len,
                None => b.len(),
            };
            TokenKind::String
        } else if c.is_ascii_whitespace() {
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            TokenKind::Whitespace
        } else if c.is_ascii_digit() {
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.' || b[i] == b'_') {
                i += 1;
            }
            TokenKind::Number
        } else if c.is_ascii_alphabetic() || c == b'_' || c >= 0x80 {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$' || b[i] >= 0x80) {
                i += 1;
            }
            let word = &src[start..i];
            let next_non_ws = src[i..].trim_start().as_bytes().first().copied();
            if is_keyword(word) {
                TokenKind::Keyword
            } else if next_non_ws == Some(b'(') {
                TokenKind::Function
            } else {
                TokenKind::Ident
            }
        } else {
            // operators / punctuation: one char at a time (keeps `;` separate), UTF-8 safe
            i += src[i..].chars().next().map(char::len_utf8).unwrap_or(1);
            TokenKind::Operator
        };
        out.push(Token { kind, range: start..i });
    }
    out
}

/// Length of a dollar-quote opening tag (`$$`, `$body$`) at the start of `b`.
/// `$1` (a bind parameter) is not a tag.
fn dollar_tag(b: &[u8]) -> Option<usize> {
    if b.first() != Some(&b'$') {
        return None;
    }
    if b.get(1).is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut j = 1;
    while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] >= 0x80) {
        j += 1;
    }
    (b.get(j) == Some(&b'$')).then_some(j + 1)
}

/// The first keyword of a statement, upper-cased (`"SELECT"`, `"WITH"`, …), skipping
/// comments and opening parentheses. Empty when the statement has none.
pub fn leading_keyword(stmt: &str) -> String {
    tokenize(stmt)
        .into_iter()
        .find(|t| !matches!(t.kind, TokenKind::Whitespace | TokenKind::Comment) && &stmt[t.range.clone()] != "(")
        .filter(|t| matches!(t.kind, TokenKind::Keyword | TokenKind::Ident | TokenKind::Function))
        .map(|t| stmt[t.range].to_ascii_uppercase())
        .unwrap_or_default()
}

/// Byte ranges of the statements in `src`, trimmed, without the trailing `;`.
/// A `;` or a blank line (outside strings and comments) ends a statement.
pub fn split_statements(src: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut end = 0;
    let flush = |start: &mut Option<usize>, end: usize, out: &mut Vec<Range<usize>>| {
        if let Some(s) = start.take() {
            out.push(s..end);
        }
    };
    for tok in tokenize(src) {
        let text = &src[tok.range.clone()];
        match tok.kind {
            TokenKind::Operator if text == ";" => flush(&mut start, end, &mut out),
            TokenKind::Whitespace if text.matches('\n').count() >= 2 => flush(&mut start, end, &mut out),
            TokenKind::Whitespace => {}
            TokenKind::Comment if start.is_none() => {} // leading comments belong to nobody
            _ => {
                if start.is_none() {
                    start = Some(tok.range.start);
                }
                end = tok.range.end;
            }
        }
    }
    flush(&mut start, end, &mut out);
    out
}

/// The statement Ctrl+Enter should run for a caret at byte offset `cursor`:
/// the one containing the caret, else the one ending earlier on the caret's line,
/// else the next one below, else the last one above.
pub fn statement_at(src: &str, cursor: usize) -> Option<Range<usize>> {
    let stmts = split_statements(src);
    let cursor = cursor.min(src.len());
    if let Some(s) = stmts.iter().find(|r| r.start <= cursor && cursor <= r.end) {
        return Some(s.clone());
    }
    let line_start = src[..cursor].rfind('\n').map(|i| i + 1).unwrap_or(0);
    if let Some(s) = stmts.iter().rev().find(|r| r.end <= cursor && r.end >= line_start) {
        return Some(s.clone());
    }
    // below the caret, else (caret after the last statement) the one above
    stmts.iter().find(|r| r.start >= cursor).or(stmts.last()).cloned()
}

/// Toggle `-- ` on every line touched by `range` (Ctrl+/). Returns the new text.
pub fn toggle_line_comment(src: &str, range: Range<usize>) -> String {
    let first = src[..range.start.min(src.len())].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let last = src[range.end.min(src.len())..].find('\n').map(|i| i + range.end).unwrap_or(src.len());
    let block = &src[first..last];
    let all_commented = block.lines().filter(|l| !l.trim().is_empty()).all(|l| l.trim_start().starts_with("--"));
    let changed: Vec<String> = block
        .split('\n')
        .map(|l| {
            if all_commented {
                let ws = l.len() - l.trim_start().len();
                let rest = &l[ws..];
                let rest = rest.strip_prefix("-- ").or_else(|| rest.strip_prefix("--")).unwrap_or(rest);
                format!("{}{}", &l[..ws], rest)
            } else if l.trim().is_empty() {
                l.to_string()
            } else {
                format!("-- {l}")
            }
        })
        .collect();
    format!("{}{}{}", &src[..first], changed.join("\n"), &src[last..])
}

/// (line, column), both 1-based, of byte offset `pos`, for the status bar.
pub fn line_col(src: &str, pos: usize) -> (usize, usize) {
    let pos = pos.min(src.len());
    let before = &src[..pos];
    let line = before.matches('\n').count() + 1;
    let col = before.rsplit('\n').next().map(|l| l.chars().count()).unwrap_or(0) + 1;
    (line, col)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keywords_sorted() {
        assert!(KEYWORDS.windows(2).all(|w| w[0] < w[1]), "KEYWORDS must stay sorted");
    }

    #[test]
    fn tokenizes_kinds() {
        let src = "SELECT count(*), 'it''s' FROM t -- hi\n/* c */ 1.5";
        let kinds: Vec<_> = tokenize(src).into_iter().filter(|t| t.kind != TokenKind::Whitespace).map(|t| t.kind).collect();
        use TokenKind::*;
        assert_eq!(
            kinds,
            vec![Keyword, Function, Operator, Operator, Operator, Operator, String, Keyword, Ident, Comment, Comment, Number]
        );
        // tokens cover the whole input
        let total: usize = tokenize(src).iter().map(|t| t.range.len()).sum();
        assert_eq!(total, src.len());
    }

    #[test]
    fn splits_on_semicolon_and_blank_lines() {
        let src = "select 1;\nselect ';' ; \n\nselect 3\nfrom t\n\n-- c\nselect 4";
        let parts: Vec<&str> = split_statements(src).into_iter().map(|r| &src[r]).collect();
        assert_eq!(parts, vec!["select 1", "select ';'", "select 3\nfrom t", "select 4"]);
    }

    #[test]
    fn dollar_quotes_keep_bodies_whole() {
        let src = "do $$ begin\n\nperform 1; end $$;\ncreate function f() returns int as $fn$ select 1; $fn$ language sql;\nselect $1";
        let parts: Vec<&str> = split_statements(src).into_iter().map(|r| &src[r]).collect();
        assert_eq!(parts.len(), 3, "{parts:?}");
        assert!(parts[0].ends_with("end $$"));
        assert!(parts[1].ends_with("language sql"));
        assert_eq!(parts[2], "select $1");
    }

    #[test]
    fn leading_keywords() {
        assert_eq!(leading_keyword("-- hi\n  select 1"), "SELECT");
        assert_eq!(leading_keyword("(SELECT 1) UNION (SELECT 2)"), "SELECT");
        assert_eq!(leading_keyword("with x as (select 1) select * from x"), "WITH");
        assert_eq!(leading_keyword("  "), "");
    }

    #[test]
    fn statement_under_cursor() {
        let src = "select 1;\nselect 2\nfrom t;\n\nselect 3;";
        let at = |c| statement_at(src, c).map(|r| &src[r]);
        assert_eq!(at(0), Some("select 1"));
        assert_eq!(at(9), Some("select 1")); // right after the `;`
        assert_eq!(at(14), Some("select 2\nfrom t"));
        assert_eq!(at(src.len()), Some("select 3"));
        assert_eq!(at(26), Some("select 2\nfrom t")); // after `;` on its line
        assert_eq!(at(27), Some("select 3")); // on the blank line → next statement
        assert_eq!(statement_at("select 1;\n\n", 11).map(|r| r.start), Some(0)); // after the last one → previous
        assert_eq!(statement_at("  \n", 1), None);
    }

    #[test]
    fn toggles_comments() {
        let src = "select 1\nfrom t";
        let c = toggle_line_comment(src, 0..src.len());
        assert_eq!(c, "-- select 1\n-- from t");
        assert_eq!(toggle_line_comment(&c, 0..1), "select 1\n-- from t");
    }

    #[test]
    fn line_and_column() {
        assert_eq!(line_col("ab\ncd", 4), (2, 2));
        assert_eq!(line_col("", 0), (1, 1));
    }
}
