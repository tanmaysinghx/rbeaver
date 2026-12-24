---
title: First steps
description: A five-minute tour of RBeaver with the built-in sample database. No server needed.
---
This tour uses a small shop database that comes with RBeaver, so you can't break anything.

## 1. Open the sample database

Choose **Help ▸ Create Sample Database**. A connection called `demo-shop.sqlite` appears at the left, with tables for customers, products, categories and orders.

![RBeaver with the sample database: connections at the left, an SQL script in the middle, its results below](../../site/public/img/docs/workspace.webp)

The window has DBeaver's four areas:

- **Connections**, at the left: your databases, with their tables, views, indexes and routines.
- **Files**, below it: your saved scripts.
- **The editor**, in the middle: scripts, tables and diagrams, each in a tab, with results underneath.
- **Chat**, at the right: the [AI assistant](ai.md), which is off until you set it up.

## 2. Run a query

Press `Ctrl+]` for a new script and type:

```sql
SELECT status, count(*) AS orders, round(sum(total), 2) AS revenue
FROM orders
GROUP BY status
ORDER BY revenue DESC;
```

Press `Ctrl+Enter`. RBeaver runs the statement under the caret and shows the result below.

## 3. Let it complete names

On a new line type `SELECT * FROM cu` and press `Ctrl+Space`. RBeaver suggests the tables it knows. Choose one with the arrow keys and `Enter`.

## 4. Change a value

1. Double-click **customers** in the tree. RBeaver shows its rows.
2. Double-click a name in the grid, type another one and press `Enter`. The cell changes colour: nothing has been sent yet.
3. Look at the SQL shown with the change, then choose **Save** below the grid.

**Cancel**, next to it, drops the change instead.

## 5. See the whole picture

Right-click **orders** in the tree and choose **ER diagram** to see how the tables are connected. Double-click a table in the diagram to open its columns, keys and data.

## Next

- [Connect to your own database](connections.md)
- [Learn the SQL editor](sql-editor.md)
- Press `Ctrl+3` at any time to find a command, a table or a script by typing a few letters of its name
