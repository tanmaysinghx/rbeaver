//! Which columns of a result hold personal or secret data (email addresses, passwords, card numbers), so that they can be
//! hidden on screen and in exports.

use serde::{Deserialize, Serialize};

use crate::connection::ConnectionType;
use crate::result::{QueryResult, Value};

/// When sensitive columns are hidden.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MaskMode {
    Never,
    #[default]
    Production,
    Always,
}

impl MaskMode {
    pub const ALL: [MaskMode; 3] = [MaskMode::Never, MaskMode::Production, MaskMode::Always];

    pub fn label(self) -> &'static str {
        match self {
            MaskMode::Never => "Never",
            MaskMode::Production => "On production connections",
            MaskMode::Always => "Always",
        }
    }

    pub fn applies_to(self, kind: ConnectionType) -> bool {
        match self {
            MaskMode::Never => false,
            MaskMode::Production => kind == ConnectionType::Prod,
            MaskMode::Always => true,
        }
    }
}

/// For every column of `r` whether it is sensitive: by its name, or because most of its first values look like email
/// addresses or card numbers (which also catches renamed columns).
pub fn sensitive_columns(r: &QueryResult) -> Vec<bool> {
    r.columns.iter().enumerate().map(|(i, c)| sensitive_name(&c.name) || sensitive_values(r, i)).collect()
}

/// `userEmail`, `user_email` and `USER EMAIL` are all ["user", "email"].
fn parts(name: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut lower_before = false;
    for c in name.chars() {
        if !c.is_alphanumeric() || (c.is_uppercase() && lower_before) {
            out.push(String::new());
        }
        if c.is_alphanumeric() {
            out.last_mut().expect("never empty").extend(c.to_lowercase());
        }
        lower_before = c.is_lowercase() || c.is_ascii_digit();
    }
    out.retain(|p| !p.is_empty());
    out
}

fn sensitive_name(name: &str) -> bool {
    let p = parts(name);
    // `email_id`, `password_changed_at`, `card_number_count` … describe the secret, they don't contain it
    if matches!(p.last().map(String::as_str), Some("id" | "at" | "on" | "count" | "type" | "status" | "verified" | "enabled")) {
        return false;
    }
    let has = |w: &str| p.iter().any(|x| x == w);
    let joined = p.concat();
    has("email")
        || joined.ends_with("mail")
        || ["password", "passwd", "passphrase", "secret", "apikey", "accesstoken", "refreshtoken", "privatekey"]
            .iter()
            .any(|w| joined.contains(w))
        || ["pwd", "ssn", "cvv", "cvc", "iban"].iter().any(|w| has(w))
        || ["cardnumber", "cardno", "creditcard", "ccnumber", "ccnum"].iter().any(|w| joined.contains(w))
}

fn sensitive_values(r: &QueryResult, col: usize) -> bool {
    let sample = r.rows.iter().filter_map(|row| row.get(col)).filter(|v| !v.is_null()).take(50);
    let (mut seen, mut hits) = (0, 0);
    for v in sample {
        seen += 1;
        hits += usize::from(match v {
            Value::Text(s) => is_email(s) || is_card(s),
            Value::Int(n) => is_card(&n.to_string()),
            _ => false,
        });
    }
    hits * 2 > seen
}

fn is_email(s: &str) -> bool {
    let Some((user, host)) = s.trim().split_once('@') else { return false };
    !user.is_empty()
        && !s.trim().contains(char::is_whitespace)
        && !host.contains('@')
        && host.split('.').count() > 1
        && host.split('.').all(|p| !p.is_empty())
}

/// 13 to 19 digits, perhaps in groups, starting like a payment card and with a correct check digit (Luhn).
fn is_card(s: &str) -> bool {
    if s.chars().any(|c| !c.is_ascii_digit() && c != ' ' && c != '-') {
        return false;
    }
    let digits: Vec<u32> = s.chars().filter_map(|c| c.to_digit(10)).collect();
    let sum: u32 = digits.iter().rev().enumerate().map(|(i, d)| if i % 2 == 1 { d * 2 / 10 + d * 2 % 10 } else { *d }).sum();
    (13..=19).contains(&digits.len()) && matches!(digits[0], 2..=6) && sum.is_multiple_of(10)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::Column;

    #[test]
    fn recognises_names() {
        for n in [
            "email",
            "userEmail",
            "E-Mail",
            "customer_email",
            "password_hash",
            "PASSWD",
            "pwd",
            "card_number",
            "CreditCard",
            "api_key",
            "SSN",
        ] {
            assert!(sensitive_name(n), "{n}");
        }
        for n in
            ["id", "name", "email_id", "password_changed_at", "card_type", "email_verified", "discard_reason", "company", "secretary_id"]
        {
            assert!(!sensitive_name(n), "{n}");
        }
    }

    #[test]
    fn recognises_values_of_renamed_columns() {
        let col = |values: &[&str]| QueryResult {
            columns: vec![Column { name: "x".into(), type_name: "text".into() }],
            rows: values.iter().map(|v| vec![if v.is_empty() { Value::Null } else { Value::Text(v.to_string()) }]).collect(),
            ..Default::default()
        };
        assert_eq!(sensitive_columns(&col(&["", "a@example.com", "b.c@example.org"])), [true]);
        assert_eq!(sensitive_columns(&col(&["4111 1111 1111 1111", "5500-0000-0000-0004"])), [true]);
        assert_eq!(sensitive_columns(&col(&["4111 1111 1111 1112", "1766561999000"])), [false], "wrong check digit; a timestamp");
        assert_eq!(sensitive_columns(&col(&["meet @ noon", "x@y", ""])), [false]);
        assert_eq!(sensitive_columns(&col(&[])), [false]);
    }

    #[test]
    fn hides_values_but_not_nulls() {
        let mut r = QueryResult { columns: vec![Column { name: "email".into(), type_name: String::new() }], ..Default::default() };
        let v = Value::Text("a@example.com".into());
        assert_eq!(*r.shown(0, &v), v);
        r.masked = sensitive_columns(&r);
        assert_eq!(*r.shown(0, &v), Value::Text(crate::result::MASK.into()));
        assert_eq!(*r.shown(0, &Value::Null), Value::Null);
        assert_eq!(*r.shown(7, &v), v);
    }
}
