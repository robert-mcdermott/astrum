---
title: Tabs and panes
description: Open, name and move tabs, bring back one you closed, split them into panes, search and copy the scrollback, follow links, and see the pictures programs print.
---

## Tabs

Each tab has a shell of its own, which keeps running whether you are looking at it or not.

| Do this | With the mouse | With the keyboard |
| --- | --- | --- |
| New tab | click `+` in the tab bar, or right-click a tab → New tab | <kbd>Ctrl+B</kbd> <kbd>c</kbd> |
| Go to a tab | click it | <kbd>Ctrl+B</kbd> <kbd>1</kbd> to <kbd>9</kbd> |
| Next or previous tab | turn the mouse wheel over the tab bar | <kbd>Ctrl+B</kbd> <kbd>n</kbd> / <kbd>p</kbd> |
| Rename a tab | right-click it → Rename | <kbd>Ctrl+B</kbd> <kbd>,</kbd> |
| Move a tab | drag it along the tab bar, or right-click it → Move left / Move right | <kbd>Ctrl+B</kbd> <kbd><</kbd> / <kbd>></kbd> |
| Close a tab | click its `✕`, middle-click it, or right-click it → Close tab | `exit` in its shell, or <kbd>Ctrl+B</kbd> <kbd>x</kbd> in its last pane |
| Bring back a tab or pane you just closed | click `undo` on the status bar, or `≡ menu` → Bring back what was closed | <kbd>Ctrl+B</kbd> <kbd>u</kbd> |
| Give a tab a color | right-click it → Color… | |
| Show the tabs as a list down the side | `≡ menu` → Settings → Tabs are shown | `tabs = "side"` in the config file |

### Opening a tab

A new tab starts in the directory of the pane you were in, so `+` is the quick way to get a second shell in the same project. A new tab opened from a [tab on another machine](other-machines.html) is on this machine; to open another there, use `≡ menu` → New tab on another machine… again.

### Going to a tab

Click it. Turning the mouse wheel over the tab bar steps through the tabs, one at a time, and wraps around at the ends. With the keyboard, <kbd>Ctrl+B</kbd> <kbd>n</kbd> and <kbd>Ctrl+B</kbd> <kbd>p</kbd> go to the next and previous tab, and <kbd>Ctrl+B</kbd> and a number from 1 to 9 goes straight to that one. In a tab split into panes, <kbd>Ctrl+B</kbd> <kbd>→</kbd> past the right-most pane goes on to the next tab, and <kbd>Ctrl+B</kbd> <kbd>←</kbd> past the left-most to the previous one.

### Naming a tab

A tab names itself after what it is doing: the program running in it if there is one, otherwise the last part of the directory its shell is in, otherwise the title its program gave it. A tab on another machine says which machine first, as in `web-3: src`.

Six tabs that each run the same program then all say the same. To name tabs after their folder instead, whatever runs in them, open `≡ menu` → Settings and click **Tabs are named after** until it says "their folder" (`tab_title = "folder"` in the config file). It changes every tab at once, and is remembered.

To give it a name of your own, right-click it and choose Rename (or press <kbd>Ctrl+B</kbd> <kbd>,</kbd>), type the name and press <kbd>Enter</kbd>. <kbd>Esc</kbd> leaves it as it was. A name you give stays with the tab, through restarts too. Rename it to nothing at all and it goes back to naming itself. `/rename name` in the agent panel does the same.

### Moving a tab

Press on a tab, hold the button, and drag it along the tab bar: it takes the place of each tab it passes over. Right-click a tab for Move left and Move right, or press <kbd>Ctrl+B</kbd> <kbd><</kbd> and <kbd>Ctrl+B</kbd> <kbd>></kbd> to move the tab you are in.

### Closing a tab

Click the tab's `✕`, middle-click the tab, or right-click it and choose Close tab. Typing `exit` in a tab's only shell closes it too.

