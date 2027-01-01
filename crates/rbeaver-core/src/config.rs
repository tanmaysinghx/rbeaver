//! Persisted state: `connections.toml` and `settings.toml` in the platform config dir
//! (`~/.config/rbeaver` on Linux, `~/Library/Application Support/dev.ArtCraft.RBeaver` on macOS,
//! `%APPDATA%\ArtCraft\RBeaver\config` on Windows).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::connection::ConnectionConfig;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("no home directory found")]
    NoHome,
    #[error("I/O error on {path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
    #[error("bad TOML in {path}: {source}")]
    Parse { path: PathBuf, source: toml::de::Error },
    #[error("can't serialise config: {0}")]
    Serialize(#[from] toml::ser::Error),
}

/// Where RBeaver keeps its files.
#[derive(Debug, Clone)]
pub struct Paths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
}

impl Paths {
    pub fn platform() -> Result<Self, ConfigError> {
        let dirs = directories::ProjectDirs::from("dev", "ArtCraft", "RBeaver").ok_or(ConfigError::NoHome)?;
        Ok(Self { config_dir: dirs.config_dir().to_path_buf(), data_dir: dirs.data_dir().to_path_buf() })
    }

    /// The project was called Rowcraft before it became RBeaver. Moves that config/data into the
    /// RBeaver locations once, when RBeaver has none yet. Returns what was moved.
    pub fn migrate_legacy() -> Vec<(PathBuf, PathBuf)> {
        let (Some(old), Some(new)) =
            (directories::ProjectDirs::from("dev", "ArtCraft", "Rowcraft"), directories::ProjectDirs::from("dev", "ArtCraft", "RBeaver"))
        else {
            return Vec::new();
        };
        [(old.config_dir(), new.config_dir()), (old.data_dir(), new.data_dir())]
            .into_iter()
            .filter(|(o, n)| o != n)
            .filter(|&(o, n)| migrate_dir(o, n))
            .map(|(o, n)| (o.to_path_buf(), n.to_path_buf()))
            .collect()
    }

    /// Where Rowcraft kept its data before the rename (for repairing saved file paths).
    pub fn legacy_data_dir() -> Option<PathBuf> {
        directories::ProjectDirs::from("dev", "ArtCraft", "Rowcraft").map(|d| d.data_dir().to_path_buf())
    }

    /// Everything under one directory (tests, portable mode).
    pub fn rooted(dir: &Path) -> Self {
        Self { config_dir: dir.join("config"), data_dir: dir.join("data") }
    }

    pub fn connections_file(&self) -> PathBuf {
        self.config_dir.join("connections.toml")
    }

    pub fn settings_file(&self) -> PathBuf {
        self.config_dir.join("settings.toml")
    }

    pub fn history_file(&self) -> PathBuf {
        self.data_dir.join("history.toml")
    }
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConnectionsFile {
    #[serde(default, rename = "connection")]
    pub connections: Vec<ConnectionConfig>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// "light" | "dark" (DBeaver's) | "sand" | "ember" | "midnight" | "forest" (our own; old "pro"/"studio"/"classic" keys are mapped on load)
    pub theme: String,
    pub ui_font_size: f32,
    pub editor_font_size: f32,
    /// Rows fetched per query before the grid stops (DBeaver's "result set fetch size").
    pub fetch_size: usize,
    pub show_null_as_text: bool,
    /// Show the splash screen while the workspace loads.
    pub show_splash: bool,
    /// Ask before statements that can destroy data in one go (see [`crate::guard`]); production connections always ask.
    pub confirm_dangerous: bool,
    /// Look for a new release once a day.
    pub check_updates: bool,
    /// When that last happened (unix seconds).
    pub last_update_check: u64,
    /// The user doesn't want to hear about this version again.
    pub skipped_version: String,
    /// When columns with email addresses, passwords and card numbers are hidden.
    pub mask_sensitive: crate::mask::MaskMode,
    /// The file with the team's connections; empty for none.
    pub team_file: String,
    /// The AI assistant is set up; nothing is sent to it before that.
    pub ai_enabled: bool,
    pub ai_model: String,
    /// Tell the assistant table and column names.
    pub ai_send_schema: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "light".into(),
            ui_font_size: 13.33,
            editor_font_size: 13.33,
            fetch_size: 200,
            show_null_as_text: true,
            show_splash: true,
            confirm_dangerous: true,
            check_updates: true,
            last_update_check: 0,
            skipped_version: String::new(),
            mask_sensitive: Default::default(),
            team_file: String::new(),
            ai_enabled: false,
            ai_model: "claude-opus-5-6".into(),
            ai_send_schema: true,
        }
    }
}

