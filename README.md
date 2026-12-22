# RBeaver

**Open-source native database client, written from scratch in pure Rust.** A fast DBeaver
replacement with DBeaver's layout and shortcuts, GPU-rendered with egui/eframe — no JVM,
no web view, no Electron. Part of the ArtCraft "Crafting Apps" family.

> Status: **v0.1 in development.** SQLite is tested end to end. The PostgreSQL and MySQL/MariaDB drivers are written and
> unit-tested but have not been run against live servers yet (and have no TLS yet).
> See [`PROGRESS.md`](PROGRESS.md) for the live checklist.

## Try it

```sh
cargo run --release -p rbeaver-app            # opens the welcome screen
cargo run --release -p rbeaver-app -- --demo  # creates a sample "shop" SQLite database and runs a query
cargo run --release -p rbeaver-app -- --portable ./rc-data --demo   # keep config/data/passwords out of your profile
```

Flags: `--demo`, `--no-splash`, `--portable <dir>`, `--version`, `--help`.
Without a terminal, logs go to `rbeaver.log` and panics to `crash.log` in the data directory
(`~/.local/share/rbeaver` on Linux, or `<dir>/data` in portable mode).

Linux needs the usual windowing dev packages (`libxkbcommon`, `wayland`, `libx11`).

## What works today

- Dockable workspace (drag tabs to rearrange): Database Navigator · SQL editors · Record panel,
  plus menu bar, toolbar and status bar in the DBeaver arrangement.
- Three themes — **Pro** (dark), **Studio** (light), **Classic** (DBeaver/Eclipse) — switchable at runtime
  (Window ▸ Theme or Preferences).
- Connections saved as TOML in your config dir; New/Edit connection wizard with engine picker.
- SQLite driver: navigator with tables (row counts), views, indexes, triggers and columns (PK marked),
  filter box, context menus, double-click a table to read its data.
- PostgreSQL driver: schemas → tables / views / materialized views / indexes / functions / sequences,
  cursor-based fetching (only the fetch size is transferred), server-side cancel.
- MySQL / MariaDB driver: databases → tables / views / indexes / routines, `KILL QUERY` cancel.
- SQL editor: syntax highlighting, line numbers, current line, bracket matching, schema-aware autocomplete,
  SQL formatter, background execution with cancel, execution log, multiple result sets, explain plan,
  persistent searchable query history.
- Result grid: virtualized rows, resizable columns, click-to-sort, type-aware cells (NULL, numbers, bool, dates, JSON),
  record view of the selected row.
- Editing data: double-click a cell in a single-table result (`SELECT * FROM table …` with a primary key), add / delete
  rows, pending changes highlighted, SQL preview, **Save** applies everything in one transaction or nothing at all.
- Filter bar (`WHERE …`) on table results; export to CSV / TSV / JSON / Markdown / SQL INSERT / XLSX (clipboard or file).
- Transactions: Auto or Manual commit per connection, Commit / Rollback buttons with a pending counter.
- Table editor tab (Columns / Keys / Indexes / DDL, read-only) and ER diagram tab (drag tables, pan, click to highlight).
- Passwords in the OS keychain (never in `connections.toml`); import connections from DBeaver (File ▸ Import).
- Splash screen and an About dialog with credits and system details.

## Shortcuts (DBeaver-compatible)

| Action | Keys |
|---|---|
| Execute statement under caret / selection | `Ctrl+Enter` |
| Execute script | `Alt+X` |
| Explain plan | `Ctrl+Shift+E` |
| Cancel query | `Ctrl+Shift+Backspace` |
| New SQL script | `Ctrl+]` |
| Toggle line comment | `Ctrl+/` |
| New connection | `Ctrl+Shift+N` |
| Content assist (autocomplete) | `Ctrl+Space` |
| Format SQL | `Ctrl+Shift+F` |
| Commit / Rollback (manual mode) | `Ctrl+Alt+C` / `Ctrl+Alt+R` |
| Search objects | `Ctrl+Shift+O` |
| Refresh navigator | `F5` |
| Close tab | `Ctrl+W` |

## Layout of the repo

```
crates/
  rbeaver-core     connection model, TOML config, Driver trait, SQL tokenizer/formatter, autocomplete,
                    change sets (grid edits → DML), export, history, DBeaver import
  rbeaver-drivers  engine drivers (SQLite, PostgreSQL, MySQL/MariaDB) + demo database
  rbeaver-ui       theme tokens (generated from docs/VISION.md), fonts, icons, highlighting, grid
  rbeaver-app      the `rbeaver` binary: workspace, navigator, editor, dialogs
design/figcraft     generator for the FigCraft design file (see below)
docs/VISION.md      product vision + the design-token table (single source of truth for colours)
assets/             app icon (SVG + PNGs) and bundled fonts (Inter, JetBrains Mono — SIL OFL)
```

## Design

The UI is designed in **FigCraft**. `design/figcraft/build_design.py` reads the token table in
`docs/VISION.md`, scripts FigCraft headless and writes `~/Documents/rbeaver-design/RBeaver.figcraft`
(pages: Design system, Workspace ×3 themes, Connection dialog, Table editor, Data grid, ER diagram,
Preferences, Welcome) plus PNG renders. Colours are FigCraft variables with Pro/Studio/Classic modes,
so the same frames switch theme by changing the mode.

```sh
python3 design/figcraft/build_design.py
```

## Licence

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
# rbeaver
