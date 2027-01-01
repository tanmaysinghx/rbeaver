<div align="center">

<img src="assets/icon/png/rbeaver-256.png" width="128" alt="RBeaver icon">

# RBeaver

**DBeaver's interface, rewritten in pure Rust.**

A native, GPU-rendered database client that looks and works like DBeaver Community, with the same layout, menus,
colours and shortcuts, and no JVM.

[Website](https://rbeaver.tanmaysinghx.com/) · [Documentation](https://rbeaver.tanmaysinghx.com/docs/) · [Features](#features) · [Install](#install) · [Shortcuts](#keyboard-shortcuts) · [Status](#project-status) · [Contributing](#contributing)

</div>

![RBeaver main window: Connections tree, SQL editor and result grid](docs/screenshots/workspace-light.png)

<details>
<summary>Dark theme</summary>

![RBeaver main window in the Dark theme](docs/screenshots/workspace-dark.png)

</details>

## Why

DBeaver is the database client many developers already know, but it is a large Eclipse/JVM application. RBeaver
keeps everything you already know, so there's nothing to relearn, and replaces what's underneath:

- **Native Rust**, rendered with [egui](https://github.com/emilk/egui) on wgpu. No JVM, no Electron, no web view.
- **Same screen.** The UI is measured against screenshots of DBeaver 26.3 (the main window is done, the other screens
  are in progress), and the colours come from DBeaver's own theme definitions.
- **Same muscle memory.** DBeaver's menu structure, toolbar order and keyboard shortcuts.

## Features

**Connections and navigation**
- SQLite, PostgreSQL, MySQL, MariaDB, Oracle, SQL Server, ClickHouse and DuckDB drivers, each running on its own background thread so the UI never blocks.
- Connections tree: databases → schemas → tables, views, indexes, functions, sequences and triggers, with a filter box
  and a "connected only" toggle.
- Query CSV, Parquet and JSON files with SQL: make a DuckDB connection to the file, or to a folder of them.
- Join tables of several connections: in a script on a DuckDB connection, write `FROM "Connection name"."schema"."table"`.
- TLS (PostgreSQL, MySQL, MariaDB) and SSH tunnels, set up on DBeaver's own connection tabs.
- Team connections: name a shared file in **Preferences** (for example in a Git repository) and its connections appear next to
  your own. The file never holds passwords or user names.
- Passwords live in the OS keychain (Secret Service, macOS Keychain, Windows Credential Manager), never in config files.
- Import your existing connections from DBeaver (File ▸ Import).

**SQL editor**
- DBeaver's highlighting, including semantic colours: tables and their aliases, columns, and derived column names
  resolved against the connected schema.
- Statement bars in the gutter, bracket matching, schema-aware autocomplete (`Ctrl+Space`), SQL formatter.
- Execute the statement under the caret (`Ctrl+Enter`) or the whole script (`Alt+X`), explain plan, cancel.
- Scripts are real `.sql` files (`Script.sql`, `Script-1.sql`, …), listed under **Files ▸ Scripts**.
- Execution log and persistent, searchable query history.
- Commit your scripts to Git, see what changed and open older versions (menu of the **Scripts** folder).

**Results**
- Virtualised grid with DBeaver's look: row numbers, type badges, thousands separators, sorting, resizable columns.
- Grid / Text / Record presentations, Value panel, filter box that adds conditions on top of your query's own `WHERE`.
- Results load page by page as you scroll, or all at once with **Fetch all data**.
- Edit data in place: change cells, add or delete rows, preview the generated SQL, then **Save** in one transaction.
  Either every change is applied or none is.
- **Table editor** with DBeaver's pages: Properties (columns, keys, foreign keys, indexes, references, DDL), Data and Diagram. New and
  deleted columns and foreign keys are collected; **Save** opens their script.
- **ER diagram**: right-click to add or delete tables, columns and foreign keys; **Generate SQL** writes the script.
- **Compare schemas…** and **Compare data…** write the script that makes one side like the other, for you to review and run.
- Fill tables with made-up rows that respect foreign keys (**Generate mock data…** in the menu of a table).
- Export to CSV, TSV, JSON, Markdown, SQL `INSERT` or XLSX, to the clipboard or a file.

**Database work**
- Auto-commit or manual transactions per connection, with Commit / Rollback and a pending-statement counter.
- Table view (columns, keys, indexes, DDL) and an ER diagram of a schema.
- Open the source of procedures, functions and triggers, edit it and save it back.

**Look and feel**
- DBeaver's **Light** and **Dark** themes (Window ▸ Appearance).
- Four themes of our own with the same layout: **Sand** (light), **Ember**, **Midnight** and **Forest** (dark).
- Noto Sans / Noto Sans Mono, the fonts DBeaver renders with on a default Linux desktop.

## Install

Downloads are on the [website](https://rbeaver.tanmaysinghx.com/#download) and the
[releases page](https://github.com/tanmaysinghx/rbeaver/releases):

| System | Files |
|---|---|
| Windows 10 or 11, x64 | installer (no administrator needed) or `.zip` |
| macOS 11 or newer, Apple silicon and Intel | `.dmg` (coming soon) |
| Linux x64, Ubuntu 22.04 / Debian 12 or newer | `.AppImage`, `.deb` or `.tar.gz` |

They aren't signed by a registered publisher yet, so Windows and macOS ask for permission on the first start:
**More info ▸ Run anyway** on Windows, **System Settings ▸ Privacy & Security ▸ Open Anyway** on macOS.

## Build and run

To build it yourself you need Rust 1.95 or newer and a C and C++ compiler (for the bundled
SQLite and DuckDB, and the Oracle driver's crypto library). The first build takes a while, about 15 minutes on a desktop
computer, most of it for DuckDB.

```sh
git clone https://github.com/tanmaysinghx/rbeaver
cd rbeaver
cargo run --release -p rbeaver-app
```

To try it without a database server, open the bundled sample shop database with **Help ▸ Create Sample Database**,
or start it straight away:

```sh
cargo run --release -p rbeaver-app -- --demo
```

**Linux** needs the usual windowing development packages. On Debian/Ubuntu:

```sh
sudo apt install libxkbcommon-dev libwayland-dev libx11-dev libxcursor-dev libxrandr-dev libxi-dev
```

### Command-line options

| Option | What it does |
|---|---|
| `--demo` | Create (if needed) and open the sample SQLite database, and run a query |
| `--portable <dir>` | Keep config, scripts, history and window state in `<dir>`; passwords stay in memory only |
| `--no-splash` | Skip the splash screen |
| `-V`, `--version` | Print the version |
| `-h`, `--help` | Print help |

### Queries from the command line

`rbeaver-cli` comes with every download except the `.AppImage`. It uses the connections saved in RBeaver, with the passwords from
the keychain (or from the `RBEAVER_PASSWORD` variable):

```sh
rbeaver-cli list
rbeaver-cli tables "Shop"
rbeaver-cli query "Shop" "SELECT * FROM orders" --limit 20
rbeaver-cli query "Shop" --file report.sql --output report.csv
```

It writes tables for reading, CSV, TSV, JSON, Markdown or `INSERT` statements. As in the app, `DELETE` and `UPDATE` without
`WHERE`, `TRUNCATE` and `DROP` need a yes (`--force`), and sensitive columns of production connections are hidden
(`--show-sensitive` shows them). `rbeaver-cli --help` lists every option.

### Where RBeaver keeps its files

| What | Linux | macOS | Windows |
|---|---|---|---|
| Connections, settings | `~/.config/rbeaver/` | `~/Library/Application Support/dev.ArtCraft.RBeaver/` | `%APPDATA%\ArtCraft\RBeaver\config\` |
| Scripts, query history, logs | `~/.local/share/rbeaver/` | same as above | `%APPDATA%\ArtCraft\RBeaver\data\` |

If a config file can't be read, RBeaver moves it aside as `<file>.corrupt-<timestamp>` instead of overwriting it.
When there's no terminal, logs go to `rbeaver.log` and crash reports to `crash.log` in the data folder.

## Keyboard shortcuts

DBeaver's defaults:

| Action | Shortcut |
|---|---|
| Execute statement under the caret (or the selection) | `Ctrl+Enter` |
| Execute script | `Alt+X` |
| Explain execution plan | `Shift+Ctrl+E` |
| Cancel the running query | `Shift+Ctrl+Backspace` |
| New SQL script | `Ctrl+]` |
| Open SQL script | `F3` / `Ctrl+O` |
| Save / Save all | `Ctrl+S` / `Shift+Ctrl+S` |
| SQL assist (autocomplete) | `Ctrl+Space` |
| Format SQL | `Shift+Ctrl+F` |
| Toggle line comment | `Ctrl+/` |
| New database connection | `Shift+Ctrl+N` |
| Open database object | `Shift+Ctrl+D` |
| Commit / Rollback (manual mode) | `Ctrl+4` / `Ctrl+8` (also `Ctrl+Alt+C` / `Ctrl+Alt+R`) |
| Refresh | `F5` |
| Close tab | `Ctrl+W` |

The full list is under **Help ▸ Show Active Keybindings**.

## Project status

RBeaver is **pre-release**. Not production-ready yet:

- **Oracle** support is new and **completely untested**: it compiles, but hasn't been run against a server. It uses Oracle's
  own `oracledb` crate (a beta; Oracle 12.1 and later, no Oracle client needed). Cancelling a running statement needs
  Oracle 18c or later and the `ALTER SYSTEM` privilege; without them only the fetching of rows can be stopped.
- **SQLite** is tested end to end. **MySQL** (8.0, 8.4), **MariaDB** (11.4) and **PostgreSQL** (17) pass a short set
  of tests on real servers.
- **SQL Server** has not been run against a real server yet, only against a stand-in used by the tests. On Windows, leave the
  user empty to sign in with your own account, or enter `DOMAIN\user`. A named instance goes into the host: `server\SQLEXPRESS`.
  The navigator shows one database, the one you connect to. A script is split at `GO` lines; `GO 5` isn't supported. "Verify CA"
  also checks the server's name.
- **ClickHouse** is used through its HTTP interface. Reading, browsing and cancelling are tested on a public server; writing,
  SSH tunnels and own certificates aren't tested yet.
- **DuckDB** is built in (2.0). A table joined from another connection is copied into memory first, whole, up to a million
  rows, again each time the statement is run. This works in the app, not in `rbeaver-cli`.
- **TLS** (PostgreSQL, MySQL, MariaDB: prefer / require / verify-ca / verify-full, client certificates) is implemented.
  On live MySQL, MariaDB and PostgreSQL servers the encrypted and unencrypted modes work and verify-full rejects an untrusted
  certificate.
- **SSH tunnels** (password, private key or SSH agent, jump servers, one-time codes; host key checked against `~/.ssh/known_hosts`) are tested against an SSH
  server inside the test suite, not yet against a real one.
- The **main window** matches DBeaver. The ER diagram and the connection wizard are being
  rebuilt to match next.
- Menu items for features that don't exist yet are shown disabled.

[`PROGRESS.md`](PROGRESS.md) is the live checklist.

## How it's built

```
crates/
  rbeaver-core      connection model, config, Driver trait, SQL tokenizer/formatter, autocomplete,
                    grid edits → DML, export, history, script files, DBeaver import
  rbeaver-drivers   SQLite, PostgreSQL, MySQL/MariaDB, Oracle, SQL Server, ClickHouse and DuckDB drivers, plus the sample database
  rbeaver-ui        theme tokens, fonts, icons, SQL highlighting, the result grid
  rbeaver-app       the `rbeaver` binary: workbench, menus, navigator, editor, dialogs; and `rbeaver-cli`
design/figcraft     generator for the FigCraft design file (the UI spec)
design/reference    screenshots of DBeaver 26.3 that the design and the app are checked against
docs/guide          the documentation, shown on the website
docs/VISION.md      product vision and the colour-token table
packaging           scripts for the Windows, macOS and Linux downloads
site                the website, an Angular app (`npm install`, then `npm start`)
.github/workflows   one pipeline: tests, the website and the downloads
```

- **Design first.** The UI spec is a FigCraft file generated by `design/figcraft/build_design.py`; the app is
  implemented to match it. Both are checked against the reference screenshots in `design/reference/`.
- **One source of colour.** Every colour is a token in [`docs/VISION.md`](docs/VISION.md), each one traced to the
  DBeaver or Eclipse theme definition it came from. A build script turns the table into Rust constants, and widgets
  never hard-code a colour.
- **Nothing blocks the UI.** Each connection runs on a worker thread; the UI sends requests and draws whatever has
  arrived.

## Contributing

Contributions are welcome. Start with [`CONTRIBUTING.md`](CONTRIBUTING.md), then [`docs/VISION.md`](docs/VISION.md)
and [`PROGRESS.md`](PROGRESS.md). Before opening a pull request:

```sh
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test --all
```

The end-to-end UI tests render headlessly. To keep their screenshots, including the side-by-side comparison scene for the
DBeaver reference:

```sh
RBEAVER_SHOTS=/tmp/rbeaver-shots cargo test -p rbeaver-app
```

## Licence

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.

Bundled fonts: Noto Sans and Noto Sans Mono, © The Noto Project Authors, [SIL Open Font License 1.1](assets/fonts/Noto-LICENSE.txt).

## Disclaimer

RBeaver is an independent open-source project. It is **not affiliated with, endorsed by or sponsored by DBeaver Corp.**
"DBeaver" is a trademark of DBeaver Corp., used here only to describe what RBeaver is compatible with.
RBeaver contains no DBeaver code or artwork; its icons and logo are its own.
