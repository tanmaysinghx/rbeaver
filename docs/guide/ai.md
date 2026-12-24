---
title: AI assistant
description: Set up the assistant, ask for queries, explanations and fixes, and know what is sent.
---
The **Chat** view writes, explains and fixes SQL with Claude, Anthropic's model. It is off until you set it up, and it needs an Anthropic account, which bills you for use.

> This feature is new and has only been tested against a mock service so far.

## Set it up

1. Choose **Set up AI assistant…** in the Chat view (`Ctrl+I`).
2. Enter an API key from the [Claude Console](https://platform.claude.com/). It is saved in your system's keychain. You can leave it empty if you signed in with `ant auth login` or set the `ANTHROPIC_API_KEY` variable.
3. Choose a model and save.

To stop using it, open the settings again and choose **Turn off AI**.

## Ask

Type a question and press `Ctrl+Enter`. For example: *"Customers who ordered in October but not in November."*

![The assistant explains a mistyped column and offers the corrected query](../../site/public/img/docs/ai.webp)

- The paperclip sends the current query along, with its error if it had one.
- **Insert into editor** puts an answer's SQL into your script.
- **+** starts a new conversation. Conversations are gone when you close RBeaver.

The assistant never runs anything. You read the SQL, then run it yourself.

## What is sent

| Sent | Never sent |
|---|---|
| Your question | Rows from your tables |
| The current query and its error, if you attach them | Passwords |
| Table and column names, unless you turn that off | |

To keep names to yourself, clear **Send table and column names with new conversations** in the AI settings. The assistant then has to ask you for them.
