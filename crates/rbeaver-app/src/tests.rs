//! End-to-end tests: the real app (dock, worker threads, SQLite driver) driven headlessly
//! through `egui_kittest`, rendered with wgpu. Screenshots go to `$RBEAVER_SHOTS`
//! (default `target/test-shots`) so a human or an agent can look at what was drawn.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use rbeaver_core::ddl::{self, Change, NewColumn};
use rbeaver_core::{ConnectionConfig, ConnectionType, Engine, ForeignKey, Value};
use rbeaver_ui::Theme;

use crate::app::RBeaverApp;
use crate::compare::{CompareForm, Place};
use crate::dialogs::{AboutTab, Dialog};
use crate::er_edit::{ErForm, New};
use crate::git::GitForm;
use crate::mock_data::MockForm;
use crate::prefs::{Page, PrefsForm};
use crate::state::{Action, AppState, Closing, ExecMode, ResultView, RowEstimate, Tab, TableView};

type App<'a> = Harness<'a, RBeaverApp>;

static N: AtomicUsize = AtomicUsize::new(0);

fn temp_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rbeaver-e2e-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn app_in(dir: &std::path::Path, splash: bool) -> App<'static> {
    app_sized(dir, splash, [1440.0, 900.0])
}

/// Several wgpu devices living at once intermittently crash the test process inside the graphics driver (access
/// violation on Windows), so GUI tests take turns: each test's thread holds this lock until it ends.
static GPU: Mutex<()> = Mutex::new(());
thread_local! {
    static GPU_TURN: MutexGuard<'static, ()> = GPU.lock().unwrap_or_else(|e| e.into_inner());
}

fn app_sized(dir: &std::path::Path, splash: bool, size: [f32; 2]) -> App<'static> {
    GPU_TURN.with(|_| {});
    let mut state = AppState::rooted(dir);
    state.show_splash = splash;
    let mut h =
        Harness::builder().with_size(size).with_step_dt(1.0 / 30.0).wgpu().build_eframe(|cc| RBeaverApp::with_state(cc, state, false));
    h.step();
    h
}

fn app() -> App<'static> {
    app_in(&temp_dir(), false)
}

fn st<'a>(h: &'a mut App<'_>) -> &'a mut AppState {
    h.state_mut().state_mut()
}

