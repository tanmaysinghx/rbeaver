//! Git for the Scripts folder: commit, compare, look back. Uses the `git` program of this computer, so the user's name,
//! signing and hooks work as always. Nothing is ever pushed or fetched.

use std::path::{Path, PathBuf};
use std::process::Command;

use egui::{Align, Layout, RichText, ScrollArea, Vec2};
use rbeaver_ui::fonts;
use rbeaver_ui::theme::Tokens;

use crate::dialogs::{hairline, header, modal_frame};
use crate::state::{Action, AppState};

/// Longest part of a diff that is shown.
const MAX_DIFF: usize = 200_000;
const MAX_COMMITS: &str = "200";

/// The folder's repository.
pub struct Repo(PathBuf);

#[derive(Debug, Clone, PartialEq)]
pub struct Commit {
    pub id: String,
    pub author: String,
    pub date: String,
    pub subject: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Changed {
    /// Git's letter: `M`odified, `A`dded or `?` (new), `D`eleted.
    pub kind: char,
    pub file: String,
}

impl Repo {
    pub fn at(dir: &Path) -> Self {
        Self(dir.to_path_buf())
    }

    /// Whether the folder is a repository itself; one further up isn't meant for the scripts.
    pub fn exists(&self) -> bool {
        self.0.join(".git").exists()
    }

    fn git(&self, args: &[&str]) -> Result<String, String> {
        let mut c = Command::new("git");
        // names as they are, and no colours, pagers or questions
        c.current_dir(&self.0).args(["--no-pager", "-c", "core.quotepath=off", "-c", "color.ui=false"]).args(args);
        c.env("GIT_TERMINAL_PROMPT", "0").env("GIT_EDITOR", "true").stdin(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let out = c.output().map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => "Git isn't installed. Get it from git-scm.com, then start RBeaver again.".to_string(),
            _ => e.to_string(),
        })?;
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
        let text = [out.stderr, out.stdout].map(|b| String::from_utf8_lossy(&b).trim().to_string());
        Err(text.into_iter().find(|t| !t.is_empty()).unwrap_or_else(|| "git failed".into()))
    }

    pub fn create(&self) -> Result<(), String> {
        std::fs::create_dir_all(&self.0).map_err(|e| e.to_string())?;
        self.git(&["init", "--quiet"]).map(|_| ())
    }

    fn has_commits(&self) -> bool {
        self.git(&["rev-parse", "--verify", "--quiet", "HEAD"]).is_ok()
    }

    /// Scripts that differ from the last commit.
    pub fn changed(&self) -> Result<Vec<Changed>, String> {
        // without renames every entry is one file
        let out = self.git(&["status", "--porcelain=v1", "-z", "--no-renames", "--untracked-files=all", "--", "*.sql"])?;
        let entry = |e: &str| {
            let (flags, file) = e.split_at_checked(3)?;
            let kind = flags.trim().chars().next()?;
            Some(Changed { kind, file: file.to_string() })
        };
        Ok(out.split('\0').filter_map(entry).collect())
    }

    /// What changed in `file` since the last commit.
    pub fn diff(&self, c: &Changed) -> Result<String, String> {
        if c.kind == '?' || !self.has_commits() {
            let text = std::fs::read_to_string(self.0.join(&c.file)).map_err(|e| e.to_string())?;
            return Ok(text.lines().map(|l| format!("+{l}\n")).collect());
        }
        self.git(&["diff", "--no-ext-diff", "HEAD", "--", &c.file])
    }

    pub fn commit(&self, files: &[String], message: &str) -> Result<(), String> {
        let files: Vec<&str> = files.iter().map(String::as_str).collect();
        // `add` also records deletions; `--only` leaves out whatever else is staged
        self.git(&[&["add", "--all", "--"][..], &files].concat())?;
        self.git(&[&["commit", "--quiet", "--only", "-m", message, "--"][..], &files].concat()).map(|_| ())
    }

    /// The newest commits, of one file or of the folder.
    pub fn history(&self, file: Option<&str>) -> Result<Vec<Commit>, String> {
        if !self.has_commits() {
            return Ok(Vec::new());
        }
        let mut args = vec!["log", "-n", MAX_COMMITS, "--date=format-local:%Y-%m-%d %H:%M", "--format=%H%x1f%an%x1f%ad%x1f%s", "--"];
        args.extend(file);
        let line = |l: &str| {
            let mut p = l.split('\x1f').map(String::from);
            Some(Commit { id: p.next()?, author: p.next()?, date: p.next()?, subject: p.next()? })
        };
        Ok(self.git(&args)?.lines().filter_map(line).collect())
    }

    /// What a commit changed.
    pub fn show(&self, id: &str, file: Option<&str>) -> Result<String, String> {
        let mut args = vec!["show", "--no-ext-diff", "--format=", id, "--"];
        args.extend(file);
        self.git(&args)
    }

    /// `file` as it was in a commit.
    pub fn version(&self, id: &str, file: &str) -> Result<String, String> {
        self.git(&["show", &format!("{id}:{file}")])
    }
}

