//! `rbeaver-cli`: run queries and export results from a terminal or a script, with the connections saved in RBeaver.
//! A program of its own because the main one is a window program: on Windows a terminal wouldn't wait for it or show
//! what it prints.

use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};

use rbeaver_core::config::{self, Paths};
use rbeaver_core::driver::{ObjectKind, ObjectNode};
use rbeaver_core::export::{Format, render};
use rbeaver_core::sql::split_statements_for;
use rbeaver_core::{ConnectionConfig, DriverError, QueryResult, Value, guard, mask};

#[allow(dead_code)] // the command line only reads passwords
mod secrets;
use secrets::SecretStore;

const HELP: &str = "\
Run queries with the connections saved in RBeaver

Usage:
  rbeaver-cli list                              saved connections
  rbeaver-cli tables <CONNECTION>               tables and views of a connection
  rbeaver-cli query <CONNECTION> [SQL] [OPTIONS]
                                                run SQL; without SQL or --file it is read from standard input

Options of query:
  -f, --file <FILE>      read the SQL from FILE
  -o, --output <FILE>    write the result to FILE; its extension sets the format
      --format <FORMAT>  table (default), csv, tsv, json, markdown or sql
      --table <NAME>     table named in the INSERT statements of --format sql
      --limit <ROWS>     fetch at most ROWS rows of each result (default: all)
      --force            run DELETE and UPDATE without WHERE, TRUNCATE and DROP
      --show-sensitive   don't hide passwords, email addresses and card numbers

Options:
      --portable <DIR>   use the connections in DIR instead of your own
  -V, --version          print the version
  -h, --help             print this help

Passwords come from the system keychain, or from the environment variable RBEAVER_PASSWORD if it is set.
Exit status: 0 done, 1 something failed, 2 wrong usage.";

enum Fail {
    Usage(String),
    Run(String),
}

impl From<DriverError> for Fail {
    fn from(e: DriverError) -> Self {
        match e {
            DriverError::SshQuestion(q) => Fail::Run(format!("{q}\nThe command line can't answer it; connect in RBeaver instead.")),
            DriverError::HostKey(k) => Fail::Run(format!("{k}\nConnect once in RBeaver to check and accept the key.")),
            e => Fail::Run(e.to_string()),
        }
    }
}

/// How results are written: aligned columns for people, or one of the export formats.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Style {
    Table,
    Export(Format),
}

impl Style {
    fn parse(name: &str) -> Option<Self> {
        if name.eq_ignore_ascii_case("table") {
            return Some(Style::Table);
        }
        let name = if name.eq_ignore_ascii_case("markdown") { "md" } else { name };
        Format::ALL.into_iter().find(|f| f.extension().eq_ignore_ascii_case(name)).map(Style::Export)
    }
}

#[derive(Default)]
struct Options {
    words: Vec<String>,
    portable: Option<PathBuf>,
    file: Option<PathBuf>,
    output: Option<PathBuf>,
    style: Option<Style>,
    table: Option<String>,
    limit: Option<usize>,
    force: bool,
    show_sensitive: bool,
}

fn parse(args: &[String]) -> Result<Options, Fail> {
    let mut o = Options::default();
    let mut args = args.iter();
    let mut only_words = false;
    while let Some(arg) = args.next() {
        // `--limit=5` is `--limit 5`
        let (name, mut inline) = match arg.split_once('=') {
            Some((n, v)) if arg.starts_with("--") => (n, Some(v.to_string())),
            _ => (arg.as_str(), None),
        };
        let mut value = || inline.take().or_else(|| args.next().cloned()).ok_or_else(|| Fail::Usage(format!("{name} needs a value")));
        match name {
            _ if only_words || !name.starts_with('-') || name == "-" => o.words.push(arg.clone()),
            "--" => only_words = true,
            "--portable" => o.portable = Some(value()?.into()),
            "-f" | "--file" => o.file = Some(value()?.into()),
            "-o" | "--output" => o.output = Some(value()?.into()),
            "--table" => o.table = Some(value()?),
            "--format" => {
                let v = value()?;
                o.style = Some(Style::parse(&v).ok_or_else(|| Fail::Usage(format!("unknown format '{v}'")))?);
            }
            "--limit" => {
                let v = value()?;
                let rows = v.parse().ok().filter(|n| *n > 0);
                o.limit = Some(rows.ok_or_else(|| Fail::Usage(format!("--limit needs a number of rows, not '{v}'")))?);
            }
            "--force" => o.force = true,
            "--show-sensitive" => o.show_sensitive = true,
            _ => return Err(Fail::Usage(format!("unknown option {name}"))),
        }
        if inline.is_some() {
            return Err(Fail::Usage(format!("{name} takes no value")));
        }
    }
    Ok(o)
}