/// Step frames until `done` holds (worker threads answer asynchronously).
fn wait(h: &mut App<'_>, what: &str, mut done: impl FnMut(&mut AppState) -> bool) {
    let start = Instant::now();
    loop {
        h.step();
        if done(st(h)) {
            h.step();
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn shot(h: &mut App<'_>, name: &str) {
    h.step();
    let dir = std::env::var_os("RBEAVER_SHOTS").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("../../target/test-shots"));
    std::fs::create_dir_all(&dir).unwrap();
    match h.render() {
        Ok(img) => img.save(dir.join(format!("{name}.png"))).unwrap(),
        Err(e) => eprintln!("no screenshot for {name}: {e}"),
    }
}

/// Open the demo database and run its whole sample script (Alt+X).
fn open_demo(h: &mut App<'_>) -> (u64, String) {
    let ctx = h.ctx.clone();
    st(h).open_demo(&ctx, false);
    h.run_steps(2);
    let id = *st(h).editors.keys().next().expect("demo script tab");
    st(h).execute(id, crate::state::ExecMode::Script, &ctx);
    wait(h, "demo results", |s| s.editors.get(&id).is_some_and(|d| !d.running && d.results.len() == 2));
    let conn = st(h).editors[&id].conn.clone().unwrap();
    (id, conn)
}

/// Open a new script with `sql`, run it and wait.
fn run(h: &mut App<'_>, conn: &str, sql: &str) -> u64 {
    let before: Vec<u64> = st(h).editors.keys().copied().collect();
    st(h).actions.push(Action::OpenEditor { conn: Some(conn.into()), title: "t.sql".into(), sql: sql.into(), run: true });
    h.step();
    let id = *st(h).editors.keys().find(|k| !before.contains(k)).unwrap();
    wait(h, sql, |s| s.editors.get(&id).is_some_and(|d| !d.running && (!d.results.is_empty() || d.error.is_some())));
    id
}

fn rerun_done(h: &mut App<'_>, id: u64) {
    wait(h, "re-run", |s| s.editors.get(&id).is_some_and(|d| !d.running && !d.results.is_empty()) && s.pending_rerun.is_empty());
}

#[test]
fn demo_workspace_runs_queries_in_every_theme() {
    let mut h = app();
    let (id, conn) = open_demo(&mut h);
    let s = st(&mut h);
    assert!(s.is_connected(&conn));
    let doc = &s.editors[&id];
    assert_eq!(doc.results.len(), 2);
    assert!(!doc.results[0].rows.is_empty() && !doc.results[1].rows.is_empty());
    assert!(doc.error.is_none());
    // the second statement is a plain single-table SELECT → editable, keyed by id
    assert_eq!(doc.meta[1].source.as_ref().unwrap().pk, ["id"]);
    assert!(doc.meta[0].source.is_none());
    assert_eq!(s.history.entries.len(), 2);
    doc_select_row(s, id, 2);
    shot(&mut h, "01-workspace-light");
    st(&mut h).set_theme(Theme::Dark);
    h.run_steps(3);
    shot(&mut h, "02-workspace-dark");
}

fn doc_select_row(s: &mut AppState, id: u64, row: usize) {
    s.editors.get_mut(&id).unwrap().grid.selected = Some((row, 2));
}

#[test]
fn splash_shows_then_gets_out_of_the_way() {
    let mut h = app_in(&temp_dir(), true);
    h.run_steps(6);
    assert!(st(&mut h).show_splash);
    h.run_steps(18);
    shot(&mut h, "04-splash");
    h.run_steps(60); // 2 s at 30 fps
    assert!(!st(&mut h).show_splash, "splash must finish on its own");
    shot(&mut h, "05-welcome");
}

#[test]
fn about_dialog_opens_from_the_help_menu() {
    let mut h = app();
    h.get_by_label("Help").click();
    h.run_steps(3);
    h.get_by_label("About").click();
    h.run_steps(3);
    assert!(matches!(st(&mut h).dialog, Some(Dialog::About(AboutTab::About))));
    shot(&mut h, "06-about");
    st(&mut h).dialog = Some(Dialog::About(AboutTab::Credits));
    shot(&mut h, "07-about-credits");
    h.get_by_label("System").click();
    h.run_steps(3);
    assert!(matches!(st(&mut h).dialog, Some(Dialog::About(AboutTab::System))));
    shot(&mut h, "08-about-system");
    let info = crate::dialogs::system_info(st(&mut h));
    assert!(info.iter().any(|(k, v)| *k == "Drivers" && v.contains("PostgreSQL") && v.contains("SQLite") && v.contains("MySQL")));
    st(&mut h).dialog = Some(Dialog::Shortcuts);
    h.run_steps(3);
    shot(&mut h, "23-shortcuts-dialog");
}

#[test]
fn grid_edits_are_saved_and_reloaded() {
    let mut h = app();
    let (_, conn) = open_demo(&mut h);
    st(&mut h).settings.fetch_size = 100_000; // see every row, including the one inserted below
    let id = run(&mut h, &conn, "SELECT * FROM order_items ORDER BY id");
    let s = st(&mut h);
    let doc = s.editors.get_mut(&id).unwrap();
    let r = &doc.results[0];
    let col = |name: &str| r.columns.iter().position(|c| c.name == name).unwrap();
    let (qty, price) = (col("qty"), col("price"));
    let before = r.rows.len();
    let deleted_id = r.rows[3][0].clone();
    let meta = &mut doc.meta[0];
    assert_eq!(meta.source.as_ref().unwrap().table, "order_items");
    meta.changes.set(r, 0, qty, Value::Int(4242));
    meta.changes.toggle_delete(r, 3);
    let new = meta.changes.add_row(r);
    let (order_id, product_id) = (r.rows[0][col("order_id")].clone(), r.rows[0][col("product_id")].clone());
    for (name, v) in [("order_id", order_id), ("product_id", product_id), ("qty", Value::Int(7)), ("price", Value::Float(123.25))] {
        meta.changes.set(r, new, col(name), v);
    }
    meta.show_script = true;
    assert_eq!(meta.changes.len(), 3);
    doc.grid.selected = Some((0, qty + 1));
    let script = s.change_script(id, 0).unwrap();
    assert_eq!(script.len(), 3);
    assert!(script[0].starts_with("DELETE FROM \"order_items\" WHERE \"id\" = "));
    shot(&mut h, "09-grid-pending-changes");

    st(&mut h).apply_changes(id, 0);
    wait(&mut h, "save", |s| s.toast.as_ref().is_some_and(|t| t.0.starts_with("Saved")) || s.editors[&id].error.is_some());
    assert_eq!(st(&mut h).editors[&id].error, None);
    rerun_done(&mut h, id);
    let doc = &st(&mut h).editors[&id];
    let r = &doc.results[0];
    assert_eq!(r.rows.len(), before, "one deleted, one inserted");
    assert_eq!(r.rows[0][qty], Value::Int(4242));
    assert!(r.rows.iter().all(|row| row[0] != deleted_id));
    assert!(r.rows.iter().any(|row| row[price] == Value::Float(123.25) && row[qty] == Value::Int(7)));
    assert!(doc.meta[0].changes.is_empty());
    shot(&mut h, "10-grid-after-save");

    // a change the database rejects (FK violation) saves nothing and says why
    let id = run(&mut h, &conn, "SELECT * FROM customers ORDER BY id");
    let s = st(&mut h);
    let doc = s.editors.get_mut(&id).unwrap();
    let rows = doc.results[0].rows.len();
    doc.meta[0].changes.set(&doc.results[0], 0, 2, Value::Text("should not stick".into()));
    doc.meta[0].changes.toggle_delete(&doc.results[0], 3);
    s.apply_changes(id, 0);
    wait(&mut h, "rejected save", |s| s.editors[&id].error.is_some());
    assert!(st(&mut h).editors[&id].error.as_ref().unwrap().contains("FOREIGN KEY"));
    let check = run(&mut h, &conn, "SELECT * FROM customers ORDER BY id");
    let r = &st(&mut h).editors[&check].results[0];
    assert_eq!(r.rows.len(), rows);
    assert_ne!(r.rows[0][2], Value::Text("should not stick".into()), "the whole save was rolled back");
}

#[test]
fn filter_bar_reruns_with_where() {
    let mut h = app();
    let (_, conn) = open_demo(&mut h);
    let id = run(&mut h, &conn, "SELECT * FROM customers;\n");
    let all = st(&mut h).editors[&id].results[0].rows.len();
    st(&mut h).editors.get_mut(&id).unwrap().meta[0].filter = "country = 'DE'".into();
    let ctx = h.ctx.clone();
    st(&mut h).apply_filter(id, 0, &ctx);
    rerun_done(&mut h, id);
    let doc = &st(&mut h).editors[&id];
    let r = &doc.results[0];
    let country = r.columns.iter().position(|c| c.name == "country").unwrap();
    assert!(!r.rows.is_empty() && r.rows.len() < all);
    assert!(r.rows.iter().all(|row| row[country] == Value::Text("DE".into())));
    assert_eq!(doc.meta[0].filter, "country = 'DE'", "the filter box keeps its text");
    assert_eq!(doc.sql, "SELECT * FROM customers;\n", "like DBeaver, filtering never rewrites the script");
    assert!(r.sql.contains("WHERE country = 'DE'"));
    shot(&mut h, "11-filter-bar");
    // a filter on a query with its own WHERE is ANDed with it
    let id2 = run(&mut h, &conn, "SELECT * FROM customers c WHERE c.country = 'DE';\n");
    assert_eq!(st(&mut h).editors[&id2].meta[0].filter, "", "the filter box starts empty");
    st(&mut h).editors.get_mut(&id2).unwrap().meta[0].filter = "c.id < 50".into();
    st(&mut h).apply_filter(id2, 0, &ctx);
    rerun_done(&mut h, id2);
    let r2 = &st(&mut h).editors[&id2].results[0];
    assert!(r2.sql.contains("WHERE (c.country = 'DE') AND (c.id < 50)"), "{}", r2.sql);
    // a broken filter reports the error instead of losing the tab
    st(&mut h).editors.get_mut(&id).unwrap().meta[0].filter = "nope = ".into();
    st(&mut h).apply_filter(id, 0, &ctx);
    wait(&mut h, "filter error", |s| !s.editors[&id].running);
    assert!(st(&mut h).editors[&id].error.is_some());
}

#[test]
fn manual_transactions_commit_and_roll_back() {
    let mut h = app();
    let (_, conn) = open_demo(&mut h);
    let count = |h: &mut App<'_>| {
        let id = run(h, &conn, "SELECT count(*) FROM order_items");
        st(h).editors[&id].results[0].rows[0][0].clone()
    };
    let total = count(&mut h);
    st(&mut h).set_manual(&conn, true);
    wait(&mut h, "manual mode", |s| s.tx.get(&conn).is_some_and(|t| t.manual));
    st(&mut h).settings.confirm_dangerous = false;
    run(&mut h, &conn, "DELETE FROM order_items");
    wait(&mut h, "pending", |s| s.tx[&conn].pending == 1);
    assert_eq!(count(&mut h), Value::Int(0), "the session sees its own uncommitted delete");
    shot(&mut h, "12-manual-transaction");
    st(&mut h).rollback(&conn);
    wait(&mut h, "rollback", |s| s.tx[&conn].pending == 0);
    assert_eq!(count(&mut h), total, "rollback restored the rows");

    run(&mut h, &conn, "DELETE FROM order_items WHERE id = 1");
    st(&mut h).commit(&conn);
    wait(&mut h, "commit", |s| s.tx[&conn].pending == 0 && s.toast.as_ref().is_some_and(|t| t.0.contains("committed")));
    st(&mut h).set_manual(&conn, false);
    wait(&mut h, "auto mode", |s| !s.tx[&conn].manual);
    let Value::Int(n) = total else { panic!("count is an integer") };
    assert_eq!(count(&mut h), Value::Int(n - 1));
}

#[test]
fn a_new_release_is_announced_and_can_be_skipped() {
    let base = crate::update::tests::serve(|_, _| (200, br#"{"tag_name":"v99.0.0","body":"Better in every way.","assets":[]}"#.to_vec()));
    let mut h = app();
    let ctx = h.ctx.clone();
    st(&mut h).update_source = crate::update::tests::source(&base);
    st(&mut h).check_for_updates(false, &ctx);
    wait(&mut h, "update check", |s| s.update.is_some());
    assert!(st(&mut h).toast.as_ref().unwrap().0.contains("99.0.0 is available"));
    assert!(st(&mut h).dialog.is_none(), "the automatic check doesn't interrupt");
    h.run_steps(2);
    h.get_by_label("Update").click();
    h.run_steps(3);
    assert!(matches!(st(&mut h).dialog, Some(Dialog::Update)));
    shot(&mut h, "32-update-available");
    h.get_by_label("Skip this version").click();
    h.run_steps(3);
    assert!(st(&mut h).dialog.is_none() && st(&mut h).update.is_none());

    // at most one automatic check a day, and a skipped version stays quiet
    st(&mut h).check_for_updates(false, &ctx);
    assert_eq!(st(&mut h).update_status, crate::update::Status::Idle);
    st(&mut h).settings.last_update_check = 0;
    st(&mut h).check_for_updates(false, &ctx);
    wait(&mut h, "second check", |s| s.update_status == crate::update::Status::Idle);
    assert!(st(&mut h).update.is_none());
    // asking for it by hand still shows it
    st(&mut h).check_for_updates(true, &ctx);
    wait(&mut h, "manual check", |s| s.update.is_some());
    assert!(matches!(st(&mut h).dialog, Some(Dialog::Update)));
}

#[test]
fn sensitive_columns_are_hidden_on_production() {
    let mut h = app();
    let (_, conn) = open_demo(&mut h);
    let id = run(&mut h, &conn, "SELECT id, name, email FROM customers");
    assert!(st(&mut h).editors[&id].results[0].masked.is_empty(), "development connections show everything");
    let mut cfg = st(&mut h).connection(&conn).unwrap().clone();
    cfg.conn_type = ConnectionType::Prod;
    st(&mut h).add_connection(cfg);
    assert_eq!(st(&mut h).editors[&id].results[0].masked, [false, false, true]);
    let id = run(&mut h, &conn, "SELECT id, email AS contact FROM customers");
    let r = &st(&mut h).editors[&id].results[0];
    assert_eq!(r.masked, [false, true], "renaming the column doesn't help");
    let text = crate::editor::text_presentation(r, &[0]);
    assert!(!text.contains('@'), "{text}");
    doc_select_row(st(&mut h), id, 1);
    shot(&mut h, "33-hidden-column");
    st(&mut h).settings.mask_sensitive = rbeaver_core::mask::MaskMode::Never;
    st(&mut h).refresh_masks();
    assert!(st(&mut h).editors[&id].results[0].masked.is_empty());
}

#[test]
fn the_assistant_answers_and_fills_the_editor() {
    let api = anthropic::transport::mock::MockHttpClient::new();
    let mut h = app();
    let (_, conn) = open_demo(&mut h);
    let ctx = h.ctx.clone();
    let id = run(&mut h, &conn, "SELECT nmae FROM customers");
    st(&mut h).ai.client = Some(api.client());

    // nothing is sent before the assistant is set up
    st(&mut h).ai.input = "What is wrong?".into();
    crate::ai_chat::send(st(&mut h), &ctx);
    h.run_steps(3);
    assert!(matches!(st(&mut h).dialog, Some(Dialog::AiSettings(_))) && api.requests().is_empty());
    shot(&mut h, "34-ai-settings");
    h.get_by_label("Save").click();
    h.run_steps(3);
    assert!(st(&mut h).settings.ai_enabled);

    let answer = "The column is called name, not nmae:\n\n```sql\nSELECT name\nFROM customers;\n```\nNothing else needs to change.";
    crate::ai::tests::reply(&api, &[serde_json::json!({"type": "text", "text": answer})], "end_turn");
    st(&mut h).ai.attach = true;
    crate::ai_chat::send(st(&mut h), &ctx);
    wait(&mut h, "answer", |s| !s.ai.chat().is_running());
    let sent = api.last_request().json();
    let (system, question) = (sent["system"].to_string(), sent["messages"][0].to_string());
    assert!(system.contains("customers(id"), "knows the schema: {system}");
    assert!(question.contains("SELECT nmae") && question.contains("no such column"), "{question}");
    shot(&mut h, "35-ai-answer");
    h.get_by_label("Insert into editor").click();
    h.run_steps(3);
    assert!(st(&mut h).editors[&id].sql.ends_with("SELECT name\nFROM customers;"));
    assert!(!st(&mut h).editors[&id].running, "nothing runs by itself");
}

/// Nothing changes before "Apply"; Cancel drops the draft.
#[test]
fn preferences_wait_for_apply() {
    let mut h = app();
    let open = |h: &mut App<'_>, page: Page| {
        let mut form = PrefsForm::new(st(h));
        form.page = page;
        form.draft.fetch_size = 500;
        form.draft.theme = "dark".into();
        st(h).dialog = Some(Dialog::Preferences(Box::new(form)));
        h.run_steps(3);
    };
    for (page, name) in
        [(Page::General, "50-preferences"), (Page::Appearance, "51-preferences-appearance"), (Page::Keys, "52-preferences-keys")]
    {
        open(&mut h, page);
        shot(&mut h, name);
    }
    h.get_by_label("Data Editor").click();
    h.run_steps(2);
    h.get_by_label("ResultSet fetch size:");
    h.get_by_label("Cancel").click();
    h.run_steps(2);
    let s = st(&mut h);
    assert!(s.dialog.is_none());
    assert_eq!((s.settings.fetch_size, s.theme), (200, Theme::Light));
    open(&mut h, Page::ResultSets);
    h.get_by_label("Restore Defaults").click();
    h.run_steps(2);
    h.get_by_label("Apply and Close").click();
    h.run_steps(2);
    let s = st(&mut h);
    assert_eq!((s.settings.fetch_size, s.theme), (200, Theme::Dark), "only the page's own settings go back");
}

#[test]
fn the_palette_finds_commands_and_tables() {
    let mut h = app();
    open_demo(&mut h);
    let ask = |h: &mut App<'_>, text: &str| {
        h.key_press_modifiers(Modifiers::COMMAND, Key::Num3);
        h.run_steps(2);
        assert!(st(h).palette.is_some());
        h.event(egui::Event::Text(text.into()));
        h.run_steps(2);
    };
    ask(&mut h, "or");
    shot(&mut h, "36-find-actions");
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(st(&mut h).palette.is_none());

    ask(&mut h, "customers");
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert!(st(&mut h).tables.values().any(|x| x.table == "customers"));

    ask(&mut h, "dark");
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(st(&mut h).theme, Theme::Dark);
    assert!(st(&mut h).palette.is_none());
}

#[test]
fn explain_shows_a_plan() {
    let mut h = app();
    let (_, conn) = open_demo(&mut h);
    let ctx = h.ctx.clone();
    let sql = "SELECT c.name, sum(o.total) FROM orders o JOIN customers c ON c.id = o.customer_id GROUP BY c.name ORDER BY 2";
    let id = run(&mut h, &conn, sql);
    st(&mut h).execute(id, ExecMode::Explain, &ctx);
    wait(&mut h, "plan", |s| !s.editors[&id].running);
    let plan = st(&mut h).editors[&id].meta[0].plan.clone().expect("a plan");
    assert!(plan.walk().iter().any(|(_, n)| n.full_scan().is_some()), "{plan:?}");
    shot(&mut h, "37-execution-plan");
}

#[test]
fn compares_schemas_and_data() {
    let mut h = app();
    let (_, demo) = open_demo(&mut h);
    let ctx = h.ctx.clone();
    // an empty database next to the demo
    let mut c = ConnectionConfig::new("copy", Engine::Sqlite);
    c.path = temp_dir().join("copy.sqlite").to_string_lossy().into_owned();
    let copy = c.id.clone();
    st(&mut h).connections.push(c);
    st(&mut h).connect(&copy, &ctx);
    wait(&mut h, "second connection", |s| s.is_connected(&copy));
    let place = |conn: &str, table: &str| Place { conn: conn.into(), schema: None, table: table.into() };
    let compare = |h: &mut App<'_>, table: &str| {
        let mut f = CompareForm::new(!table.is_empty(), place(&demo, table));
        f.sides[1] = place(&copy, table);
        st(h).dialog = Some(Dialog::Compare(Box::new(f)));
        h.run_steps(3);
        h.get_by_label("Compare").click();
        h.run_steps(2);
        wait(h, "comparison", |s| matches!(&s.dialog, Some(Dialog::Compare(f)) if f.outcome.is_some()));
        h.run_steps(2);
        let s: &AppState = st(h);
        let Some(Dialog::Compare(f)) = &s.dialog else { unreachable!() };
        crate::compare::script(s, f)
    };
    let apply = |h: &mut App<'_>, sql: String| {
        let id = st(h).new_editor(Some(copy.clone()), "s.sql".into(), sql);
        st(h).execute(id, ExecMode::Script, &ctx);
        wait(h, "script", |s| !s.editors[&id].running);
        assert_eq!(st(h).editors[&id].error, None);
        st(h).refresh(&copy);
        h.run_steps(5);
    };
    let script = compare(&mut h, "").expect("everything is missing");
    shot(&mut h, "39-compare-schemas");
    apply(&mut h, script);
    wait(&mut h, "new tables", |s| {
        s.tree_of(&copy).iter().any(|n| n.children.as_ref().is_some_and(|c| c.iter().any(|t| t.name == "orders")))
    });
    assert_eq!(compare(&mut h, ""), None, "no difference is left");

    let script = compare(&mut h, "categories").expect("the copy has no rows");
    shot(&mut h, "40-compare-data");
    apply(&mut h, script);
    apply(&mut h, "UPDATE categories SET name = 'x' WHERE id = 1; INSERT INTO categories (id, name) VALUES (999, 'y')".into());
    let script = compare(&mut h, "categories").expect("one row differs");
    assert_eq!(script.matches("UPDATE").count(), 1, "{script}");
    assert!(!script.contains("DELETE"), "deleting has to be ticked: {script}");
}

