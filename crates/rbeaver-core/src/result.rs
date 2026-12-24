use std::borrow::Cow;
use std::fmt;
use std::time::Duration;

/// One cell value, already converted from the engine's wire type.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    Bytes(Vec<u8>),
}

impl Value {
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    /// Numbers are right-aligned in the grid.
    pub fn is_numeric(&self) -> bool {
        matches!(self, Value::Int(_) | Value::Float(_))
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Null => f.write_str("[NULL]"),
            Value::Bool(b) => write!(f, "{b}"),
            Value::Int(i) => write!(f, "{i}"),
            Value::Float(x) => write!(f, "{x}"),
            Value::Text(s) => f.write_str(s),
            Value::Bytes(b) => {
                write!(f, "0x")?;
                for byte in b.iter().take(32) {
                    write!(f, "{byte:02X}")?;
                }
                if b.len() > 32 {
                    write!(f, "… ({} bytes)", b.len())?;
                }
                Ok(())
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    pub name: String,
    /// Declared type as the engine reports it (`int8`, `TEXT`, …); may be empty.
    pub type_name: String,
}

/// Shown instead of a hidden value.
pub const MASK: &str = "••••••";

/// The outcome of one statement.
#[derive(Debug, Clone, Default)]
pub struct QueryResult {
    pub sql: String,
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<Value>>,
    /// Rows changed by DML; `None` for queries.
    pub affected: Option<u64>,
    /// True when more rows existed than the fetch size.
    pub truncated: bool,
    pub elapsed: Duration,
    /// Columns whose values are hidden (see [`crate::mask`]); empty when none are.
    pub masked: Vec<bool>,
}

impl QueryResult {
    pub fn is_masked(&self, col: usize) -> bool {
        self.masked.get(col).copied().unwrap_or(false)
    }

    /// `v` of column `col` as it may be shown or exported.
    pub fn shown<'a>(&self, col: usize, v: &'a Value) -> Cow<'a, Value> {
        if self.is_masked(col) && !v.is_null() { Cow::Owned(Value::Text(MASK.into())) } else { Cow::Borrowed(v) }
    }

    /// Row `i` as it may be shown or exported.
    pub fn shown_row(&self, i: usize) -> impl Iterator<Item = Cow<'_, Value>> {
        self.rows[i].iter().enumerate().map(|(c, v)| self.shown(c, v))
    }

    pub fn is_query(&self) -> bool {
        !self.columns.is_empty()
    }

    pub fn summary(&self) -> String {
        let ms = self.elapsed.as_secs_f64() * 1000.0;
        if self.is_query() {
            let more = if self.truncated { "+" } else { "" };
            format!("{}{more} rows · {ms:.0} ms", self.rows.len())
        } else {
            format!("{} rows affected · {ms:.0} ms", self.affected.unwrap_or(0))
        }
    }
}
