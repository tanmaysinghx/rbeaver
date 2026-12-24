//! Looks for a newer RBeaver among the project's GitHub releases, downloads it and hands over to it.
//!
//! The request carries nothing but the program's name and version. A download is only used when it matches the release's
//! `SHA256SUMS.txt`, and only from the project's own release folder.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::Sender;
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::worker::Event;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Seconds between two automatic checks.
pub const CHECK_EVERY: u64 = 24 * 60 * 60;
/// No release is anywhere near this big.
const MAX_DOWNLOAD: u64 = 500 * 1024 * 1024;
const SUMS: &str = "SHA256SUMS.txt";

/// Where releases come from (tests use a local server).
#[derive(Debug, Clone)]
pub struct Source {
    pub latest: String,
    /// Downloads must start with this.
    pub downloads: String,
    /// The page shown when this copy can't replace itself.
    pub page: String,
}

impl Default for Source {
    fn default() -> Self {
        let repo = "tanmaysinghx/rbeaver";
        Self {
            latest: format!("https://api.github.com/repos/{repo}/releases/latest"),
            downloads: format!("https://github.com/{repo}/releases/download/"),
            page: format!("https://github.com/{repo}/releases/latest"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Release {
    pub version: String,
    pub notes: String,
    /// File name and address of every download.
    pub files: Vec<(String, String)>,
}

impl Release {
    /// Whether it has the file that `method` needs. The macOS one can be published later than the others.
    pub fn suits(&self, method: &Method) -> bool {
        method.file().is_none_or(|f| self.files.iter().any(|(name, _)| name == f))
    }
}

/// How this copy of RBeaver gets replaced.
#[derive(Debug, Clone, PartialEq)]
pub enum Method {
    /// Installed on Windows: run the new installer, which starts the new version.
    Installer,
    /// Swap the AppImage file.
    AppImage(PathBuf),
    /// Open the disk image; the user drags the app over the old one.
    DiskImage,
    /// Unpacked by hand or installed by a package manager: show the download page.
    Page,
}

impl Method {
    pub fn detect() -> Self {
        let exe = std::env::current_exe().unwrap_or_default();
        if cfg!(windows) && exe.with_file_name("unins000.exe").exists() {
            Method::Installer
        } else if let Some(p) = std::env::var_os("APPIMAGE").filter(|_| cfg!(target_os = "linux")) {
            Method::AppImage(p.into())
        } else if cfg!(target_os = "macos") && exe.to_string_lossy().contains(".app/Contents/MacOS/") {
            Method::DiskImage
        } else {
            Method::Page
        }
    }

    /// The release file this method needs (names from `packaging/`).
    fn file(&self) -> Option<&'static str> {
        match self {
            Method::Installer => Some("RBeaver-windows-x64-setup.exe"),
            Method::AppImage(_) => Some("RBeaver-linux-x64.AppImage"),
            Method::DiskImage => Some("RBeaver-macos-universal.dmg"),
            Method::Page => None,
        }
    }

    /// The caption of the button that starts the update.
    pub fn button(&self) -> &'static str {
        match self {
            Method::Installer | Method::AppImage(_) => "Update and restart",
            Method::DiskImage => "Download",
            Method::Page => "Open download page",
        }
    }
}

/// The update as the UI shows it.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    /// Bytes loaded and expected (0 = unknown).
    Downloading(u64, u64),
    Failed(String),
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .user_agent(format!("rbeaver/{VERSION}"))
        .build()
        .into()
}

/// (major, minor, patch, is a final release); a pre-release sorts before its final version.
fn parse_version(v: &str) -> Option<(u64, u64, u64, bool)> {
    let v = v.trim().trim_start_matches('v');
    let v = v.split('+').next()?;
    let (core, pre) = v.split_once('-').map_or((v, None), |(c, p)| (c, Some(p)));
    let mut n = core.split('.').map(|p| p.parse::<u64>().ok());
    let out = (n.next()??, n.next()??, n.next()??, pre.is_none());
    n.next().is_none().then_some(out)
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    matches!((parse_version(candidate), parse_version(current)), (Some(a), Some(b)) if a > b)
}

/// The newest published release, or `None` when there isn't any.
pub fn latest(src: &Source) -> Result<Option<Release>, String> {
    let mut res = match agent().get(&src.latest).header("Accept", "application/vnd.github+json").call() {
        Ok(r) => r,
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
        Err(ureq::Error::StatusCode(403 | 429)) => return Err("GitHub is busy; try again in an hour.".into()),
        Err(e) => return Err(e.to_string()),
    };
    let text = res.body_mut().with_config().limit(4 * 1024 * 1024).read_to_string().map_err(|e| e.to_string())?;
    parse_release(&text).map(Some)
}

fn parse_release(json: &str) -> Result<Release, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("unexpected answer from GitHub: {e}"))?;
    let s = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let version = s(&v, "tag_name").trim_start_matches('v').to_string();
    if parse_version(&version).is_none() {
        return Err("unexpected answer from GitHub: no version".into());
    }
    let files = v.get("assets").and_then(|a| a.as_array()).into_iter().flatten().map(|a| (s(a, "name"), s(a, "browser_download_url")));
    Ok(Release { version, notes: s(&v, "body"), files: files.collect() })
}