#[test]
fn commits_scripts_from_the_files_view() {
    let mut h = app();
    let dir = st(&mut h).scripts().unwrap().dir().to_path_buf();
    let _ = std::fs::remove_dir_all(&dir);
    crate::git::tests::repo(&dir);
    std::fs::write(dir.join("Report.sql"), "SELECT 1;\nSELECT 2;\n").unwrap();
    st(&mut h).dialog = Some(Dialog::Git(GitForm::new(&dir, false, None)));
    h.run_steps(3);
    if let Some(Dialog::Git(f)) = &mut st(&mut h).dialog {
        f.message = "Add the report".into();
    }
    h.run_steps(2);
    let (a, b) = (h.get_by_label("+SELECT 1;").rect(), h.get_by_label("+SELECT 2;").rect());
    assert!(b.top() > a.top() && b.left() == a.left(), "one line below the other: {a} {b}");
    shot(&mut h, "41-git-commit");
    h.get_by_label("Commit").click();
    h.run_steps(3);
    assert_eq!(st(&mut h).toast.clone().map(|t| t.0).as_deref(), Some("Committed 1 script"));
    st(&mut h).dialog = Some(Dialog::Git(GitForm::new(&dir, true, Some("Report.sql".into()))));
    h.run_steps(3);
    shot(&mut h, "42-git-history");
    h.get_by_label("Open this version").click();
    h.run_steps(3);
    assert!(st(&mut h).editors.values().any(|d| d.title.starts_with("Report (") && d.sql.contains("SELECT 2")));
}

#[test]
fn team_connections_stay_in_their_file() {
    let (dir, other) = (temp_dir(), temp_dir());
    let file = dir.join("team.toml");
    let team_file = file.to_string_lossy().into_owned();
    let mut a = AppState::rooted(&dir);
    a.settings.team_file = team_file.clone();
    let mut c = ConnectionConfig::new("Shared", Engine::Postgres);
    (c.host, c.user, c.password) = ("db.example.com".into(), "asha".into(), "hunter2".into());
    let id = c.id.clone();
    a.add_connection(c);
    a.share_with_team(&id);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("db.example.com") && !text.contains("asha") && !text.contains("hunter2"), "{text}");

    let mut b = AppState::rooted(&other);
    b.settings.team_file = team_file;
    b.load_team();
    let shared = b.connections[0].clone();
    assert!(shared.team);
    b.delete_connection(&shared.id);
    assert_eq!(b.connections.len(), 1, "it can only be removed from the file");
    b.save_connections();
    assert!(rbeaver_core::config::load_connections(b.paths.as_ref().unwrap()).unwrap().is_empty());
    // a copy with an own user name hides the team's version, until it is deleted
    b.add_connection(ConnectionConfig { user: "ben".into(), team: false, ..shared.clone() });
    b.load_team();
    assert_eq!((b.connections.len(), b.connections[0].user.as_str()), (1, "ben"));
    b.delete_connection(&shared.id);
    assert_eq!((b.connections.len(), b.connections[0].team), (1, true));
    // another server gets another id, and with it no saved password
    std::fs::write(&file, text.replace("db.example.com", "evil.example.com")).unwrap();
    b.load_team();
    assert_ne!(b.connections[0].id, shared.id);
}

#[test]
fn mock_data_fills_a_table() {
    let mut h = app();
    let (_, conn) = open_demo(&mut h);
    let count = |h: &mut App<'_>| {
        let id = run(h, &conn, "SELECT count(*), (SELECT count(*) FROM pragma_foreign_key_check) FROM orders");
        st(h).editors[&id].results[0].rows[0].clone()
    };
    let before = count(&mut h);
    let form = MockForm { conn: conn.clone(), schema: None, table: "orders".into(), rows: 250 };
    st(&mut h).dialog = Some(Dialog::MockData(form));
    h.run_steps(3);
    shot(&mut h, "38-mock-data");
    h.get_by_label("Generate").click();
    h.run_steps(2);
    wait(&mut h, "new rows", |s| s.toast.as_ref().is_some_and(|t| !t.0.starts_with("Adding")));
    assert_eq!(st(&mut h).toast.clone().unwrap().0, "Added 250 rows to orders");
    let (Value::Int(a), Value::Int(b)) = (&before[0], &count(&mut h)[0]) else { panic!("counts are integers") };
    assert_eq!(b - a, 250);
    assert_eq!(count(&mut h)[1], Value::Int(0), "every key points to a row");
}

#[test]
fn dangerous_statements_wait_for_a_yes() {
    let mut h = app();
    let (_, conn) = open_demo(&mut h);
    let ctx = h.ctx.clone();
    let count = |h: &mut App<'_>| {
        let id = run(h, &conn, "SELECT count(*) FROM order_items");
        let Value::Int(n) = st(h).editors[&id].results[0].rows[0][0] else { panic!("count is an integer") };
        n as u64
    };
    let total = count(&mut h);
    let id = st(&mut h).new_editor(Some(conn.clone()), "t.sql".into(), "SELECT 1; DELETE FROM order_items;".into());
    st(&mut h).execute(id, ExecMode::Script, &ctx);
    let rows = |s: &AppState| match &s.dialog {
        Some(Dialog::ConfirmDangerous(q)) => q.items[0].1,
        _ => panic!("no question"),
    };
    wait(&mut h, "row estimate", |s| rows(s) != RowEstimate::Pending);
    assert_eq!(rows(st(&mut h)), RowEstimate::Rows(total));
    shot(&mut h, "30-confirm-dangerous");
    h.get_by_label("No").click();
    h.run_steps(3);
    assert!(st(&mut h).dialog.is_none());
    assert!(st(&mut h).editors[&id].log.is_empty(), "not even the harmless statement ran");
    assert_eq!(count(&mut h), total);

    // switched off, only production connections still ask
    st(&mut h).settings.confirm_dangerous = false;
    st(&mut h).connections.iter_mut().find(|c| c.id == conn).unwrap().conn_type = ConnectionType::Prod;
    st(&mut h).execute(id, ExecMode::Script, &ctx);
    h.run_steps(3);
    st(&mut h).active_editor = Some(id);
    shot(&mut h, "31-confirm-dangerous-production");
    h.get_by_label("Yes").click();
    wait(&mut h, "confirmed script", |s| !s.editors[&id].running && s.editors[&id].log.len() == 2);
    assert_eq!(count(&mut h), 0);
}

