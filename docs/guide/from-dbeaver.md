---
title: Coming from DBeaver
description: Bring your connections over, and see what is the same, what is new and what is missing.
---
RBeaver keeps DBeaver's menus, toolbar order, wording and shortcuts, so your habits carry over.

## Import your connections

Choose **File ▸ Import ▸ DBeaver connections (data-sources.json)**. RBeaver looks in the places where DBeaver Community keeps its General project, including the Snap and Flatpak versions.

- **Comes along:** name, server, port, database, user name, connection type, the read-only setting and the [driver properties](connections.md) RBeaver has.
- **Doesn't come along:** passwords, because DBeaver stores them encrypted, and SSL and SSH settings. Set those again in [the connection's settings](connections.md).
- **Is skipped:** connections to databases RBeaver has no driver for. It tells you how many.

Your DBeaver files are only read, never changed.

## What RBeaver adds

- [Queries over CSV, Parquet and JSON files, and joins across connections](files-and-joins.md)
- [A question before statements that destroy data](safety.md#dangerous-statements), with an estimate of the rows affected
- [Hidden email addresses, passwords and card numbers](safety.md#sensitive-columns) on production connections
- [Schema and data comparison, and mock data](compare.md)
- [Git for your scripts](scripts.md#version-control), and [connections shared with a team](connections.md#share-connections-with-a-team)
- [A command line tool](cli.md) that uses your saved connections

## What is missing

Commands that don't exist yet are shown greyed out in the menus. The ones you are most likely to miss:

- **Undo, redo, and find and replace** in the Edit menu
- **Databases** other than the eight listed in the [introduction](index.md#what-works-today)
- **Execute SQL in new tab**, SQL templates and the outline
- **Tasks, dashboards and bookmarks**
- **Changing key bindings:** Preferences shows them but can't edit them
- **Moving views** by dragging them to another place

The [roadmap](https://github.com/tanmaysinghx/rbeaver/blob/main/PROGRESS.md) shows what is being worked on. If something you need isn't there, [open an issue](https://github.com/tanmaysinghx/rbeaver/issues).
