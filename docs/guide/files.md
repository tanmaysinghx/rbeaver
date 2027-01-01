---
title: Preferences and files
description: What you can set, where RBeaver keeps its files, and its start options.
---
## Preferences

Open **Window ▸ Preferences**. Changes take effect when you choose **Apply** or **Apply and Close**.

| Page | What you can set |
|---|---|
| General | Daily update check, splash screen |
| AI | The [assistant](ai.md)'s key and model |
| Connections | The file with your [team's connections](connections.md#share-connections-with-a-team) |
| Editors ▸ Data Editor | Rows fetched at a time, [hidden columns](safety.md#sensitive-columns) |
| Editors ▸ SQL Editor | Font size of the editor and the grid |
| User Interface ▸ Appearance | Theme (Light and Dark are DBeaver's; Sand, Ember, Midnight and Forest are our own), font size of the window |
| User Interface ▸ Confirmations | The question before [dangerous statements](safety.md#dangerous-statements) |
| User Interface ▸ Keys | The list of shortcuts |

To put the views back where they were at first, choose **Window ▸ Reset Perspective**.

## Files and folders

| System | Connections and settings | Scripts, history and logs |
|---|---|---|
| Windows | `%APPDATA%\ArtCraft\RBeaver\config\` | `%APPDATA%\ArtCraft\RBeaver\data\` |
| macOS | `~/Library/Application Support/dev.ArtCraft.RBeaver/` | The same folder |
| Linux | `~/.config/rbeaver/` | `~/.local/share/rbeaver/` |

- `connections.toml` holds your connections, without passwords.
- `settings.toml` holds your preferences.
- `scripts` is the folder with your SQL scripts.

To move to another computer, copy these folders and enter your passwords again.

## Start options

| Option | What it does |
|---|---|
| `--demo` | Open the sample database |
| `--portable <DIR>` | Keep everything in this folder; passwords stay in memory only |
| `--no-splash` | Skip the splash screen |
| `-V`, `--version` | Print the version |
| `-h`, `--help` | Print the help |
