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
7. **Themes** — DBeaver Light (default) and DBeaver Dark, colour-for-colour. Four of our own beside them: Sand (light),
   Ember, Midnight and Forest (dark). They change colours only, never layout, sizes or wording.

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
Sand, Ember, Midnight and Forest are our own palettes; a unit test in `theme.rs` keeps their text readable (WCAG contrast).

The table between the `tokens:begin` / `tokens:end` markers is machine-read: the Rust theme
(`crates/rbeaver-ui/build.rs`) and the FigCraft design generator (`design/figcraft/build_design.py`)
both parse it. Change a colour here and both pick it up. `#RRGGBBAA` = colour with alpha.

<!-- tokens:begin -->
| Token | Key | Light | Dark | Sand | Ember | Midnight | Forest | Source of Light and Dark (DBeaver/Eclipse definition; ≈ = estimate, verify) |
|---|---|---|---|---|---|---|---|---|
| App bg / trim | `app_bg` | `#F8F8F8` | `#48484C` | `#F3ECDF` | `#2A211D` | `#171E2E` | `#1C2622` | measured in DBeaver 26.3 (Linux) screenshots: editor area / view tab strips |
| View / panel | `panel` | `#FFFFFF` | `#2F2F2F` | `#FDF9F1` | `#1F1815` | `#101624` | `#141C19` | L: e4-dbeaver_prefstyle `.View Composite` · D: e4-dark `Shell Tree/Table` |
| Dialog / popup | `elevated` | `#F6F5F4` | `#48484C` | `#F7F1E5` | `#332924` | `#1E273A` | `#25312C` | measured in DBeaver 26.3 (Linux) screenshots: dialogs (Preferences, wizard) |
| Border / keyline | `border` | `#E5E5E5` | `#515658` | `#E2D7C3` | `#46382F` | `#2B364E` | `#34443D` | measured in DBeaver 26.3 (Linux) screenshots: keylines between views |
| Grid line | `grid_line` | `#F0F0F0` | `#1E1E1E` | `#EFE7D8` | `#2B221D` | `#1A2234` | `#1D2824` | resultset.color.lines.normal |
| Text | `text` | `#000000` | `#CCCCCC` | `#3A2E26` | `#EADFD6` | `#D5DEF0` | `#D8E4DC` | L: COLOR_LIST_FOREGROUND · D: `.MPart Tree` = icons.default |
| Text secondary | `text_secondary` | `#444444` | `#BBBBBB` | `#5C4C40` | `#CDBEB2` | `#B3C0D9` | `#B5C6BB` | L ≈ · D: INACTIVE_TAB_TEXT_COLOR |
| Text muted / hint | `text_muted` | `#666666` | `#A0A0A0` | `#75644F` | `#A89788` | `#8695B3` | `#8CA196` | `.dbeaverFormHint` |
| Accent | `accent` | `#3387C5` | `#4489BF` | `#B4541A` | `#E98A4F` | `#6CA8F5` | `#5FBF8A` | ui.icons.accent |
| On accent | `on_accent` | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` | ≈ |
| Selection | `selection` | `#AFD7FF` | `#466B91` | `#F3D3B0` | `#6B3F26` | `#2C4A7C` | `#2C5C45` | resultset.color.selection.background |
| Selection text | `selection_text` | `#000000` | `#F4F4F4` | `#2B211A` | `#FFF6EE` | `#F2F6FF` | `#F0FAF4` | resultset.color.selection.foreground |
| Active tab / focus | `focus` | `#2160BB` | `#2B79D7` | `#B4541A` | `#E8602C` | `#4C8DF0` | `#3FA873` | measured in DBeaver 26.3 (Linux) screenshots: active editor tab top highlight (2px) |
| Active tab bg | `tab_active` | `#FFFFFF` | `#383C3F` | `#FDF9F1` | `#3A2E28` | `#242F46` | `#2C3A34` | measured in DBeaver 26.3 (Linux) screenshots: selected editor tab |
| Tree selection | `tree_selection` | `#3584E4` | `#3584E4` | `#B4541A` | `#A8481C` | `#2F62B5` | `#2A7450` | measured in DBeaver 26.3 (Linux) screenshots: GTK system selection (focused tree/list) |
| Tree selection text | `tree_selection_text` | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` | measured in DBeaver 26.3 (Linux) screenshots |
| Editor bg | `editor_bg` | `#FFFFFF` | `#2F2F2F` | `#FDF9F1` | `#1F1815` | `#101624` | `#141C19` | L: sql text.background · D: AbstractTextEditor.Color.Background |
| Current line | `current_line` | `#E8F2FE` | `#373737` | `#F6EDDC` | `#2A201B` | `#182033` | `#1B2622` | Eclipse currentLineColor |
| Gutter text | `gutter` | `#787878` | `#77919A` | `#8A7864` | `#93806F` | `#7183A6` | `#76907F` | Eclipse lineNumberColor |
| Statement bar | `stmt_bar` | `#E4E4F2` | `#676775` | `#E9DFCD` | `#5A463A` | `#33415F` | `#3B5046` | measured in DBeaver 26.3 (Linux) screenshots: SQL editor gutter bar beside each statement block |
| Fold marker | `fold_marker` | `#B2BFCE` | `#9AA6B0` | `#C4B193` | `#A18D7D` | `#7F90B2` | `#86A092` | measured in DBeaver 26.3 (Linux) screenshots: ⊖ fold marker in the SQL editor gutter |
| Input bg | `input_bg` | `#FFFFFF` | `#333333` | `#FFFDF8` | `#261E1A` | `#151C2D` | `#18221E` | L measured in DBeaver 26.3 (Linux) screenshots · D: `Text[SWT.SEARCH]` |
| Input border | `input_border` | `#CDC7C2` | `#646464` | `#CDBDA3` | `#5E4B40` | `#3C4A68` | `#475A51` | L measured in DBeaver 26.3 (Linux) screenshots · D ≈ |
| Button bg | `button_bg` | `#F1F0EE` | `#48484C` | `#F1E8D8` | `#3A2E28` | `#242F46` | `#2C3A34` | L measured in DBeaver 26.3 (Linux) screenshots (GTK button) · D ≈ |
| Menu bar bg | `menu_bg` | `#F6F5F4` | `#353535` | `#F7F1E5` | `#2E2420` | `#1B2437` | `#212C27` | measured in DBeaver 26.3 (Linux) screenshots: menu bar |
| Toolbar bg | `toolbar_bg` | `#F8F8F8` | `#48484C` | `#F3ECDF` | `#2A211D` | `#171E2E` | `#1C2622` | measured in DBeaver 26.3 (Linux) screenshots: main toolbar |
| Status bar bg | `status_bg` | `#F8F8F8` | `#48484C` | `#F3ECDF` | `#2A211D` | `#171E2E` | `#1C2622` | measured in DBeaver 26.3 (Linux) screenshots: status line |
| Status bar text | `status_text` | `#000000` | `#EEEEEE` | `#3A2E26` | `#EADFD6` | `#D5DEF0` | `#D8E4DC` | L ≈ · D: DARK_FOREGROUND |
| Icon | `icon` | `#71717A` | `#CCCCCC` | `#6F5F50` | `#D2C3B7` | `#BAC6DD` | `#BCCDC2` | ui.icons.default |
| Icon secondary | `icon_secondary` | `#B7B1AD` | `#8F8985` | `#B9A98F` | `#857467` | `#62708D` | `#687C71` | ui.icons.secondary |
| Grid odd row | `grid_alt` | `#EBF5FF` | `#252525` | `#F8F0E1` | `#251D19` | `#141B2C` | `#18211D` | resultset.color.cell.odd.background |
| Grid header | `grid_header` | `#FBFBFB` | `#48484C` | `#F5EEE1` | `#332924` | `#1E273A` | `#25312C` | measured in DBeaver 26.3 (Linux) screenshots (D also resultset.color.header.background) |
| Grid header selected | `grid_header_selected` | `#9AC1F1` | `#3C5774` | `#EBC39A` | `#6B3F26` | `#2C4A7C` | `#2C5C45` | L measured in DBeaver 26.3 (Linux) screenshots · D: resultset.color.header.selected.background |
| Grid selected cell | `grid_cell_selected` | `#B8DBFF` | `#494949` | `#F3D3B0` | `#57382A` | `#2A3F66` | `#2B4D3D` | measured in DBeaver 26.3 (Linux) screenshots |
| Grid selected row | `grid_row_selected` | `#E3F1FF` | `#2A2A2A` | `#F9E9D3` | `#2F231D` | `#1A253D` | `#1D2B25` | measured in DBeaver 26.3 (Linux) screenshots (rest of the selected row) |
| Grid selected row number | `grid_rownum_selected` | `#9AC1F1` | `#5F5F70` | `#EBC39A` | `#5C4032` | `#33486E` | `#355847` | measured in DBeaver 26.3 (Linux) screenshots |
| Grid row-number separator | `grid_rownum_sep` | `#000000` | `#696969` | `#8A7864` | `#5E4B40` | `#3C4A68` | `#475A51` | resultset.color.header.border (COLOR_WIDGET_DARK_SHADOW / dark #696969), measured in DBeaver 26.3 (Linux) screenshots |
| Tab highlight (unfocused stack) | `tab_highlight_inactive` | `#8A8A8A` | `#A6A6A6` | `#9C8B76` | `#A18D7D` | `#8091B3` | `#86A092` | measured in DBeaver 26.3 (Linux) screenshots: selected view tab underline when its stack isn't active |
| Filter box bg | `filter_bg` | `#E7E7E7` | `#383B3D` | `#EBE1CF` | `#2F2520` | `#1C2538` | `#222D28` | measured in DBeaver 26.3 (Linux) screenshots: results filter expression box |
| Editor chrome | `editor_chrome` | `#F8F8F8` | `#2F2F2F` | `#F3ECDF` | `#1F1815` | `#101624` | `#141C19` | measured in DBeaver 26.3 (Linux) screenshots: SQL editor side toolbar, result tab strip, results toolbars and status |
| Filter query text | `filter_sql` | `#008000` | `#008000` | `#45721B` | `#9CBF6A` | `#7FCB9A` | `#8FD08A` | measured in DBeaver 26.3 (Linux) screenshots: query shown in the results filter row (SWT COLOR_DARK_GREEN, not themed) |
| Cell modified | `pending` | `#FFE4B5` | `#963000` | `#FFDF9E` | `#7A3A10` | `#6B4A12` | `#6A4A14` | resultset.color.cell.modified.background |
| Cell new | `cell_new` | `#E4FFB5` | `#004000` | `#DDEEB4` | `#2F4519` | `#12492F` | `#1E5A2E` | resultset.color.cell.new.background |
| Cell deleted | `cell_deleted` | `#FF6347` | `#400000` | `#F2A08C` | `#5A1E18` | `#5A1F2E` | `#5A2420` | resultset.color.cell.deleted.background |
| NULL value | `null_value` | `#A0A0A0` | `#646464` | `#A39582` | `#78685C` | `#5F6D8A` | `#64786D` | resultset.color.null.foreground |
| Grid number | `value_number` | `#0000FF` | `#C0C0FF` | `#2F5FB0` | `#9CC3E8` | `#A9C7FF` | `#A8D4E8` | resultset.color.numeric.foreground |
| Grid date/time | `value_datetime` | `#006600` | `#5CA259` | `#3F7A22` | `#A9C77A` | `#8CD6A6` | `#A5DB8E` | resultset.color.datetime.foreground |
| Grid boolean | `value_bool` | `#FF6400` | `#808080` | `#B8480A` | `#F0A060` | `#F0B072` | `#EDB36C` | resultset.color.boolean.foreground |
| Grid binary | `value_binary` | `#646464` | `#808000` | `#75644F` | `#B8A24A` | `#B5B06A` | `#BDB765` | resultset.color.binary.foreground |
| Connection type: Test | `conn_test` | `#C4FFB5` | `#2C4225` | `#D5E8B4` | `#34451F` | `#1C4436` | `#2F4F24` | ≈ org.jkiss.dbeaver.color.connectionType.qa.background |
| Connection type: Production | `conn_prod` | `#F7C5C4` | `#5C2B2B` | `#F3C2B4` | `#6B2A20` | `#5E2738` | `#602C28` | ≈ org.jkiss.dbeaver.color.connectionType.prod.background |
| Success | `success` | `#4FA143` | `#62A858` | `#4E8A2E` | `#7DB05A` | `#58BE8A` | `#62C27E` | ui.icons.positive |
| Warning | `warning` | `#808000` | `#E6C850` | `#8A6A00` | `#E8C04E` | `#E8C55A` | `#E5C657` | ui.general.color.warning.foreground |
| Danger / error | `danger` | `#800000` | `#FF7878` | `#A62B1A` | `#FF8A73` | `#FF8095` | `#FF8B7E` | ui.general.color.error.foreground |
| SQL keyword (bold) | `syn_keyword` | `#800000` | `#739ECA` | `#A33A0E` | `#F08A50` | `#7FB2FF` | `#6FD39B` | sql.editor.color.keyword |
| SQL data type | `syn_datatype` | `#000080` | `#C1AA6C` | `#7A4B9C` | `#E3B97A` | `#C3A6FF` | `#E0C27A` | sql.editor.color.datatype |
| SQL function | `syn_function` | `#000080` | `#C1AA6C` | `#7A5A00` | `#E9C46A` | `#8FD3F4` | `#8FD0DC` | sql.editor.color.function |
| SQL string | `syn_string` | `#008000` | `#CAC580` | `#45721B` | `#A9C77A` | `#9EDBA8` | `#C4D98A` | sql.editor.color.string |
| SQL number | `syn_number` | `#0000FF` | `#C0C0C0` | `#2F5FB0` | `#9CC3E8` | `#F5B97F` | `#A8D4E8` | sql.editor.color.number |
| SQL comment | `syn_comment` | `#808080` | `#669768` | `#857561` | `#94806F` | `#6F80A3` | `#73897C` | sql.editor.color.comment |
| SQL text | `syn_ident` | `#000000` | `#9E9E9E` | `#3A2E26` | `#DDD0C5` | `#C9D4EA` | `#CBDACF` | sql.editor.color.text |
| SQL operator | `syn_operator` | `#000000` | `#9E9E9E` | `#3A2E26` | `#DDD0C5` | `#C9D4EA` | `#CBDACF` | sql.editor.color.text (DBeaver doesn't colour operators) |
| SQL delimiter `;` | `syn_delimiter` | `#FF0000` | `#EECC64` | `#C22F12` | `#F2A65A` | `#F2C572` | `#EBCB6B` | sql.editor.color.delimiter |
| SQL table | `syn_table` | `#8E00C6` | `#B788D3` | `#8A2F6B` | `#E79AB5` | `#D8A5F5` | `#D5B0EC` | sql.editor.color.table |
| SQL column | `syn_column` | `#006464` | `#00B8B8` | `#0F6B6B` | `#7CC4B8` | `#6FD6DC` | `#7FD6C8` | sql.editor.color.column |
| SQL schema | `syn_schema` | `#956037` | `#CC9B75` | `#8A5A2B` | `#D6A37C` | `#E0AE8A` | `#DDB28C` | sql.editor.color.schema |
| SQL parameter | `syn_parameter` | `#000080` | `#7EBAD3` | `#2F5FB0` | `#9CC3E8` | `#8FC4FF` | `#9CCBF0` | sql.editor.color.parameter |
| Tree: table | `icon_table` | `#3387C5` | `#4489BF` | `#B4541A` | `#E98A4F` | `#6CA8F5` | `#5FBF8A` | ui.icons.accent |
| Tree: view | `icon_view` | `#4FA143` | `#62A858` | `#4E8A2E` | `#7DB05A` | `#58BE8A` | `#62C27E` | ui.icons.positive |
| Tree: index | `icon_index` | `#B778F4` | `#B284E3` | `#8A5BB5` | `#C095D8` | `#B795F2` | `#BB9AE3` | ui.icons.important |
| Tree: function | `icon_function` | `#ED8000` | `#DC8B4A` | `#C77700` | `#EFA04F` | `#EDA75C` | `#E8A858` | ui.icons.attention |
| Tree: folder | `icon_folder` | `#ED8000` | `#ED8000` | `#C98A2B` | `#E0803C` | `#7E9BD1` | `#7FB08F` | measured in DBeaver 26.3 (Linux) screenshots: folders in the navigator and Files view |
| Hover tint | `hover` | `#3584E41F` | `#FFFFFF1A` | `#B4541A1F` | `#FFE3CF1A` | `#A9C7FF1F` | `#C8F0D81A` | ≈ row, toolbar button and button under the pointer |
| Control accent | `control_accent` | `#3584E4` | `#3584E4` | `#B4541A` | `#C4501E` | `#3670D0` | `#2A8058` | L measured in DBeaver 26.3 (Linux) screenshots: checked boxes, focus ring, default button · D ≈ |
| Dialog header band | `dialog_header` | `#FFFFFF` | `#48484C` | `#FDF9F1` | `#332924` | `#1E273A` | `#25312C` | measured in DBeaver 26.3 (Linux) screenshots: title area of wizards |
| Section list bg | `section_bg` | `#DFDFDF` | `#434343` | `#E6DBC7` | `#3A2E28` | `#242F46` | `#2C3A34` | measured in DBeaver 26.3 (Linux) screenshots: vertical tabs of the table editor, wizard categories |
| Section list border | `section_border` | `#C6C6C6` | `#6D6D6D` | `#CDBDA3` | `#5E4B40` | `#3C4A68` | `#475A51` | measured in DBeaver 26.3 (Linux) screenshots |
| Scroll bar thumb | `scroll_thumb` | `#7E8182` | `#A4A4A3` | `#A08F79` | `#8A7666` | `#5F7095` | `#688072` | measured in DBeaver 26.3 (Linux) screenshots |
| Scroll bar track | `scroll_track` | `#CECECE` | `#313131` | `#E3D8C4` | `#2A211D` | `#182033` | `#1B2622` | measured in DBeaver 26.3 (Linux) screenshots |
| ER: table header | `er_head` | `#000000` | `#202020` | `#3A2E26` | `#120D0B` | `#0A0E18` | `#0C1210` | measured in DBeaver 26.3 (Linux) screenshots |
| ER: main table header | `er_head_main` | `#FF8040` | `#804020` | `#BE5418` | `#A8481C` | `#2F62B5` | `#2A7450` | measured in DBeaver 26.3 (Linux) screenshots |
| ER: header text | `er_head_text` | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` | measured in DBeaver 26.3 (Linux) screenshots |
| ER: table body | `er_body` | `#FFFFFF` | `#404040` | `#FFFDF8` | `#332924` | `#1E273A` | `#25312C` | measured in DBeaver 26.3 (Linux) screenshots |
| ER: table border | `er_border` | `#008FCF` | `#0064AE` | `#B4541A` | `#B5602F` | `#3F73C4` | `#37885F` | measured in DBeaver 26.3 (Linux) screenshots |
| ER: relation | `er_line` | `#87CAE8` | `#19486B` | `#DDB48F` | `#6B4430` | `#34507F` | `#33604A` | measured in DBeaver 26.3 (Linux) screenshots |
| ER: relation end | `er_dot` | `#666666` | `#757575` | `#75644F` | `#A89788` | `#8695B3` | `#8CA196` | measured in DBeaver 26.3 (Linux) screenshots |
| Engine Postgres | `engine_pg` | `#336791` | `#336791` | `#336791` | `#336791` | `#336791` | `#336791` | vendor brand |
| Engine MySQL | `engine_mysql` | `#00758F` | `#00758F` | `#00758F` | `#00758F` | `#00758F` | `#00758F` | vendor brand |
| Engine MariaDB | `engine_maria` | `#B56549` | `#C0765A` | `#B56549` | `#C0765A` | `#C0765A` | `#C0765A` | vendor brand |
| Engine SQLite | `engine_sqlite` | `#0F5B8A` | `#0F5B8A` | `#0F5B8A` | `#0F5B8A` | `#0F5B8A` | `#0F5B8A` | vendor brand |
| Engine ClickHouse | `engine_ch` | `#F2C94C` | `#F2C94C` | `#F2C94C` | `#F2C94C` | `#F2C94C` | `#F2C94C` | vendor brand |
| Engine SQL Server | `engine_mssql` | `#CC2927` | `#CC2927` | `#CC2927` | `#CC2927` | `#CC2927` | `#CC2927` | vendor brand |
| Engine Oracle | `engine_oracle` | `#C74634` | `#C74634` | `#C74634` | `#C74634` | `#C74634` | `#C74634` | vendor brand |
| Engine DuckDB | `engine_duckdb` | `#1E2327` | `#1A1D21` | `#1E2327` | `#1A1D21` | `#1A1D21` | `#1A1D21` | vendor brand |
| Engine DuckDB mark | `engine_duckdb_fg` | `#F5D547` | `#F5D547` | `#F5D547` | `#F5D547` | `#F5D547` | `#F5D547` | vendor brand |
| Engine badge text | `engine_fg` | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` | — |
| Engine text on yellow | `engine_ch_fg` | `#1E2327` | `#1E2327` | `#1E2327` | `#1E2327` | `#1E2327` | `#1E2327` | — |
| Splash background, left | `splash_from` | `#3B302F` | `#3B302F` | `#3B302F` | `#3B302F` | `#3B302F` | `#3B302F` | own artwork, in the warm tone of DBeaver 25's splash |
| Splash background, right | `splash_to` | `#A69488` | `#A69488` | `#A69488` | `#A69488` | `#A69488` | `#A69488` | own artwork |
| Splash title / progress | `splash_title` | `#E8602C` | `#E8602C` | `#E8602C` | `#E8602C` | `#E8602C` | `#E8602C` | own artwork: the app icon's orange |
| Splash text | `splash_text` | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` | `#FFFFFF` | DBeaverSplashHandler draws in white |
| Splash art: card | `splash_card` | `#EFE6DC` | `#EFE6DC` | `#EFE6DC` | `#EFE6DC` | `#EFE6DC` | `#EFE6DC` | own artwork |
| Splash art: edge / lines | `splash_line` | `#54453F` | `#54453F` | `#54453F` | `#54453F` | `#54453F` | `#54453F` | own artwork |
| Corner radius | `radius` | `3` | `3` | `3` | `3` | `3` | `3` | L measured in DBeaver 26.3 (Linux) screenshots (buttons/inputs; tabs stay square) · D ≈ |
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
