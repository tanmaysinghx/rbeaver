---
title: Tables and diagrams
description: Look at a table, change its structure, draw an ER diagram and edit stored code.
---
## Open a table

Double-click a table in the tree to see its rows. For everything about the table, right-click it and choose **Open table (columns, keys, DDL)**. The tab has three pages:

- **Properties:** columns, keys, foreign keys, indexes, references (the keys of other tables that point here) and the DDL.
- **Data:** the rows, with everything the [results grid](results.md) can do.
- **Diagram:** this table and the ones connected to it.

![The Properties page of a table with one column marked for deletion](../../site/public/img/docs/table.webp)

## Change the structure

On the **Properties** page, use the buttons at the bottom to add a column or a foreign key, or to delete the selected one. RBeaver only collects your changes. **Save** opens the SQL for them in an editor, where you read it and run it. **Revert** forgets them.

> Nothing changes in the database until you run that script.

Changing an existing column, such as its type or name, isn't possible here yet. Use an `ALTER TABLE` statement.

## ER diagram

Right-click a schema or a table and choose **ER diagram**.

![An ER diagram with a new table and a new column, not saved yet](../../site/public/img/docs/diagram.webp)

- Drag tables to arrange them, and drag the background to move around. **Auto layout** arranges them for you.
- Click a table to highlight its relations. Double-click to open it.
- Right-click the background to create a table, or a table to add or delete columns and foreign keys.
- **Generate SQL** opens the script of your changes.

## Procedures, functions and triggers

Right-click one in the tree and choose **Open SP / function editor** or **Open trigger editor** (`F4`). Change the source and press `Ctrl+S` to save it in the database.