/// Finds a connection by its name or id; a name may be typed in any case if that is unambiguous.
fn find<'a>(all: &'a [ConnectionConfig], name: &str) -> Result<&'a ConnectionConfig, Fail> {
    let by = |f: &dyn Fn(&ConnectionConfig) -> bool| all.iter().filter(|c| f(c)).collect::<Vec<_>>();
    let mut hits = by(&|c| c.id == name);
    if hits.is_empty() {
        hits = by(&|c| c.name == name);
    }
    if hits.is_empty() {
        hits = by(&|c| c.name.to_lowercase() == name.to_lowercase());
    }
    match hits[..] {
        [c] => Ok(c),
        [] => Err(Fail::Run(format!("there is no connection '{name}'; `rbeaver-cli list` shows them"))),
        _ => Err(Fail::Run(format!("several connections are called '{name}'; use the id shown by `rbeaver-cli list`"))),
    }
}

/// Aligned columns. Line breaks and other control characters are written as escapes: they would break the columns, and
/// a value must not be able to send commands to the terminal.
fn columns(head: &[String], rows: &[Vec<String>], right: &[bool]) -> String {
    let clean =
        |s: &String| s.chars().flat_map(|c| if c.is_control() { c.escape_default().collect() } else { vec![c] }).collect::<String>();
    let head: Vec<String> = head.iter().map(clean).collect();
    let rows: Vec<Vec<String>> = rows.iter().map(|r| r.iter().map(clean).collect()).collect();
    let mut width: Vec<usize> = head.iter().map(|h| h.chars().count()).collect();
    for r in &rows {
        for (w, v) in width.iter_mut().zip(r) {
            *w = (*w).max(v.chars().count());
        }
    }
    let line = |cells: &[String]| {
        let cells = cells.iter().enumerate().map(|(i, v)| {
            let w = width[i];
            if right.get(i).copied().unwrap_or(false) { format!("{v:>w$}") } else { format!("{v:<w$}") }
        });
        cells.collect::<Vec<_>>().join("  ").trim_end().to_string() + "\n"
    };
    let mut out = line(&head) + &line(&width.iter().map(|w| "-".repeat(*w)).collect::<Vec<_>>());
    out.extend(rows.iter().map(|r| line(r)));
    out
}

fn as_table(r: &QueryResult) -> String {
    let head: Vec<String> = r.columns.iter().map(|c| c.name.clone()).collect();
    let text = |v: &Value| if v.is_null() { "NULL".to_string() } else { v.to_string() };
    let rows: Vec<Vec<String>> = (0..r.rows.len()).map(|i| r.shown_row(i).map(|v| text(&v)).collect()).collect();
    let right: Vec<bool> = (0..head.len())
        .map(|c| !r.is_masked(c) && r.rows.iter().map(|row| &row[c]).find(|v| !v.is_null()).is_some_and(Value::is_numeric))
        .collect();
    columns(&head, &rows, &right)
}

fn tables(nodes: &[ObjectNode], schema: Option<&str>, out: &mut Vec<Vec<String>>) {
    for n in nodes {
        match n.kind {
            ObjectKind::Table | ObjectKind::View => {
                let kind = if n.kind == ObjectKind::Table { "table" } else { "view" };
                out.push(vec![schema.unwrap_or_default().into(), n.name.clone(), kind.into()]);
            }
            ObjectKind::Schema | ObjectKind::Database => tables(n.children.as_deref().unwrap_or_default(), Some(&n.name), out),
            ObjectKind::Folder => tables(n.children.as_deref().unwrap_or_default(), schema, out),
            _ => {}
        }
    }
}