pub(crate) fn read_toml<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> Result<T, ConfigError> {
    match std::fs::read_to_string(path) {
        Ok(s) => toml::from_str(&s).map_err(|source| ConfigError::Parse { path: path.into(), source }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(source) => Err(ConfigError::Io { path: path.into(), source }),
    }
}

pub(crate) fn write_toml<T: Serialize>(path: &Path, value: &T) -> Result<(), ConfigError> {
    let text = toml::to_string_pretty(value)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|source| ConfigError::Io { path: dir.into(), source })?;
    }
    // write-then-rename so a crash never leaves a half-written file
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text).map_err(|source| ConfigError::Io { path: tmp.clone(), source })?;
    std::fs::rename(&tmp, path).map_err(|source| ConfigError::Io { path: path.into(), source })
}

/// Moves `old` to `new` if `old` exists and `new` doesn't. Never overwrites anything.
pub fn migrate_dir(old: &Path, new: &Path) -> bool {
    if !old.is_dir() || new.exists() {
        return false;
    }
    if let Some(parent) = new.parent()
        && std::fs::create_dir_all(parent).is_err()
    {
        return false;
    }
    match std::fs::rename(old, new) {
        Ok(()) => true,
        Err(e) => {
            log::error!("can't move {} to {}: {e}", old.display(), new.display());
            false
        }
    }
}

/// File-based connections saved before the Rowcraft → RBeaver rename point into the old data folder, which the
/// migration moved. Re-point each one whose file is gone from `old_data` but present under `new_data`.
/// Returns whether anything changed (the caller saves).
pub fn rebase_moved_paths(connections: &mut [ConnectionConfig], old_data: &Path, new_data: &Path) -> bool {
    let mut changed = false;
    for c in connections.iter_mut().filter(|c| c.engine.is_file_based()) {
        let current = PathBuf::from(&c.path);
        if current.exists() {
            continue;
        }
        if let Ok(rest) = current.strip_prefix(old_data) {
            let moved = new_data.join(rest);
            if moved.exists() {
                log::info!("connection {}: {} moved to {}", c.name, current.display(), moved.display());
                c.path = moved.to_string_lossy().into_owned();
                changed = true;
            }
        }
    }
    changed
}

/// Moves an unreadable file aside (`connections.toml` → `connections.toml.corrupt-<unix secs>`) so the
/// next save can't overwrite what the user had. Returns the backup path.
pub fn quarantine(path: &Path) -> Option<PathBuf> {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let mut name = path.file_name()?.to_os_string();
    name.push(format!(".corrupt-{secs}"));
    let backup = path.with_file_name(name);
    match std::fs::rename(path, &backup) {
        Ok(()) => Some(backup),
        Err(e) => {
            log::error!("can't move {} aside: {e}", path.display());
            None
        }
    }
}

pub fn load_connections(paths: &Paths) -> Result<Vec<ConnectionConfig>, ConfigError> {
    read_toml::<ConnectionsFile>(&paths.connections_file()).map(|f| f.connections)
}

/// Saves the user's own connections; those from the team's file stay there.
pub fn save_connections(paths: &Paths, connections: &[ConnectionConfig]) -> Result<(), ConfigError> {
    let own = connections.iter().filter(|c| !c.team).cloned().collect();
    write_toml(&paths.connections_file(), &ConnectionsFile { connections: own })
}

/// Connections that a team keeps in a file of its own, usually in a Git repository. The file holds no passwords.
///
/// Whoever can change that file could point a connection at another server, and a password saved for the old one must not
/// go there. So the id, by which passwords are saved, depends on everything that decides where the password is sent and
/// how it is protected.
pub fn load_team(file: &Path) -> Result<Vec<ConnectionConfig>, ConfigError> {
    use sha2::{Digest, Sha256};
    let text = std::fs::read_to_string(file).map_err(|source| ConfigError::Io { path: file.into(), source })?;
    let list: ConnectionsFile = toml::from_str(&text).map_err(|source| ConfigError::Parse { path: file.into(), source })?;
    let team = |mut c: ConnectionConfig| {
        let place = format!("{:?}", (&c.id, c.engine, &c.host, c.port, &c.database, &c.ssl, &c.ssh, &c.oracle));
        let hash = Sha256::digest(place.as_bytes());
        c.id = format!("team-{}", hash[..12].iter().map(|b| format!("{b:02x}")).collect::<String>());
        // a database file next to the list
        if c.engine.is_file_based()
            && Path::new(&c.path).is_relative()
            && let Some(dir) = file.parent()
        {
            c.path = dir.join(&c.path).to_string_lossy().into_owned();
        }
        c.team = true;
        c
    };
    Ok(list.connections.into_iter().map(team).collect())
}