/// "Commit…" and "Show in History" of the Files view.
pub struct GitForm {
    repo: Repo,
    history: bool,
    /// History of one script only.
    file: Option<String>,
    changed: Vec<(bool, Changed)>,
    commits: Vec<Commit>,
    selected: usize,
    text: String,
    pub message: String,
    pub error: Option<String>,
}

impl GitForm {
    pub fn new(dir: &Path, history: bool, file: Option<String>) -> Self {
        let mut f = Self {
            repo: Repo::at(dir),
            history,
            file,
            changed: Vec::new(),
            commits: Vec::new(),
            selected: 0,
            text: String::new(),
            message: String::new(),
            error: None,
        };
        f.load();
        f
    }

    fn load(&mut self) {
        self.error = None;
        if !self.repo.exists() {
            return;
        }
        let done = if self.history {
            self.repo.history(self.file.as_deref()).map(|c| self.commits = c)
        } else {
            self.repo.changed().map(|c| self.changed = c.into_iter().map(|c| (true, c)).collect())
        };
        self.error = done.err();
        self.select(0);
    }

    fn select(&mut self, i: usize) {
        self.selected = i;
        let text = if self.history {
            self.commits.get(i).map(|c| self.repo.show(&c.id, self.file.as_deref()))
        } else {
            self.changed.get(i).map(|c| self.repo.diff(&c.1))
        };
        self.text = text.unwrap_or(Ok(String::new())).unwrap_or_else(|e| e);
        if self.text.len() > MAX_DIFF {
            let cut = (0..=MAX_DIFF).rev().find(|i| self.text.is_char_boundary(*i)).unwrap_or(0);
            self.text.truncate(cut);
            self.text.push_str("\n… (cut)");
        }
    }
}

fn diff_view(ui: &mut egui::Ui, text: &str, size: Vec2, t: &Tokens) {
    egui::Frame::new().fill(t.editor_bg).stroke(egui::Stroke::new(1.0, t.border)).inner_margin(6).show(ui, |ui| {
        ui.set_min_size(size - Vec2::splat(12.0));
        ui.set_max_size(size - Vec2::splat(12.0));
        let lines: Vec<&str> = text.lines().collect();
        let font = fonts::mono(12.0);
        let height = ui.fonts_mut(|f| f.row_height(&font));
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::both().id_salt("git-diff").auto_shrink([false, false]).show_rows(ui, height, lines.len(), |ui, rows| {
            for l in &lines[rows] {
                let color = match l.as_bytes().first() {
                    _ if l.starts_with("+++") || l.starts_with("---") || l.starts_with("diff ") => t.text_muted,
                    Some(b'+') => t.success,
                    Some(b'-') => t.danger,
                    Some(b'@') => t.accent,
                    _ => t.text,
                };
                ui.add(egui::Label::new(RichText::new(*l).font(font.clone()).color(color)).extend());
            }
        });
    });
}

