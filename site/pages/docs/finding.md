---
title: Finding things
description: One list that finds any action, tab, setting or conversation, and a history of the commands you ran, to find one and type it again.
---

## Find anything

Astrum has a menu for everything, a settings screen, a list of themes, a list of saved conversations, and tabs. **Find anything** is all of them in one list, for when you know what you want and not where it is.

Click `≡ menu` → **Find anything…**, or press <kbd>Ctrl+B</kbd> <kbd>P</kbd>.

{{shot anything | The Find anything list open over a shell, with "tab" typed: New tab, Next tab, Previous tab and other actions with their keys, then Go to tab 1 and Go to tab 2, then the settings Tabs are named after and Tabs are shown with their values | Find anything, narrowed to "tab"}}

Type a few letters and the list narrows as you type. Several words narrow it further, in any order: `side tab` finds "Tabs are shown". Click an entry, or move to it with <kbd>↑</kbd> <kbd>↓</kbd> and press <kbd>Enter</kbd>. <kbd>Esc</kbd> closes the list.

| The list has | Choosing one |
| --- | --- |
| every action, with its key | does it, as the menu or the key would |
| the tabs | goes to that tab |
| your [layouts](layouts.html) | opens it |
| the settings, each with its value | opens the settings screen at that row |
| the themes | changes to that theme |
| the saved [conversations](agent.html#conversations) | opens it in this tab |

Words narrow every other list in Astrum the same way now: the models, the themes, the conversations.

## The history of commands

Astrum keeps the commands you run, across tabs, sessions and restarts, so that the one from last week can be found without remembering which tab it was typed in.

Click `≡ menu` → **History of commands…**, or press <kbd>Ctrl+B</kbd> <kbd>H</kbd>, or type `/ran` in the agent panel.

{{shot history | The History of commands list open over a shell: eight commands, the newest first, each with how long ago it ran and in which folder; pytest is marked exit 1 | The history of commands}}

The list has the newest first, each command once, with when it last ran, where, and how it ended if it failed. Commands run in the folder you are in are marked `here`. Type to narrow it; several words in any order.

Choosing a command types it at the prompt of the pane you are in. It is not run: look at it, change it, then press <kbd>Enter</kbd> yourself.

### What is kept

For each command that ends at a prompt:

- the line you typed;
- the folder it ran in, and the machine if it was not this one;
- how it ended (its exit code), when it started and how long it took;
- which session it ran in.

What it printed is not kept. Nor is anything typed into a program rather than at the shell's prompt.

It is kept in `~/.local/share/astrum/history/`, in a file only you can read, for 90 days. `history_days` in the config file sets another number, and `0` keeps it for good (the newest 50,000). It needs shell integration, which zsh, bash and fish have.

### What is left out

- **A line typed with a space in front** is not kept, as shells have it for their own history. It is the way to run one command without a trace.
- **A secret in a line** is taken out before the line is written: a key or token with a shape Astrum knows, a password in a URL, something set under a name such as `API_KEY=`. The rest of the line is kept. This is the same check that hides secrets from the model, and has the same limit: it is a safety net, not a guarantee. See [Secrets](agent.html#secrets).

### The agent can search it

The agent has a tool that reads the history, so it can answer "what did I run to deploy last time?" or "which commands failed today?". It only reads, and is not asked about, like its other reading. What it is given is the lines as they are kept, secrets already out.

### Turning it off, and deleting it

`≡ menu` → Settings → **Keep a history of commands** turns it off (`history = false` in the config file). What was kept stays until you delete it:

```bash
astrum history --forget
```

From a shell, `astrum history` prints what is kept, and `astrum history words` what has those words. See [Scripting](scripting.html#the-history-of-commands-from-a-shell).

## Finding text on screen

To find words in what a pane has printed, see [Finding text](tabs-and-panes.html#finding-text). To get from one command's output to the next, see [From prompt to prompt](tabs-and-panes.html#from-prompt-to-prompt).