/// The checksum of `file` in the output of `sha256sum`.
fn checksum_of(sums: &str, file: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let (hash, name) = l.split_once(char::is_whitespace)?;
        (name.trim_start().trim_start_matches('*') == file && hash.len() == 64).then(|| hash.to_ascii_lowercase())
    })
}

/// Download `file` of `release` into `dir` and check it. Nothing is left behind unless it is complete and correct.
fn download(src: &Source, release: &Release, file: &str, dir: &Path, mut progress: impl FnMut(u64, u64)) -> Result<PathBuf, String> {
    let url = |name: &str| {
        let (_, u) = release.files.iter().find(|(n, _)| n == name).ok_or(format!("the release has no {name}"))?;
        if u.starts_with(&src.downloads) { Ok(u.clone()) } else { Err(format!("unexpected download address {u}")) }
    };
    let (file_url, sums_url) = (url(file)?, url(SUMS)?);
    let sums = agent().get(&sums_url).call().and_then(|mut r| r.body_mut().read_to_string()).map_err(|e| format!("{SUMS}: {e}"))?;
    let want = checksum_of(&sums, file).ok_or(format!("{SUMS} doesn't list {file}"))?;

    let mut res = agent().get(&file_url).call().map_err(|e| e.to_string())?;
    let total = res.body().content_length().unwrap_or(0);
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut tmp = Partial::create(dir.join(format!("{file}.part")))?;
    let mut reader = res.body_mut().with_config().limit(MAX_DOWNLOAD).reader();
    let (mut hash, mut got, mut buf) = (Sha256::new(), 0u64, vec![0u8; 64 * 1024]);
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        tmp.file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        got += n as u64;
        progress(got, total);
    }
    let have: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if have != want {
        return Err("the download is damaged (its checksum doesn't match); nothing was installed".into());
    }
    tmp.keep_as(dir.join(file))
}

/// A download in progress; deleted unless it is kept.
struct Partial {
    file: std::fs::File,
    path: PathBuf,
}

impl Partial {
    fn create(path: PathBuf) -> Result<Self, String> {
        let file = std::fs::File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self { file, path })
    }

    fn keep_as(self, target: PathBuf) -> Result<PathBuf, String> {
        self.file.sync_all().map_err(|e| e.to_string())?;
        // Windows can't rename over a file that exists
        let _ = std::fs::remove_file(&target);
        std::fs::rename(&self.path, &target).map_err(|e| format!("{}: {e}", target.display()))?;
        Ok(target)
    }
}