/// Returns whether the dialog stays open.
pub fn show(ctx: &egui::Context, s: &mut AppState, f: &mut GitForm, t: &Tokens) -> bool {
    let mut keep = true;
    let resp = egui::Modal::new(egui::Id::new("git")).frame(modal_frame(ctx, t)).show(ctx, |ui| {
        ui.set_width(820.0);
        let what = f.file.clone().unwrap_or_else(|| "Scripts".into());
        if header(ui, t, if f.history { "History" } else { "Commit changes" }, &what) {
            keep = false;
        }
        ui.add_space(12.0);
        if !f.repo.exists() {
            ui.label("The Scripts folder isn't under version control yet.");
            ui.add_space(8.0);
            if ui.add(egui::Button::new("Create Git repository").min_size(Vec2::new(150.0, 28.0))).clicked() {
                match f.repo.create() {
                    Ok(()) => f.load(),
                    Err(e) => f.error = Some(e),
                }
            }
        } else {
            let mut pick = None;
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(Vec2::new(270.0, 320.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_min_size(Vec2::new(270.0, 320.0));
                    ScrollArea::vertical().id_salt("git-list").auto_shrink([false, false]).show(ui, |ui| {
                        if f.history {
                            for (i, c) in f.commits.iter().enumerate() {
                                let r = ui.add(egui::Button::selectable(i == f.selected, c.subject.as_str()).truncate());
                                let r = r.on_hover_text(format!("{} · {} · {}", &c.id[..c.id.len().min(8)], c.author, c.date));
                                if r.clicked() {
                                    pick = Some(i);
                                }
                                ui.label(RichText::new(format!("{} · {}", c.date, c.author)).size(11.0).color(t.text_muted));
                            }
                        }
                        for (i, (on, c)) in f.changed.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                ui.checkbox(on, "");
                                let kind = match c.kind {
                                    'A' | '?' => "new",
                                    'D' => "deleted",
                                    _ => "changed",
                                };
                                if ui.selectable_label(i == f.selected, &c.file).clicked() {
                                    pick = Some(i);
                                }
                                ui.label(RichText::new(kind).size(11.0).color(t.text_muted));
                            });
                        }
                        if f.changed.is_empty() && f.commits.is_empty() && f.error.is_none() {
                            ui.label(RichText::new(if f.history { "No commits yet." } else { "Nothing has changed." }).color(t.text_muted));
                        }
                    });
                });
                let size = Vec2::new(ui.available_width(), 320.0);
                // its lines go below each other, not side by side like this row
                ui.vertical(|ui| diff_view(ui, &f.text, size, t));
            });
            if let Some(i) = pick {
                f.select(i);
            }
            if !f.history {
                ui.add_space(8.0);
                ui.label(RichText::new("Commit message").size(11.5).color(t.text_secondary));
                ui.add(egui::TextEdit::multiline(&mut f.message).desired_rows(3).desired_width(f32::INFINITY));
            }
        }
        if let Some(e) = &f.error {
            ui.add_space(6.0);
            ui.label(RichText::new(e.as_str()).color(t.danger));
        }
        ui.add_space(12.0);
        hairline(ui, t.border);
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let main = |text: &str| {
                    egui::Button::new(RichText::new(text).color(t.on_accent).font(fonts::semibold(12.5)))
                        .fill(t.accent)
                        .stroke(egui::Stroke::NONE)
                        .min_size(Vec2::new(80.0, 28.0))
                };
                if f.repo.exists() && f.history {
                    if let (Some(file), Some(c)) = (f.file.clone(), f.commits.get(f.selected))
                        && ui.add(main("Open this version")).clicked()
                    {
                        match f.repo.version(&c.id, &file) {
                            Ok(sql) => {
                                let title = format!("{} ({})", file.trim_end_matches(".sql"), &c.id[..c.id.len().min(8)]);
                                s.actions.push(Action::OpenEditor { conn: None, title, sql, run: false });
                                keep = false;
                            }
                            Err(e) => f.error = Some(e),
                        }
                    }
                } else if f.repo.exists() {
                    let files: Vec<String> = f.changed.iter().filter(|c| c.0).map(|c| c.1.file.clone()).collect();
                    let ready = !files.is_empty() && !f.message.trim().is_empty();
                    if ui.add_enabled(ready, main("Commit")).clicked() {
                        match f.repo.commit(&files, f.message.trim()) {
                            Ok(()) => {
                                let n = files.len();
                                s.toast = Some((format!("Committed {n} script{}", if n == 1 { "" } else { "s" }), true));
                                keep = false;
                            }
                            Err(e) => f.error = Some(e),
                        }
                    }
                }
                if ui.add(egui::Button::new(if f.history { "Close" } else { "Cancel" }).min_size(Vec2::new(76.0, 28.0))).clicked() {
                    keep = false;
                }
            });
        });
    });
    keep && !resp.should_close()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A repository with a name to commit under, whatever this computer is set up with.
    pub fn repo(dir: &Path) -> Repo {
        let r = Repo::at(dir);
        r.create().unwrap();
        for (k, v) in [("user.name", "Test"), ("user.email", "test@example.com"), ("commit.gpgsign", "false"), ("core.autocrlf", "false")] {
            r.git(&["config", k, v]).unwrap();
        }
        r
    }

    #[test]
    fn commits_and_looks_back() {
        let dir = std::env::temp_dir().join(format!("rbeaver-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let r = repo(&dir);
        assert_eq!(r.history(None), Ok(vec![]));
        std::fs::write(dir.join("Größe 1.sql"), "select 1;\n").unwrap();
        std::fs::write(dir.join("b.sql"), "select 2;\n").unwrap();
        std::fs::write(dir.join(".connections.toml"), "x = 1\n").unwrap();
        let changed = r.changed().unwrap();
        assert_eq!(changed.iter().map(|c| c.file.as_str()).collect::<Vec<_>>(), ["Größe 1.sql", "b.sql"]);
        assert_eq!(r.diff(&changed[0]).unwrap(), "+select 1;\n");
        r.commit(&["Größe 1.sql".into()], "first -- one").unwrap();
        assert_eq!(r.changed().unwrap(), [Changed { kind: '?', file: "b.sql".into() }], "only the chosen script");

        std::fs::write(dir.join("Größe 1.sql"), "select 3;\n").unwrap();
        let c = r.changed().unwrap().into_iter().find(|c| c.kind == 'M').unwrap();
        assert!(r.diff(&c).unwrap().contains("-select 1;\n+select 3;"));
        r.commit(&["Größe 1.sql".into()], "second").unwrap();
        std::fs::remove_file(dir.join("Größe 1.sql")).unwrap();
        r.commit(&["Größe 1.sql".into()], "gone").unwrap();

        let h = r.history(Some("Größe 1.sql")).unwrap();
        assert_eq!(h.iter().map(|c| c.subject.as_str()).collect::<Vec<_>>(), ["gone", "second", "first -- one"]);
        assert_eq!(r.version(&h[2].id, "Größe 1.sql").unwrap(), "select 1;\n");
        assert!(r.show(&h[1].id, None).unwrap().contains("+select 3;"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
