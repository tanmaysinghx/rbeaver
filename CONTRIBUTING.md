# Contributing to RBeaver

1. Read [`docs/VISION.md`](docs/VISION.md) (product + design tokens) and [`PROGRESS.md`](PROGRESS.md).
2. Pick the first unchecked item of the current phase (or open an issue to discuss something else).
3. When it's done: tick it in `PROGRESS.md` and add a dated line to the Log.

## Ground rules

- **Pure Rust.** No web views, no Electron, no JVM.
- **DBeaver's UI, exactly.** Layout, menus, wording and shortcuts match DBeaver 26.3. The FigCraft file
  (`design/figcraft/build_design.py`) is the spec: change it first, then the code, and check both against the
  screenshots in `design/reference/`. Never copy DBeaver's logo, artwork or code.
- **Colours come only from the token table** in `docs/VISION.md`. `crates/rbeaver-ui/build.rs`
  turns it into `Tokens` constants; widgets read `rbeaver_ui::theme::tokens(ctx)`. Never write a
  hex value in a widget — add a token row instead (and regenerate the FigCraft file).
- **The UI never blocks on the database.** Drivers run on a worker thread per connection
  (`crates/rbeaver-app/src/worker.rs`); the UI sends requests and drains events.

## Before you push

```sh
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test --all
# end-to-end UI tests render headlessly (wgpu); keep the screenshots to look at them:
RBEAVER_SHOTS=/tmp/rbeaver-shots cargo test -p rbeaver-app
# driver tests against real servers (skipped when unset):
RBEAVER_PG_TEST=postgres://user:pass@localhost/postgres RBEAVER_MYSQL_TEST=mysql://root:pass@localhost:3306/test cargo test -p rbeaver-drivers live_server
```

CI runs the same on Linux, macOS and Windows.

## Adding a driver

Implement `rbeaver_core::Driver` in `crates/rbeaver-drivers/src/<engine>.rs`, wire it into
`rbeaver_drivers::connect` and `is_supported`, and add tests that run without a server where possible.
