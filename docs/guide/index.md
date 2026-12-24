---
title: Introduction
description: What RBeaver is, what works today and where to start.
---
RBeaver is a database client for Windows and Linux, and soon macOS, with DBeaver Community's layout, menus and shortcuts. It is written in Rust and runs as one native program: no Java runtime and no web view.

If you know DBeaver, you can skip most of this guide. Start with [Coming from DBeaver](from-dbeaver.md), which lists what is the same, what is new and what is still missing.

## Where to start

- **New here?** [Install RBeaver](install.md), then take the [five-minute tour](first-steps.md) with the built-in sample database.
- **Have a server to connect to?** Go to [Connections](connections.md), and to [SSL and SSH](security.md) if it isn't directly reachable.
- **Looking for a key?** See [Keyboard shortcuts](shortcuts.md).

## What works today

RBeaver is a pre-release. The drivers haven't all been proven to the same degree:

| Database | State |
|---|---|
| SQLite | Tested end to end |
| PostgreSQL, MySQL, MariaDB | Pass a short set of tests on real servers |
| DuckDB | Built in and tested, including CSV, Parquet and JSON files |
| ClickHouse | Reading, browsing and cancelling tested on a real server; writing isn't yet |
| SQL Server | Tested against a stand-in only, never on a real server |
| Oracle | Experimental: never run on a server |

> **Don't use it on production data yet.** If you have to, make the connection [read-only](safety.md#read-only-connections).

## About this guide

It describes the newest source code, the `main` branch. A release you downloaded earlier may lack some of what you read here; **Help ▸ About** shows your version.

Menus are written as **Database ▸ New Database Connection**. Shortcuts are given for Windows and Linux. On a Mac, use `Cmd` in place of `Ctrl`.
