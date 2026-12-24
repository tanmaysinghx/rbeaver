# RBeaver — Vision & Product Idea

> **DBeaver, rewritten in pure Rust.**

RBeaver is a native, GPU-rendered rewrite of DBeaver Community. It looks and behaves like DBeaver —
same layout, menus, toolbars, dialogs, colours and shortcuts — so a DBeaver user needs zero relearning.
It is part of the ArtCraft "Crafting Apps" family (PhotoCraft, WordCraft, PdfCraft,
FilmCraft, VectorCraft, …).

## Why it exists

DBeaver is powerful but slow (JVM/Eclipse) and heavy on memory. RBeaver keeps DBeaver's UI
exactly and changes what's underneath:

- **Fast** — native Rust, instant startup, smooth scrolling over millions of rows.
- **Native** — GPU-rendered (egui/eframe + wgpu). No web view, no Electron.
- **Open** — permissive licence (proposed: MIT OR Apache-2.0), plugin-friendly drivers.

## Target users

Backend developers, data engineers, DBAs and analysts who live in SQL all day and
currently use DBeaver, DataGrip, TablePlus or pgAdmin.

## Core feature set (v1)

1. **Connections** — Postgres, MySQL/MariaDB, SQLite first; then SQL Server, ClickHouse,
   DuckDB, Oracle (later). SSH tunnels, SSL, secrets in OS keychain.
2. **Database Navigator** — tree: Connection → Databases → Schemas → Tables / Views /
   Indexes / Functions / Sequences, with engine icons, filter box, lazy loading.
3. **SQL Editor** — syntax highlight, autocomplete (schema-aware), multiple result tabs,
   execute statement (Ctrl+Enter) / script (Alt+X), explain plan, query history.
4. **Data Grid** — virtualized, editable cells, filter/sort bar, value panel,
   export (CSV/JSON/SQL/XLSX), pending-changes highlighting, commit/rollback.
5. **Object Editors** — table properties: columns, keys, indexes, DDL, ER preview.
6. **Transactions** — Auto / Manual mode, commit/rollback toolbar, pending tx counter.
7. **Themes** — DBeaver Light (default) and DBeaver Dark, colour-for-colour.

## Design: DBeaver, exactly

**The FigCraft file is the single source of truth for the UI.** `design/figcraft/build_design.py`
generates `~/Documents/rbeaver-design/RBeaver.figcraft`; every screen in the app must match it, and
every screen in it must match DBeaver Community (reference: DBeaver 26.3 on Linux, Windows layout).
Never design in code: change the generator, regenerate, then implement.

What we copy from DBeaver: layout, menus and their order, toolbars, dialogs and wizards, tab
behaviour, colours (table below), shortcuts, wording. What we do **not** copy: DBeaver's logo,
beaver mascot or icon artwork (trademarked / theirs) — RBeaver draws its own icons in the same
style (monochrome line icons, `icon` + one accent colour, 16px).

Colours are DBeaver's own, read from its theme sources (Apache-2.0): `colorDefinition`s in the
`org.jkiss.dbeaver.ui*` plugin.xml files, `e4-*dbeaver*.css`, and Eclipse's `e4-dark_*` theme
that DBeaver Dark inherits. The Source column says which definition each value came from;
`≈` marks an estimate (OS-dependent system colour) to verify against a real DBeaver screenshot.

The table between the `tokens:begin` / `tokens:end` markers is machine-read: the Rust theme
(`crates/rbeaver-ui/build.rs`) and the FigCraft design generator (`design/figcraft/build_design.py`)
both parse it. Change a colour here and both pick it up. `#RRGGBBAA` = colour with alpha.