/// `input` is standard input, `None` when that is a keyboard. Results go to `out`, notes about them to `notes`.
fn run(args: &[String], input: Option<&mut dyn Read>, out: &mut dyn Write, notes: &mut dyn Write) -> Result<(), Fail> {
    let o = parse(args)?;
    let (command, words) = o.words.split_first().ok_or_else(|| Fail::Usage("say what to do".into()))?;
    let paths = match &o.portable {
        Some(dir) => Paths::rooted(dir),
        None => Paths::platform().map_err(|e| Fail::Run(e.to_string()))?,
    };
    let mut connections = config::load_connections(&paths).map_err(|e| Fail::Run(e.to_string()))?;
    let team = config::load_settings(&paths).map(|s| s.team_file).unwrap_or_default();
    if !team.trim().is_empty() {
        match config::load_team(Path::new(team.trim())) {
            Ok(team) => {
                for c in team {
                    if !connections.iter().any(|o| o.id == c.id) {
                        connections.push(c);
                    }
                }
            }
            Err(e) => writeln!(notes, "The team's connections are missing: {e}").map_err(|e| Fail::Run(e.to_string()))?,
        }
    }
    let io = |e: std::io::Error| Fail::Run(e.to_string());
    let connect = |name: &str| -> Result<_, Fail> {
        let mut cfg = find(&connections, name)?.clone();
        if !cfg.engine.is_file_based() {
            // the keychain belongs to the user's own connections; a portable folder has none
            let saved = |key: &str| if o.portable.is_some() { None } else { secrets::Keychain.get(key) };
            cfg.password = std::env::var("RBEAVER_PASSWORD").ok().or_else(|| saved(&cfg.id)).unwrap_or_default();
            if cfg.ssh.enabled {
                for (key, server) in secrets::ssh_secrets(&mut cfg) {
                    *server.password = saved(&key).unwrap_or_default();
                }
            }
        }
        Ok((rbeaver_drivers::connect(&cfg)?, cfg))
    };
    match (command.as_str(), words) {
        ("list", []) => {
            let head = ["Name", "Driver", "Type", "Address", "Id"].map(String::from);
            let row =
                |c: &ConnectionConfig| vec![c.name.clone(), c.engine.label().into(), c.conn_type.label().into(), c.summary(), c.id.clone()];
            out.write_all(columns(&head, &connections.iter().map(row).collect::<Vec<_>>(), &[]).as_bytes()).map_err(io)
        }
        ("tables", [name]) => {
            let mut rows = Vec::new();
            tables(&connect(name)?.0.list_objects()?, None, &mut rows);
            let head = ["Schema", "Name", "Type"].map(String::from);
            out.write_all(columns(&head, &rows, &[]).as_bytes()).map_err(io)
        }
        ("query", [name, sql @ ..]) if sql.len() < 2 => {
            let sql = match (sql.first(), &o.file, input) {
                (Some(_), Some(_), _) => return Err(Fail::Usage("give either SQL or --file, not both".into())),
                (Some(sql), None, _) if sql != "-" => sql.clone(),
                (_, Some(f), _) => std::fs::read_to_string(f).map_err(|e| Fail::Run(format!("{}: {e}", f.display())))?,
                (_, None, Some(input)) => std::io::read_to_string(input).map_err(io)?,
                (_, None, None) => return Err(Fail::Usage("no SQL given".into())),
            };
            query(&o, &connections, name, &sql, &paths, &connect, out, notes)
        }
        ("list" | "tables" | "query", _) => Err(Fail::Usage(format!("wrong number of arguments for {command}"))),
        _ => Err(Fail::Usage(format!("unknown command '{command}'"))),
    }
}

type Connection = (Box<dyn rbeaver_core::Driver>, ConnectionConfig);