impl Drop for Partial {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path); // gone already when it was kept
    }
}

/// Look for a new release in the background.
pub fn check(src: Source, manual: bool, events: Sender<Event>, ctx: egui::Context) {
    background("update-check", move || {
        let _ = events.send(Event::UpdateChecked { manual, result: latest(&src) });
        ctx.request_repaint();
    });
}

/// Download the release in the background and get it ready to take over.
pub fn fetch(src: Source, release: Release, method: Method, dir: PathBuf, events: Sender<Event>, ctx: egui::Context) {
    background("update-download", move || {
        let mut shown = 0;
        let progress = |got: u64, total: u64| {
            // a few updates per megabyte are plenty
            if got - shown >= 256 * 1024 || got == total {
                shown = got;
                let _ = events.send(Event::UpdateProgress(got, total));
                ctx.request_repaint();
            }
        };
        let result = method
            .file()
            .ok_or_else(|| "this copy can't update itself".to_string())
            .and_then(|f| download(&src, &release, f, &dir, progress))
            .and_then(|file| hand_over(&method, &file));
        let _ = events.send(Event::UpdateReady(result));
        ctx.request_repaint();
    });
}

fn background(name: &str, job: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().name(name.into()).spawn(job) {
        log::error!("{name}: {e}");
    }
}

/// Start the new version (or its installer). Returns whether this one should close now.
fn hand_over(method: &Method, file: &Path) -> Result<bool, String> {
    let start = |c: &mut Command| c.spawn().map(|_| ()).map_err(|e| format!("can't start the update: {e}"));
    match method {
        Method::Installer => {
            start(Command::new(file).args(["/SILENT", "/NORESTART", "/CLOSEAPPLICATIONS", "/relaunch=yes"]))?;
            Ok(true)
        }
        Method::AppImage(current) => {
            swap(file, current)?;
            start(&mut Command::new(current))?;
            Ok(true)
        }
        Method::DiskImage => {
            start(Command::new("open").arg(file))?;
            Ok(false)
        }
        Method::Page => Ok(false),
    }
}

/// Put `new` in place of the program file `current`: copied beside it first, so that the switch itself is one rename.
fn swap(new: &Path, current: &Path) -> Result<(), String> {
    let mut name = current.file_name().unwrap_or_default().to_os_string();
    name.push(".new");
    let beside = current.with_file_name(name);
    let done = (|| {
        std::fs::copy(new, &beside)?;
        std::fs::set_permissions(&beside, std::fs::metadata(current)?.permissions())?;
        std::fs::rename(&beside, current)
    })();
    done.map_err(|e| {
        let _ = std::fs::remove_file(&beside);
        format!("can't replace {}: {e}", current.display())
    })
}

