//! Made-up rows for a table: values that suit the column's name and type, keys that exist in the tables they refer to.

use std::collections::{HashMap, HashSet};

use crate::connection::Engine;
use crate::driver::{ColumnInfo, TableInfo};
use crate::edit::sql_literal;
use crate::result::Value;
use crate::sql::{TokenKind, tokenize};

/// A small random generator (SplitMix64): the same seed always makes the same rows.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }

    fn pick<'a, T: ?Sized>(&mut self, from: &[&'a T]) -> &'a T {
        from[self.below(from.len() as u64) as usize]
    }
}

const FIRST: [&str; 16] =
    ["Asha", "Ben", "Carla", "Dev", "Elena", "Farid", "Grace", "Hugo", "Ines", "Jonas", "Kavya", "Liam", "Mei", "Noor", "Omar", "Priya"];
const LAST: [&str; 14] =
    ["Alvarez", "Bauer", "Chen", "Diaz", "Eriksen", "Fischer", "Gupta", "Haddad", "Ito", "Jensen", "Khan", "Lopez", "Moreau", "Novak"];
const CITY: [&str; 10] = ["Berlin", "Chennai", "Denver", "Geneva", "Lagos", "Lisbon", "Osaka", "Oslo", "Quito", "Toronto"];
const COUNTRY: [&str; 10] = ["Brazil", "Canada", "France", "Germany", "India", "Japan", "Kenya", "Norway", "Portugal", "Spain"];
const COUNTRY_CODE: [&str; 10] = ["BR", "CA", "FR", "DE", "IN", "JP", "KE", "NO", "PT", "ES"];
const STREET: [&str; 8] = ["Cedar Lane", "Elm Street", "Harbour Road", "Hill Road", "Lake View", "Main Street", "Mill Lane", "Park Avenue"];
const STATUS: [&str; 5] = ["new", "active", "pending", "done", "cancelled"];
const WORD: [&str; 16] = [
    "amber", "basic", "bright", "classic", "compact", "copper", "daily", "green", "light", "modern", "north", "quiet", "rapid", "silver",
    "solid", "urban",
];
const THING: [&str; 12] = ["bag", "bottle", "chair", "desk", "guide", "jacket", "kettle", "lamp", "mug", "notebook", "speaker", "watch"];

/// What the values of a column look like, from its declared type.
#[derive(Debug, Clone, PartialEq)]
enum Kind {
    /// Largest value that fits.
    Int(i64),
    /// Digits before and after the decimal point.
    Decimal(u32, u32),
    Bool,
    Date,
    DateTime,
    Time,
    Uuid,
    Json,
    /// Longest text that fits.
    Text(usize),
    OneOf(Vec<String>),
    Unknown,
}

