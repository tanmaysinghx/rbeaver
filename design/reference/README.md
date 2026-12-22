# DBeaver reference screenshots

Ground truth for the RBeaver UI. Every screen in the FigCraft design (`design/figcraft/build_design.py`) must
match these. If a FigCraft screen and a reference disagree, the reference wins.

**Source:** DBeaver Community 26.3.0 on Linux (GTK, default fonts), 1920×1080, captured 2026-12-22 on an off-screen
Xvfb display with a throwaway workspace and the RBeaver demo database (`demo-shop.sqlite`, same rows as our design).
Each screen exists as `light-NN-*.png` and `dark-NN-*.png`.

| # | Screen | What to copy |
|---|--------|--------------|
| 00 | Empty workspace | Connections/Projects tabs, Files view, AI Chat view, key-assist hints in the editor area |
| 01 | SQL editor + results | main toolbar (Commit/Rollback/Auto/connection selector), editor side toolbar, results: filter bar, vertical Grid/Text/Record tabs, Value panel, Panels strip, bottom toolbar, fetch-status line, status bar |
| 02 | Table editor | Properties/Data/Diagram tabs, header fields, vertical section list, `[v]` checks, Refresh/Save/Revert bar |
| 03 | Table DDL | DDL section of the table editor |
| 04 | Table indexes | Indexes section |
| 05 | ER diagram | focused table header in orange, related tables, Keep layout / zoom bar |
| 06 | Connect wizard: databases | category list, search, Title/Score sort, driver grid (vendor logos: draw our own) |
| 07 | Connect wizard: driver variant | "Select a driver" step |
| 08 | Connect wizard: PostgreSQL Main | Main/Advanced/Driver properties tabs, "+ SSH, SSL, …", profile, Connection name, Test Connection |
| 09 | Window menu | menu style, check items, submenus |
| 10 | Preferences: General | search, tree, Restore Defaults/Apply, Cancel/Apply and Close |
| 11 | Preferences: Appearance | Theme: Light / Dark |
| 12 | Preferences: Keys | DBeaver scheme, Command/Binding/When/Category table |
| 13 | Grid pending edit | modified cell (`pending` token), Save/Cancel enabled |
| menu-01…08 | Main menus (Light) | File, Edit, Navigate, Search, SQL Editor, Database, Window, Help: items, order, separators, shortcuts |

Compare the app against these with `RBEAVER_SHOTS=<dir> cargo test -p rbeaver-app matches_the_dbeaver`, which renders the
01 scenario (same data, same script, same selection) at 1920×1080 as `ref-light-01.png` / `ref-dark-01.png`.

Do not copy DBeaver's logo, the AI Chat branding, or vendor logos in the driver grid; draw our own.

## Re-capturing (e.g. after a DBeaver upgrade)

Needs `xorg-server-xvfb`, `xdotool`, ImageMagick. Each run gets its own `HOME`, `XDG_DATA_HOME`, Java `user.home`,
workspace, Eclipse config area and a private D-Bus. **All of these are needed:** Java ignores `$HOME`, and the
2026-12-22 capture (run before `user.home`/`XDG_DATA_HOME` were set) wrote window layout, caches and a driver jar into
the real `~/.local/share/DBeaverData` (connections and passwords were not touched). The fixed script was verified on the menu capture run (0 files changed);
keep checking with a marker file and `find ~/.local/share/DBeaverData -newer <marker>`.

```sh
W=$(mktemp -d); cp design/reference/capture/*.sh "$W"/
mkdir -p "$W/mkdemo/src" "$W/shots"
cp design/reference/capture/mkdemo-Cargo.toml "$W/mkdemo/Cargo.toml"   # fix the rbeaver-drivers path inside
cp design/reference/capture/mkdemo-main.rs "$W/mkdemo/src/main.rs"
(cd "$W/mkdemo" && cargo run -q -- "$W/demo-shop.sqlite")
Xvfb :99 -screen 0 1920x1080x24 -nolisten tcp &
for t in light dark; do "$W/launch.sh" $t & "$W/walk.sh" $t; "$W/stop.sh" $t; done
```

`walk.sh` clicks fixed coordinates. Check every shot afterwards: if a click lands on the wrong row, the following
screens will be wrong too. The first connect downloads the SQLite JDBC driver into the throwaway home.
