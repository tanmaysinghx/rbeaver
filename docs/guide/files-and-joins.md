---
title: Files and joins
description: Query CSV, Parquet and JSON files with SQL, and join tables from different databases in one query.
---
Both features use DuckDB, which is built into RBeaver.

## Query files

1. Create a [new connection](connections.md) and pick **DuckDB**.
2. As **Database file**, enter the path of a file or of a folder.

Each file becomes a view named after it, so `sales.csv` is `sales`. RBeaver reads `.csv`, `.tsv`, `.parquet`, `.json`, `.jsonl` and `.ndjson`, also when they are compressed as `.gz` or `.zst`. Folders inside the folder aren't included.

```sql
SELECT region, sum(amount) AS total
FROM sales
GROUP BY region
ORDER BY total DESC;
```

## Join across connections

In a script on any DuckDB connection, name a table with its connection first:

```sql
SELECT c.name, sum(p.amount) AS paid
FROM "Shop"."public"."customers" AS c
JOIN "Billing"."payments" AS p ON p.customer_id = c.id
GROUP BY c.name;
```

`"Shop"` and `"Billing"` are the names of two saved connections. They can be any databases RBeaver connects to, also through SSH tunnels. Leave the schema out for databases without schemas.

If you don't have a DuckDB connection yet, create one with `:memory:` as the file.

### What to know

- **Whole tables are copied into memory,** up to 1,000,000 rows each. For a larger table, create a view with the rows you need in its own database, and use that.
- **They are copied again every time** you run the statement, so you always see current data.
- **They can only be read.** Change a table in a script on its own connection.
- **Hidden stays hidden.** If a production connection takes part, [sensitive columns](safety.md#sensitive-columns) are hidden in the result.
- It works in the app, not in the [command line tool](cli.md).