fn kind(c: &ColumnInfo, engine: Engine) -> Kind {
    let mut ty = c.type_name.trim();
    for wrap in ["LowCardinality(", "Nullable("] {
        ty = ty.strip_prefix(wrap).and_then(|t| t.strip_suffix(')')).unwrap_or(ty);
    }
    let lower = ty.to_ascii_lowercase();
    if lower.starts_with("enum") {
        // enum('a','b'), Enum8('a' = 1, 'b' = 2)
        let values: Vec<String> = ty.split('\'').skip(1).step_by(2).filter(|v| !v.is_empty()).map(String::from).collect();
        return if values.is_empty() { Kind::Unknown } else { Kind::OneOf(values) };
    }
    if lower.ends_with("[]") || lower.starts_with("array") {
        return Kind::Unknown;
    }
    let name: String = lower.chars().take_while(|ch| ch.is_alphanumeric() || *ch == '_').collect();
    let sizes: Vec<usize> = lower
        .split_once('(')
        .map(|(_, r)| {
            r.split(')').next().unwrap_or_default().split(',').filter_map(|n| n.split_whitespace().next()?.parse().ok()).collect()
        })
        .unwrap_or_default();
    let size = |i: usize| sizes.get(i).copied();
    match name.as_str() {
        "tinyint" if size(0) == Some(1) => Kind::Bool,
        "utinyint" | "tinyint" | "int8" if name != "int8" || engine == Engine::ClickHouse => Kind::Int(127),
        "uint8" => Kind::Int(255),
        "smallint" | "smallserial" | "int2" | "int16" | "uint16" | "usmallint" | "year" => {
            Kind::Int(if name == "year" { 2100 } else { 32_767 })
        }
        "mediumint" => Kind::Int(8_388_607),
        "int" | "integer" | "bigint" | "int4" | "int8" | "int32" | "int64" | "uint32" | "uint64" | "serial" | "bigserial" | "uinteger"
        | "ubigint" | "hugeint" => Kind::Int(i32::MAX as i64),
        // Oracle's NUMBER: whole numbers unless it has decimals
        "number" if size(1).unwrap_or(0) == 0 => Kind::Int(10i64.pow(size(0).unwrap_or(9).clamp(1, 9) as u32) - 1),
        "decimal" | "numeric" | "number" => {
            let scale = size(1).unwrap_or(if size(0).is_some() { 0 } else { 2 });
            Kind::Decimal(size(0).unwrap_or(10).saturating_sub(scale) as u32, scale.min(6) as u32)
        }
        "real" | "float" | "double" | "float4" | "float8" | "float32" | "float64" | "money" | "binary_float" | "binary_double" => {
            Kind::Decimal(6, 2)
        }
        "smallmoney" => Kind::Decimal(5, 2),
        "bit" if engine == Engine::SqlServer => Kind::Bool,
        "timestamp" if engine == Engine::SqlServer => Kind::Unknown,
        "bool" | "boolean" => Kind::Bool,
        "date" if engine == Engine::Oracle => Kind::DateTime,
        "date" | "date32" => Kind::Date,
        "datetime" | "datetime2" | "smalldatetime" | "datetimeoffset" | "datetime64" | "timestamp" | "timestamptz" => Kind::DateTime,
        "time" => Kind::Time,
        "uuid" | "uniqueidentifier" => Kind::Uuid,
        "json" | "jsonb" => Kind::Json,
        "char" | "nchar" | "character" | "bpchar" | "varchar" | "nvarchar" | "varchar2" | "nvarchar2" | "fixedstring" => {
            let one = matches!(name.as_str(), "char" | "nchar") || lower == "character";
            Kind::Text(size(0).unwrap_or(if one { 1 } else { usize::MAX }))
        }
        "tinytext" => Kind::Text(255),
        "text" | "ntext" | "mediumtext" | "longtext" | "string" | "clob" | "nclob" | "citext" => Kind::Text(usize::MAX),
        // SQLite tables may leave the type out
        "" if engine == Engine::Sqlite => Kind::Text(usize::MAX),
        _ => Kind::Unknown,
    }
}

/// The texts a CHECK rule allows in `column`: `status IN ('new', 'done')`, or `status = ANY (ARRAY['new', …])` as
/// PostgreSQL writes it.
fn allowed(column: &str, ddl: &str) -> Option<Vec<String>> {
    let tokens: Vec<_> = tokenize(ddl).into_iter().filter(|t| !matches!(t.kind, TokenKind::Whitespace | TokenKind::Comment)).collect();
    let word = |i: usize| tokens.get(i).map_or("", |t| &ddl[t.range.clone()]);
    let is_column = |i: usize| word(i).trim_matches(['"', '`', '[', ']']).eq_ignore_ascii_case(column);
    (0..tokens.len()).filter(|i| is_column(*i)).find_map(|i| {
        // past the brackets and casts between the name and the list
        let list = (i + 1..i + 12).find(|j| word(*j).eq_ignore_ascii_case("IN") || word(*j).eq_ignore_ascii_case("ANY"))?;
        if (i + 1..list).any(|j| matches!(word(j), "," | ";") || word(j).eq_ignore_ascii_case("NOT") || word(j).eq_ignore_ascii_case("AND"))
        {
            return None;
        }
        let texts: Vec<String> = (list + 1..tokens.len())
            .skip_while(|j| matches!(word(*j), "(" | "[") || word(*j).eq_ignore_ascii_case("ARRAY"))
            .take_while(|j| !matches!(word(*j), ")" | "]"))
            .filter(|j| tokens[*j].kind == TokenKind::String)
            .map(|j| word(j).split_once('\'').map_or("", |(_, v)| v.strip_suffix('\'').unwrap_or(v)).replace("''", "'"))
            .collect();
        (!texts.is_empty()).then_some(texts)
    })
}

