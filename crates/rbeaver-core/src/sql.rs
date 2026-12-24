//! Lightweight SQL lexing: enough for syntax highlighting and for finding statement
//! boundaries the way DBeaver does (`;` or a blank line ends a statement).

use std::borrow::Cow;
use std::ops::Range;

use crate::connection::Engine;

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
        } else if let Some(len) = q_quoted(&src[i..]) {
            i += len;
            TokenKind::String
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

/// `src` in a form [`tokenize`] understands: SQL Server's `[names]` become `"names"`. Every byte keeps its place, so ranges
/// found in the result fit `src`.
pub fn lexable(src: &str, engine: Engine) -> Cow<'_, str> {
    if engine != Engine::SqlServer || !src.contains('[') {
        return Cow::Borrowed(src);
    }
    let mut b = src.as_bytes().to_vec();
    let mut i = 0;
    // the index of the first `end` from `from` on, or the end of the text
    let find = |b: &[u8], from: usize, end: &[u8]| {
        b.get(from..).and_then(|r| r.windows(end.len()).position(|w| w == end)).map_or(b.len(), |p| from + p + end.len())
    };
    while i < b.len() {
        i = match (b[i], b.get(i + 1)) {
            (b'-', Some(b'-')) => find(&b, i, b"\n"),
            (b'/', Some(b'*')) => find(&b, i + 2, b"*/"),
            // a doubled quote simply starts the next string
            (q @ (b'\'' | b'"'), _) => find(&b, i + 1, &[q]),
            (b'[', _) => {
                b[i] = b'"';
                i += 1;
                while i < b.len() {
                    match (b[i], b.get(i + 1)) {
                        (b']', Some(b']')) => {
                            b[i] = b'_';
                            b[i + 1] = b'_';
                            i += 1;
                        }
                        (b']', _) => {
                            b[i] = b'"';
                            break;
                        }
                        (b'"', _) => b[i] = b'_',
                        _ => {}
                    }
                    i += 1;
                }
                i + 1
            }
            _ => i + 1,
        };
    }
    // only ASCII bytes were replaced, by other ASCII bytes
    String::from_utf8(b).map_or(Cow::Borrowed(src), Cow::Owned)
}

/// A table of another saved connection, named in a query.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Reference {
    /// Index of the connection's name.
    pub connection: usize,
    pub schema: Option<String>,
    pub table: String,
    /// The statement changes the table.
    pub written: bool,
}

/// The tables written as `"connection"."table"` or `"connection"."schema"."table"` where a table can stand, for the
/// connections called `names`.
pub fn other_connections(sql: &str, names: &[&str]) -> Vec<Reference> {
    let toks: Vec<Token> = tokenize(sql).into_iter().filter(|t| !matches!(t.kind, TokenKind::Whitespace | TokenKind::Comment)).collect();
    let word = |i: usize| toks.get(i).map_or(String::new(), |t| sql[t.range.clone()].to_ascii_uppercase());
    let name = |i: usize| {
        let t = toks.get(i)?;
        let text = &sql[t.range.clone()];
        match t.kind {
            TokenKind::QuotedIdent if text.len() >= 2 && text.starts_with('"') => Some(text[1..text.len() - 1].replace("\"\"", "\"")),
            TokenKind::Ident | TokenKind::Keyword | TokenKind::Function => Some(text.to_string()),
            _ => None,
        }
    };
    let mut out = Vec::new();
    for i in 1..toks.len() {
        let before = word(i - 1);
        if !matches!(before.as_str(), "FROM" | "JOIN" | "INTO" | "UPDATE" | "TABLE" | "VIEW" | "EXISTS") || word(i + 1) != "." {
            continue;
        }
        let Some(connection) = name(i).and_then(|n| names.iter().position(|x| x.eq_ignore_ascii_case(&n))) else { continue };
        let Some(second) = name(i + 2) else { continue };
        let third = if word(i + 3) == "." { name(i + 4) } else { None };
        let (schema, table) = match third {
            Some(t) => (Some(second), t),
            None => (None, second),
        };
        let written = !matches!(before.as_str(), "FROM" | "JOIN") || (i >= 2 && word(i - 2) == "DELETE");
        out.push(Reference { connection, schema, table, written });
    }
    out
}

