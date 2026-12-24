---
title: Scripts and Git
description: Where scripts are saved, and how to commit them, see changes and get an old version back.
---
## Scripts are files

Every script is an ordinary `.sql` file, named `Script.sql`, `Script-1.sql` and so on. You find them in the **Files** view under **Scripts**. RBeaver remembers which connection each one belongs to.

- Save the current script with `Ctrl+S`, or all of them with `Ctrl+Shift+S`.
- Open any other `.sql` file with `Ctrl+O`.

The folder is listed in [Files and folders](files.md).

## Version control

If [Git](https://git-scm.com/) is installed, you can keep the history of your scripts.

1. Right-click **Scripts** in the Files view and choose **Commit…**. The first time, choose **Create Git repository**.
2. Tick the scripts to commit. The right side shows what changed.
3. Write a message and choose **Commit**.

![Committing a new script, with its content shown as the change](../../site/public/img/docs/git.webp)

**Show in History**, in the menu of the folder or of one script, lists earlier commits and what they changed. **Open this version** opens a script as it was then.

RBeaver never pushes or fetches. To share scripts, use your usual Git tools in that folder.
