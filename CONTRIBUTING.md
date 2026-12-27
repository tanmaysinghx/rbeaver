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

CI runs the same on Linux and Windows, unless only the website or the guide changed. macOS is tested for releases and when the
workflow is started by hand.

## Making a release

Merge into `main`. When the app changed since the last release, the pipeline (`.github/workflows/pipeline.yml`) tests it, builds
the Windows and Linux downloads, publishes them as a GitHub release and publishes the website again, which then shows the new
version. Changes to the website, the guide or the `.md` files in the main folder alone don't make a release.

The version is the last release's plus one: v0.2.0, v0.2.1, and so on. It is written into the build only, so `Cargo.toml` doesn't
change. For a bigger step set `version` in `Cargo.toml` (for example 0.3.0) and run `cargo check` so `Cargo.lock` follows. A
version with a hyphen (`0.3.0-beta.1`) becomes a pre-release, which the download buttons skip; take it out again for the next merge.

A newer push to `main` replaces the run in progress, and its release has the changes of both. macOS is built in a run of its own
after the release: its download is added when it is done, and until then the website says "Coming soon". If that run fails, use
"Re-run failed jobs"; the release isn't affected. To try packaging without releasing, run the workflow by hand from the Actions tab.

## The website

`site/` is an Angular app. `npm install` and `npm start` in that folder run it locally; every push to `main` publishes it.
Every page is rendered to HTML when the site is built, so GitHub Pages can serve it without a server.

The documentation is Markdown in `docs/guide/`. Change it together with what it describes. `site/tools/prepare.mjs` turns it
into pages, the search index and the sitemap, and stops the build when a link, section or picture doesn't exist. A new page
also goes into the list `GROUPS` in that file. Pictures are `.webp` files in `site/public/img/docs/`, cut from the
screenshots that the UI tests make.

The download buttons show only when a release exists: the pipeline passes its tag as `RELEASE`. To see them locally, run
`RELEASE=v0.2.0 RELEASE_MACOS=true npm start`.

## Adding a driver

Implement `rbeaver_core::Driver` in `crates/rbeaver-drivers/src/<engine>.rs`, wire it into
`rbeaver_drivers::connect` and `is_supported`, and add tests that run without a server where possible.