/// Length of an Oracle alternative-quoted literal (`q'[it's]'`, `nq'!…!'`) at the start of `s`.
fn q_quoted(s: &str) -> Option<usize> {
    let after_n = s.strip_prefix(['n', 'N']).unwrap_or(s);
    let body = after_n.strip_prefix(['q', 'Q'])?.strip_prefix('\'')?;
    let open = body.chars().next().filter(|c| !c.is_whitespace())?;
    let close = match open {
        '[' => ']',
        '(' => ')',
        '{' => '}',
        '<' => '>',
        c => c,
    };
    let rest = &body[open.len_utf8()..];
    let end = rest.find(&format!("{close}'"))?;
    Some(s.len() - rest.len() + end + close.len_utf8() + 1)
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

/// The words and punctuation of `sql`, upper-cased, without whitespace and comments. Quoted names and strings are kept
/// as written, so they never look like a keyword.
fn words(sql: &str) -> impl Iterator<Item = String> + '_ {
    tokenize(sql).into_iter().filter(|t| !matches!(t.kind, TokenKind::Whitespace | TokenKind::Comment)).map(|t| match t.kind {
        TokenKind::String | TokenKind::QuotedIdent => sql[t.range].to_string(),
        _ => sql[t.range].to_ascii_uppercase(),
    })
}

/// True for `BEGIN`, `BEGIN TRANSACTION`, `START TRANSACTION`, … but not for a PL/SQL block (`BEGIN proc; END;`).
pub fn begins_transaction(sql: &str) -> bool {
    let mut w = words(sql);
    let first = w.next().unwrap_or_default();
    let second = w.next().unwrap_or_default();
    match first.as_str() {
        "BEGIN" => matches!(
            second.as_str(),
            "" | ";"
                | "TRAN"
                | "TRANSACTION"
                | "WORK"
                | "ISOLATION"
                | "READ"
                | "NOT"
                | "DEFERRABLE"
                | "DEFERRED"
                | "IMMEDIATE"
                | "EXCLUSIVE"
                | "CONCURRENT"
        ),
        "START" => second == "TRANSACTION",
        _ => false,
    }
}

/// Whether running `sql` a second time is harmless, so more of its rows can be fetched later: a plain query without
/// `FOR UPDATE` and without data-changing parts (`WITH … DELETE … RETURNING`, `SELECT … INTO`, sequence steps).
pub fn can_run_again(sql: &str) -> bool {
    let mut w = words(sql);
    let first = w.next().unwrap_or_default();
    matches!(first.as_str(), "SELECT" | "WITH" | "VALUES" | "TABLE" | "FROM")
        && !w.any(|x| {
            matches!(x.as_str(), "INSERT" | "UPDATE" | "DELETE" | "MERGE" | "INTO" | "NEXTVAL" | "SETVAL")
                // SQL Server needs no `;` before the next statement
                || matches!(x.as_str(), "EXEC" | "EXECUTE" | "CREATE" | "ALTER" | "DROP" | "TRUNCATE")
        })
}

/// Words that make a T-SQL statement more than a query. All are reserved there (or followed by one that is), so an
/// unquoted name can't be mistaken for them.
const TSQL_CHANGES: &[&str] = &[
    "INSERT",
    "UPDATE",
    "DELETE",
    "MERGE",
    "INTO",
    "EXEC",
    "EXECUTE",
    "CREATE",
    "ALTER",
    "DROP",
    "TRUNCATE",
    "GRANT",
    "REVOKE",
    "DENY",
    "BACKUP",
    "RESTORE",
    "BULK",
    "DBCC",
    "KILL",
    "SHUTDOWN",
    "RECONFIGURE",
    "WRITETEXT",
    "UPDATETEXT",
    "TRIGGER",
    "OPENQUERY",
    "OPENROWSET",
    "OPENDATASOURCE",
    "CONVERSATION",
    "RECEIVE",
    "SIGNATURE",
    "STATISTICS",
];