/// Whether the database fills the column itself, so that it must be left out of the INSERT.
fn automatic(c: &ColumnInfo, info: &TableInfo, engine: Engine) -> bool {
    let default = c.default.to_ascii_lowercase();
    if default.contains("nextval(") || default.starts_with("materialized") || default.starts_with("alias") {
        return true;
    }
    if engine == Engine::SqlServer {
        // rowversions, computed columns and, on any column, IDENTITY
        let identity = format!("{} {} identity(", engine.quote_ident(&c.name), c.type_name).to_ascii_lowercase();
        return matches!(c.type_name.as_str(), "timestamp" | "rowversion")
            || default.starts_with("as (")
            || info.ddl.lines().any(|l| l.trim().to_ascii_lowercase().starts_with(&identity));
    }
    if !c.pk || info.columns.iter().filter(|c| c.pk).count() != 1 {
        return false;
    }
    // the column's own line of the CREATE TABLE statement
    let quoted = engine.quote_ident(&c.name).to_ascii_lowercase();
    let line = info.ddl.lines().map(|l| l.trim().to_ascii_lowercase()).find(|l| l.starts_with(&quoted)).unwrap_or_default();
    (engine == Engine::Sqlite && c.type_name.eq_ignore_ascii_case("integer"))
        || line.contains("auto_increment")
        || line.contains("as identity")
}

/// `value` cut to `max` characters, keeping `suffix` (which makes it unique) whole.
fn fit(value: &str, suffix: &str, max: usize) -> String {
    let keep = max.saturating_sub(suffix.chars().count());
    value.chars().take(keep).chain(suffix.chars()).take(max).collect()
}

fn text(name: &str, max: usize, unique: Option<i64>, r: &mut Rng) -> String {
    let n = name.to_ascii_lowercase();
    let has = |w: &str| n.contains(w);
    let (first, last) = (r.pick(&FIRST), r.pick(&LAST));
    let number = unique.map(|u| u.to_string()).unwrap_or_default();
    if has("mail") {
        // example.com is reserved: nobody can receive mail there
        let number = if number.is_empty() { r.below(1000).to_string() } else { number };
        return fit(&format!("{}.{}", first.to_lowercase(), last.to_lowercase()), &format!("{number}@example.com"), max);
    }
    let value = if has("first") || has("given") {
        first.to_string()
    } else if has("last") || has("surname") || has("family") {
        last.to_string()
    } else if has("phone") || has("mobile") || n == "fax" {
        // 555-01xx is reserved for made-up numbers
        format!("+1 {} 555 01{:02}", 201 + r.below(700), r.below(100))
    } else if has("city") || has("town") {
        r.pick(&CITY).to_string()
    } else if has("country") {
        if max <= 3 { r.pick(&COUNTRY_CODE).to_string() } else { r.pick(&COUNTRY).to_string() }
    } else if has("address") || has("street") {
        format!("{} {}", 1 + r.below(200), r.pick(&STREET))
    } else if has("zip") || has("postal") || has("postcode") {
        format!("{:05}", 10_000 + r.below(89_999))
    } else if has("url") || has("website") || has("link") {
        format!("https://example.com/{}", r.pick(&WORD))
    } else if has("status") || has("state") {
        r.pick(&STATUS).to_string()
    } else if has("user") || has("login") {
        format!("{}{}", first.to_lowercase(), &last.to_lowercase()[..1])
    } else if has("customer") || has("person") || has("author") || has("contact") || n == "full_name" || n == "fullname" {
        format!("{first} {last}")
    } else if has("code") || has("sku") {
        format!("{}-{:04}", r.pick(&WORD).to_uppercase(), r.below(10_000))
    } else if has("note") || has("description") || has("comment") || has("body") || has("text") {
        let words: Vec<&str> = (0..4 + r.below(8)).map(|_| r.pick(&WORD)).collect();
        format!("{} {}.", words.join(" "), r.pick(&THING))
    } else {
        format!("{} {}", r.pick(&WORD), r.pick(&THING))
    };
    let suffix = if number.is_empty() || max < 4 { number } else { format!(" {number}") };
    fit(&value, &suffix, max)
}

fn date(r: &mut Rng) -> String {
    format!("{}-{:02}-{:02}", 2023 + r.below(3), 1 + r.below(12), 1 + r.below(28))
}

fn time(r: &mut Rng) -> String {
    format!("{:02}:{:02}:{:02}", r.below(24), r.below(60), r.below(60))
}

