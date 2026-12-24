---
title: Safety
description: How RBeaver protects you from destructive statements and keeps sensitive data off the screen.
---
## Dangerous statements

RBeaver asks before it runs a statement that can destroy a lot of data at once:

- `DELETE` or `UPDATE` without `WHERE`
- `TRUNCATE`
- `DROP`

![RBeaver asks before a DELETE without WHERE on a production connection, and estimates 12,433 rows](../../site/public/img/docs/confirm.webp)

The question shows about how many rows are affected. If the statement is part of a script, nothing of the script has run yet. You can turn the question off in **Preferences ▸ User Interface ▸ Confirmations**, but production connections always ask.

It is a safety net, not a guarantee: a `DELETE` with a wrong `WHERE` runs without a question.

## Read-only connections

Tick **Read-only connection** in a connection's settings to refuse every change made through it. It is ticked for you when you set the type to **Production**.

For real protection, also use a database account that is only allowed to read.

## Sensitive columns

On production connections, RBeaver shows dots in place of email addresses, passwords and card numbers. That goes for the grid, the other views and every export.

It finds these columns by name, such as `email`, `password` or `card_number`, and by content, so a renamed column is usually caught too. Choose **Never**, **On production connections** or **Always** in **Preferences ▸ Editors ▸ Data Editor**.

This keeps data off your screen and out of files. It isn't access control: a query can change a value so that it is no longer recognised.

## What leaves your computer

RBeaver has no telemetry. It talks to:

- **your databases**, and SSH servers if you use them
- **GitHub**, once a day, to [look for a new version](install.md#updates); you can turn that off
- **Anthropic**, only if you set up the [AI assistant](ai.md#what-is-sent)
