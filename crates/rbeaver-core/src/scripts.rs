//! SQL scripts as files, like DBeaver's `Scripts` folder: `Script.sql`, `Script-1.sql`, … in `<data_dir>/scripts/`.
//! Which connection a script runs on is kept next to them in `.connections.toml` (DBeaver keeps the same
//! association in its project metadata, not inside the .sql file).

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::Paths;

#[derive(Debug, Clone, PartialEq)]
pub struct ScriptFile {
    /// File name without `.sql` (what DBeaver shows in the tab: `<conn> Script-1`).
    pub name: String,
    pub path: PathBuf,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Links {
    /// file name → connection id
    #[serde(default)]
    connection: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct ScriptStore {
    dir: PathBuf,
}

impl ScriptStore {
    pub fn new(paths: &Paths) -> Self {
        Self { dir: paths.data_dir.join("scripts") }
    }

    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// All `.sql` files, sorted by name (DBeaver's Scripts folder order).
    pub fn list(&self) -> Vec<ScriptFile> {
        let Ok(rd) = std::fs::read_dir(&self.dir) else { return Vec::new() };
        let mut out: Vec<ScriptFile> = rd
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("sql")))
            .filter_map(|p| Some(ScriptFile { name: p.file_stem()?.to_string_lossy().into_owned(), path: p }))
            .collect();
        out.sort_by_key(|f| natural_key(&f.name));
        out
    }

    /// DBeaver's naming: `Script`, then `Script-1`, `Script-2`, …
    pub fn next_name(&self) -> String {
        let taken = |n: &str| self.dir.join(format!("{n}.sql")).exists();
        if !taken("Script") {
            return "Script".into();
        }
        (1..).map(|i| format!("Script-{i}")).find(|n| !taken(n)).unwrap_or_else(|| "Script".into())
    }

    /// Create the next script file with `sql` and remember its connection.
    pub fn create(&self, sql: &str, connection: Option<&str>) -> io::Result<ScriptFile> {
        std::fs::create_dir_all(&self.dir)?;
        let name = self.next_name();
        let path = self.dir.join(format!("{name}.sql"));
        save(&path, sql)?;
        if let Some(c) = connection {
            self.set_connection(&path, Some(c))?;
        }
        Ok(ScriptFile { name, path })
    }

    pub fn connection_of(&self, path: &Path) -> Option<String> {
        let key = path.file_name()?.to_string_lossy().into_owned();
        self.links().connection.get(&key).cloned()
    }

    pub fn set_connection(&self, path: &Path, connection: Option<&str>) -> io::Result<()> {
        let Some(key) = path.file_name().map(|f| f.to_string_lossy().into_owned()) else { return Ok(()) };
        let mut links = self.links();
        match connection {
            Some(c) => links.connection.insert(key, c.to_string()),
            None => links.connection.remove(&key),
        };
        let text = toml::to_string_pretty(&links).map_err(io::Error::other)?;
        std::fs::create_dir_all(&self.dir)?;
        save(&self.dir.join(".connections.toml"), &text)
    }

    fn links(&self) -> Links {
        std::fs::read_to_string(self.dir.join(".connections.toml")).ok().and_then(|s| toml::from_str(&s).ok()).unwrap_or_default()
    }
}

/// Write-then-rename so a crash never leaves a half-written script.
pub fn save(path: &Path, sql: &str) -> io::Result<()> {
    let tmp = path.with_extension("sql.tmp");
    std::fs::write(&tmp, sql)?;
    std::fs::rename(&tmp, path)
}

/// "Script-10" sorts after "Script-9".
fn natural_key(name: &str) -> (String, u64) {
    match name.rsplit_once('-') {
        Some((base, n)) if n.chars().all(|c| c.is_ascii_digit()) && !n.is_empty() => (base.to_string(), n.parse().unwrap_or(0) + 1),
        _ => (name.to_string(), 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(tag: &str) -> (ScriptStore, PathBuf) {
        let dir = std::env::temp_dir().join(format!("rbeaver-scripts-{tag}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        (ScriptStore::at(dir.join("scripts")), dir)
    }

    #[test]
    fn names_like_dbeaver_and_lists_in_order() {
        let (s, dir) = store("names");
        assert!(s.list().is_empty());
        assert_eq!(s.next_name(), "Script");
        let a = s.create("select 1;", Some("c1")).unwrap();
        assert_eq!(a.name, "Script");
        for _ in 0..10 {
            s.create("", None).unwrap();
        }
        let names: Vec<String> = s.list().into_iter().map(|f| f.name).collect();
        assert_eq!(names.first().map(String::as_str), Some("Script"));
        assert_eq!(names[1], "Script-1");
        assert_eq!(names.last().map(String::as_str), Some("Script-10"));
        assert_eq!(std::fs::read_to_string(&a.path).unwrap(), "select 1;");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn remembers_connections_and_saves_atomically() {
        let (s, dir) = store("links");
        let a = s.create("x", Some("c1")).unwrap();
        let b = s.create("y", None).unwrap();
        assert_eq!(s.connection_of(&a.path).as_deref(), Some("c1"));
        assert_eq!(s.connection_of(&b.path), None);
        s.set_connection(&b.path, Some("c2")).unwrap();
        s.set_connection(&a.path, None).unwrap();
        assert_eq!(s.connection_of(&a.path), None);
        assert_eq!(s.connection_of(&b.path).as_deref(), Some("c2"));
        save(&a.path, "select 2;").unwrap();
        assert_eq!(std::fs::read_to_string(&a.path).unwrap(), "select 2;");
        assert!(!a.path.with_extension("sql.tmp").exists());
        // the sidecar isn't listed as a script
        assert_eq!(s.list().len(), 2);
        std::fs::remove_dir_all(dir).ok();
    }
}