/// Show `url` in the user's browser.
pub fn open_page(ctx: &egui::Context, url: &str) {
    ctx.open_url(egui::OpenUrl::new_tab(url));
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::net::TcpListener;

    /// Serves fixed answers over plain HTTP: path → (status, body). Runs until the test process ends.
    pub(crate) fn serve(routes: impl Fn(&str, &str) -> (u16, Vec<u8>) + Send + 'static) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let own = base.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut s = stream.unwrap();
                let (mut head, mut b) = (Vec::new(), [0u8; 1]);
                while !head.ends_with(b"\r\n\r\n") && s.read(&mut b).unwrap_or(0) == 1 {
                    head.push(b[0]);
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                let (code, body) = routes(&own, head.split(' ').nth(1).unwrap_or(""));
                let _ = write!(s, "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = s.write_all(&body);
            }
        });
        base
    }

    pub(crate) fn source(base: &str) -> Source {
        Source { latest: format!("{base}/latest"), downloads: format!("{base}/dl/"), page: format!("{base}/page") }
    }

    fn release_json(base: &str, version: &str) -> Vec<u8> {
        let file = |n: &str| format!(r#"{{"name":"{n}","browser_download_url":"{base}/dl/{n}"}}"#);
        format!(r#"{{"tag_name":"v{version}","body":"New things","assets":[{},{}]}}"#, file("app.bin"), file(SUMS)).into_bytes()
    }

    fn sums(body: &[u8]) -> Vec<u8> {
        let h: String = Sha256::digest(body).iter().map(|b| format!("{b:02x}")).collect();
        format!("{h}  app.bin\n").into_bytes()
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rbeaver-update-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn compares_versions() {
        for (a, b) in [("0.2.0", "0.1.9"), ("v0.10.0", "0.9.0"), ("1.0.0", "1.0.0-beta.1"), ("0.1.1-rc.1", "0.1.0")] {
            assert!(is_newer(a, b), "{a} > {b}");
            assert!(!is_newer(b, a), "{b} < {a}");
        }
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("nightly", "0.1.0"));
        assert!(!is_newer("1.2", "0.1.0"));
    }

    #[test]
    fn finds_downloads_and_checks_a_release() {
        let body = vec![7u8; 300_000];
        let served = body.clone();
        let base = serve(move |base, path| match path {
            "/latest" => (200, release_json(base, "9.1.0")),
            "/dl/app.bin" => (200, served.clone()),
            "/dl/SHA256SUMS.txt" => (200, sums(&served)),
            _ => (404, Vec::new()),
        });
        let src = source(&base);
        let r = latest(&src).unwrap().unwrap();
        assert_eq!((r.version.as_str(), r.notes.as_str(), r.files.len()), ("9.1.0", "New things", 2));
        let d = dir("ok");
        let mut last = (0, 0);
        let file = download(&src, &r, "app.bin", &d, |a, b| last = (a, b)).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), body);
        assert_eq!(last, (300_000, 300_000));
        assert!(download(&src, &r, "other.bin", &d, |_, _| {}).unwrap_err().contains("has no other.bin"));
        // a file from anywhere else is refused
        let elsewhere = Source { downloads: "https://github.com/x/".into(), ..src };
        assert!(download(&elsewhere, &r, "app.bin", &d, |_, _| {}).unwrap_err().contains("unexpected download address"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_damaged_download_is_thrown_away() {
        let base = serve(|base, path| match path {
            "/latest" => (200, release_json(base, "9.1.0")),
            "/dl/app.bin" => (200, b"tampered".to_vec()),
            "/dl/SHA256SUMS.txt" => (200, sums(b"original")),
            _ => (404, Vec::new()),
        });
        let src = source(&base);
        let d = dir("bad");
        let r = latest(&src).unwrap().unwrap();
        assert!(download(&src, &r, "app.bin", &d, |_, _| {}).unwrap_err().contains("checksum"));
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0, "nothing is left behind");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn no_release_yet_is_not_an_error() {
        let src = source(&serve(|_, _| (404, Vec::new())));
        assert_eq!(latest(&src), Ok(None));
        let src = source(&serve(|_, _| (200, b"<html>".to_vec())));
        assert!(latest(&src).unwrap_err().contains("unexpected answer"));
    }

    #[test]
    fn swaps_the_program_file() {
        let d = dir("swap");
        std::fs::write(d.join("new"), "2").unwrap();
        std::fs::write(d.join("RBeaver.AppImage"), "1").unwrap();
        swap(&d.join("new"), &d.join("RBeaver.AppImage")).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("RBeaver.AppImage")).unwrap(), "2");
        assert!(swap(&d.join("new"), &d.join("missing")).is_err());
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_release_without_the_file_for_this_system_is_not_offered() {
        let release = Release { files: vec![("RBeaver-windows-x64-setup.exe".into(), String::new())], ..Default::default() };
        assert!(release.suits(&Method::Installer));
        assert!(!release.suits(&Method::DiskImage));
        assert!(release.suits(&Method::Page), "the download page always works");
    }
}