#[test]
fn table_editor_and_er_diagram_load() {
    let mut h = app();
    let (_, conn) = open_demo(&mut h);
    st(&mut h).actions.push(Action::OpenTable { conn: conn.clone(), schema: None, table: "orders".into() });
    wait(&mut h, "table info", |s| s.tables.values().any(|t| t.info.is_some()));
    let (tid, info) = {
        let s = st(&mut h);
        let (id, t) = s.tables.iter().next().unwrap();
        (*id, t.info.clone().unwrap().unwrap())
    };
    assert!(h.state().has_tab(Tab::Table(tid)));
    assert_eq!(info.columns.len(), 8);
    assert!(info.columns[0].pk);
    assert_eq!(info.foreign_keys[0].ref_table, "customers");
    assert!(info.indexes.iter().any(|i| i.name == "orders_customer_idx"));
    assert!(info.ddl.contains("CREATE TABLE orders"));
    shot(&mut h, "13-table-columns");
    for (view, name) in [
        (TableView::ForeignKeys, "14-table-keys"),
        (TableView::Indexes, "15-table-indexes"),
        (TableView::References, "46-table-references"),
        (TableView::Ddl, "16-table-ddl"),
    ] {
        st(&mut h).tables.get_mut(&tid).unwrap().view = view;
        h.run_steps(2);
        shot(&mut h, name);
    }
    // a column is deleted, taken back, and the rows are in the "Data" page
    h.get_by_label("Columns").click();
    h.run_steps(2);
    st(&mut h).tables.get_mut(&tid).unwrap().selected = Some("shipped_at".into());
    h.run_steps(2);
    let er = *st(&mut h).diagrams.keys().next().unwrap();
    ddl::add(&mut st(&mut h).diagrams.get_mut(&er).unwrap().edits, Change::DropColumn { table: "orders".into(), column: "note".into() });
    shot(&mut h, "47-table-edited");
    h.get_by_label("Revert").click();
    h.run_steps(2);
    assert!(st(&mut h).diagrams[&er].edits.is_empty());
    h.get_by_label("Data").click();
    wait(&mut h, "the rows", |s| s.tables[&tid].data.is_some_and(|d| !s.editors[&d].running && !s.editors[&d].results.is_empty()));
    h.run_steps(2);
    assert_eq!(st(&mut h).active_conn.as_ref(), Some(&conn), "the toolbar commits on the table's connection");
    shot(&mut h, "48-table-data");
    let doc = st(&mut h).tables[&tid].data.unwrap();
    assert!(!h.state().has_tab(Tab::Editor(doc)), "the rows have no tab of their own");
    h.get_by_label("Diagram").click();
    h.run_steps(3);
    shot(&mut h, "49-table-diagram");
    h.get_by_label("Properties").click();
    h.run_steps(2);
    // opening the same table again focuses the existing tab
    st(&mut h).actions.push(Action::OpenTable { conn: conn.clone(), schema: None, table: "orders".into() });
    h.run_steps(2);
    assert_eq!(st(&mut h).tables.len(), 1);

    st(&mut h).actions.push(Action::OpenEr { conn: conn.clone(), schema: None });
    wait(&mut h, "foreign keys", |s| s.diagrams.values().any(|d| d.fks.is_some()));
    h.run_steps(2);
    let s = st(&mut h);
    let d = s.diagrams.values_mut().next().unwrap();
    assert_eq!(d.fks.as_ref().unwrap().as_ref().unwrap().len(), 5);
    assert_eq!(d.pos.len(), 5, "every table is placed");
    d.selected = Some("orders".into());
    shot(&mut h, "17-er-diagram");

    // a new table with a key, and a new column; the script waits in an editor and nothing has changed yet
    let er = *st(&mut h).diagrams.keys().next().unwrap();
    let mut form = ErForm::table(er, Engine::Sqlite);
    if let New::Table { name, columns } = &mut form.what {
        *name = "refunds".into();
        columns.push(NewColumn { name: "order_id".into(), type_name: "integer".into(), nullable: true, pk: false });
    }
    st(&mut h).dialog = Some(Dialog::ErForm(form));
    h.run_steps(3);
    shot(&mut h, "43-er-new-table");
    h.get_by_label("OK").click();
    h.run_steps(3);
    let d = st(&mut h).diagrams.get_mut(&er).unwrap();
    assert_eq!(d.edits.len(), 1);
    ddl::add(
        &mut d.edits,
        Change::AddKey(ForeignKey {
            name: "fk_refunds_order_id".into(),
            table: "refunds".into(),
            columns: vec!["order_id".into()],
            ref_table: "orders".into(),
            ref_columns: vec!["id".into()],
        }),
    );
    let note = NewColumn { name: "refund_note".into(), type_name: "text".into(), nullable: true, pk: false };
    ddl::add(&mut d.edits, Change::AddColumn { table: "orders".into(), column: note });
    d.pos.insert("refunds".into(), egui::pos2(60.0, 420.0));
    shot(&mut h, "44-er-edited");
    let before: Vec<u64> = st(&mut h).editors.keys().copied().collect();
    h.get_by_label("Generate SQL").click();
    h.run_steps(4);
    let id = *st(&mut h).editors.keys().find(|k| !before.contains(k)).expect("the script opens");
    let sql = st(&mut h).editors[&id].sql.clone();
    assert!(sql.contains("CREATE TABLE \"refunds\"") && sql.contains("ADD COLUMN \"refund_note\" text"), "{sql}");
    assert_eq!(st(&mut h).diagrams[&er].edits.len(), 3);
    // once the script is run, the diagram has it from the database
    let ctx = h.ctx.clone();
    st(&mut h).execute(id, ExecMode::Script, &ctx);
    wait(&mut h, "the changes to arrive", |s| s.diagrams[&er].edits.is_empty());
    let d = &st(&mut h).diagrams[&er];
    assert!(d.fks.as_ref().unwrap().as_ref().unwrap().iter().any(|k| k.table == "refunds" && k.ref_table == "orders"));
}

#[test]
fn autocomplete_and_format() {
    let mut h = app();
    let (_, conn) = open_demo(&mut h);
    st(&mut h).actions.push(Action::OpenEditor {
        conn: Some(conn.clone()),
        title: "ac.sql".into(),
        sql: "SELECT * FROM cu".into(),
        run: false,
    });
    h.run_steps(3);
    let id = *st(&mut h).editors.iter().find(|(_, d)| d.title == "ac.sql").unwrap().0;
    assert_eq!(st(&mut h).active_editor, Some(id));
    h.key_press_modifiers(Modifiers::COMMAND, Key::Space);
    h.run_steps(2);
    let labels: Vec<String> =
        st(&mut h).editors[&id].completion.as_ref().expect("popup opens").items.iter().map(|i| i.label.clone()).collect();
    assert_eq!(labels, ["customers", "v_top_customers"]);
    shot(&mut h, "18-autocomplete");
    h.key_press(Key::Enter);
    h.run_steps(3);
    let doc = &st(&mut h).editors[&id];
    assert_eq!(doc.sql, "SELECT * FROM customers");
    assert!(doc.completion.is_none());
    assert_eq!(doc.cursor(), doc.sql.len());

    st(&mut h).editors.get_mut(&id).unwrap().sql = "select id,email from customers where country='DE' and id>3 order by id".into();
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::F);
    h.run_steps(2);
    assert_eq!(st(&mut h).editors[&id].sql, "SELECT id,\n       email\nFROM customers\nWHERE country = 'DE'\n  AND id > 3\nORDER BY id\n");
    // Ctrl+Enter runs it
    h.key_press_modifiers(Modifiers::COMMAND, Key::Enter);
    wait(&mut h, "ctrl+enter", |s| s.editors[&id].results.len() == 1 && !s.editors[&id].running);
    assert!(st(&mut h).editors[&id].error.is_none());
    shot(&mut h, "19-formatted-query");
}

#[test]
fn errors_history_and_persistence() {
    let dir = temp_dir();
    let mut h = app_in(&dir, false);
    let (_, conn) = open_demo(&mut h);
    let id = run(&mut h, &conn, "SELECT * FROM no_such_table");
    let s = st(&mut h);
    let doc = &s.editors[&id];
    assert!(doc.error.as_ref().unwrap().contains("no such table"));
    assert_eq!(doc.view, ResultView::Log);
    assert!(!doc.log.last().unwrap().ok);
    assert_eq!(s.history.entries.len(), 3);
    assert!(!s.history.entries.last().unwrap().ok);
    s.editors.get_mut(&id).unwrap().view = ResultView::History;
    shot(&mut h, "20-history");
    drop(h);
    // a fresh start sees the saved connection and history
    let again = AppState::rooted(&dir);
    assert_eq!(again.connections.len(), 1);
    assert_eq!(again.history.entries.len(), 3);
}

