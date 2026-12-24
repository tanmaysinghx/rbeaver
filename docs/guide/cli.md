---
title: Command line
description: Run queries and export results from a terminal with rbeaver-cli and your saved connections.
---
`rbeaver-cli` runs SQL on the connections you saved in RBeaver. Use it in scripts and scheduled jobs. It comes with every download except the AppImage.

| Installed with | Where it is |
|---|---|
| Windows installer | In RBeaver's folder, usually `%LOCALAPPDATA%\Programs\RBeaver` |
| macOS | `/Applications/RBeaver.app/Contents/MacOS/rbeaver-cli` |
| `.deb` | On your path: `rbeaver-cli` |
| `.zip`, `.tar.gz` | Next to `rbeaver` |

## Examples

```sh
# saved connections, then the tables of one
rbeaver-cli list
rbeaver-cli tables "Shop"

# a quick look
rbeaver-cli query "Shop" "SELECT * FROM orders" --limit 20

# run a file and save the result; .csv sets the format
rbeaver-cli query "Shop" --file report.sql --output report.csv

# SQL from another program
echo "SELECT count(*) FROM orders" | rbeaver-cli query "Shop" --format json
```

## Options of `query`

| Option | What it does |
|---|---|
| `-f`, `--file <FILE>` | Read the SQL from a file |
| `-o`, `--output <FILE>` | Write the result to a file; its extension sets the format |
| `--format <FORMAT>` | `table` (default), `csv`, `tsv`, `json`, `markdown` or `sql` |
| `--table <NAME>` | The table named in the `INSERT` statements of `--format sql` |
| `--limit <ROWS>` | Fetch at most this many rows of each result (default: all) |
| `--force` | Run `DELETE` and `UPDATE` without `WHERE`, `TRUNCATE` and `DROP` |
| `--show-sensitive` | Show passwords, email addresses and card numbers |
| `--portable <DIR>` | Use the connections in this folder instead of your own |

## Passwords

They come from the system keychain. Where there is none, such as on a build server, set the `RBEAVER_PASSWORD` variable.

## Safety

The app's [safety rules](safety.md) apply here too. Without `--force`, a script that contains a dangerous statement isn't started at all. Sensitive columns of production connections are hidden unless you add `--show-sensitive`.

## Exit status

| Status | Meaning |
|---|---|
| 0 | Done |
| 1 | Something failed |
| 2 | Wrong usage |
