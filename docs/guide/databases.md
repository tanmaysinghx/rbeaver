---
title: Database notes
description: What to enter for each database, and what doesn't work yet.
---
## PostgreSQL

Default port 5432. The tree shows every schema of the database you connect to. For another database on the same server, make another connection.

## MySQL and MariaDB

Default port 3306. Leave **Database** empty to see all databases.

## SQLite

Choose the database file. A path that doesn't exist yet becomes a new, empty database when you choose **Finish**. Row counts in the tree are estimates for files larger than 64 MB.

## DuckDB

DuckDB is built in, so there is nothing to install. The **Database file** can be:

- a DuckDB database
- `:memory:`, for a database that disappears when you disconnect
- a CSV, TSV, Parquet or JSON file, or a folder of them: see [Files and joins](files-and-joins.md)

## SQL Server

Default port 1433. This driver hasn't been run against a real server yet.

- **Windows sign-in:** on Windows, leave the user name empty to sign in with your own account, or enter `DOMAIN\user`.
- **Named instances:** add the name to the host, as in `server\SQLEXPRESS`.
- **Scripts** are split at `GO` lines. `GO 5`, to repeat a batch, isn't supported.
- **The tree** shows one database, the one you connect to.
- **Certificates:** `verify-ca` also checks the server's name.

## ClickHouse

RBeaver uses the HTTP interface: port 8123, or usually 8443 with SSL. Results can't be edited in the grid, because ClickHouse's keys aren't unique and it has no transactions. Use SQL statements instead.

## Oracle

Default port 1521, for Oracle 12.1 and newer. You don't need an Oracle client. This driver has never been run against a server.

Choose how to name the database under **Connection Type**:

- **Basic:** host, port and a service name or SID.
- **TNS:** an alias from `tnsnames.ora`. **TNS Path** is the folder with that file; if it is empty, the `TNS_ADMIN` variable is used.
- **Custom:** a connect string such as `tcps://db.example.com:2484/service`, or a `jdbc:oracle:thin:@…` address. Use `tcps` for an encrypted connection.

Cancelling a running statement needs Oracle 18c or newer and the `ALTER SYSTEM` privilege. Without them, RBeaver can only stop fetching rows. `DBMS_OUTPUT` and bind variables aren't supported yet.