#[test]
fn dbeaver_import_and_connection_passwords() {
    let dir = temp_dir();
    let file = dir.join("data-sources.json");
    std::fs::write(
        &file,
        r#"{"connections": {
            "pg-1": {"provider": "postgresql", "driver": "postgres-jdbc", "name": "prod", "configuration": {"host": "db", "port": "5432", "database": "shop"}},
            "sq-1": {"provider": "generic", "driver": "sqlite_jdbc", "name": "local", "configuration": {"database": "/tmp/x.db"}},
            "db2-1": {"provider": "db2", "driver": "db2", "name": "mainframe", "configuration": {}}}}"#,
    )
    .unwrap();
    let mut h = app_in(&dir, false);
    let s = st(&mut h);
    s.import_dbeaver(Some(file.clone()));
    assert_eq!(s.connections.len(), 2);
    assert!(s.toast.as_ref().unwrap().0.contains("Imported 2 connections"));
    s.import_dbeaver(Some(file));
    assert_eq!(s.connections.len(), 2, "importing twice adds nothing");

    // passwords go to the secret store, never to connections.toml
    let mut cfg = s.connections.iter().find(|c| c.name == "prod").unwrap().clone();
    cfg.password = "s3cret".into();
    let id = cfg.id.clone();
    s.add_connection(cfg);
    assert_eq!(s.secrets.get(&id).as_deref(), Some("s3cret"));
    let toml = std::fs::read_to_string(s.paths.as_ref().unwrap().connections_file()).unwrap();
    assert!(!toml.contains("s3cret") && !toml.lines().any(|l| l.trim_start().starts_with("password")));
    s.delete_connection(&id);
    assert_eq!(s.secrets.get(&id), None);
    s.dialog = Some(Dialog::new_connection());
    h.run_steps(3);
    shot(&mut h, "21-connection-dialog");
    // step 1: settings view
    h.get_by_label("Next >").click();
    h.run_steps(3);
    shot(&mut h, "22-connection-settings");
}

#[test]
fn routine_editor_loads_edits_and_saves_trigger() {
    let mut h = app();
    let (_, conn) = open_demo(&mut h);
    let create_sql =
        "CREATE TRIGGER tr_order_note AFTER INSERT ON orders BEGIN UPDATE orders SET note = 'new' WHERE id = NEW.id AND note IS NULL; END";
    let setup_id = st(&mut h).new_editor(Some(conn.clone()), "setup.sql".into(), String::new());
    let ctx = h.ctx.clone();
    st(&mut h).run_statements(setup_id, vec![create_sql.into()], &ctx);
    wait(&mut h, "create trigger", |s| s.editors.get(&setup_id).is_some_and(|d| !d.running));
    assert_eq!(st(&mut h).editors[&setup_id].error, None);

    st(&mut h).actions.push(Action::OpenRoutine { conn: conn.clone(), schema: None, name: "tr_order_note".into() });
    wait(&mut h, "routine info", |s| s.routines.values().any(|r| r.info.is_some()));
    let rid = *st(&mut h).routines.keys().next().unwrap();
    assert!(h.state().has_tab(Tab::Routine(rid)));
    let r = st(&mut h).routines.get_mut(&rid).unwrap();
    assert!(r.sql.contains("tr_order_note"), "unexpected routine sql: {:?} info: {:?}", r.sql, r.info);
    assert!(!r.is_dirty());
    // edit the trigger body and verify dirty flag + save
    r.sql = r.sql.replace("'new'", "'created'");
    assert!(r.is_dirty());
    h.run_steps(3);
    shot(&mut h, "24-routine-editor");

    st(&mut h).save_routine(rid);
    wait(&mut h, "routine saved", |s| s.routines.get(&rid).is_some_and(|r| !r.saving && !r.is_dirty()));
    let r = &st(&mut h).routines[&rid];
    assert_eq!(r.error, None);
    assert!(r.original_sql.contains("'created'"));

    // verify invalid SQL rolls back atomically and leaves the saved trigger intact
    st(&mut h).routines.get_mut(&rid).unwrap().sql = "CREATE TRIGGER tr_order_note SYNTAX ERROR".into();
    st(&mut h).save_routine(rid);
    wait(&mut h, "routine save error", |s| s.routines.get(&rid).is_some_and(|r| !r.saving && r.error.is_some()));
    assert!(st(&mut h).routines[&rid].error.is_some());
    let check = run(&mut h, &conn, "SELECT sql FROM sqlite_schema WHERE type = 'trigger' AND name = 'tr_order_note'");
    let sql_text = st(&mut h).editors[&check].results[0].rows[0][0].to_string();
    assert!(sql_text.contains("'created'"), "failed save must roll back atomically: {sql_text}");
}

#[test]
fn crashed_worker_releases_waiting_editors() {
    let dir = std::env::temp_dir().join(format!("rbeaver-crash-{}", std::process::id()));
    let mut s = AppState::rooted(&dir);
    let ed = s.new_editor(Some("c1".into()), "q".into(), "select 1".into());
    s.editors.get_mut(&ed).unwrap().running = true;
    s.events_tx.send(crate::worker::Event::Crashed { conn: "c1".into(), error: "boom".into() }).unwrap();
    s.drain_events();
    let doc = &s.editors[&ed];
    assert!(!doc.running);
    assert!(doc.error.as_deref().unwrap().contains("boom"));
    assert!(matches!(s.conn_state.get("c1"), Some(crate::state::ConnState::Failed(e)) if e == "boom"));
    std::fs::remove_dir_all(dir).ok();
}

/// The scenario of the DBeaver reference shots (`design/reference/dbeaver-26.3-linux/*-01-sql-editor.png`), at the
/// same 1920×1080: demo connection with Tables expanded, the same script, the last statement run, row 1 selected.
/// Writes `ref-light-01` / `ref-dark-01` for side-by-side comparison.
#[test]
fn matches_the_dbeaver_reference_scenario() {
    let mut h = app_sized(&temp_dir(), false, [1920.0, 1080.0]);
    let ctx = h.ctx.clone();
    st(&mut h).open_demo(&ctx, false);
    h.run_steps(2);
    let id = *st(&mut h).editors.keys().next().expect("demo script tab");
    let conn = st(&mut h).editors[&id].conn.clone().unwrap();
    wait(&mut h, "connect", |s| s.is_connected(&conn));
    let sql = "-- Top customers by revenue\nSELECT o.customer_id, c.email, count(*) AS orders, round(sum(o.total), 2) AS revenue\nFROM orders o JOIN customers c ON c.id = o.customer_id\nWHERE o.status <> 'cancelled'\nGROUP BY o.customer_id, c.email ORDER BY revenue DESC LIMIT 200;\n\nSELECT * FROM orders o WHERE o.created_at >= '2026-11-01' ORDER BY o.id;";
    {
        let s = st(&mut h);
        let doc = s.editors.get_mut(&id).unwrap();
        doc.sql = sql.into();
        doc.selection = sql.len()..sql.len();
        s.expanded.insert(conn.clone());
        s.expanded.insert(format!("{conn}/Tables"));
        s.nav_selected = Some(conn.clone());
    }
    st(&mut h).execute(id, crate::state::ExecMode::Statement, &ctx);
    wait(&mut h, "reference query", |s| s.editors.get(&id).is_some_and(|d| !d.running && !d.results.is_empty()));
    {
        let doc = st(&mut h).editors.get_mut(&id).unwrap();
        assert_eq!(doc.meta[0].source.as_ref().map(|s| s.table.as_str()), Some("orders"));
        doc.grid.selected = Some((0, 1));
    }
    h.run_steps(3);
    shot(&mut h, "ref-light-01");
    st(&mut h).set_theme(Theme::Dark);
    h.run_steps(3);
    shot(&mut h, "ref-dark-01");
}

/// DBeaver's SSL tab in the connection dialog: switch to it and set verify-full (reference: light-15-connect-ssl-tab).
#[test]
fn connection_dialog_has_dbeavers_ssl_page() {
    let mut h = app();
    let mut cfg = rbeaver_core::ConnectionConfig::new("prod-postgres", rbeaver_core::Engine::Postgres);
    cfg.ssl.mode = rbeaver_core::SslMode::VerifyFull;
    cfg.ssl.ca_cert = "/etc/ssl/certs/company-ca.pem".into();
    st(&mut h).dialog = Some(Dialog::edit_connection(cfg));
    h.run_steps(3);
    h.get_by_label("SSL").click();
    h.run_steps(3);
    h.get_by_label("CA Certificate:");
    shot(&mut h, "25-connection-ssl");
}

/// DBeaver's SSH tab: "+ SSH" adds it, the × removes it (references: light-17, light-18).
#[test]
fn connection_dialog_has_dbeavers_ssh_page() {
    let mut h = app();
    let cfg = rbeaver_core::ConnectionConfig::new("prod-postgres", rbeaver_core::Engine::Postgres);
    st(&mut h).dialog = Some(Dialog::edit_connection(cfg.clone()));
    h.run_steps(3);
    assert!(h.query_by_label("SSH").is_none(), "no SSH tab until it is added");
    h.get_by_label("Add SSH").click();
    h.run_steps(3);
    h.get_by_label("Password:");
    h.get_by_label("Test tunnel configuration").click();
    for _ in 0..200 {
        if h.query_by_label_contains("host isn't set").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        h.run_steps(1);
    }
    h.run_steps(3); // the dialog grows and re-centres
    h.get_by_label_contains("host isn't set");
    h.get_by_label("Remove SSH").click();
    h.run_steps(3);
    assert!(h.query_by_label("SSH").is_none());

    let mut cfg = cfg;
    cfg.ssh = rbeaver_core::SshConfig {
        enabled: true,
        host: "bastion.internal".into(),
        user: "deploy".into(),
        auth: rbeaver_core::SshAuth::PublicKey,
        key_file: "~/.ssh/id_ed25519".into(),
        jumps: vec![rbeaver_core::SshConfig {
            host: "gate.example.com".into(),
            user: "deploy".into(),
            auth: rbeaver_core::SshAuth::Agent,
            ..Default::default()
        }],
        ..Default::default()
    };
    st(&mut h).dialog = Some(Dialog::edit_connection(cfg));
    h.run_steps(3);
    h.get_by_label("SSH").click();
    h.run_steps(3);
    h.get_by_label("Private Key:");
    h.get_by_label("Passphrase:");
    shot(&mut h, "28-connection-ssh");
}

