---
title: Results and editing
description: Read, filter, sort, edit and export query results, and work with transactions.
---
## Read

RBeaver fetches 200 rows at first, and more when you scroll to the end. **Fetch all data**, below the grid, gets the rest. To change the number, use the box below the grid or **Preferences ▸ Editors ▸ Data Editor**.

Every further page runs your query again and skips the rows you already have, as DBeaver does. If rows change in between, a row can appear twice or be missing. Add an `ORDER BY` on a unique column to avoid that.

Use the labels at the left of the results to switch between:

- **Grid**, the table
- **Text**, plain text that is easy to copy
- **Record**, one row at a time, with columns listed downwards

The **Value** panel at the right shows the whole content of the selected cell.

## Filter and sort

Type a condition in the box above the results, for example `total > 1000 AND status = 'pending'`, and press `Enter`. RBeaver adds it to the conditions your query already has and runs it again.

Click a column header to sort. This sorts the rows that have been fetched; to sort the whole table, use `ORDER BY`.

## Edit

You can edit a result when RBeaver can tell which row is which:

- the query is a plain `SELECT * FROM one_table`, with or without `WHERE`, `ORDER BY` and `LIMIT`
- the table has a primary key
- the database isn't ClickHouse

![A changed, a deleted and a new row, with the SQL that will be sent](../../site/public/img/edit.webp)

- **Change** a cell by double-clicking it. Right-click it to set it to `NULL`.
- **Add** or **delete** rows with the buttons below the grid.
- **Check** the SQL that RBeaver shows for your changes.
- **Save** sends everything in one transaction: either all changes are applied or none.
- **Cancel** drops the changes.

If you close a tab while changed rows aren't saved yet, RBeaver asks first.

## Export

**Export data**, below the grid, copies the rows or saves them to a file:

| Format | Clipboard | File |
|---|---|---|
| CSV, TSV | Yes | Yes |
| JSON | Yes | Yes |
| Markdown | Yes | Yes |
| SQL `INSERT` statements | Yes | Yes |
| Excel (`.xlsx`) | No | Yes |

It exports the rows that have been fetched. For all of them, choose **Fetch all data** first, or use the [command line tool](cli.md).

## Transactions

A new connection commits every statement at once. To decide yourself, choose **Database ▸ Transaction mode ▸ Manual Commit**. The toolbar then counts the statements waiting to be committed.

- Commit: `Ctrl+4` or `Ctrl+Alt+C`
- Roll back: `Ctrl+8` or `Ctrl+Alt+R`
