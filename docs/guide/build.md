---
title: Build from source
description: Build RBeaver yourself, run its tests and find your way around the code.
---
## What you need

- [Rust](https://rustup.rs/) 1.95 or newer
- a C and a C++ compiler, for the bundled SQLite and DuckDB: Visual Studio Build Tools on Windows, Xcode's command line tools on macOS, `build-essential` on Debian and Ubuntu
- on Linux, a few windowing packages:

```sh
sudo apt install libxkbcommon-dev libwayland-dev libx11-dev libxcursor-dev libxrandr-dev libxi-dev
```

## Build and run

```sh
git clone https://github.com/tanmaysinghx/rbeaver
cd rbeaver
cargo run --release -p rbeaver-app -- --demo
```

The last command opens the sample database. The first build takes a while, about 15 minutes on a desktop computer, mostly for DuckDB. Later builds take much less.

The programs are `target/release/rbeaver` and `target/release/rbeaver-cli`.

## Test

```sh
cargo fmt --all
cargo clippy --all --all-targets -- -D warnings
cargo test --all
```

The tests of the window run without a screen. To look at what they drew, name a folder for the pictures:

```sh
RBEAVER_SHOTS=/tmp/shots cargo test --all
```

## The code

| Folder | What is in it |
|---|---|
| `crates/rbeaver-core` | Connections, settings, SQL parsing, completion, editing, export |
| `crates/rbeaver-drivers` | The database drivers, SSL and SSH |
| `crates/rbeaver-ui` | Theme, fonts, icons, the grid |
| `crates/rbeaver-app` | The window, and `rbeaver-cli` |
| `docs/guide` | This guide |
| `site` | This website |

[CONTRIBUTING.md](https://github.com/tanmaysinghx/rbeaver/blob/main/CONTRIBUTING.md) has the rules for changes, and [PROGRESS.md](https://github.com/tanmaysinghx/rbeaver/blob/main/PROGRESS.md) the list of what to work on.