/// An unknown SSH server: the statement that needed the connection waits for the answer; "No" fails it.
#[test]
fn unknown_ssh_host_keys_are_confirmed_by_the_user() {
    let mut h = app();
    let mut cfg = rbeaver_core::ConnectionConfig::new("prod-postgres", rbeaver_core::Engine::Postgres);
    cfg.ssh.enabled = true;
    let id = cfg.id.clone();
    let s = st(&mut h);
    s.add_connection(cfg);
    let editor = s.new_editor(Some(id.clone()), "q".into(), "select 1".into());
    s.editors.get_mut(&editor).unwrap().running = true;
    s.queued.insert(id.clone(), vec![(editor, vec!["select 1".into()])]);
    let key = rbeaver_core::HostKeyPrompt {
        host: "bastion.internal".into(),
        port: 22,
        algorithm: "ssh-ed25519".into(),
        fingerprint: "SHA256:uNiVztksCsDhcc0u9e8BrDJkSvrSVLKfVgKmpGtA9zA".into(),
        key: String::new(),
    };
    let error = rbeaver_core::DriverError::HostKey(Box::new(key));
    s.events_tx.send(crate::worker::Event::ConnectFailed { conn: id.clone(), error }).unwrap();
    h.run_steps(3);
    h.get_by_label("SHA256:uNiVztksCsDhcc0u9e8BrDJkSvrSVLKfVgKmpGtA9zA");
    assert!(st(&mut h).editors[&editor].running, "still waiting for the answer");
    shot(&mut h, "29-ssh-host-key");
    h.get_by_label("No").click();
    h.run_steps(3);
    let s = st(&mut h);
    assert!(s.host_keys.is_empty());
    assert!(!s.editors[&editor].running);
    assert!(s.editors[&editor].error.as_ref().unwrap().contains("can't be established"));
}

/// A one-time code: asked for in a dialog, sent with the next attempt, forgotten when the connection is given up.
#[test]
fn ssh_servers_can_ask_for_a_code() {
    let mut h = app();
    let mut cfg = rbeaver_core::ConnectionConfig::new("prod-postgres", rbeaver_core::Engine::Postgres);
    cfg.ssh.enabled = true;
    let id = cfg.id.clone();
    let s = st(&mut h);
    s.add_connection(cfg);
    let q = rbeaver_core::SshQuestion {
        user: "deploy".into(),
        host: "bastion.internal".into(),
        port: 22,
        prompt: "Verification code:".into(),
        echo: false,
        rejected: true,
    };
    let ask = |s: &mut AppState| {
        let error = rbeaver_core::DriverError::SshQuestion(Box::new(q.clone()));
        s.events_tx.send(crate::worker::Event::ConnectFailed { conn: id.clone(), error }).unwrap();
    };
    ask(s);
    h.run_steps(3);
    st(&mut h).ssh_questions[0].2 = "123456".into();
    shot(&mut h, "45-ssh-question");
    h.get_by_label("OK").click();
    h.run_steps(1);
    assert_eq!(st(&mut h).ssh_answers.get(&id), Some(&vec![(q.key(), "123456".to_string())]));
    ask(st(&mut h));
    wait(&mut h, "the question again", |s| !s.ssh_questions.is_empty());
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    assert!(st(&mut h).ssh_questions.is_empty());
}

/// The SSH password follows the same rule as the database password: secret store only, gone with the connection.
#[test]
fn ssh_passwords_stay_in_the_secret_store() {
    let mut h = app();
    let s = st(&mut h);
    let mut cfg = rbeaver_core::ConnectionConfig::new("tunnelled", rbeaver_core::Engine::Postgres);
    cfg.ssh = rbeaver_core::SshConfig { enabled: true, password: "tunnel-pw".into(), ..Default::default() };
    let (id, key) = (cfg.id.clone(), crate::secrets::ssh_key(&cfg.id));
    s.add_connection(cfg.clone());
    assert_eq!(s.secrets.get(&key).as_deref(), Some("tunnel-pw"));
    let toml = std::fs::read_to_string(s.paths.as_ref().unwrap().connections_file()).unwrap();
    assert!(!toml.contains("tunnel-pw"));
    let mut reloaded = cfg.clone();
    reloaded.ssh.password.clear();
    s.fill_ssh_password(&mut reloaded);
    assert_eq!(reloaded.ssh.password, "tunnel-pw");

    // jump servers have their own, and it goes when they do
    let jump = rbeaver_core::SshConfig { host: "gate".into(), user: "me".into(), password: "jump-pw".into(), ..Default::default() };
    cfg.ssh.jumps = vec![jump];
    s.add_connection(cfg.clone());
    assert_eq!(s.secrets.get(&format!("{key}.me@gate:22")).as_deref(), Some("jump-pw"));
    assert!(!std::fs::read_to_string(s.paths.as_ref().unwrap().connections_file()).unwrap().contains("jump-pw"));
    cfg.ssh.jumps.clear();
    s.add_connection(cfg.clone());
    assert_eq!(s.secrets.get(&format!("{key}.me@gate:22")), None);

    cfg.ssh.save_credentials = false;
    s.add_connection(cfg.clone());
    assert_eq!(s.secrets.get(&key), None, "unticking Save credentials forgets the saved one");
    cfg.ssh.save_credentials = true;
    s.add_connection(cfg);
    s.delete_connection(&id);
    assert_eq!(s.secrets.get(&key), None);
}

/// Shift+Ctrl+N opens New Database Connection; it must not also match Ctrl+N (new script).
#[test]
fn shift_shortcuts_are_not_swallowed_by_their_plain_versions() {
    let mut h = app();
    let before = st(&mut h).editors.len();
    let key =
        |m: egui::Modifiers, k: egui::Key| egui::Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: m };
    h.input_mut().events.push(key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::N));
    h.run_steps(2);
    assert!(matches!(st(&mut h).dialog, Some(Dialog::Connection(_))), "Shift+Ctrl+N opens the connection wizard");
    assert_eq!(st(&mut h).editors.len(), before, "…and does not create a script");
    st(&mut h).dialog = None;
    h.input_mut().events.push(key(egui::Modifiers::COMMAND, egui::Key::N));
    h.run_steps(2);
    assert_eq!(st(&mut h).editors.len(), before + 1, "Ctrl+N alone creates a script");
}

/// Side panels keep their width while the app repaints and tabs open (they used to creep ~1 px narrower every frame),
/// and default to DBeaver's proportions at a typical 1280-px window.
#[test]
fn side_panels_keep_their_width() {
    let mut h = app_sized(&temp_dir(), false, [1280.0, 900.0]);
    let ctx = h.ctx.clone();
    let w = |ctx: &egui::Context, id: &str| {
        egui::containers::panel::PanelState::load(ctx, egui::Id::new(id)).map(|p| p.outer_rect.width()).unwrap()
    };
    h.run_steps(3);
    let (left, right) = (w(&ctx, "wb-left"), w(&ctx, "wb-right"));
    assert!((300.0..=340.0).contains(&left), "left panel ≈ 25% of the window, got {left}");
    assert!((230.0..=300.0).contains(&right), "right panel ≈ 22%, got {right}");
    st(&mut h).open_demo(&ctx, false);
    for _ in 0..3 {
        st(&mut h).open_new_script();
        h.run_steps(10);
    }
    assert_eq!((w(&ctx, "wb-left"), w(&ctx, "wb-right")), (left, right), "panels must not shrink as the app repaints");
}

fn click_at(h: &mut App<'_>, pos: egui::Pos2, times: usize) {
    h.input_mut().events.push(egui::Event::PointerMoved(pos));
    for _ in 0..times {
        for pressed in [true, false] {
            h.input_mut().events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
            h.step();
        }
    }
}

/// Double-clicking a table opens its data and leaves the tree alone; its chevron expands it (DBeaver).
#[test]
fn double_clicking_a_table_opens_it_without_expanding() {
    let mut h = app();
    let ctx = h.ctx.clone();
    let (_, conn) = open_demo(&mut h);
    let orders = format!("{conn}/Tables/orders");
    st(&mut h).expanded.insert(conn.clone());
    st(&mut h).expanded.insert(format!("{conn}/Tables"));
    h.run_steps(3);
    // rows are painted, not labelled: walk down the tree until `orders` gets selected
    let y = (100..500)
        .step_by(12)
        .map(|y| y as f32)
        .find(|y| {
            click_at(&mut h, egui::pos2(150.0, *y), 1);
            h.run_steps(15); // let the double-click window pass
            st(&mut h).nav_selected.as_deref() == Some(orders.as_str())
        })
        .expect("orders is in the tree");
    let editors = st(&mut h).editors.len();
    click_at(&mut h, egui::pos2(150.0, y), 2);
    h.run_steps(20);
    assert_eq!(st(&mut h).editors.len(), editors + 1, "double-click opens the table");
    assert!(!st(&mut h).expanded.contains(&orders), "…without expanding it");
    let left = egui::containers::panel::PanelState::load(&ctx, egui::Id::new("wb-left")).unwrap().outer_rect.left();
    // tables sit at depth 2: 3 px + 2 × 18 px indent, then the chevron
    click_at(&mut h, egui::pos2(left + 3.0 + 3.0 + 36.0 + 8.0, y), 1);
    h.run_steps(3);
    assert!(st(&mut h).expanded.contains(&orders), "the chevron expands it");
}

/// The results panel at ordinary and at minimum window sizes, with more tabs than fit.
#[test]
fn narrow_windows_keep_the_results_usable() {
    let value_w = |ctx: &egui::Context, id: u64| {
        egui::containers::panel::PanelState::load(ctx, egui::Id::new(("value-panel", id))).map(|p| p.outer_rect.width())
    };
    for (size, name, shows_value) in [([1280.0, 900.0], "26-narrow-1280", true), ([900.0, 560.0], "27-narrow-900", false)] {
        let mut h = app_sized(&temp_dir(), false, size);
        let ctx = h.ctx.clone();
        let (_, conn) = open_demo(&mut h);
        for _ in 0..6 {
            st(&mut h).open_new_script();
            h.step();
        }
        let id = run(&mut h, &conn, "SELECT * FROM orders ORDER BY id");
        st(&mut h).editors.get_mut(&id).unwrap().grid.selected = Some((0, 1));
        h.run_steps(3);
        shot(&mut h, name);
        let w = value_w(&ctx, id);
        assert_eq!(w.is_some(), shows_value, "{name}: value panel {w:?}");
        if let Some(w) = w {
            assert!(w < 220.0, "{name}: the Value panel leaves the grid most of the width, got {w}");
        }
        assert!(st(&mut h).editors[&id].value_panel, "{name}: hiding is automatic, the user's choice is kept");
    }
}