/// Adds a connection to the team's file, or replaces the one with the same name. What is personal stays out: user names
/// and the paths of key files. Comments in the file are lost.
pub fn share_with_team(file: &Path, c: &ConnectionConfig) -> Result<(), ConfigError> {
    let mut list: ConnectionsFile = read_toml(file)?;
    let mut c = c.clone();
    c.user.clear();
    c.ssh.user.clear();
    c.ssh.key_file.clear();
    for jump in &mut c.ssh.jumps {
        jump.user.clear();
        jump.key_file.clear();
    }
    c.ssl.client_cert.clear();
    c.ssl.client_key.clear();
    match list.connections.iter_mut().find(|o| o.name == c.name) {
        Some(old) => {
            c.id = old.id.clone();
            *old = c;
        }
        None => list.connections.push(c),
    }
    write_toml(file, &list)
}

pub fn load_settings(paths: &Paths) -> Result<Settings, ConfigError> {
    read_toml(&paths.settings_file())
}

pub fn save_settings(paths: &Paths, settings: &Settings) -> Result<(), ConfigError> {
    write_toml(&paths.settings_file(), settings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection::Engine;

    #[test]
    fn connections_round_trip() {
        let dir = std::env::temp_dir().join(format!("rbeaver-test-{}", std::process::id()));
        let paths = Paths::rooted(&dir);
        assert!(load_connections(&paths).unwrap().is_empty());
        let mut c = ConnectionConfig::new("local", Engine::Sqlite);
        c.path = "/tmp/x.db".into();
        save_connections(&paths, std::slice::from_ref(&c)).unwrap();
        assert_eq!(load_connections(&paths).unwrap(), vec![c]);
        let s = Settings { theme: "dark".into(), ..Settings::default() };
        save_settings(&paths, &s).unwrap();
        assert_eq!(load_settings(&paths).unwrap(), s);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn legacy_dir_migrates_once_and_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("rbeaver-migrate-{}", std::process::id()));
        let (old, new) = (dir.join("rowcraft"), dir.join("rbeaver"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("connections.toml"), "x").unwrap();
        assert!(migrate_dir(&old, &new));
        assert_eq!(std::fs::read_to_string(new.join("connections.toml")).unwrap(), "x");
        assert!(!old.exists());
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("connections.toml"), "stale").unwrap();
        assert!(!migrate_dir(&old, &new));
        assert_eq!(std::fs::read_to_string(new.join("connections.toml")).unwrap(), "x");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn file_connections_follow_the_moved_data_folder() {
        let dir = std::env::temp_dir().join(format!("rbeaver-rebase-{}", std::process::id()));
        let (old, new) = (dir.join("rowcraft"), dir.join("rbeaver"));
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(new.join("demo-shop.sqlite"), "x").unwrap();
        let mut moved = ConnectionConfig::new("demo", Engine::Sqlite);
        moved.path = old.join("demo-shop.sqlite").to_string_lossy().into_owned();
        let mut elsewhere = ConnectionConfig::new("other", Engine::Sqlite);
        elsewhere.path = "/srv/data/app.db".into();
        let mut pg = ConnectionConfig::new("pg", Engine::Postgres);
        pg.path = moved.path.clone();
        let mut conns = vec![moved, elsewhere.clone(), pg.clone()];
        assert!(rebase_moved_paths(&mut conns, &old, &new));
        assert_eq!(conns[0].path, new.join("demo-shop.sqlite").to_string_lossy());
        assert_eq!(conns[1], elsewhere, "paths outside the old folder are left alone");
        assert_eq!(conns[2], pg, "network connections are left alone");
        assert!(!rebase_moved_paths(&mut conns, &old, &new), "second run changes nothing");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn corrupt_file_is_moved_aside_not_lost() {
        let dir = std::env::temp_dir().join(format!("rbeaver-corrupt-{}", std::process::id()));
        let paths = Paths::rooted(&dir);
        std::fs::create_dir_all(&paths.config_dir).unwrap();
        std::fs::write(paths.connections_file(), "[[connection]\nname = 'broken").unwrap();
        let Err(ConfigError::Parse { path, .. }) = load_connections(&paths) else { panic!("expected a parse error") };
        let backup = quarantine(&path).unwrap();
        assert!(!paths.connections_file().exists());
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), "[[connection]\nname = 'broken");
        assert!(load_connections(&paths).unwrap().is_empty());
        std::fs::remove_dir_all(dir).ok();
    }
}