/// `unique` is a number no other row of the table has, for columns that must not repeat.
fn value(name: &str, kind: &Kind, unique: Option<i64>, r: &mut Rng) -> Value {
    let lower = name.to_ascii_lowercase();
    match kind {
        Kind::Int(max) => Value::Int(match unique {
            Some(u) => u,
            None if lower == "year" || lower.ends_with("_year") => 1990 + r.below(35) as i64,
            None if lower == "age" => 18 + r.below(60) as i64,
            None if lower.contains("quantity") || lower.contains("qty") => 1 + r.below(10) as i64,
            None => 1 + r.below((*max).min(1000) as u64) as i64,
        }),
        Kind::Decimal(before, after) => {
            let whole = 10u64.pow((*before).clamp(0, 3));
            let part = 10u64.pow(*after);
            let n = unique.map(|u| u as u64 * part).unwrap_or_else(|| r.below(whole * part));
            Value::Float(n as f64 / part as f64)
        }
        Kind::Bool => Value::Bool(r.below(2) == 1),
        Kind::Date => Value::Text(date(r)),
        Kind::DateTime => Value::Text(format!("{} {}", date(r), time(r))),
        Kind::Time => Value::Text(time(r)),
        Kind::Uuid => {
            let (a, b) = (r.next(), r.next());
            let (c, d, e) = (a >> 32, (a >> 16) & 0xffff, a & 0xfff);
            Value::Text(format!("{c:08x}-{d:04x}-4{e:03x}-{:04x}-{:012x}", 0x8000 | ((b >> 48) & 0x3fff), b & 0xffff_ffff_ffff))
        }
        Kind::Json => Value::Text(format!("{{\"{}\": {}}}", r.pick(&WORD), r.below(100))),
        Kind::Text(max) => Value::Text(text(name, *max, unique, r)),
        Kind::OneOf(values) => Value::Text(values[r.below(values.len() as u64) as usize].clone()),
        Kind::Unknown => Value::Null,
    }
}

/// Rows of the tables that this one refers to: for each of [`TableInfo::foreign_keys`] values of its `ref_columns`.
pub type Parents = Vec<Vec<Vec<Value>>>;

/// The columns that are filled and `rows` new rows for them. `start` is a number above every whole-number key of the
/// table. Fewer rows come back when there aren't enough combinations for a unique key made of foreign keys.
pub fn generate(
    info: &TableInfo,
    engine: Engine,
    parents: &Parents,
    start: i64,
    rows: usize,
    seed: u64,
) -> Result<(Vec<String>, Vec<Vec<Value>>), String> {
    let mut r = Rng(seed);
    let in_key = |name: &str| info.foreign_keys.iter().any(|k| k.columns.iter().any(|c| c == name));
    // sets of columns that must not repeat together
    let mut unique: Vec<Vec<&str>> =
        info.indexes.iter().filter(|i| i.unique || i.primary).map(|i| i.columns.iter().map(String::as_str).collect()).collect();
    unique.push(info.columns.iter().filter(|c| c.pk).map(|c| c.name.as_str()).collect());
    unique.retain(|u| !u.is_empty());

    let mut used: Vec<(&ColumnInfo, Kind)> = Vec::new();
    for c in &info.columns {
        let mut k = kind(c, engine);
        if let (Kind::Text(_), Some(values)) = (&k, allowed(&c.name, &info.ddl)) {
            k = Kind::OneOf(values);
        }
        if automatic(c, info, engine) {
            continue;
        }
        if k == Kind::Unknown && !in_key(&c.name) {
            if c.nullable || !c.default.is_empty() {
                continue;
            }
            return Err(format!("Column {} has the type {}, for which no values can be made up.", c.name, c.type_name));
        }
        used.push((c, k));
    }
    if used.is_empty() {
        return Err("The database fills every column of this table itself.".into());
    }
    for (key, known) in info.foreign_keys.iter().zip(parents) {
        let required = used.iter().any(|(c, _)| !c.nullable && key.columns.contains(&c.name));
        if known.is_empty() && required {
            return Err(format!("{} has no rows to refer to. Generate data for it first.", key.ref_table));
        }
    }
    // a column is numbered when it alone must be unique, or when no other column of its key can tell the rows apart
    let numbered = |c: &ColumnInfo, k: &Kind| {
        matches!(k, Kind::Int(_) | Kind::Decimal(..) | Kind::Text(_))
            && !in_key(&c.name)
            && unique.iter().any(|u| u.iter().find(|n| !in_key(n)).is_some_and(|n| *n == c.name))
    };
    let mut out: Vec<Vec<Value>> = Vec::with_capacity(rows);
    let mut seen: Vec<HashSet<String>> = vec![HashSet::new(); unique.len()];
    for i in 0..rows as i64 {
        // a repeated combination of foreign keys is drawn again a few times
        for _ in 0..50 {
            let mut keys: HashMap<&str, Value> = HashMap::new();
            for (key, known) in info.foreign_keys.iter().zip(parents) {
                let row = (!known.is_empty()).then(|| &known[r.below(known.len() as u64) as usize]);
                for (n, c) in key.columns.iter().enumerate() {
                    keys.insert(c, row.and_then(|v| v.get(n)).cloned().unwrap_or(Value::Null));
                }
            }
            let mut row = Vec::with_capacity(used.len());
            for (c, k) in &used {
                let unique = numbered(c, k).then_some(start + i);
                if let (Some(u), Kind::Int(max)) = (unique, k)
                    && u > *max
                {
                    return Err(format!("Column {} ({}) has no room for that many different values.", c.name, c.type_name));
                }
                row.push(match keys.remove(c.name.as_str()) {
                    Some(v) => v,
                    None if c.nullable && unique.is_none() && r.below(10) == 0 => Value::Null,
                    None => value(&c.name, k, unique, &mut r),
                });
            }
            let combined = |u: &Vec<&str>| -> Option<String> {
                let of: Vec<&Value> = u.iter().filter_map(|n| used.iter().position(|(c, _)| c.name == *n)).map(|p| &row[p]).collect();
                (of.len() == u.len() && !of.iter().any(|v| v.is_null())).then(|| format!("{of:?}"))
            };
            let made: Vec<Option<String>> = unique.iter().map(combined).collect();
            if made.iter().zip(&seen).any(|(m, s)| m.as_ref().is_some_and(|m| s.contains(m))) {
                continue;
            }
            for (m, s) in made.into_iter().zip(&mut seen) {
                s.extend(m);
            }
            out.push(row);
            break;
        }
    }
    Ok((used.iter().map(|(c, _)| c.name.clone()).collect(), out))
}

