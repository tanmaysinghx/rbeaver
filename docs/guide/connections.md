---
title: Connections
description: Create, test, colour, import and share database connections.
---
## Create a connection

1. Choose **Database ▸ New Database Connection** (`Ctrl+Shift+N`).
2. Pick your database and choose **Next**.
3. Fill in the settings.
4. Choose **Test Connection…**. If it fails, the message says why.
5. Choose **Finish**.

![The first step of a new connection: the eight databases RBeaver connects to](../../site/public/img/docs/new-connection.webp)

The settings are the usual ones: host, port, database, user name and password. SQLite and DuckDB ask for a file instead. [Database notes](databases.md) covers what is special about each database.

Have a connection URL? Choose **Connect by: URL** and paste it, for example `jdbc:postgresql://db.example.com:5432/shop`. RBeaver fills the fields from it, including the user name and password if they are in it, and names the parameters it doesn't use. Only the fields are saved. Oracle has its own connection types instead.

The **Driver properties** tab has the settings of the driver itself, by the names DBeaver uses:

| Database | Properties |
|---|---|
| PostgreSQL | `ApplicationName`, `connectTimeout` (seconds), `options`, `tcpKeepAlive` |
| MySQL, MariaDB | `connectTimeout` (milliseconds), `sessionVariables`, `tcpKeepAlive` |
| SQL Server | `applicationIntent`, `applicationName`, `loginTimeout` (seconds) |
| ClickHouse | `connection_timeout` (milliseconds) |

Leave a value empty for the default, shown in grey. They are saved in `connections.toml`, so don't put passwords there.

Double-click a connection to connect. Its menu (right-click) has **Edit connection…**, and `F4` opens the same settings.

## Where passwords are kept

Passwords go into your system's keychain: Windows Credential Manager, the macOS Keychain, or the Secret Service on Linux. RBeaver never writes them to its own files. In [portable mode](install.md#portable-use) they are kept in memory until you close the program.

## Connection types

Each connection is **Development**, **Test** or **Production**. The type colours the connection in the toolbar, so you can see where you are. **Production** also changes how RBeaver behaves:

- It ticks **Read-only connection** when you choose it. You can clear that again.
- It always asks before [dangerous statements](safety.md#dangerous-statements), even if you turned the question off.
- It hides [sensitive columns](safety.md#sensitive-columns), unless you changed that in Preferences.
- It limits a `SELECT` that has no limit of its own, so a stray query can't read a whole table. Oracle is the exception.

## SSL and SSH

The settings have an **SSL** tab, and **+ SSH** adds a tunnel. Both are explained in [SSL and SSH](security.md).

## Share connections with a team

A team can keep a list of connections in one file, for example in a Git repository. RBeaver shows them next to your own.

1. In **Window ▸ Preferences ▸ Connections**, enter the path of the file as **Team connections**.
2. To add one of your connections to it, right-click the connection and choose **Share with team**.

The file never contains passwords, user names or the paths of key files; everyone enters their own. A password you save for a team connection belongs to that exact server and those security settings. If someone changes the address in the file, your password isn't sent there and RBeaver asks for it again.

## Disconnect

**Database ▸ Disconnect** closes the current connection, and **Disconnect All** closes every one of them. **Invalidate/Reconnect** reads the tables again, for example after someone else changed them.
