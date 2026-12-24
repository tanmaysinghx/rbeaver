//! Result-set export: CSV, TSV, JSON, Markdown and SQL `INSERT` script.
//! (XLSX lives in the app crate because it needs a binary writer.)

use crate::connection::Engine;
use crate::edit::column_literal;
use crate::result::{QueryResult, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Csv,
    Tsv,
    Json,
    Markdown,
    SqlInsert,
}

impl Format {
    pub const ALL: [Format; 5] = [Format::Csv, Format::Tsv, Format::Json, Format::Markdown, Format::SqlInsert];

    pub fn label(self) -> &'static str {
        match self {
            Format::Csv => "CSV",
            Format::Tsv => "TSV",
            Format::Json => "JSON",
            Format::Markdown => "Markdown",
            Format::SqlInsert => "SQL INSERT",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Csv => "csv",
            Format::Tsv => "tsv",
            Format::Json => "json",
            Format::Markdown => "md",
            Format::SqlInsert => "sql",
        }
    }
}

/// Plain text of a cell for text formats (NULL → empty).
fn plain(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn csv_field(s: &str, sep: char) -> String {
    if s.contains(sep) || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn delimited(r: &QueryResult, rows: &[usize], sep: char) -> String {
    let mut out = String::new();
    let sep_s = sep.to_string();
    out.push_str(&r.columns.iter().map(|c| csv_field(&c.name, sep)).collect::<Vec<_>>().join(&sep_s));
    out.push('\n');
    for &i in rows {
        out.push_str(&r.shown_row(i).map(|v| csv_field(&plain(&v), sep)).collect::<Vec<_>>().join(&sep_s));
        out.push('\n');
    }
    out
}

fn json_value(v: &Value) -> serde_json::Value {
    match v {
        Value::Null => serde_json::Value::Null,
        Value::Bool(b) => (*b).into(),
        Value::Int(i) => (*i).into(),
        Value::Float(f) => serde_json::Number::from_f64(*f).map(serde_json::Value::Number).unwrap_or(serde_json::Value::Null),
        Value::Text(s) => s.clone().into(),
        Value::Bytes(_) => v.to_string().into(),
    }
}

fn json(r: &QueryResult, rows: &[usize]) -> String {
    let arr: Vec<serde_json::Value> = rows
        .iter()
        .map(|&i| {
            // serde_json's Map keeps insertion order only with a feature flag, so build the text per row
            let mut m = serde_json::Map::new();
            for (c, v) in r.columns.iter().zip(r.shown_row(i)) {
                m.insert(c.name.clone(), json_value(&v));
            }
            serde_json::Value::Object(m)
        })
        .collect();
    serde_json::to_string_pretty(&arr).unwrap_or_else(|_| "[]".into()) + "\n"
}

fn markdown(r: &QueryResult, rows: &[usize]) -> String {
    let esc = |s: String| s.replace('|', "\\|").replace('\n', " ");
    let mut out = format!("| {} |\n", r.columns.iter().map(|c| esc(c.name.clone())).collect::<Vec<_>>().join(" | "));
    out.push_str(&format!("|{}\n", " --- |".repeat(r.columns.len())));
    for &i in rows {
        out.push_str(&format!("| {} |\n", r.shown_row(i).map(|v| esc(plain(&v))).collect::<Vec<_>>().join(" | ")));
    }
    out
}

fn sql_insert(r: &QueryResult, rows: &[usize], table: &str, engine: Engine) -> String {
    let cols = r.columns.iter().map(|c| engine.quote_ident(&c.name)).collect::<Vec<_>>().join(", ");
    let mut out = String::new();
    for &i in rows {
        let vals = r.shown_row(i).zip(&r.columns).map(|(v, c)| column_literal(&v, engine, &c.type_name)).collect::<Vec<_>>().join(", ");
        out.push_str(&format!("INSERT INTO {table} ({cols}) VALUES ({vals});\n"));
    }
    out
}

/// Render `rows` (indexes into `r.rows`, in display order) of `r`.
/// `table` is the already-quoted target name for [`Format::SqlInsert`].
pub fn render(r: &QueryResult, rows: &[usize], format: Format, table: &str, engine: Engine) -> String {
    match format {
        Format::Csv => delimited(r, rows, ','),
        Format::Tsv => delimited(r, rows, '\t'),
        Format::Json => json(r, rows),
        Format::Markdown => markdown(r, rows),
        Format::SqlInsert => sql_insert(r, rows, table, engine),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::Column;

    fn sample() -> QueryResult {
        QueryResult {
            columns: vec![Column { name: "id".into(), type_name: "int".into() }, Column { name: "note".into(), type_name: "text".into() }],
            rows: vec![vec![Value::Int(1), Value::Text("a,b \"q\"".into())], vec![Value::Int(2), Value::Null]],
            ..Default::default()
        }
    }

    #[test]
    fn csv_quotes_and_nulls() {
        assert_eq!(render(&sample(), &[0, 1], Format::Csv, "", Engine::Sqlite), "id,note\n1,\"a,b \"\"q\"\"\"\n2,\n");
        assert_eq!(render(&sample(), &[1], Format::Tsv, "", Engine::Sqlite), "id\tnote\n2\t\n");
    }

    #[test]
    fn hidden_columns_stay_hidden_in_every_format() {
        let r = QueryResult { masked: vec![false, true], ..sample() };
        for f in Format::ALL {
            let text = render(&r, &[0, 1], f, "t", Engine::Sqlite);
            assert!(text.contains(crate::result::MASK) && !text.contains("a,b"), "{f:?}: {text}");
        }
    }

    #[test]
    fn json_markdown_sql() {
        let j: serde_json::Value = serde_json::from_str(&render(&sample(), &[0, 1], Format::Json, "", Engine::Sqlite)).unwrap();
        assert_eq!(j[0]["id"], 1);
        assert!(j[1]["note"].is_null());
        let md = render(&sample(), &[1], Format::Markdown, "", Engine::Sqlite);
        assert_eq!(md, "| id | note |\n| --- | --- |\n| 2 |  |\n");
        let sql = render(&sample(), &[1, 0], Format::SqlInsert, "\"t\"", Engine::Postgres);
        assert_eq!(
            sql,
            "INSERT INTO \"t\" (\"id\", \"note\") VALUES (2, NULL);\nINSERT INTO \"t\" (\"id\", \"note\") VALUES (1, 'a,b \"q\"');\n"
        );
    }
}