/// Whether `sql` leaves the data of a SQL Server alone. The server has no read-only mode for a connection, so the driver
/// checks this itself.
pub fn tsql_only_reads(sql: &str) -> bool {
    let lexed = lexable(sql, Engine::SqlServer);
    let w: Vec<String> = words(&lexed).collect();
    let first = w.iter().find(|x| *x != "(" && *x != ";").map(String::as_str).unwrap_or("");
    // a procedure can be called by its bare name at the start
    matches!(first, "SELECT" | "WITH" | "SET" | "USE" | "DECLARE" | "BEGIN" | "COMMIT" | "ROLLBACK" | "SAVE" | "PRINT" | "EXPLAIN")
        && !w.iter().any(|x| TSQL_CHANGES.contains(&x.as_str()))
        && !w.windows(2).any(|x| x[0] == "NEXT" && x[1] == "VALUE")
}

/// `sql` with a row limit added, if it is a query without one of its own. Keeps the server from producing (and sending)
/// rows nobody will look at. Not for Oracle and SQL Server, whose drivers stop reading, nor for ClickHouse, which is told
/// the limit.
pub fn with_row_limit(sql: &str, engine: Engine, rows: usize) -> Option<String> {
    let body = sql.trim().trim_end_matches(';').trim_end();
    if matches!(engine, Engine::Oracle | Engine::ClickHouse | Engine::SqlServer)
        || !can_run_again(body)
        || !matches!(leading_keyword(body).as_str(), "SELECT" | "WITH")
    {
        return None;
    }
    let mut depth = 0usize;
    for w in words(body) {
        match w.as_str() {
            "(" => depth += 1,
            ")" => depth = depth.saturating_sub(1),
            // already limited, or a clause that has to stay last
            "LIMIT" | "FETCH" | "OFFSET" | "FOR" | "LOCK" | "PROCEDURE" | ";" if depth == 0 => return None,
            _ => {}
        }
    }
    // on its own line: the query may end in a comment
    Some(format!("{body}\nLIMIT {rows}"))
}

/// True for Oracle statements that contain `;` themselves and must be sent with their last one: anonymous blocks and
/// `CREATE` of procedures, functions, packages, triggers and type bodies.
pub fn is_plsql(sql: &str) -> bool {
    let w: Vec<String> = words(sql).take(9).collect();
    plsql_start(&w.iter().map(String::as_str).collect::<Vec<_>>()).is_some()
}

