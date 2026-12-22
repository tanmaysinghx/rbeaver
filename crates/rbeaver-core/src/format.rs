//! SQL formatter (Ctrl+Shift+F) and bracket matching. Token based: it never changes
//! strings, comments or identifiers, only whitespace and keyword case.

use crate::sql::{TokenKind, is_keyword, tokenize};

const CLAUSES: &[&str] = &[
    "SELECT",
    "FROM",
    "WHERE",
    "GROUP",
    "ORDER",
    "HAVING",
    "LIMIT",
    "OFFSET",
    "UNION",
    "EXCEPT",
    "INTERSECT",
    "VALUES",
    "SET",
    "RETURNING",
    "JOIN",
    "LEFT",
    "RIGHT",
    "INNER",
    "FULL",
    "CROSS",
    "INSERT",
    "UPDATE",
    "DELETE",
    "WITH",
];
const JOIN_PREFIX: &[&str] = &["LEFT", "RIGHT", "INNER", "FULL", "CROSS", "OUTER", "NATURAL"];

/// Pretty-print `src`.
pub fn format_sql(src: &str) -> String {
    let toks: Vec<(TokenKind, &str)> =
        tokenize(src).into_iter().filter(|t| t.kind != TokenKind::Whitespace).map(|t| (t.kind, &src[t.range])).collect();
    let mut out = String::new();
    // one entry per open paren: true when it opened a subquery (gets its own indent level)
    let mut parens: Vec<bool> = Vec::new();
    let mut clause = String::new();
    let mut prev = String::new();
    let mut prev_kind = TokenKind::Whitespace;
    let mut between = false; // the AND of BETWEEN … AND … stays inline
    let mut at_statement_start = true;
    let mut unary = false;

    let indent = |parens: &[bool]| "    ".repeat(parens.iter().filter(|p| **p).count());
    let newline = |out: &mut String, pad: &str| {
        while out.ends_with(' ') {
            out.pop();
        }
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(pad);
    };

    for (i, &(kind, text)) in toks.iter().enumerate() {
        let word = matches!(kind, TokenKind::Keyword | TokenKind::Ident | TokenKind::Function);
        let upper = if word { text.to_ascii_uppercase() } else { String::new() };
        let is_kw = kind == TokenKind::Keyword
            || (word && (CLAUSES.contains(&upper.as_str()) || matches!(upper.as_str(), "AND" | "OR" | "ON" | "BETWEEN")));
        let rendered = if is_kw && (kind == TokenKind::Keyword || is_keyword(text) || CLAUSES.contains(&upper.as_str())) {
            upper.clone()
        } else {
            text.to_string()
        };
        let in_subquery = parens.last().copied().unwrap_or(true);
        let pad = indent(&parens);

        if kind == TokenKind::Comment {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push(' ');
            }
            out.push_str(text.trim_end());
            if text.starts_with("--") {
                out.push('\n');
                out.push_str(&pad);
            }
            prev_kind = kind;
            prev = text.to_string();
            continue;
        }

        match text {
            ";" => {
                while out.ends_with(' ') || out.ends_with('\n') {
                    out.pop();
                }
                out.push_str(";\n\n");
                parens.clear();
                clause.clear();
                at_statement_start = true;
                prev = ";".into();
                prev_kind = kind;
                continue;
            }
            "(" => {
                let next_upper = toks.get(i + 1).map(|t| t.1.to_ascii_uppercase()).unwrap_or_default();
                let sub = matches!(next_upper.as_str(), "SELECT" | "WITH");
                let call = prev_kind == TokenKind::Function
                    || (prev_kind == TokenKind::Ident)
                    || matches!(prev.as_str(), "COUNT" | "SUM" | "MIN" | "MAX" | "AVG" | "CAST" | "COALESCE");
                if !(call || out.ends_with('(') || out.ends_with(' ') || out.ends_with('\n') || out.is_empty()) {
                    out.push(' ');
                }
                out.push('(');
                parens.push(sub);
                prev = "(".into();
                prev_kind = kind;
                continue;
            }
            ")" => {
                let sub = parens.pop().unwrap_or(false);
                while out.ends_with(' ') {
                    out.pop();
                }
                if sub {
                    newline(&mut out, &indent(&parens));
                }
                out.push(')');
                prev = ")".into();
                prev_kind = kind;
                continue;
            }
            "," => {
                while out.ends_with(' ') {
                    out.pop();
                }
                out.push(',');
                if in_subquery && clause == "SELECT" {
                    newline(&mut out, &format!("{pad}       "));
                } else {
                    out.push(' ');
                }
                prev = ",".into();
                prev_kind = kind;
                continue;
            }
            "." => {
                while out.ends_with(' ') {
                    out.pop();
                }
                out.push('.');
                prev = ".".into();
                prev_kind = kind;
                continue;
            }
            _ => {}
        }

        // clause keywords start a new line (only at statement / subquery level)
        let starts_clause = is_kw
            && in_subquery
            && CLAUSES.contains(&upper.as_str())
            && !(upper == "JOIN" && JOIN_PREFIX.contains(&prev.as_str()))
            && !(matches!(upper.as_str(), "SELECT" | "VALUES" | "SET" | "UPDATE" | "DELETE") && at_statement_start)
            && !(upper == "SELECT" && (prev == "(" || matches!(prev.as_str(), "UNION" | "ALL" | "EXCEPT" | "INTERSECT" | "AS")))
            && !(upper == "SET" && prev != ")" && clause != "UPDATE")
            && !(upper == "UPDATE" && matches!(prev.as_str(), "DO" | "FOR" | "ON"))
            && !(upper == "DELETE" && prev == "ON")
            && !(upper == "INSERT" && !at_statement_start)
            && !(upper == "WITH" && !at_statement_start && prev != "(");
        if starts_clause {
            if !(at_statement_start && out.ends_with('\n')) || prev == "(" {
                newline(&mut out, &pad);
            }
            clause = upper.clone();
            between = false;
        } else if is_kw
            && in_subquery
            && matches!(upper.as_str(), "AND" | "OR")
            && !between
            && matches!(clause.as_str(), "WHERE" | "HAVING")
        {
            newline(&mut out, &format!("{pad}  "));
        } else if is_kw && in_subquery && upper == "AND" && between {
            between = false;
            out.push(' ');
        } else if prev == "(" && parens.last() == Some(&true) {
            newline(&mut out, &pad);
        } else if !(out.is_empty() || out.ends_with('\n') || out.ends_with(' ') || out.ends_with('(') || out.ends_with('.')) {
            let next = toks.get(i + 1).map(|t| t.1).unwrap_or("");
            let cast = prev == ":" || (text == ":" && next == ":");
            let tight = kind == TokenKind::Operator
                && prev_kind == TokenKind::Operator
                && !matches!(prev.as_str(), ")" | "," | "*")
                && !matches!(text, "*" | "-" | "+");
            if !(tight || cast || unary) {
                out.push(' ');
            }
        }
        // a sign right after `,`, `(`, an operator or a keyword is unary: no space after it
        unary = matches!(text, "-" | "+")
            && (matches!(prev.as_str(), "," | "(") || (prev_kind == TokenKind::Operator && prev != ")") || prev_kind == TokenKind::Keyword);
        if upper == "BETWEEN" {
            between = true;
        }
        if at_statement_start && word {
            clause = upper.clone();
        }
        out.push_str(&rendered);
        at_statement_start = false;
        prev = if word { upper } else { text.to_string() };
        prev_kind = kind;
    }
    let trimmed = out.trim_end();
    if trimmed.is_empty() { String::new() } else { format!("{trimmed}\n") }
}