#[allow(clippy::too_many_arguments)]
fn query(
    o: &Options,
    connections: &[ConnectionConfig],
    name: &str,
    sql: &str,
    paths: &Paths,
    connect: &dyn Fn(&str) -> Result<Connection, Fail>,
    out: &mut dyn Write,
    notes: &mut dyn Write,
) -> Result<(), Fail> {
    let extension = o.output.as_deref().and_then(Path::extension).map(|e| e.to_string_lossy().into_owned());
    let style = match (o.style, extension) {
        (Some(s), _) => s,
        (None, Some(e)) if e.eq_ignore_ascii_case("txt") => Style::Table,
        (None, Some(e)) => Style::parse(&e).ok_or_else(|| Fail::Usage(format!("no format is known for .{e} files; add --format")))?,
        (None, None) => Style::Table,
    };
    if style == Style::Export(Format::SqlInsert) && o.table.is_none() {
        return Err(Fail::Usage("INSERT statements need a table name: add --table".into()));
    }
    let engine = find(connections, name)?.engine;
    let statements = split_statements_for(sql, engine);
    if statements.is_empty() {
        return Err(Fail::Usage("no SQL given".into()));
    }
    // checked for the whole script first, so that it doesn't stop halfway
    let dangers = guard::dangers(sql, engine);
    if !o.force && !dangers.is_empty() {
        let list: Vec<String> = dangers.iter().map(|d| d.describe()).collect();
        return Err(Fail::Run(format!("{}\nNothing was run. Add --force if you mean it.", list.join("\n"))));
    }
    let settings = config::load_settings(paths).map_err(|e| Fail::Run(e.to_string()))?;
    let (mut driver, cfg) = connect(name)?;
    let hide = !o.show_sensitive && settings.mask_sensitive.applies_to(cfg.conn_type);

    let io = |e: std::io::Error| Fail::Run(e.to_string());
    let count = statements.len();
    let mut file = String::new();
    let mut results = 0;
    for (i, range) in statements.into_iter().enumerate() {
        let failed = |e: DriverError| match Fail::from(e) {
            Fail::Run(m) if count > 1 => Fail::Run(format!("statement {} of {count}: {m}", i + 1)),
            f => f,
        };
        let mut r = driver.execute(&sql[range], o.limit.unwrap_or(usize::MAX)).map_err(failed)?;
        if r.is_query() {
            if hide {
                r.masked = mask::sensitive_columns(&r);
            }
            let rows: Vec<usize> = (0..r.rows.len()).collect();
            let text = match style {
                Style::Table => as_table(&r),
                Style::Export(f) => render(&r, &rows, f, o.table.as_deref().unwrap_or_default(), engine),
            };
            let gap = if results > 0 { "\n" } else { "" };
            results += 1;
            match o.output {
                Some(_) => file.extend([gap, &text]),
                None => write!(out, "{gap}{text}").and_then(|()| out.flush()).map_err(io)?,
            }
            let hidden: Vec<&str> = r.columns.iter().enumerate().filter(|(c, _)| r.is_masked(*c)).map(|(_, c)| c.name.as_str()).collect();
            if !hidden.is_empty() {
                writeln!(notes, "Hidden: {} (--show-sensitive shows them)", hidden.join(", ")).map_err(io)?;
            }
        }
        writeln!(notes, "{}", r.summary()).map_err(io)?;
    }
    // only now, so that a failed query leaves an existing file as it was
    if let Some(path) = &o.output {
        if results == 0 {
            return Err(Fail::Run(format!("the SQL returned no rows to save; {} was not written", path.display())));
        }
        std::fs::write(path, file).map_err(|e| Fail::Run(format!("{}: {e}", path.display())))?;
    }
    Ok(())
}

fn main() -> std::process::ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("error")).init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("-V" | "--version") => {
            println!("rbeaver-cli {}", env!("CARGO_PKG_VERSION"));
            return 0.into();
        }
        Some("-h" | "--help" | "help") => {
            println!("{HELP}");
            return 0.into();
        }
        _ => {}
    }
    let mut stdin = std::io::stdin();
    let input = if stdin.is_terminal() { None } else { Some(&mut stdin as &mut dyn Read) };
    match run(&args, input, &mut std::io::stdout(), &mut std::io::stderr()) {
        Ok(()) => 0.into(),
        Err(Fail::Run(m)) => {
            eprintln!("rbeaver-cli: {m}");
            1.into()
        }
        Err(Fail::Usage(m)) => {
            eprintln!("rbeaver-cli: {m}\nTry 'rbeaver-cli --help'.");
            2.into()
        }
    }
}

#[cfg(test)]
mod cli_tests {
    use super::*;
    use rbeaver_core::Engine;
    use rbeaver_core::connection::ConnectionType;