/// `INSERT` statements for `rows`, many rows in each. `table` is the quoted name.
pub fn inserts(table: &str, engine: Engine, columns: &[String], rows: &[Vec<Value>]) -> Vec<String> {
    let names = columns.iter().map(|c| engine.quote_ident(c)).collect::<Vec<_>>().join(", ");
    let literal = |v: &Value| match v {
        // Oracle reads dates in the session's own format, so say which one this is
        Value::Text(t) if engine == Engine::Oracle && is_timestamp(t) => format!("TIMESTAMP '{t}'"),
        Value::Text(t) if engine == Engine::SqlServer && is_timestamp(t) => format!("'{}'", t.replace(' ', "T")),
        v => sql_literal(v, engine),
    };
    // Oracle takes several rows only since 23ai
    let per_statement = if engine == Engine::Oracle { 1 } else { 500 };
    rows.chunks(per_statement)
        .map(|chunk| {
            let values: Vec<String> = chunk.iter().map(|r| format!("({})", r.iter().map(literal).collect::<Vec<_>>().join(", "))).collect();
            format!("INSERT INTO {table} ({names}) VALUES\n{}", values.join(",\n"))
        })
        .collect()
}

fn is_timestamp(t: &str) -> bool {
    t.len() == 19 && t.bytes().zip(*b"0000-00-00 00:00:00").all(|(b, p)| if p == b'0' { b.is_ascii_digit() } else { b == p })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver::{ForeignKey, IndexInfo};

    fn col(name: &str, type_name: &str, nullable: bool, pk: bool) -> ColumnInfo {
        ColumnInfo { name: name.into(), type_name: type_name.into(), nullable, pk, ..Default::default() }
    }

    fn at<'a>(columns: &[String], row: &'a [Value], name: &str) -> &'a Value {
        &row[columns.iter().position(|c| c == name).unwrap()]
    }

    #[test]
    fn respects_keys_lengths_and_uniqueness() {
        let info = TableInfo {
            columns: vec![
                col("id", "int", false, true),
                col("customer_id", "int", false, false),
                col("email", "varchar(24)", false, false),
                col("price", "decimal(4,2)", false, false),
                col("mood", "enum('good','bad')", false, false),
                col("shape", "geometry", true, false),
            ],
            indexes: vec![IndexInfo { name: "u".into(), columns: vec!["email".into()], unique: true, primary: false }],
            foreign_keys: vec![ForeignKey {
                columns: vec!["customer_id".into()],
                ref_table: "customers".into(),
                ref_columns: vec!["id".into()],
                ..Default::default()
            }],
            ..Default::default()
        };
        let parents = vec![vec![vec![Value::Int(7)], vec![Value::Int(9)]]];
        let (columns, rows) = generate(&info, Engine::MySql, &parents, 101, 300, 1).unwrap();
        assert!(!columns.contains(&"shape".to_string()));
        assert_eq!(rows.len(), 300);
        assert_eq!(at(&columns, &rows[0], "id"), &Value::Int(101));
        let mut emails = HashSet::new();
        for r in &rows {
            assert!(matches!(at(&columns, r, "customer_id"), Value::Int(7 | 9)));
            assert!(matches!(at(&columns, r, "price"), Value::Float(p) if *p < 100.0));
            assert!(matches!(at(&columns, r, "mood"), Value::Text(m) if m == "good" || m == "bad"));
            let Value::Text(e) = at(&columns, r, "email") else { panic!() };
            assert!(e.len() <= 24 && e.ends_with("@example.com") && emails.insert(e.clone()), "{e}");
        }
        assert_eq!(generate(&info, Engine::MySql, &parents, 101, 300, 1).unwrap().1, rows, "same seed, same rows");
        let e = generate(&info, Engine::MySql, &vec![vec![]], 1, 5, 1).unwrap_err();
        assert!(e.starts_with("customers has no rows"), "{e}");
    }

    #[test]
    fn link_tables_never_repeat_a_pair() {
        let key =
            |c: &str| ForeignKey { columns: vec![c.into()], ref_table: c.into(), ref_columns: vec!["id".into()], ..Default::default() };
        let info = TableInfo {
            columns: vec![col("a", "int", false, true), col("b", "int", false, true)],
            foreign_keys: vec![key("a"), key("b")],
            ..Default::default()
        };
        let known = vec![vec![Value::Int(1)], vec![Value::Int(2)]];
        let (_, rows) = generate(&info, Engine::Postgres, &vec![known.clone(), known], 1, 50, 3).unwrap();
        assert_eq!(rows.len(), 4, "only four pairs exist");
    }

    #[test]
    fn leaves_automatic_keys_to_the_database() {
        let mut id = col("id", "integer", false, true);
        id.default = "nextval('t_id_seq'::regclass)".into();
        let info = TableInfo { columns: vec![id, col("name", "text", false, false)], ..Default::default() };
        assert_eq!(generate(&info, Engine::Postgres, &vec![], 1, 1, 1).unwrap().0, ["name"]);
        let info = TableInfo {
            columns: vec![col("id", "int", false, true), col("name", "text", false, false)],
            ddl: "CREATE TABLE `t` (\n  `id` int NOT NULL AUTO_INCREMENT,\n  `name` text\n)".into(),
            ..Default::default()
        };
        assert_eq!(generate(&info, Engine::MySql, &vec![], 1, 1, 1).unwrap().0, ["name"]);
    }

    #[test]
    fn reads_allowed_values_from_checks() {
        let yes = Some(vec!["new".to_string(), "it's".to_string()]);
        assert_eq!(allowed("status", "create table t (id int, status text not null check (status IN ('new', 'it''s')))"), yes);
        assert_eq!(allowed("status", "`status` text, CONSTRAINT c CHECK ((`status` in (_utf8mb4'new',_utf8mb4'it''s')))"), yes);
        assert_eq!(allowed("status", "CHECK ((status = ANY (ARRAY['new'::text, 'it''s'::text])))"), yes);
        assert_eq!(
            allowed("status", "CHECK (((status)::text = ANY ((ARRAY['new'::character varying, 'it''s'::character varying])::text[])))"),
            yes
        );
        assert_eq!(allowed("status", "status text, kind text check (kind in ('a'))"), None);
        assert_eq!(allowed("status", "check (status not in ('a'))"), None);
    }

    #[test]
    fn writes_inserts() {
        let rows = vec![vec![Value::Int(1), Value::Text("2024-01-02 03:04:05".into())], vec![Value::Int(2), Value::Null]];
        let c = ["id".to_string(), "at".to_string()];
        assert_eq!(
            inserts("\"t\"", Engine::Postgres, &c, &rows),
            ["INSERT INTO \"t\" (\"id\", \"at\") VALUES\n(1, '2024-01-02 03:04:05'),\n(2, NULL)"]
        );
        let oracle = inserts("\"T\"", Engine::Oracle, &c, &rows);
        assert_eq!(oracle.len(), 2);
        assert!(oracle[0].ends_with("(1, TIMESTAMP '2024-01-02 03:04:05')"));
    }
}