/// If the caret touches a bracket, the byte offsets of it and its partner.
pub fn matching_bracket(src: &str, cursor: usize) -> Option<(usize, usize)> {
    let brackets: Vec<(usize, u8)> = tokenize(src)
        .into_iter()
        .filter(|t| t.kind == TokenKind::Operator)
        .filter_map(|t| {
            let c = src.as_bytes()[t.range.start];
            b"()[]{}".contains(&c).then_some((t.range.start, c))
        })
        .collect();
    // prefer the bracket right before the caret, then the one under it
    let idx = brackets.iter().position(|(p, _)| p + 1 == cursor).or_else(|| brackets.iter().position(|(p, _)| *p == cursor))?;
    let (pos, c) = brackets[idx];
    let (open, close, forward) = match c {
        b'(' => (b'(', b')', true),
        b'[' => (b'[', b']', true),
        b'{' => (b'{', b'}', true),
        b')' => (b'(', b')', false),
        b']' => (b'[', b']', false),
        _ => (b'{', b'}', false),
    };
    let mut depth = 0i32;
    let mut scan = |(p, ch): &(usize, u8)| -> Option<usize> {
        if *ch == if forward { open } else { close } {
            depth += 1;
        } else if *ch == if forward { close } else { open } {
            depth -= 1;
            if depth == 0 {
                return Some(*p);
            }
        }
        None
    };
    let other = if forward { brackets[idx..].iter().find_map(&mut scan) } else { brackets[..=idx].iter().rev().find_map(&mut scan) }?;
    Some((pos, other))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_select() {
        let src = "select o.id,c.email, count(*) as n from orders o left join customers c on c.id=o.customer_id where o.status<>'x' and o.total between 1 and 5 or c.id in (1,2) group by o.id order by n desc limit 10";
        let want = "SELECT o.id,
       c.email,
       count(*) AS n
FROM orders o
LEFT JOIN customers c ON c.id = o.customer_id
WHERE o.status <> 'x'
  AND o.total BETWEEN 1 AND 5
  OR c.id IN (1, 2)
GROUP BY o.id
ORDER BY n DESC
LIMIT 10
";
        assert_eq!(format_sql(src), want);
        // formatting is stable
        assert_eq!(format_sql(want), want);
    }

    #[test]
    fn formats_subqueries_dml_and_comments() {
        let src = "-- top\nselect * from (select id from t where a=1) x; update t set a=1,b='q;' where id=2;insert into t(a,b) values(1,2)";
        let want = "-- top
SELECT *
FROM (
    SELECT id
    FROM t
    WHERE a = 1
) x;

UPDATE t
SET a = 1, b = 'q;'
WHERE id = 2;

INSERT INTO t(a, b)
VALUES (1, 2)
";
        assert_eq!(format_sql(src), want);
        assert_eq!(format_sql("  "), "");
        assert_eq!(format_sql("select a::text, -1, x->>'k' from t"), "SELECT a::TEXT,\n       -1,\n       x ->> 'k'\nFROM t\n");
    }

    #[test]
    fn matches_brackets() {
        let s = "select (a + (b)) from t where x = ')'";
        assert_eq!(matching_bracket(s, 7), Some((7, 15)));
        assert_eq!(matching_bracket(s, 16), Some((15, 7)));
        assert_eq!(matching_bracket(s, 13), Some((12, 14)));
        assert_eq!(matching_bracket(s, 2), None);
        assert_eq!(matching_bracket("(a", 1), None);
    }
}
