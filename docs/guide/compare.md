---
title: Compare and mock data
description: Find the differences between two schemas or tables, and fill tables with made-up rows.
---
Both comparisons answer the same question: *what has to change in the target to make it like the source?* The answer is a script. RBeaver opens it in an editor and never runs it by itself.

## Compare schemas

1. Connect to both sides. They must be the same kind of database.
2. Right-click a schema and choose **Compare schemas…**. For SQLite and DuckDB, right-click the connection.
3. Choose **Source** and **Target**, then **Compare**.
4. Tick the changes you want and choose **Open script**.

![Two databases compared, with the tables missing in the target](../../site/public/img/docs/compare.webp)

Changes in red can lose data or fail because of rows that are already there. Drops aren't ticked at first.

It compares tables, columns, indexes and foreign keys. It doesn't compare `CHECK` rules, triggers, views or identity columns.

## Compare data

Right-click a table and choose **Compare data…**. You see how many rows would be added and changed, how many exist only in the target, and how many are equal. Rows that exist only in the target are kept unless you tick **Delete the rows that are only in the target**.

- It reads up to 20,000 rows from each table.
- Columns that are [hidden](safety.md#sensitive-columns) aren't compared, because the script would show their values. The dialog names them.

## Mock data

Right-click a table and choose **Generate mock data…**, then enter how many rows you want, up to 100,000.

The values suit the names and types of the columns: a column called `email` gets addresses, `country` gets countries. They respect unique keys, foreign keys and lists such as `CHECK (status IN ('new', 'done'))`. Foreign keys point to rows that exist, so fill the parent tables first. Either every row is added or none.

This isn't available on read-only and production connections.
