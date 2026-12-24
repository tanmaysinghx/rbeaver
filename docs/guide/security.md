---
title: SSL and SSH
description: Encrypt a connection, check the server's certificate, and reach databases through SSH tunnels and jump servers.
---
## SSL

Open the **SSL** tab of the connection's settings. The **SSL mode** decides two things: whether the connection is encrypted, and what is checked.

| SSL mode | Encrypted | Certificate checked | Server name checked |
|---|---|---|---|
| `disable` | No | No | No |
| `allow` | Only if the server insists | No | No |
| `prefer` (default) | If the server can | No | No |
| `require` | Always | Only if you give a CA certificate | No |
| `verify-ca` | Always | Yes | No |
| `verify-full` | Always | Yes | Yes |

Use `verify-full` for any server you reach over the internet. The modes without a certificate check protect against someone listening, but not against someone pretending to be your server.

All files are in PEM format, and all are optional:

- **CA Certificate:** the authority that signed the server's certificate. Without one, RBeaver uses the certificates your system trusts.
- **Client Certificate** and **Client Private Key:** only if the server asks you to identify yourself with a certificate.

Oracle has no SSL tab. Choose encryption in its connect string instead; see [Oracle](databases.md#oracle).

## SSH tunnels

If the database can only be reached from another machine, let RBeaver go through that machine.

![SSH settings of a connection, with one jump server](../../site/public/img/docs/ssh.webp)

1. In the connection's settings choose **+ SSH**.
2. Enter the SSH server's address and your user name there.
3. Choose how you sign in: **Password**, **Public Key** (with the key's passphrase, if it has one) or **Agent**.
4. Choose **Test tunnel configuration**.

On the **Main** tab, enter the database's address *as the SSH server sees it*. If the database runs on the SSH server itself, that is `localhost`.

**Agent** uses the keys of your running SSH agent. On Windows, PuTTY's Pageant works too.

### Jump servers

If you have to pass through several machines, open **Jump servers** and choose **Add jump server** for each. The first one is reached directly, and each one leads to the next. Every server has its own sign-in.

### One-time codes

If the server asks for a code, RBeaver shows its question while connecting. Codes aren't saved.

### Unknown host keys

The first time you connect, RBeaver shows the server's key fingerprint and asks whether to trust it. Compare it with the one your administrator gives you. Keys you accept are added to `~/.ssh/known_hosts`, the same file `ssh` uses. If a server's key has *changed* since then, RBeaver refuses to connect.

> **MySQL and MariaDB:** `verify-full` doesn't work through an SSH tunnel yet. Use `verify-ca` there.