Closing the last tab ends the session for good: nothing of it is kept, and the next `astrum` starts a fresh one. To leave with everything still running, detach instead. See [Sessions that come back](sessions.html#when-a-session-ends-for-good).

### Bringing back what you closed {#bringing-back}

A tab or pane you close is not ended at once. It is taken off the screen and kept for a minute, still running, and the status bar says so: `closed "npm" · undo`. Click `undo` (or `≡ menu` → Bring back what was closed, or <kbd>Ctrl+B</kbd> <kbd>u</kbd>) and it is back where it was: a tab in its place in the bar, a pane in its place among the splits, with everything in it as it was. One slip on a `✕` no longer costs what was running there.

When the minute is up, its shells are ended. Until then they go on running, so a tab closed to stop what runs in it stops when the time is up and not at once. Close several things and `undo` brings them back one at a time, the last one first.

Not kept, and closed at once as before:

- a shell that ended by itself: `exit`, or a program that was the tab's only one finishing;
- the last tab of a session, since closing it ends the session;
- a tab or pane on [another machine](other-machines.html);
- anything at all once the session is stopped, or moved onto a new Astrum by `astrum upgrade`.

`undo_close_secs` in the config file sets the time. `0` closes everything at once, as before 0.15.0.

### A color for a tab

Right-click a tab → **Color…** and choose red, yellow, green, blue, the theme's color or its second color. The tab gets a bar of that color before its number, in the tab bar and in the list at the side, and keeps it through restarts. Nothing else about the tab changes. Choose **No color** to take it off.

### Tabs in a list down the side {#tabs-at-the-side}

The tab bar has room for a number and a name. With several tabs that each have an agent at work, there is more to say than that. `≡ menu` → Settings → **Tabs are shown**, clicked until it says "in a list down the side" (`tabs = "side"` in the config file), puts the tabs in a column at the left instead:

{{shot sidetabs | A terminal window running Astrum with the tabs listed down the left side: tab 1, inventory, whose agent is asking to edit a file; tab 2, npm, whose agent is running a build; and tab 3, notes, which is finished. The rest of the window shows a failed test run and the agent panel asking to make the fix | The tabs in a list down the side, each with what it is doing}}

- Each tab has its number, its mark, its name and its `✕`, and under them a line saying what it is doing: what its agent is asking, the command its agent is running, what one of its panes says, or else its folder or the program running there, and how many panes it has.
- Click a tab to go to it, its `✕` to close it, and `+ new tab` under the last one for another. Drag a tab up or down to move it, and right-click it for its menu, as in the bar.
- The session's name is at the top. Click it for the [sessions](sessions.html).
- The row the tab bar had goes to the shell.

The list takes 24 columns (`tabs_width`). Click `«` at its top to fold it to five, which keep the numbers and the marks; `»` opens it again. Whether it is folded is remembered (`tabs_folded`).

In a window narrower than 70 columns there is no room for a list, and the tab bar is shown as before. With more tabs than rows, each tab takes one row; with more than that, the ones around the tab in front are shown. Where the agent panel goes [beside the shell by itself](agent.html#opening-the-panel), it does so from 140 columns of what the list leaves.

Until you choose it, nothing changes: the tab bar along the top is how Astrum starts.

### What the tab bar shows

A tab can carry a mark before its name, so that you know what is going on in tabs you are not looking at:

| Mark | Means |
| --- | --- |
| a spinner | the tab's agent is at work |
| `?` | the tab's agent is asking you something |
| `✓` | the tab's agent finished while you were in another tab |
| `✗` | the tab's agent stopped with an error while you were in another tab |
| `●`, in the accent color | something happened there while you were away: a command finished, or a program rang the bell |
| `●`, in yellow | a command is running there |

A tab on a [machine you asked to be careful on](agent.html#machines-to-be-careful-on) has its number in red.

The marks for what happened while you were away go once you look at the tab. If there are more tabs than fit, the bar ends with `…`. In a named session, the session's name is at the right-hand end of the bar. [Several agents at once](several-agents.html) has more on following the agents of several tabs.

## Panes

A tab can be split into panes, each with a shell of its own, and split again as often as there is room.

{{shot panes | A terminal window running Astrum with three tabs in the tab bar, the front tab divided into three panes: an editor with a source file on the left, a failed test run at the top right and a server's log at the bottom right | A tab split into three panes}}

| Do this | With the mouse | With the keyboard |
| --- | --- | --- |
| Split side by side | right-click the pane → Split right, or `≡ menu` → Split right | <kbd>Ctrl+B</kbd> <kbd>\|</kbd> or <kbd>%</kbd> |
| Split one above the other | right-click the pane → Split down, or `≡ menu` → Split down | <kbd>Ctrl+B</kbd> <kbd>-</kbd> or <kbd>"</kbd> |
| Move between panes | click the pane | <kbd>Ctrl+B</kbd> and an arrow key |
| Resize panes | drag the divider between them | <kbd>Ctrl+B</kbd>, then <kbd>Alt</kbd> and an arrow key |
| Zoom one pane to fill the tab, and back | right-click it → Zoom / Unzoom, or `≡ menu` → Zoom pane | <kbd>Ctrl+B</kbd> <kbd>z</kbd> |
| Move a pane, or have two change places | right-click it → Move this pane…, then click where it goes | <kbd>Ctrl+B</kbd> <kbd>M</kbd>, then click |
| Close a pane | right-click it → Close pane | <kbd>Ctrl+B</kbd> <kbd>x</kbd>, or `exit` in its shell |

### Splitting

Split right puts a new pane to the right of the one you are in, and Split down puts one below it; each takes half the space. The new pane's shell starts in the directory of the pane it was split from, and the keyboard goes to it. In a tab on another machine, the new pane is on that machine too. When a pane is too small to halve, Astrum says there is not enough room.

### Moving between panes

Click a pane to type in it. With the keyboard, <kbd>Ctrl+B</kbd> and an arrow key moves to the pane in that direction. The divider is lit along the pane the keyboard is in.

The mouse wheel scrolls whichever pane it is over, without moving the keyboard there, so you can look back through one pane while typing in another.

### Resizing

Press on the line between two panes and drag it. The panes on either side grow and shrink as you go, and the programs in them are told their new size.

### Moving a pane

Right-click a pane → **Move this pane…** and the pane is held: it is marked, and as you move the pointer over the other panes a frame shows where it would go.

- Click the **middle** of another pane and the two change places.
- Click near an **edge** of another pane (its outer quarter) and the pane you hold is given that half of the other's space: to its left or right, above or below it. Its old neighbour takes over the space it left.

{{shot move | A tab split in two, a failed test run on the left and an editor on the right. The left pane has a frame around it and the words "moving this pane"; the lower half of the right pane has a brighter frame and the words "put it here" | A pane held for moving, and where it would go}}

Any key, or the right button, lets go of it without moving anything. The keyboard goes with the pane, and whatever runs in it carries on; nothing is restarted. The floating pane is not moved this way: drag it by its title.

### Zooming

Zoom lets one pane fill the whole tab for a while; the others are hidden, not stopped, and carry on running. The status bar says so while it lasts (`⤢ zoomed · 1 of 3 panes`). Right-click and choose Unzoom, or press <kbd>Ctrl+B</kbd> <kbd>z</kbd> again, to bring them back. Splitting a zoomed tab brings the others back first. Zoom is only offered in a tab with more than one pane.

### Closing a pane

Right-click the pane and choose Close pane, press <kbd>Ctrl+B</kbd> <kbd>x</kbd>, or type `exit` in its shell. The pane next to it takes the space. Closing the last pane of a tab closes the tab.

A pane closed from the menu or with the key can be [brought back](#bringing-back) for a minute, like a tab: `undo` on the status bar puts it back beside the panes it was among.

### Dimming the other panes

In a tab with several panes, the divider is lit along the one the keyboard is in. To make it stand out more, `≡ menu` → Settings → **Dim the panes the keyboard is not in** (`dim_panes = true`) draws the others fainter. With a theme that colors what programs print, each color goes part of the way to the background; with your terminal's own colors, the text is drawn faint. Pictures are left as they are. It is off unless you turn it on.

### A floating pane

For a quick command without disturbing the splits, a tab can have one pane that floats over the others.

| Do this | With the mouse | With the keyboard |
| --- | --- | --- |
| Open a floating pane | right-click a pane → Open a floating pane | <kbd>Ctrl+B</kbd> <kbd>F</kbd> |
| Put it away, still running | click the `✕` on its frame | <kbd>Ctrl+B</kbd> <kbd>F</kbd> |
| Bring it back | right-click the tab, or a pane → Show the floating pane | <kbd>Ctrl+B</kbd> <kbd>F</kbd> |
| Move it | drag its title | |
| Change its size | drag the `◢` at its bottom right corner | |
| Make a pane of the splits float | right-click it → Float this pane | |
| Put it into the splits | right-click it → Put it back into the splits | |

{{shot float | A tab split in two, a failed test run on the left and an editor on the right; over the middle of both, a framed pane titled zsh showing git log and git status, with a ✕ at its top right and a corner mark at its bottom right | A floating pane over the tab's two panes}}

It starts at about 60% of the tab, in the middle, with a shell in the folder of the pane you were in. A click outside it moves the keyboard to the pane you clicked, and it stays in view; a click inside it brings the keyboard back. Putting it away does not stop what runs in it, and its tab is marked if it then needs you. It closes when its shell ends.

A tab has one. Where it is, and whether it is shown, is kept with the session: it comes back after a restart, and through `astrum upgrade`. `astrum run --float -- CMD` runs a command in one (see [Scripts and the command line](scripting.html)).

### The agent and panes

The agent works in one pane at a time: the one the keyboard was in when you asked it something. It stays there until it has finished, so you can move to another pane and carry on while it works. After that it follows the keyboard again. See [The agent](agent.html).

## Scrollback

Each pane remembers the last 10,000 lines its programs printed. `scrollback` in the config file changes that; the change applies to shells started afterwards.

| Do this | With the mouse | With the keyboard |
| --- | --- | --- |
| Scroll back and forward | turn the mouse wheel over the pane | <kbd>Shift+PageUp</kbd> / <kbd>Shift+PageDown</kbd>, or <kbd>Ctrl+B</kbd> <kbd>PageUp</kbd> / <kbd>PageDown</kbd> |
| Back to the bottom | scroll down, or start typing | any key typed into the shell |

A full-screen program (an editor, a pager) has the screen to itself. If it uses the mouse, the wheel goes to it; if it does not, the wheel is sent to it as arrow keys, so a pager such as `less` scrolls with the wheel too.

## Finding text

The search looks through everything a pane still remembers, newest first, and finds as you type.

| Do this | With the mouse | With the keyboard |
| --- | --- | --- |
| Open the search | right-click the pane → Find…, or `≡ menu` → Find in scrollback | <kbd>Ctrl+B</kbd> <kbd>/</kbd> |
| Next older match | click `↑` on the search bar | <kbd>Enter</kbd> or <kbd>↑</kbd> |
| Next newer match | click `↓` | <kbd>↓</kbd> |
| Close the search | click `✕` | <kbd>Esc</kbd> |

The matches are lit up in the pane, and the bar says which one you are on and how many there are (`3 of 12`), or that there is no match. Small letters find capitals too; a capital letter in what you type makes the search exact. <kbd>Backspace</kbd> takes back a letter, <kbd>Ctrl+U</kbd> clears the text, and pasting puts the pasted text into the search.

Pressing <kbd>Tab</kbd> keeps the search and turns it into [copy mode](#copy-mode): <kbd>n</kbd> and <kbd>N</kbd> then step to the older and newer matches, <kbd>v</kbd> starts selecting, <kbd>y</kbd> copies, and <kbd>q</kbd> leaves. Click the search text to type in it again.

{{shot find | A pane showing a git log, with a find bar across its top: the word being looked for, how many places it was found in, and buttons to step through them and to close | Finding a word in what has scrolled by}}

## Copying text

With the mouse:

- Drag across text to select it. When you let go, it is copied, and Astrum says how many characters.
- Double-click a word to select it, and click a third time for the whole line.
- Drag past the top or bottom of the pane and it scrolls, so a selection can reach into the scrollback.
- Click anywhere else to let go of the selection.

Copied text is handed to your terminal app's clipboard (that also works over SSH, where the terminal lets programs set the clipboard), and to the clipboard tool of the machine `astrum` runs on: `pbcopy` on macOS, `wl-copy` or `xclip` on Linux. `ASTRUM_CLIPBOARD_TOOL`, set before starting `astrum`, names another program to hand it to, or `none` to leave copying to the terminal alone.

To keep a selection from being copied the moment you let go, turn off `≡ menu` → Settings → Copy text as soon as it is selected (`copy_on_select = false` in the config file).

Paste the way you always do in your terminal app. What you paste goes to wherever the keyboard is: the shell, the agent panel, or a search.

### A command's output, whole

With shell integration (zsh, bash and fish have it), Astrum knows where each command and what it printed begin and end. Right-click anywhere in a command or its output:

- **Copy this command's output** copies everything it printed, however far it runs back into the scrollback.
- **Paste** pastes the text on the clipboard, as your terminal's own paste does. It is on the menu where Astrum can read the clipboard of the machine its terminal runs on: a Mac (`pbpaste`), a Linux desktop (`wl-paste` or `xclip`), WSL (Windows' own). Reached over `ssh`, that machine has no clipboard of yours, and the menu does not offer it: use your terminal's paste, which is often <kbd>Shift</kbd> with the right button, or <kbd>Ctrl+Shift+V</kbd>. `ASTRUM_PASTE_TOOL` names another program that prints the clipboard, or `none`.
- **Copy it with the command** copies the prompt and the command line too.

What was copied is shown selected for a moment, so you can see it was the right one.

The same menu has **Ask the agent about this command**, which hands the command and what it printed to [the agent](agent.html#asking-about-something-in-a-pane) with your question, and **Save this command and its output…**.

### A command and its output, saved to a file {#saving-a-command}

Right-click a command or its output → **Save this command and its output…**, then choose:

- **Save it as text**: the prompt, the command and what it printed, as plain text.
- **Save it as a web page, with its colors**: the same as a page any browser opens, drawn in the colors it had on screen. Good for a failed test run or a diff that is to go into a ticket or a message.

The file is written to your Downloads folder, or your home folder where there is no Downloads; `save_dir` in the config file names another place. It is named after the command and the time (`astrum-cargo-test-20261209-141502.html`), nothing is ever overwritten, and its path is copied, ready to paste. Secrets are taken out first, as they are for the model: see [Secrets](agent.html#secrets).

### From prompt to prompt

Scrolled back with the mouse, right-click the pane → **Previous prompt** or **Next prompt** to move the view from one command to the next; in copy mode, <kbd>[</kbd> and <kbd>]</kbd> do the same with the cursor.

### The history in your editor

Right-click a pane → **Open the history in my editor**: everything the pane has kept (its scrollback and its screen, as plain text) opens in your editor, at the line you were looking at, in a pane zoomed over this one. Search it, copy from it, save part of it elsewhere. It is written to a file only you can read, in Astrum's own folder, which is removed when the editor ends.

### In programs that use the mouse

Programs such as `vim` and `htop` handle the mouse themselves and get your clicks and drags as usual. Hold <kbd>Shift</kbd> while you drag to select text inside them with Astrum's selection instead, and hold <kbd>Shift</kbd> while you right-click to get Astrum's menu rather than theirs.

## Copy mode

Copy mode is the keyboard's way to select text. Press <kbd>Ctrl+B</kbd> <kbd>[</kbd>, or click `≡ menu` → Select with the keyboard. A `COPY` chip appears on the bar, and a cursor in the pane that moves through the screen and the scrollback. Nothing typed in copy mode reaches the shell.

| Key | Does |
| --- | --- |
| arrows, or <kbd>h</kbd> <kbd>j</kbd> <kbd>k</kbd> <kbd>l</kbd> | move the cursor |
| <kbd>w</kbd> / <kbd>b</kbd> / <kbd>e</kbd> | to the next word, the word before, the end of the word |
| <kbd>W</kbd> / <kbd>B</kbd> / <kbd>E</kbd> | the same, with words separated only by spaces |
| <kbd>0</kbd> / <kbd>$</kbd>, or <kbd>Home</kbd> / <kbd>End</kbd> | to the start or end of the line |
| <kbd>^</kbd> | to the first character on the line that is not a space |
| <kbd>H</kbd> / <kbd>M</kbd> / <kbd>L</kbd> | to the top, middle or bottom of the pane |
| <kbd>{</kbd> / <kbd>}</kbd> | to the paragraph before or after |
| <kbd>%</kbd> | to the matching bracket |
| <kbd>g</kbd> / <kbd>G</kbd> | to the oldest or the newest line |
| <kbd>PageUp</kbd> / <kbd>PageDown</kbd> | a page back or forward |
| <kbd>Ctrl+U</kbd> / <kbd>Ctrl+D</kbd> | half a page back or forward |
| <kbd>v</kbd> or <kbd>Space</kbd> | start selecting at the cursor |
| <kbd>V</kbd> | select whole lines |
| <kbd>Ctrl+V</kbd> | select a block |
| <kbd>y</kbd> or <kbd>Enter</kbd> | copy the selection and leave |
| <kbd>/</kbd> | search, as in [Finding text](#finding-text) |
| <kbd>[</kbd> / <kbd>]</kbd> | to the prompt before or after (with shell integration) |
| <kbd>n</kbd> / <kbd>N</kbd> | the next older or newer match |
| <kbd>q</kbd> or <kbd>Esc</kbd> | leave (<kbd>Esc</kbd> first lets go of a selection, if there is one) |

A click in the pane moves the cursor there. The `✕` on the bar leaves copy mode, and so does <kbd>Ctrl+B</kbd> <kbd>[</kbd> again.

## Links

A web address in a pane can be followed, and so can a link a program marked as one (`ls --hyperlink`, `gh`, compilers that link to their documentation). Point at it and the status bar shows where it really goes, which for a marked link may not be what its text says.

- Right-click it for Open link and Copy link.
- Or hold <kbd>Ctrl</kbd> and click it.
- In a [tab on another machine](other-machines.html#using-a-port-there-from-here), a link to that machine itself (`http://localhost:3000`) is opened through a port on yours, forwarded for it.

Some terminals keep <kbd>Ctrl</kbd>-click for themselves (macOS Terminal is one); there, the right-click is the way.

Astrum opens web and mail links and nothing else, with the system's own `open` (macOS) or `xdg-open` (Linux) on the machine where you ran `astrum`. Under WSL, where `xdg-open` is often missing, the link is then given to `wslview`, or to Windows itself. A link to a file is not opened that way, because opening a file can mean running it; it can still be copied. `ASTRUM_OPEN_TOOL` names another program to open links with, or `none`.

### File paths

A file named in a pane opens in your editor, at the line: `src/app.py`, `src/app.py:42`, `src/app.py:42:7` and `src/App.cs(42,7)`, the ways compilers, test runners and `grep -n` print them, and `a/src/app.py` as `git diff` does. Only a file that is there, in the pane's folder (or by its full path), counts; point at one and the status bar shows it.

- Hold <kbd>Ctrl</kbd> and click it to open it.
- Or right-click it for **Open in editor** and **Copy path**.

It opens in a new pane beside this one, in the pane's folder, which closes when the editor does. The editor is `$VISUAL`, else `$EDITOR`, as the shell you started `astrum` from has them, else `vi`; it is told the line as it expects (`+42 file` for most, `-g file:42:7` for VS Code and its kind, `file:42:7` for Sublime Text, Zed and Helix). In a tab on another machine, whose files are there, file paths are not followed yet.

## Pictures

A picture a program prints is shown in the pane: `imgcat`, `kitten icat`, `chafa`, `img2sixel`, or a plotting library that draws to the terminal. It scrolls with the text around it, is cleared with it, and is there again when you look back through the scrollback.

Programs send pictures in three ways (iTerm2's, kitty's and sixel), and Astrum understands all three. Each attached terminal is sent the picture in a way that terminal has:

| Your terminal | What it is shown |
| --- | --- |
| iTerm2, WezTerm | everything, except raw pixels a program sent compressed in kitty's way |
| Ghostty, kitty | pictures sent in kitty's way, and PNG files sent in iTerm2's |
| A terminal that only draws sixel | sixel pictures |
| macOS Terminal, and others with no pictures | a line saying what the picture is |

Where a picture cannot be shown, a faint block the size it would have been takes its place, with a line such as `PNG 640×480 · this terminal cannot show it`. The same block stands in while a picture is partly off the edge of its pane or under a menu: a terminal cannot be asked to draw part of a picture, so it is drawn whole or not at all. A picture is drawn once it has been still for a moment, not at every line while output is pouring past.

Things to know:

- A program finds out whether pictures work by asking, and is answered for the terminal you are using at that moment. One that decides from the terminal's name sees `TERM_PROGRAM=astrum` and may need telling which way to use (`chafa -f kitty`, for example).
- Astrum passes pictures on and does not decode them, which is why some pairs in the table are missing: a JPEG cannot be turned into what kitty's way needs, and nothing can be turned into sixel.
- Moving pictures drawn as one frame after another, such as a video played in the terminal, are not shown: no frame stays still long enough.
- Sixel is drawn pixel for pixel, so it is shown only on a terminal that says how large its cells are. After changing your terminal's font size, detach and attach again before printing pictures, or they are sized for the old one.
- Pictures are not saved with the session, and the agent is not shown them: it is told `[PNG 640×480]` in their place.
- `images = false` in the config file turns pictures off; the line saying what each one is stays. If Astrum is wrong about your terminal, the environment variable `ASTRUM_IMAGES`, set before starting `astrum`, says outright which ways it has: `kitty`, `iterm`, `sixel`, several with commas, or `none`.

## Several windows on one session

The same session can be open in several terminal windows at once: run `astrum` in another window (with `-s name` for a [named session](sessions.html#named-sessions)). Each window has its own view of the session: its own tab in front, its own menus, drawn edge to edge at its own size. So one window can stay on a build while another edits in a different tab.

Two windows looking at the same tab share it: what is typed in one shows in the other. A tab's shells can only have one size, so they are sized for the window that used the tab last. The other window shows the tab at that size, with dots where it does not reach, until a key or a click in that window brings the tab over to its own size.

Each window is sent pictures in the way its own terminal can show them. <kbd>Ctrl+B</kbd> <kbd>d</kbd> detaches the window you are in; <kbd>Ctrl+B</kbd> <kbd>D</kbd> detaches every window from the session. See [Sessions that come back](sessions.html#several-terminals-at-once).