/// Click the widget called `label` with the mouse, as a user would.
fn press(h: &mut App<'_>, label: &str) {
    let at = h.get_by_label(label).rect().center();
    click_at(h, at, 1);
    h.run_steps(15); // let the double-click window pass
}

/// Every tab in the workbench can be picked and closed with the mouse, active or not.
#[test]
fn the_cross_closes_every_tab() {
    let mut h = app();
    let (_, conn) = open_demo(&mut h);
    for title in ["one.sql", "two.sql", "three.sql"] {
        st(&mut h).actions.push(Action::OpenEditor { conn: None, title: title.into(), sql: String::new(), run: false });
        h.run_steps(2);
    }
    let id = |h: &mut App<'_>, title: &str| st(h).editors.iter().find(|(_, d)| d.title == title).map(|(id, _)| *id);
    let two = id(&mut h, "two.sql").unwrap();
    press(&mut h, "<None> one.sql");
    let one = id(&mut h, "one.sql").unwrap();
    assert_eq!(st(&mut h).active_editor, Some(one), "a click picks the tab");
    press(&mut h, "Close <None> one.sql");
    assert_eq!(id(&mut h, "one.sql"), None, "the active tab closes");
    press(&mut h, "<None> two.sql");
    assert_eq!(st(&mut h).active_editor, Some(two));
    press(&mut h, "Close <None> three.sql");
    assert_eq!(id(&mut h, "three.sql"), None, "a tab in the background closes");
    assert_eq!(st(&mut h).active_editor, Some(two), "…and the one in front stays there");

    st(&mut h).actions.push(Action::OpenTable { conn: conn.clone(), schema: None, table: "orders".into() });
    h.run_steps(3);
    press(&mut h, "Close orders");
    assert!(st(&mut h).tables.is_empty(), "a table's tab closes");
    for view in [("Connections", Tab::Navigator), ("Projects", Tab::Projects), ("Files", Tab::Files), ("Chat", Tab::AiChat)] {
        assert!(h.state().has_tab(view.1));
        press(&mut h, view.0);
        press(&mut h, &format!("Close {}", view.0));
        assert!(!h.state().has_tab(view.1), "the {} view closes", view.0);
    }
    shot(&mut h, "60-views-closed");
}

/// The ✕ of a result closes that result only; with changed rows it asks first.
#[test]
fn the_cross_closes_results_and_the_value_panel() {
    let mut h = app();
    let (_, conn) = open_demo(&mut h);
    let id = run(&mut h, &conn, "SELECT 1 AS a");
    let ctx = h.ctx.clone();
    st(&mut h).run_statements(id, ["SELECT 1 AS a", "SELECT * FROM orders", "SELECT 3 AS c"].map(String::from).to_vec(), &ctx);
    wait(&mut h, "three results", |s| !s.editors[&id].running && s.editors[&id].results.len() == 3);
    h.run_steps(3);
    let left = |h: &mut App<'_>| st(h).editors[&id].results.iter().map(|r| r.sql.clone()).collect::<Vec<_>>();
    let view = |h: &mut App<'_>| st(h).editors[&id].view;
    assert_eq!(view(&mut h), ResultView::Result(2));

    press(&mut h, "Close Value");
    assert!(!st(&mut h).editors[&id].value_panel);
    assert!(h.query_by_label("Close Value").is_none(), "the panel is gone and stays away");
    st(&mut h).editors.get_mut(&id).unwrap().value_panel = true;
    h.run_steps(3);
    press(&mut h, "Hide the panel");
    assert!(!st(&mut h).editors[&id].value_panel);

    press(&mut h, "Close Results 1");
    assert_eq!(left(&mut h), ["SELECT * FROM orders", "SELECT 3 AS c"]);
    assert_eq!(view(&mut h), ResultView::Result(1), "the result on screen stays on screen");

    let doc = st(&mut h).editors.get_mut(&id).unwrap();
    doc.meta[0].changes.toggle_delete(&doc.results[0], 0);
    h.run_steps(2);
    press(&mut h, "Close orders 1");
    assert_eq!(left(&mut h).len(), 2, "changed rows aren't dropped without asking");
    shot(&mut h, "61-close-unsaved");
    press(&mut h, "Cancel");
    assert!(st(&mut h).dialog.is_none());
    assert_eq!(left(&mut h).len(), 2);
    st(&mut h).actions.push(Action::CloseTab(Tab::Editor(id)));
    h.run_steps(3);
    assert!(matches!(st(&mut h).dialog, Some(Dialog::ConfirmClose(Closing::Tab(_)))), "the same goes for the whole script");
    press(&mut h, "Close (Esc)");
    press(&mut h, "Close orders 1");
    press(&mut h, "Close without saving");
    assert_eq!(left(&mut h), ["SELECT 3 AS c"]);
    assert_eq!(view(&mut h), ResultView::Result(0));

    // rows that are still arriving belong to a position, so nothing closes meanwhile
    st(&mut h).editors.get_mut(&id).unwrap().running = true;
    h.run_steps(2);
    press(&mut h, "Close Results 1");
    assert_eq!(left(&mut h).len(), 1);
    st(&mut h).editors.get_mut(&id).unwrap().running = false;
    h.run_steps(2);
    press(&mut h, "Close Results 1");
    assert!(left(&mut h).is_empty(), "the last one closes too");
    shot(&mut h, "62-results-closed");
}

/// Maximise and minimise at the right of a tab strip, and a double click on a tab.
#[test]
fn tab_strip_buttons_answer_to_the_mouse() {
    let mut h = app();
    open_demo(&mut h);
    h.run_steps(3);
    let buttons = |h: &App<'_>, label: &str| h.get_all_by_label(label).map(|n| n.rect().center()).collect::<Vec<_>>();
    let strips = buttons(&h, "Maximize").len();
    assert_eq!(strips, 4, "Connections, Files, scripts, Chat");
    let editors = |h: &App<'_>| h.get_by_label_contains("Close <").rect().center();
    let right_of =
        |h: &App<'_>, x: f32, label: &str| buttons(h, label).into_iter().filter(|p| p.x > x).min_by(|a, b| a.x.total_cmp(&b.x)).unwrap();
    let at = editors(&h);
    let max = right_of(&h, at.x, "Maximize");
    click_at(&mut h, max, 1);
    h.run_steps(15);
    assert_eq!(buttons(&h, "Maximize").len(), 1, "only the scripts are left");
    let at = editors(&h);
    let min = right_of(&h, at.x, "Minimize");
    click_at(&mut h, min, 1);
    h.run_steps(15);
    assert_eq!(buttons(&h, "Maximize").len(), strips, "back again");
    let tab = editors(&h) - egui::vec2(40.0, 0.0);
    click_at(&mut h, tab, 2);
    h.run_steps(15);
    assert_eq!(buttons(&h, "Maximize").len(), 1, "a double click maximises");
}

/// The ✕ at the top right of every dialog that has one.
#[test]
fn the_cross_closes_every_dialog() {
    let mut h = app();
    let (id, conn) = open_demo(&mut h);
    let place = crate::compare::CompareForm::new(false, Default::default());
    let cfg = st(&mut h).connection(&conn).unwrap().clone();
    let dialogs = vec![
        ("new connection", Dialog::new_connection()),
        ("connection settings", Dialog::edit_connection(cfg)),
        ("delete", Dialog::ConfirmDelete(conn.clone())),
        ("unsaved", Dialog::ConfirmClose(Closing::Tab(Tab::Editor(id)))),
        ("AI settings", Dialog::ai_settings(st(&mut h))),
        ("mock data", Dialog::MockData(MockForm { conn: conn.clone(), schema: None, table: "orders".into(), rows: 100 })),
        ("compare", Dialog::Compare(Box::new(place))),
        ("git", Dialog::Git(GitForm::new(&temp_dir(), false, None))),
        ("shortcuts", Dialog::Shortcuts),
        ("about", Dialog::About(AboutTab::About)),
    ];
    for (name, dialog) in dialogs {
        st(&mut h).dialog = Some(dialog);
        h.run_steps(5);
        press(&mut h, "Close (Esc)");
        assert!(st(&mut h).dialog.is_none(), "{name}");
    }
    assert!(st(&mut h).connection(&conn).is_some() && st(&mut h).editors.contains_key(&id), "closing a question does nothing else");
}

/// The arrow keys walk through the navigator, and a filter that finds nothing says so.
#[test]
fn the_navigator_works_with_the_keyboard() {
    let mut h = app();
    let (_, conn) = open_demo(&mut h);
    st(&mut h).expanded.insert(conn.clone());
    st(&mut h).expanded.remove(&format!("{conn}/Tables"));
    st(&mut h).nav_selected = Some(conn.clone());
    h.state_mut().wb.focused = crate::workbench::Stack::Left;
    h.ctx.memory_mut(|m| m.request_focus(egui::Id::new("nav-tree")));
    h.run_steps(2);
    let at = |h: &mut App<'_>| st(h).nav_selected.clone().unwrap();
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    assert_eq!(at(&mut h), format!("{conn}/Tables"));
    h.key_press(Key::ArrowRight);
    h.run_steps(2);
    assert!(st(&mut h).expanded.contains(&format!("{conn}/Tables")));
    h.key_press(Key::ArrowRight);
    h.run_steps(2);
    let first = at(&mut h);
    assert!(first.starts_with(&format!("{conn}/Tables/")), "{first}");
    shot(&mut h, "63-navigator-keyboard");
    let before = h.state().wb.editors.len();
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(h.state().wb.editors.len(), before + 1, "Enter opens the table");

    st(&mut h).nav_filter = "nothing-is-called-this".into();
    h.run_steps(2);
    h.get_by_label_contains("Nothing matches");
    shot(&mut h, "64-navigator-no-match");
    press(&mut h, "Clear filter");
    h.run_steps(2);
    assert!(h.query_by_label_contains("Nothing matches").is_none());
}