    /// A portable folder with one SQLite connection, "Shop" (production).
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rbeaver-cli-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut c = ConnectionConfig::new("Shop", Engine::Sqlite);
        c.path = dir.join("shop.db").to_string_lossy().into_owned();
        c.conn_type = ConnectionType::Prod;
        config::save_connections(&Paths::rooted(&dir), &[c]).unwrap();
        let made = go(
            &dir,
            &["query", "shop", "create table users(id integer, email text); insert into users values (1,'a@b.c'),(12,null)"],
            None,
        );
        assert_eq!(made.0, Ok(()), "{}", made.2);
        dir
    }

    /// Exit status, output and notes.
    fn go(dir: &Path, args: &[&str], input: Option<&str>) -> (Result<(), String>, String, String) {
        let mut args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        args.extend(["--portable".into(), dir.to_string_lossy().into_owned()]);
        let (mut out, mut notes) = (Vec::new(), Vec::new());
        let mut input = input.map(str::as_bytes);
        let done = run(&args, input.as_mut().map(|i| i as &mut dyn Read), &mut out, &mut notes);
        let done = done.map_err(|e| match e {
            Fail::Usage(m) => format!("usage: {m}"),
            Fail::Run(m) => m,
        });
        (done, String::from_utf8(out).unwrap(), String::from_utf8(notes).unwrap())
    }

    #[test]
    fn lists_and_queries() {
        let d = folder("query");
        assert!(go(&d, &["list"], None).1.contains("Shop"));
        assert!(go(&d, &["tables", "Shop"], None).1.contains("users"));
        assert_eq!(go(&d, &["query", "Shop", "select id from users"], None).1, "id\n--\n 1\n12\n");
        assert_eq!(go(&d, &["query", "Shop", "--format=csv", "--limit", "1"], Some("select id from users")).1, "id\n1\n");
        assert_eq!(go(&d, &["query", "Shop", "select 'a' || char(27) || 'b' as x"], None).1, "x\n--------\na\\u{1b}b\n");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn hides_sensitive_columns_on_production() {
        let d = folder("mask");
        let (_, out, notes) = go(&d, &["query", "Shop", "select email from users"], None);
        assert!(!out.contains("a@b.c") && notes.contains("Hidden: email"), "{out}{notes}");
        assert!(go(&d, &["query", "Shop", "select email from users", "--show-sensitive"], None).1.contains("a@b.c"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn dangerous_scripts_need_force_and_run_nothing_without_it() {
        let d = folder("guard");
        let script = "insert into users values (3, null); delete from users";
        assert!(go(&d, &["query", "Shop", script], None).0.unwrap_err().contains("--force"));
        assert_eq!(go(&d, &["query", "Shop", "select count(*) n from users", "--format", "csv"], None).1, "n\n2\n");
        assert_eq!(go(&d, &["query", "Shop", script, "--force"], None).0, Ok(()));
        assert_eq!(go(&d, &["query", "Shop", "select count(*) n from users", "--format", "csv"], None).1, "n\n0\n");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn writes_files_only_when_everything_worked() {
        let d = folder("file");
        let file = d.join("out.json");
        let path = file.to_str().unwrap();
        assert_eq!(go(&d, &["query", "Shop", "select id from users", "-o", path], None).0, Ok(()));
        let saved = std::fs::read_to_string(&file).unwrap();
        assert!(saved.contains("12"));
        assert!(
            go(&d, &["query", "Shop", "select 1; select * from nope", "-o", path], None).0.unwrap_err().starts_with("statement 2 of 2")
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), saved);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn explains_wrong_usage() {
        let d = folder("usage");
        for (args, says) in [
            (&["fly"][..], "unknown command"),
            (&["query", "Shop"], "no SQL given"),
            (&["query", "Shop", "select 1", "--format", "pdf"], "unknown format"),
            (&["query", "Shop", "select 1", "--format", "sql"], "--table"),
            (&["query", "Shop", "select 1", "--limit", "x"], "number of rows"),
            (&["query", "Shop", "select 1", "--force=no"], "takes no value"),
        ] {
            let e = go(&d, args, None).0.unwrap_err();
            assert!(e.starts_with("usage: ") && e.contains(says), "{e}");
        }
        assert!(go(&d, &["query", "Other", "select 1"], None).0.unwrap_err().contains("no connection 'Other'"));
        std::fs::remove_dir_all(d).unwrap();
    }
}