<!-- tokens:begin -->
| Token | Key | Light | Dark | Source (DBeaver/Eclipse definition; ≈ = estimate, verify) |
|---|---|---|---|---|
| App bg / trim | `app_bg` | `#F8F8F8` | `#48484C` | measured in DBeaver 26.3 (Linux) screenshots: editor area / view tab strips |
| View / panel | `panel` | `#FFFFFF` | `#2F2F2F` | L: e4-dbeaver_prefstyle `.View Composite` · D: e4-dark `Shell Tree/Table` |
| Dialog / popup | `elevated` | `#F6F5F4` | `#48484C` | measured in DBeaver 26.3 (Linux) screenshots: dialogs (Preferences, wizard) |
| Border / keyline | `border` | `#E5E5E5` | `#515658` | measured in DBeaver 26.3 (Linux) screenshots: keylines between views |
| Grid line | `grid_line` | `#F0F0F0` | `#1E1E1E` | resultset.color.lines.normal |
| Text | `text` | `#000000` | `#CCCCCC` | L: COLOR_LIST_FOREGROUND · D: `.MPart Tree` = icons.default |
| Text secondary | `text_secondary` | `#444444` | `#BBBBBB` | L ≈ · D: INACTIVE_TAB_TEXT_COLOR |
| Text muted / hint | `text_muted` | `#666666` | `#A0A0A0` | `.dbeaverFormHint` |
| Accent | `accent` | `#3387C5` | `#4489BF` | ui.icons.accent |
| On accent | `on_accent` | `#FFFFFF` | `#FFFFFF` | ≈ |
| Selection | `selection` | `#AFD7FF` | `#466B91` | resultset.color.selection.background |
| Selection text | `selection_text` | `#000000` | `#F4F4F4` | resultset.color.selection.foreground |
| Active tab / focus | `focus` | `#2160BB` | `#2B79D7` | measured in DBeaver 26.3 (Linux) screenshots: active editor tab top highlight (2px) |
| Active tab bg | `tab_active` | `#FFFFFF` | `#383C3F` | measured in DBeaver 26.3 (Linux) screenshots: selected editor tab |
| Tree selection | `tree_selection` | `#3584E4` | `#3584E4` | measured in DBeaver 26.3 (Linux) screenshots: GTK system selection (focused tree/list) |
| Tree selection text | `tree_selection_text` | `#FFFFFF` | `#FFFFFF` | measured in DBeaver 26.3 (Linux) screenshots |
| Editor bg | `editor_bg` | `#FFFFFF` | `#2F2F2F` | L: sql text.background · D: AbstractTextEditor.Color.Background |
| Current line | `current_line` | `#E8F2FE` | `#373737` | Eclipse currentLineColor |
| Gutter text | `gutter` | `#787878` | `#77919A` | Eclipse lineNumberColor |
| Statement bar | `stmt_bar` | `#E4E4F2` | `#676775` | measured in DBeaver 26.3 (Linux) screenshots: SQL editor gutter bar beside each statement block |
| Fold marker | `fold_marker` | `#B2BFCE` | `#9AA6B0` | measured in DBeaver 26.3 (Linux) screenshots: ⊖ fold marker in the SQL editor gutter |
| Input bg | `input_bg` | `#FFFFFF` | `#333333` | L measured in DBeaver 26.3 (Linux) screenshots · D: `Text[SWT.SEARCH]` |
| Input border | `input_border` | `#CDC7C2` | `#646464` | L measured in DBeaver 26.3 (Linux) screenshots · D ≈ |
| Button bg | `button_bg` | `#F1F0EE` | `#48484C` | L measured in DBeaver 26.3 (Linux) screenshots (GTK button) · D ≈ |
| Menu bar bg | `menu_bg` | `#F6F5F4` | `#353535` | measured in DBeaver 26.3 (Linux) screenshots: menu bar |
| Toolbar bg | `toolbar_bg` | `#F8F8F8` | `#48484C` | measured in DBeaver 26.3 (Linux) screenshots: main toolbar |
| Status bar bg | `status_bg` | `#F8F8F8` | `#48484C` | measured in DBeaver 26.3 (Linux) screenshots: status line |
| Status bar text | `status_text` | `#000000` | `#EEEEEE` | L ≈ · D: DARK_FOREGROUND |
| Icon | `icon` | `#71717A` | `#CCCCCC` | ui.icons.default |
| Icon secondary | `icon_secondary` | `#B7B1AD` | `#8F8985` | ui.icons.secondary |
| Grid odd row | `grid_alt` | `#EBF5FF` | `#252525` | resultset.color.cell.odd.background |
| Grid header | `grid_header` | `#FBFBFB` | `#48484C` | measured in DBeaver 26.3 (Linux) screenshots (D also resultset.color.header.background) |
| Grid header selected | `grid_header_selected` | `#9AC1F1` | `#3C5774` | L measured in DBeaver 26.3 (Linux) screenshots · D: resultset.color.header.selected.background |
| Grid selected cell | `grid_cell_selected` | `#B8DBFF` | `#494949` | measured in DBeaver 26.3 (Linux) screenshots |
| Grid selected row | `grid_row_selected` | `#E3F1FF` | `#2A2A2A` | measured in DBeaver 26.3 (Linux) screenshots (rest of the selected row) |
| Grid selected row number | `grid_rownum_selected` | `#9AC1F1` | `#5F5F70` | measured in DBeaver 26.3 (Linux) screenshots |
| Grid row-number separator | `grid_rownum_sep` | `#000000` | `#696969` | resultset.color.header.border (COLOR_WIDGET_DARK_SHADOW / dark #696969), measured in DBeaver 26.3 (Linux) screenshots |
| Tab highlight (unfocused stack) | `tab_highlight_inactive` | `#8A8A8A` | `#A6A6A6` | measured in DBeaver 26.3 (Linux) screenshots: selected view tab underline when its stack isn't active |
| Filter box bg | `filter_bg` | `#E7E7E7` | `#383B3D` | measured in DBeaver 26.3 (Linux) screenshots: results filter expression box |
| Editor chrome | `editor_chrome` | `#F8F8F8` | `#2F2F2F` | measured in DBeaver 26.3 (Linux) screenshots: SQL editor side toolbar, result tab strip, results toolbars and status |
| Filter query text | `filter_sql` | `#008000` | `#008000` | measured in DBeaver 26.3 (Linux) screenshots: query shown in the results filter row (SWT COLOR_DARK_GREEN, not themed) |
| Cell modified | `pending` | `#FFE4B5` | `#963000` | resultset.color.cell.modified.background |
| Cell new | `cell_new` | `#E4FFB5` | `#004000` | resultset.color.cell.new.background |
| Cell deleted | `cell_deleted` | `#FF6347` | `#400000` | resultset.color.cell.deleted.background |
| NULL value | `null_value` | `#A0A0A0` | `#646464` | resultset.color.null.foreground |
| Grid number | `value_number` | `#0000FF` | `#C0C0FF` | resultset.color.numeric.foreground |
| Grid date/time | `value_datetime` | `#006600` | `#5CA259` | resultset.color.datetime.foreground |
| Grid boolean | `value_bool` | `#FF6400` | `#808080` | resultset.color.boolean.foreground |
| Grid binary | `value_binary` | `#646464` | `#808000` | resultset.color.binary.foreground |
| Connection type: Test | `conn_test` | `#C4FFB5` | `#2C4225` | ≈ org.jkiss.dbeaver.color.connectionType.qa.background |
| Connection type: Production | `conn_prod` | `#F7C5C4` | `#5C2B2B` | ≈ org.jkiss.dbeaver.color.connectionType.prod.background |
| Success | `success` | `#4FA143` | `#62A858` | ui.icons.positive |
| Warning | `warning` | `#808000` | `#E6C850` | ui.general.color.warning.foreground |
| Danger / error | `danger` | `#800000` | `#FF7878` | ui.general.color.error.foreground |
| SQL keyword (bold) | `syn_keyword` | `#800000` | `#739ECA` | sql.editor.color.keyword |
| SQL data type | `syn_datatype` | `#000080` | `#C1AA6C` | sql.editor.color.datatype |
| SQL function | `syn_function` | `#000080` | `#C1AA6C` | sql.editor.color.function |
| SQL string | `syn_string` | `#008000` | `#CAC580` | sql.editor.color.string |
| SQL number | `syn_number` | `#0000FF` | `#C0C0C0` | sql.editor.color.number |
| SQL comment | `syn_comment` | `#808080` | `#669768` | sql.editor.color.comment |
| SQL text | `syn_ident` | `#000000` | `#9E9E9E` | sql.editor.color.text |
| SQL operator | `syn_operator` | `#000000` | `#9E9E9E` | sql.editor.color.text (DBeaver doesn't colour operators) |
| SQL delimiter `;` | `syn_delimiter` | `#FF0000` | `#EECC64` | sql.editor.color.delimiter |
| SQL table | `syn_table` | `#8E00C6` | `#B788D3` | sql.editor.color.table |
| SQL column | `syn_column` | `#006464` | `#00B8B8` | sql.editor.color.column |
| SQL schema | `syn_schema` | `#956037` | `#CC9B75` | sql.editor.color.schema |
| SQL parameter | `syn_parameter` | `#000080` | `#7EBAD3` | sql.editor.color.parameter |
| Tree: table | `icon_table` | `#3387C5` | `#4489BF` | ui.icons.accent |
| Tree: view | `icon_view` | `#4FA143` | `#62A858` | ui.icons.positive |
| Tree: index | `icon_index` | `#B778F4` | `#B284E3` | ui.icons.important |
| Tree: function | `icon_function` | `#ED8000` | `#DC8B4A` | ui.icons.attention |
| Tree: folder | `icon_folder` | `#71717A` | `#CCCCCC` | ui.icons.default |
| Engine Postgres | `engine_pg` | `#336791` | `#336791` | vendor brand |
| Engine MySQL | `engine_mysql` | `#00758F` | `#00758F` | vendor brand |
| Engine MariaDB | `engine_maria` | `#B56549` | `#C0765A` | vendor brand |
| Engine SQLite | `engine_sqlite` | `#0F5B8A` | `#0F5B8A` | vendor brand |
| Engine ClickHouse | `engine_ch` | `#F2C94C` | `#F2C94C` | vendor brand |
| Engine SQL Server | `engine_mssql` | `#CC2927` | `#CC2927` | vendor brand |
| Engine Oracle | `engine_oracle` | `#C74634` | `#C74634` | vendor brand |
| Engine DuckDB | `engine_duckdb` | `#1E2327` | `#1A1D21` | vendor brand |
| Engine DuckDB mark | `engine_duckdb_fg` | `#F5D547` | `#F5D547` | vendor brand |
| Engine badge text | `engine_fg` | `#FFFFFF` | `#FFFFFF` | — |
| Engine text on yellow | `engine_ch_fg` | `#1E2327` | `#1E2327` | — |
| Splash background, left | `splash_from` | `#3B302F` | `#3B302F` | own artwork, in the warm tone of DBeaver 25's splash |
| Splash background, right | `splash_to` | `#A69488` | `#A69488` | own artwork |
| Splash title / progress | `splash_title` | `#E8602C` | `#E8602C` | own artwork: the app icon's orange |
| Splash text | `splash_text` | `#FFFFFF` | `#FFFFFF` | DBeaverSplashHandler draws in white |
| Splash art: card | `splash_card` | `#EFE6DC` | `#EFE6DC` | own artwork |
| Splash art: edge / lines | `splash_line` | `#54453F` | `#54453F` | own artwork |
| Corner radius | `radius` | `3` | `3` | L measured in DBeaver 26.3 (Linux) screenshots (buttons/inputs; tabs stay square) · D ≈ |
<!-- tokens:end -->

SQL keywords are bold (DBeaver default). Type: DBeaver uses the OS UI font (Segoe UI 9pt on Windows,
the GTK font on Linux) and the OS monospace font in the SQL editor and grid (Consolas / DejaVu Sans
Mono 10pt). Density: DBeaver's — tree rows ≈ 20px, grid rows ≈ 20px, 1px keylines, square tabs.

**App icon:** RBeaver's own mark: a beaver in an orange gear holding a database cylinder
(`assets/icon/`). It is not DBeaver's logo, and DBeaver's artwork is never used.

## Tech stack (proposed)

- UI: `egui` + `eframe` (wgpu backend), `egui_extras` tables (or custom virtualized grid)
- Async: `tokio`
- Drivers: `sqlx` (Postgres/MySQL/SQLite), `tiberius` (MSSQL), `clickhouse`, `duckdb`
- SQL parsing/highlight: `sqlparser-rs`, `tree-sitter-sql`
- Editor widget: custom on top of egui `TextEdit` / `egui_code_editor`
- Config: `serde` + TOML in platform config dir (`directories` crate)
- Secrets: `keyring`
- Packaging: scripts in `packaging/` run by `.github/workflows/pipeline.yml` (Inno Setup installer/zip, dmg, AppImage/deb/tar.gz)
