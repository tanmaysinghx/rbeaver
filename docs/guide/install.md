---
title: Install and update
description: Install RBeaver on Windows, macOS or Linux, get past the first-start warning, update it and remove it.
---
Downloads are on the [home page](/#download) and on the [releases page](https://github.com/tanmaysinghx/rbeaver/releases). If there is no release for your system, you can [build RBeaver from source](build.md).

## Windows

You need Windows 10 or 11, 64-bit.

1. Run `RBeaver-windows-x64-setup.exe`. It installs for your user only, so it needs no administrator.
2. If Windows shows "Windows protected your PC", choose **More info**, then **Run anyway**. The warning appears because the installer isn't signed by a registered publisher yet.
3. Read the licences, choose **I accept the agreement**, and follow the remaining steps.
4. Start RBeaver from the Start menu. You can delete the setup file; if you open it again, it offers to start RBeaver.

To run RBeaver without installing it, unpack `RBeaver-windows-x64.zip` and start `rbeaver.exe`.

## macOS

> **Coming soon.** As long as the [home page](/#download) says so, there is no download for the Mac yet, and you have to [build RBeaver from source](build.md).

You need macOS 11 or newer. The download runs on Apple silicon and Intel.

1. Open `RBeaver-macos-universal.dmg` and drag RBeaver to Applications.
2. Open RBeaver once. macOS refuses, because the app isn't signed by a registered developer yet.
3. Go to **System Settings ▸ Privacy & Security** and choose **Open Anyway**.

## Linux

You need a 64-bit system as new as Ubuntu 22.04 or Debian 12.

**AppImage:** make it executable, then start it.

```sh
chmod +x RBeaver-linux-x64.AppImage
./RBeaver-linux-x64.AppImage
```

**Debian and Ubuntu:**

```sh
sudo apt install ./RBeaver-linux-x64.deb
```

**Anything else:** unpack `RBeaver-linux-x64.tar.gz` and run `rbeaver`.

## Check a download

Every release has a `SHA256SUMS.txt`. Put it next to the file you downloaded and compare:

```sh
sha256sum --ignore-missing -c SHA256SUMS.txt
```

On Windows, run `Get-FileHash RBeaver-windows-x64-setup.exe` in PowerShell and compare the result with the line in the file.

## Updates

Once a day RBeaver asks GitHub whether there is a newer release. If there is, an **Update** button appears in the toolbar. It shows the release notes and lets you update, wait, or skip that version. To look right away, use **Help ▸ Check for Updates**.

What the update button does depends on how you installed RBeaver:

| Installed with | What happens |
|---|---|
| Windows installer | The new version is installed and RBeaver restarts |
| AppImage | The file is replaced and RBeaver restarts |
| macOS `.dmg` | The new disk image opens; drag RBeaver over the old one |
| `.zip`, `.deb`, `.tar.gz` | The download page opens |

A downloaded update is used only if it matches the checksum published with the release. The daily request contains the program's name and version and nothing else. To turn it off, clear **Automatic updates check** in **Window ▸ Preferences ▸ General**.

## Portable use

Start RBeaver with a folder of its own and it keeps settings, connections, scripts and history there:

```sh
rbeaver --portable ./rbeaver-data
```

Passwords aren't written to that folder. They are kept in memory until you close RBeaver.

## Uninstall

- **Windows:** Settings ▸ Apps ▸ Installed apps ▸ RBeaver ▸ Uninstall.
- **macOS:** move RBeaver from Applications to the Trash.
- **Linux:** `sudo apt remove rbeaver`, or delete the AppImage or folder.

Your connections and scripts stay behind. [Files and folders](files.md) says where they are if you want to delete them too.