/// If `w` (the first words of a statement) opens a PL/SQL unit: how many of them belong to its opening.
fn plsql_start(w: &[&str]) -> Option<usize> {
    match w.first().copied()? {
        "DECLARE" => Some(1),
        "BEGIN" if !matches!(w.get(1).copied(), None | Some(";")) => Some(0),
        "CREATE" => {
            let mut i = 1;
            while matches!(w.get(i).copied(), Some("OR" | "REPLACE" | "EDITIONABLE" | "NONEDITIONABLE")) {
                i += 1;
            }
            match w.get(i).copied()? {
                "PROCEDURE" | "FUNCTION" | "PACKAGE" | "TRIGGER" => Some(i + 1),
                "TYPE" if w.get(i + 1) == Some(&"BODY") => Some(i + 2),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Whether `w` (the first words of a statement) defines a T-SQL module, which has to be alone in its batch.
fn tsql_module(w: &[&str]) -> bool {
    let kind = match w {
        ["CREATE", "OR", "ALTER", k, ..] | ["CREATE" | "ALTER", k, ..] => k,
        _ => return false,
    };
    matches!(*kind, "PROC" | "PROCEDURE" | "FUNCTION" | "TRIGGER" | "VIEW")
}

/// T-SQL: a line with only `GO` ends a batch. Inside one, `;` and blank lines end statements, until a statement that
/// needs what follows it: a module's body, a block, or the variables it declares.
fn split_tsql(src: &str) -> Vec<Range<usize>> {
    let lexed = lexable(src, Engine::SqlServer);
    let src: &str = &lexed;
    let toks = tokenize(src);
    let text = |i: usize| &src[toks[i].range.clone()];
    let solid = |i: usize| !matches!(toks[i].kind, TokenKind::Whitespace | TokenKind::Comment);
    let go = |i: usize| {
        let r = &toks[i].range;
        text(i).eq_ignore_ascii_case("GO")
            && src[..r.start].rsplit('\n').next().is_none_or(|l| l.trim().is_empty())
            && src[r.end..].split('\n').next().is_none_or(|l| l.trim().is_empty())
    };
    let next_word = |i: usize| (i + 1..toks.len()).find(|k| solid(*k)).map(|k| text(k).to_ascii_uppercase()).unwrap_or_default();
    let needs_the_rest = |i: usize| {
        if matches!(toks[i].kind, TokenKind::String | TokenKind::QuotedIdent | TokenKind::Whitespace | TokenKind::Comment) {
            return false;
        }
        match text(i).to_ascii_uppercase().as_str() {
            "DECLARE" | "WHILE" | "GOTO" => true,
            // not DROP … IF EXISTS name
            "IF" => {
                next_word(i) != "EXISTS" || {
                    let exists = (i + 1..toks.len()).find(|k| solid(*k)).unwrap_or(i);
                    next_word(exists) == "("
                }
            }
            "BEGIN" => !matches!(next_word(i).as_str(), "" | ";" | "TRAN" | "TRANSACTION" | "DISTRIBUTED" | "DIALOG" | "CONVERSATION"),
            _ => false,
        }
    };
    let mut out = Vec::new();
    let (mut i, mut batch_end) = (0, 0);
    while i < toks.len() {
        if !solid(i) || text(i) == ";" || go(i) {
            i += 1;
            continue;
        }
        if i >= batch_end {
            batch_end = (i..toks.len()).find(|k| go(*k)).unwrap_or(toks.len());
        }
        let mut stop = (i..batch_end)
            .find(|k| text(*k) == ";" || toks[*k].kind == TokenKind::Whitespace && text(*k).matches('\n').count() >= 2)
            .unwrap_or(batch_end);
        let first: Vec<String> = (i..batch_end).filter(|k| solid(*k)).take(4).map(|k| text(k).to_ascii_uppercase()).collect();
        if tsql_module(&first.iter().map(String::as_str).collect::<Vec<_>>()) || (i..stop).any(needs_the_rest) {
            stop = batch_end;
        }
        let last = (i..stop).rev().find(|k| toks[*k].kind != TokenKind::Whitespace).unwrap_or(i);
        out.push(toks[i].range.start..toks[last].range.end);
        i = stop;
    }
    out
}

/// [`split_statements`] for `engine`. In Oracle a PL/SQL unit is one statement, including its last `;`; a line with
/// only `/` always ends a statement, as in SQL*Plus. SQL Server: see [`split_tsql`].
pub fn split_statements_for(src: &str, engine: Engine) -> Vec<Range<usize>> {
    if engine == Engine::SqlServer {
        return split_tsql(src);
    }
    if engine != Engine::Oracle {
        return split_statements(src);
    }
    let toks = tokenize(src);
    let text = |i: usize| &src[toks[i].range.clone()];
    let solid = |i: usize| !matches!(toks[i].kind, TokenKind::Whitespace | TokenKind::Comment);
    let slash_line = |i: usize| {
        let r = &toks[i].range;
        text(i) == "/"
            && src[..r.start].rsplit('\n').next().is_none_or(|l| l.trim().is_empty())
            && src[r.end..].split('\n').next().is_none_or(|l| l.trim().is_empty())
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        if !solid(i) || text(i) == ";" || slash_line(i) {
            i += 1;
            continue;
        }
        let start = toks[i].range.start;
        let first: Vec<(usize, String)> =
            (i..toks.len()).filter(|&k| solid(k)).take(9).map(|k| (k, text(k).to_ascii_uppercase())).collect();
        let mut end = toks[i].range.end;
        if let Some(opening) = plsql_start(&first.iter().map(|(_, w)| w.as_str()).collect::<Vec<_>>()) {
            i = first.get(opening).map_or(toks.len(), |(k, _)| *k);
            let mut unit = PlsqlUnit::default();
            while i < toks.len() && !slash_line(i) {
                if solid(i) {
                    end = toks[i].range.end;
                    if unit.ends_with(&toks[i].kind, text(i)) {
                        i += 1;
                        break;
                    }
                }
                i += 1;
            }
        } else {
            while i < toks.len() && text(i) != ";" && !slash_line(i) {
                if toks[i].kind == TokenKind::Whitespace && text(i).matches('\n').count() >= 2 {
                    break;
                }
                if toks[i].kind != TokenKind::Whitespace {
                    end = toks[i].range.end;
                }
                i += 1;
            }
        }
        out.push(start..end);
    }
    out
}

/// Follows the nesting of a PL/SQL unit to find the `;` that ends it.
#[derive(Default)]
struct PlsqlUnit {
    /// Open BEGIN / IF / LOOP / CASE.
    depth: usize,
    /// Subprograms declared inside the unit whose body hasn't ended yet.
    inner: usize,
    /// Between PROCEDURE / FUNCTION and its IS / AS; a `;` instead makes it a mere declaration.
    header: bool,
    /// The previous word was END: the next one may be the IF / LOOP / CASE it closes.
    after_end: bool,
    /// An END that closed the outermost open block; the following `;` ends the unit or an inner subprogram.
    closed: bool,
    /// A CASE expression outside any block (a default value in the declarations): its END ends nothing.
    outer_case: bool,
    compound_trigger: bool,
}

impl PlsqlUnit {
    /// Feed the next token; true when it is the `;` that ends the unit.
    fn ends_with(&mut self, kind: &TokenKind, text: &str) -> bool {
        if matches!(kind, TokenKind::String | TokenKind::QuotedIdent) {
            self.after_end = false;
            return false;
        }
        let word = text.to_ascii_uppercase();
        let after_end = std::mem::take(&mut self.after_end);
        match word.as_str() {
            "IF" | "LOOP" | "CASE" if after_end => {}
            "BEGIN" | "LOOP" | "CASE" => {
                self.outer_case = self.depth == 0 && word == "CASE" || self.outer_case;
                self.depth += 1;
                self.closed = false;
            }
            "IF" if self.depth > 0 => self.depth += 1,
            "END" => {
                self.after_end = true;
                if self.depth == 0 {
                    // the END of a package or type body, which has no BEGIN of its own
                    self.inner = 0;
                }
                self.depth = self.depth.saturating_sub(1);
                if self.depth == 0 {
                    self.closed = !std::mem::take(&mut self.outer_case);
                }
            }
            "COMPOUND" => self.compound_trigger = true,
            "PROCEDURE" | "FUNCTION" if self.depth == 0 => self.header = true,
            "IS" | "AS" if self.header => {
                self.header = false;
                self.inner += 1;
            }
            ";" => {
                self.header = false;
                if std::mem::take(&mut self.closed) && !self.compound_trigger {
                    if self.inner == 0 {
                        return true;
                    }
                    self.inner -= 1;
                }
            }
            _ => {}
        }
        false
    }
}

/// The statement Ctrl+Enter should run for a caret at byte offset `cursor`:
/// the one containing the caret, else the one ending earlier on the caret's line,
/// else the next one below, else the last one above.
pub fn statement_at(src: &str, cursor: usize) -> Option<Range<usize>> {
    nearest(src, cursor, split_statements(src))
}

/// [`statement_at`] with `engine`'s idea of a statement (see [`split_statements_for`]).
pub fn statement_at_for(src: &str, cursor: usize, engine: Engine) -> Option<Range<usize>> {
    nearest(src, cursor, split_statements_for(src, engine))
}

fn nearest(src: &str, cursor: usize, stmts: Vec<Range<usize>>) -> Option<Range<usize>> {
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
    fn row_limit_is_added_only_where_it_is_safe() {
        let lim = |s: &str| with_row_limit(s, Engine::Postgres, 10);
        assert_eq!(lim("select * from t;").unwrap(), "select * from t\nLIMIT 10");
        assert_eq!(lim("select 1 -- all").unwrap(), "select 1 -- all\nLIMIT 10");
        assert!(lim("select * from (select * from t limit 5) x").is_some(), "only the outer query counts");
        assert!(lim("with a as (select 1) select * from a").is_some());
        for s in [
            "select * from t limit 5",
            "select * from t offset 5",
            "select * from t for update",
            "select * from t fetch first 3 rows only",
            "select * into u from t",
            "with d as (delete from t returning *) select * from d",
            "delete from t",
            "explain select 1",
            "show tables",
        ] {
            assert_eq!(lim(s), None, "{s}");
        }
        assert_eq!(with_row_limit("select * from t", Engine::Oracle, 10), None);
    }

    #[test]
    fn splits_tsql_batches() {
        let split = |s: &str| split_statements_for(s, Engine::SqlServer).into_iter().map(|r| s[r].to_string()).collect::<Vec<_>>();
        assert_eq!(
            split("select 1; select 2\n\nselect [a;b] from [it's]; go\nGO\nselect 3"),
            ["select 1", "select 2", "select [a;b] from [it's]", "go", "select 3"]
        );
        let proc = "CREATE OR ALTER PROC p AS\nBEGIN\n  SELECT 1;\n\n  SELECT 2;\nEND;";
        assert_eq!(split(&format!("DROP PROC IF EXISTS p;\n{proc}\ngo\nEXEC p;")), ["DROP PROC IF EXISTS p", proc, "EXEC p"]);
        let vars = "DECLARE @a int = 1;\n\nSELECT @a;";
        assert_eq!(split(&format!("SET NOCOUNT ON;\n{vars}")), ["SET NOCOUNT ON", vars]);
        let block = "IF EXISTS (SELECT 1 FROM t) BEGIN DELETE FROM t; END";
        assert_eq!(split(block), [block]);
        assert_eq!(split("BEGIN TRAN; UPDATE t SET a = 1; COMMIT"), ["BEGIN TRAN", "UPDATE t SET a = 1", "COMMIT"]);
        assert_eq!(split("BEGIN;\nDELETE FROM t WHERE a = 1;\nCOMMIT;").len(), 3);
    }

    #[test]
    fn bracketed_names_keep_their_place() {
        let l = |s: &str| lexable(s, Engine::SqlServer).into_owned();
        assert_eq!(l("[a \"b]]c] '[x]' -- [y]\n/* [z] */ [é]"), "\"a _b__c\" '[x]' -- [y]\n/* [z] */ \"é\"");
        assert_eq!(l("[open"), "\"open");
        assert_eq!(l("'it''s [x]' [y]"), "'it''s [x]' \"y\"");
        assert_eq!(lexable("a[1]", Engine::Postgres), "a[1]");
    }

    #[test]
    fn tells_reading_tsql_from_changes() {
        for ok in [
            "select [delete] from [into]",
            "with a as (select 1 x) select * from a",
            "set nocount on",
            "declare @a int; select @a",
            "(select 1)",
        ] {
            assert!(tsql_only_reads(ok), "{ok}");
        }
        for no in [
            "select 1 drop table t",
            "select * into t2 from t",
            "sp_rename 'a', 'b'",
            "exec p",
            "declare @a int; delete t",
            "",
            "select next value for s",
            "with a as (select 1 x) delete from a",
            "select * from openquery(x, 'delete t')",
        ] {
            assert!(!tsql_only_reads(no), "{no}");
        }
        assert!(!can_run_again("select 1 exec p"));
    }

    #[test]
    fn finds_tables_of_other_connections() {
        let find = |sql: &str| {
            other_connections(sql, &["My Shop", "crm"])
                .into_iter()
                .map(|r| (r.connection, r.schema.unwrap_or_default(), r.table, r.written))
                .collect::<Vec<_>>()
        };
        let sql = "select crm.x from \"my shop\".orders o join CRM.public.\"Users\" u on u.id = o.id where 'from crm.t' <> ''";
        assert_eq!(find(sql), [(0, "".into(), "orders".into(), false), (1, "public".into(), "Users".into(), false)]);
        assert_eq!(find("select * from crm, other.t join t on true"), []);
        assert!(find("insert into crm.t select 1")[0].3 && find("delete from crm.t")[0].3 && find("drop table crm.t")[0].3);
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
