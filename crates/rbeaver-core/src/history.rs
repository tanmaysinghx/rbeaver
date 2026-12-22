//! Query history, persisted as TOML in the data dir (newest last, capped).

use serde::{Deserialize, Serialize};

use crate::config::{ConfigError, Paths, read_toml, write_toml};

pub const MAX_ENTRIES: usize = 1000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    /// Unix seconds.
    pub at: u64,
    pub connection: String,
    pub sql: String,
    pub ok: bool,
    pub summary: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    #[serde(default, rename = "entry")]
    pub entries: Vec<HistoryEntry>,
}

impl History {
    pub fn load(paths: &Paths) -> Result<Self, ConfigError> {
        read_toml(&paths.history_file())
    }

    pub fn save(&self, paths: &Paths) -> Result<(), ConfigError> {
        write_toml(&paths.history_file(), self)
    }

    /// Append; re-running the same statement on the same connection moves it to the end.
    pub fn push(&mut self, entry: HistoryEntry) {
        self.entries.retain(|e| !(e.sql == entry.sql && e.connection == entry.connection));
        self.entries.push(entry);
        if self.entries.len() > MAX_ENTRIES {
            let extra = self.entries.len() - MAX_ENTRIES;
            self.entries.drain(..extra);
        }
    }

    /// Newest first, filtered by a case-insensitive substring.
    pub fn search<'a>(&'a self, needle: &str) -> impl Iterator<Item = &'a HistoryEntry> {
        let needle = needle.trim().to_lowercase();
        self.entries
            .iter()
            .rev()
            .filter(move |e| needle.is_empty() || e.sql.to_lowercase().contains(&needle) || e.connection.to_lowercase().contains(&needle))
    }
}

/// "2026-11-14 09:05" (UTC) from unix seconds, without a date crate.
pub fn format_time(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // civil-from-days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", rem / 3600, rem / 60 % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(sql: &str, at: u64) -> HistoryEntry {
        HistoryEntry { at, connection: "c".into(), sql: sql.into(), ok: true, summary: String::new() }
    }

    #[test]
    fn dedupes_caps_and_searches() {
        let mut h = History::default();
        h.push(e("select 1", 1));
        h.push(e("select 2", 2));
        h.push(e("select 1", 3));
        assert_eq!(h.entries.iter().map(|x| x.sql.as_str()).collect::<Vec<_>>(), ["select 2", "select 1"]);
        assert_eq!(h.search("2").count(), 1);
        assert_eq!(h.search("").next().unwrap().at, 3);
        for i in 0..MAX_ENTRIES + 5 {
            h.push(e(&format!("q{i}"), i as u64));
        }
        assert_eq!(h.entries.len(), MAX_ENTRIES);
    }

    #[test]
    fn round_trips_and_formats_time() {
        let dir = std::env::temp_dir().join(format!("rbeaver-hist-{}", std::process::id()));
        let paths = Paths::rooted(&dir);
        let mut h = History::default();
        h.push(e("select 'x'\nfrom t", 1_794_646_800));
        h.save(&paths).unwrap();
        assert_eq!(History::load(&paths).unwrap(), h);
        std::fs::remove_dir_all(dir).ok();
        assert_eq!(format_time(0), "1970-01-01 00:00");
        assert_eq!(format_time(1_794_646_800), "2026-11-14 09:00");
    }
}