/// Clicking a cell gives the grid the keyboard: arrows move, Enter edits, Esc gives up.
#[test]
fn the_grid_works_with_the_keyboard() {
    let mut h = app();
    let (_, conn) = open_demo(&mut h);
    let id = run(&mut h, &conn, "SELECT * FROM orders");
    h.run_steps(3);
    st(&mut h).editors.get_mut(&id).unwrap().grid.selected = Some((0, 1));
    h.ctx.memory_mut(|m| m.request_focus(egui::Id::new(("grid", id, 0usize))));
    h.run_steps(2);
    for key in [Key::ArrowDown, Key::ArrowRight, Key::ArrowRight] {
        h.key_press(key);
        h.run_steps(2);
    }
    assert_eq!(st(&mut h).editors[&id].grid.selected, Some((1, 3)));
    h.key_press(Key::End);
    h.run_steps(3);
    h.run_steps(20);
    assert!(st(&mut h).editors[&id].grid.sideways > 0.0, "the last column is scrolled into view");
    let columns = st(&mut h).editors[&id].results[0].columns.len();
    assert_eq!(st(&mut h).editors[&id].grid.selected, Some((1, columns)));
    shot(&mut h, "65-grid-scrolled-sideways");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert!(st(&mut h).editors[&id].grid.editing.is_some());
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(st(&mut h).editors[&id].grid.editing.is_none());
    assert!(st(&mut h).editors[&id].meta[0].changes.is_empty());
}

/// A message about something that worked goes away by itself; an error waits to be read.
#[test]
fn only_errors_stay_on_screen() {
    let mut h = app();
    st(&mut h).toast = Some(("Saved".into(), true));
    h.run_steps(30);
    assert!(st(&mut h).toast.is_some());
    h.run_steps(300);
    assert!(st(&mut h).toast.is_none());
    st(&mut h).toast = Some(("Couldn't save: the disk is full".into(), false));
    h.run_steps(300);
    assert!(st(&mut h).toast.is_some());
    press(&mut h, "Dismiss");
    assert!(st(&mut h).toast.is_none());
}

/// The wizard's categories and filter always leave something selected that Next can open.
#[test]
fn the_connection_wizard_filters_databases() {
    let mut h = app();
    st(&mut h).dialog = Some(Dialog::new_connection());
    h.run_steps(3);
    press(&mut h, "Embedded");
    assert!(h.query_by_label("PostgreSQL").is_none());
    shot(&mut h, "66-wizard-embedded");
    h.key_press(Key::Enter);
    h.run_steps(3);
    h.get_by_label("Path:");
    shot(&mut h, "67-wizard-file");
    press(&mut h, "< Back");
    h.run_steps(2);
    press(&mut h, "Cancel");
    assert!(st(&mut h).dialog.is_none());
}

/// The dialogs and editors once more in the dark theme, to look at.
#[test]
fn dark_screens() {
    let mut h = app();
    let (_, conn) = open_demo(&mut h);
    st(&mut h).set_theme(Theme::Dark);
    st(&mut h).actions.push(Action::OpenTable { conn: conn.clone(), schema: None, table: "orders".into() });
    wait(&mut h, "table info", |s| s.tables.values().any(|t| t.info.is_some()));
    h.run_steps(2);
    shot(&mut h, "70-dark-table");
    h.get_by_label("Diagram").click();
    wait(&mut h, "relations", |s| s.diagrams.values().all(|d| d.fks.is_some()));
    h.run_steps(3);
    shot(&mut h, "71-dark-diagram");
    st(&mut h).dialog = Some(Dialog::new_connection());
    h.run_steps(3);
    shot(&mut h, "72-dark-wizard");
    press(&mut h, "Next >");
    h.run_steps(3);
    shot(&mut h, "73-dark-settings");
    for (name, dialog) in [
        ("74-dark-about", Dialog::About(crate::dialogs::AboutTab::About)),
        ("75-dark-delete", Dialog::ConfirmDelete(conn.clone())),
        ("76-dark-shortcuts", Dialog::Shortcuts),
    ] {
        st(&mut h).dialog = Some(dialog);
        h.run_steps(3);
        shot(&mut h, name);
    }
    let prefs = Dialog::preferences(st(&mut h));
    st(&mut h).dialog = Some(prefs);
    h.run_steps(3);
    shot(&mut h, "77-dark-preferences");
    st(&mut h).dialog = None;
    h.run_steps(2);
}

fn right_click(h: &mut App<'_>, at: egui::Pos2) {
    h.input_mut().events.push(egui::Event::PointerMoved(at));
    for pressed in [true, false] {
        let event = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
        h.input_mut().events.push(event);
        h.step();
    }
    h.run_steps(4);
}

/// The menus that have no other picture: tree, grid, menu bar and a drop-down.
#[test]
fn menus_open() {
    let mut h = app();
    let (_, conn) = open_demo(&mut h);
    run(&mut h, &conn, "SELECT * FROM orders");
    h.run_steps(3);
    let left = egui::containers::panel::PanelState::load(&h.ctx.clone(), egui::Id::new("wb-left")).unwrap().outer_rect.left();
    right_click(&mut h, egui::pos2(left + 90.0, 222.0));
    h.get_by_label_contains("ER diagram");
    shot(&mut h, "80-menu-tree");
    h.key_press(Key::Escape);
    h.run_steps(3);
    right_click(&mut h, egui::pos2(600.0, 620.0));
    shot(&mut h, "81-menu-grid");
    h.key_press(Key::Escape);
    h.run_steps(3);
    let at = h.get_by_label("Database").rect().center();
    click_at(&mut h, at, 1);
    h.run_steps(4);
    shot(&mut h, "82-menu-bar");
    h.key_press(Key::Escape);
    h.run_steps(3);
    let mut form = PrefsForm::new(st(&mut h));
    form.page = Page::Appearance;
    st(&mut h).dialog = Some(Dialog::Preferences(Box::new(form)));
    h.run_steps(3);
    let at = h.get_by_role(egui::accesskit::Role::ComboBox).rect().center();
    click_at(&mut h, at, 1);
    h.run_steps(4);
    shot(&mut h, "83-drop-down");
}

/// Our own themes: each can be chosen, is remembered, and has a picture of the workspace, a diagram and a dialog.
#[test]
fn our_own_themes() {
    let mut h = app();
    let (_, conn) = open_demo(&mut h);
    run(&mut h, &conn, "-- orders that are late\nSELECT id, status, total FROM orders WHERE total > 100 AND status = 'shipped'");
    let own = Theme::ALL.into_iter().skip_while(|t| *t != Theme::FIRST_OWN);
    for (i, theme) in own.enumerate() {
        st(&mut h).set_theme(theme);
        h.run_steps(3);
        assert_eq!(rbeaver_ui::theme::current(&h.ctx), theme);
        shot(&mut h, &format!("{}-theme-{}", 90 + i, theme.key()));
        let mut form = PrefsForm::new(st(&mut h));
        assert_eq!(form.draft.theme, theme.key());
        form.page = Page::Appearance;
        st(&mut h).dialog = Some(Dialog::Preferences(Box::new(form)));
        h.run_steps(3);
        shot(&mut h, &format!("{}-theme-{}-preferences", 90 + i, theme.key()));
        st(&mut h).dialog = None;
    }
    st(&mut h).actions.push(Action::OpenTable { conn, schema: None, table: "orders".into() });
    wait(&mut h, "table info", |s| s.tables.values().any(|t| t.info.is_some()));
    h.get_by_label("Diagram").click();
    wait(&mut h, "relations", |s| s.diagrams.values().all(|d| d.fks.is_some()));
    h.run_steps(3);
    shot(&mut h, "94-theme-forest-diagram");
}

/// "Connect by: URL" fills the fields, and driver properties are saved with the connection.
#[test]
fn connection_url_and_driver_properties() {
    use egui::accesskit::Role;
    let mut h = app();
    st(&mut h).dialog = Some(Dialog::new_connection());
    h.run_steps(3);
    press(&mut h, "Next >");
    h.run_steps(3);
    shot(&mut h, "95-connect-by-host");
    press(&mut h, "URL");
    h.run_steps(2);
    let shown = "jdbc:postgresql://localhost:5432/";
    let typed = |h: &mut App<'_>, role: Role, find: &str, text: &str| {
        let at = h.get_all_by_role(role).find(|n| n.value().as_deref() == Some(find)).expect("the field").rect().center();
        click_at(h, at, 1);
        h.key_press_modifiers(Modifiers::COMMAND, Key::A);
        h.run_steps(1);
        h.event(egui::Event::Text(text.into()));
        h.run_steps(3);
    };
    typed(&mut h, Role::TextInput, shown, "jdbc:postgresql://");
    shot(&mut h, "95-connect-bad-url");
    h.get_by_label("The URL has no host");
    let url = "jdbc:postgresql://db.invalid:6543/shop?user=app&gssEncMode=disable";
    typed(&mut h, Role::TextInput, "jdbc:postgresql://", url);
    h.get_by_label("Not used by RBeaver: gssEncMode");
    shot(&mut h, "96-connect-by-url");
    press(&mut h, "Driver properties");
    h.run_steps(3);
    let field = |h: &App<'_>| h.get_by_role_and_label(Role::TextInput, "connectTimeout").rect().center();
    for (text, ok) in [("soon", false), ("1", true)] {
        let at = field(&h);
        click_at(&mut h, at, 1);
        h.key_press_modifiers(Modifiers::COMMAND, Key::A);
        h.run_steps(1);
        h.event(egui::Event::Text(text.into()));
        h.run_steps(3);
        assert_eq!(h.query_by_label_contains("should be a whole number").is_none(), ok);
    }
    shot(&mut h, "97-driver-properties");
    press(&mut h, "Finish");
    h.run_steps(2);
    let c = st(&mut h).connections.last().cloned().unwrap();
    assert_eq!((c.host.as_str(), c.port, c.database.as_str(), c.user.as_str()), ("db.invalid", Some(6543), "shop", "app"));
    assert_eq!((c.name.as_str(), c.property("connectTimeout")), ("PostgreSQL@db.invalid", "1"));
}
