---
title: Troubleshooting
description: Fixes for start, connection, SSH and certificate problems, and what to put in a bug report.
---
## RBeaver doesn't start

- **Windows or macOS shows a warning:** see [Install](install.md); the downloads aren't signed yet.
- **The AppImage does nothing:** make it executable with `chmod +x`.
- **The window closes at once:** look at `crash.log` and `rbeaver.log` in the [data folder](files.md#files-and-folders). RBeaver draws with your graphics card, so also try updating its driver.

For more detail, start RBeaver from a terminal with logging turned on:

```sh
RUST_LOG=debug rbeaver
```

## It can't connect

1. Open the connection's settings and choose **Test Connection…** to see the full message.
2. Check that the host and port are right, and that a firewall doesn't block them.
3. If the database is only reachable from inside a network, add an [SSH tunnel](security.md#ssh-tunnels).

**It says "Connecting" and never finishes.** The server accepted the connection but doesn't answer. RBeaver has no time limit for this yet. Check that the port belongs to the database and not to another service.

## Certificate errors

- **The certificate isn't trusted:** your server probably uses a private authority. Give its certificate as **CA Certificate** on the [SSL tab](security.md#ssl).
- **The name doesn't match:** connect with the name in the certificate, not with an IP address.

Don't switch to `require` only to make the message go away. It turns the check off.

## SSH problems

- **The host key has changed:** RBeaver refuses to connect, because someone might be posing as the server. If you know that the server was reinstalled, remove the old line with `ssh-keygen -R <host>` and connect again.
- **The tunnel works, but the database doesn't answer:** on the **Main** tab, enter the database's address as the SSH server sees it.

## Rows can't be edited

The result must come from one table with a primary key, through a plain `SELECT *`. [Results and editing](results.md#edit) has the full list. Also check that the connection isn't read-only.

## Connections or settings are gone

If RBeaver can't read one of its files, it renames it to `<file>.corrupt-<time>` and starts with an empty one. Your data is still in the renamed file, in the [settings folder](files.md#files-and-folders).

## Report a problem

[Open an issue on GitHub](https://github.com/tanmaysinghx/rbeaver/issues) and include:

- what you did, what you expected and what happened
- the details from **Help ▸ About ▸ System ▸ Copy details**
- the kind and version of your database

Remove server names, user names and data you don't want to be public. Issues can be read by everyone.
