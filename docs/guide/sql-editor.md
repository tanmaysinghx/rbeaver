---
title: SQL editor
description: Write, complete, format, run and cancel SQL, read execution plans and find old queries again.
---
Press `Ctrl+]` for a new script. It runs on the connection shown in the toolbar; choose another one there at any time.

## Run

| To run | Press |
|---|---|
| The statement under the caret, or the selected text | `Ctrl+Enter` |
| The whole script | `Alt+X` |

Bars at the left of the text show where each statement begins and ends. Each result gets a tab of its own below the script; the ✕ on a tab closes that result. If the connection isn't open, RBeaver opens it first.

To stop a running query, press `Ctrl+Shift+Backspace` or choose **SQL Editor ▸ Cancel active query**. The rest of the window keeps working while a query runs.

## Complete and format

- `Ctrl+Space` completes tables, columns, schemas, functions and keywords. It knows aliases: after `FROM orders o`, typing `o.` offers the columns of `orders`.
- `Ctrl+Shift+F` formats the script.
- `Ctrl+/` turns the current lines into comments and back.

Tables, aliases and columns are coloured by what they are in the connected database, so a mistyped name is easy to spot.

## Execution plan

Press `Ctrl+Shift+E` to see how the database would run the statement under the caret.

![An execution plan as a tree, with the full table scan marked and explained](../../site/public/img/docs/plan.webp)

The plan is a tree. Where the database gives costs, bars show which steps are the most expensive. Full table scans are marked, and advice about indexes appears below. Not every database's plan can be shown as a tree; the others appear as the database returns them.

## Find anything

Press `Ctrl+3` and type a few letters. The list has commands, tables of connected databases and your scripts.

![The search box after typing two letters: matching commands and tables](../../site/public/img/docs/find.webp)

## History and log

Two buttons at the right of the result tabs open them:

- **Query history** keeps the last 1,000 statements you ran, across restarts. Search it, then add a statement to the script or copy it. **Help ▸ Clear History…** empties it.
- **Execution log** lists what ran in this script, how long it took and what went wrong.
