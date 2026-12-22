# Astrum roadmap

## What Astrum is

A terminal session manager with a built-in terminal agent, for people who are
not terminal-multiplexer experts. You start it inside whatever terminal app you
like; it looks and behaves like your normal shell, keeps your sessions alive in
the background, gives you tabs you can click, and has an agent one keystroke
away that works in the same shell you do.

## Principles

1. **Invisible until wanted.** By default it is your shell with a tab bar. No
   prompt rewriting, no changed colors, no config edits.
2. **Mouse and keyboard are equals.** Everything reachable by a shortcut is
   also clickable, and the screen says what the shortcuts are.
3. **One self-contained binary.** No external multiplexer, no helper daemons,
   no runtime dependencies, no vendor SDKs. Astrum's own code is all Rust; the
   only native code is the TLS library's cryptography, compiled as part of the
   build, so `cargo` and a C compiler are all it takes.
4. **The agent shares the user's session** and never acts beyond the autonomy
   the user chose. Destructive commands always ask.
5. **Any model.** Providers are plain HTTP; nothing is tied to one vendor.
6. **Fast.** Input-to-screen latency and scrolling throughput are features.

## Design decisions

These came out of studying how existing terminal multiplexers and terminal
agents are built and where they ran into trouble. Ideas were borrowed; no code was.

| Decision | Why |
| --- | --- |
| Background server + thin client over a Unix socket | Sessions outlive the terminal window. |
| Client sends semantic key/mouse events; server re-encodes them per pane | Passing raw bytes through breaks as soon as inner programs change keyboard or mouse modes. |
| A pure-Rust terminal emulation library | Fast and mature, and it adds nothing to the build. Emulators that require another language's toolchain conflict with principle 3. |
| Server draws the whole UI and ships cell diffs inside synchronized updates | Simplest correct model; no tearing. Drawing the tab bar and status bar in the client scales better with several clients (see wave 3). |
| Shell hooks emit OSC 133 / OSC 7 marks carrying a per-pane secret | Gives exact command boundaries, output and exit codes, and program output cannot forge them. |
| Agent commands are typed into the user's live shell | Shared state (cwd, env), visible work, and the user can take over. Falls back to a subshell when the terminal is busy. |
| Short wait, then hand control back to the model with `command_status` / `send_input` | Long-running and interactive commands never block the conversation. |
| Layered approval: destructive always asks → read-only allowlist → autonomy level | A local read-only classifier decides, rather than trusting the model's own judgment of what is safe. |
| Approval card with edit-first and decline-with-guidance | Saying no should redirect the agent, not just stop it. |
| Shell-first, agent one key away | Astrum must feel like a plain shell by default. |

## How the work is organized

Work happens in **waves**. A wave becomes a release when it is complete:
wave 1 ships as v0.1.0, wave 2 as v0.2.0, and so on. Inside a wave, each
logical group of work is a **slice**. The last slice of every wave is release
prep, followed by a pull request into `main`.

Each wave is developed on its own branch (`wave-1`, `wave-2`, …), with slices
landing there as they are finished.

| Wave | Release | Theme | State |
| --- | --- | --- | --- |
| 1 | v0.1.0 | A dependable first version | Released 2026-11-10 |
| 2 | v0.2.0 | Agent depth | Released 2026-11-11 |
| 3 | v0.3.0 | Multiplexer depth | Released 2026-11-11 |
| 4 | v0.4.0 | Polish and distribution | Released 2026-11-11 |
| 5 | v0.5.0 | Remote machines | Released 2026-11-11 |
| 6 | v0.6.0 | The agent's reach, and a website | Released 2026-11-12 |
| – | v0.6.1 | The git branch in the status bar (between waves) | Released 2026-11-14 |
| 7 | v0.7.0 | Knowing what needs you, and getting back to it | Released 2026-11-15 |
| 8 | v0.8.0 | Upgrading without stopping anything | Released 2026-11-15 |
| 9 | v0.9.0 | The workspace: scripts, layouts and a floating pane | Released 2026-11-15 |
| 10 | v0.10.0 | Upgrading in one command, and panes that move | Released 2026-11-16 |
| 11 | v0.11.0 | How hard the model thinks, calls that are tried again, and tables | Released 2026-11-16 |
| 12 | v0.12.0 | A port on another machine, used from this one (experimental) | Released 2026-11-16 |
| 13 | v0.13.0 | A file given to another machine, and its network used from this one (experimental) | Released 2026-11-18 |
| 14 | v0.14.0 | The first contributions from outside | Released 2026-11-29 |
| 15 | v0.15.0 | Getting text out, getting things back, and finding them | Released 2026-12-09 |
| – | v0.15.1 | Keeping secrets out of saved commands, and what a restore must not lose (between waves) | Released 2026-12-21 |
| 16 | v0.16.0 | Keeping a session safe across interruptions and several windows | Planned |
| 17 | v0.17.0 | Finding past work, catching up and managing panes | Planned |

The [priorities after 0.15.0](#priorities-after-0150) show which release
and slice each recommendation belongs to. Slices in later waves are a
first cut and will be reshaped when each wave starts.
Ideas worth doing that no wave has taken yet are under [Future](#future), in
order of priority; ideas looked at and set aside are in the
[Parking lot](#parking-lot).

## Wave 1 → v0.1.0: a dependable first version — released

### Slice 1: foundation — done

- [x] Session server and thin client; detach / reattach; named sessions;
      `astrum ls`, `astrum kill`
- [x] Tabs: create, switch, close, rename; new tabs open in the current directory
- [x] Mouse: clickable tabs, `+`, `✕`, status chips; wheel scrollback; drag,
      double- and triple-click selection with copy; mouse passthrough to
      full-screen programs; draggable agent panel divider
- [x] Terminal emulation with 10k-line scrollback, alternate screen, bracketed
      paste, focus events, OSC 52 clipboard from inner programs
- [x] Shell integration for zsh, bash and fish, loaded automatically
- [x] Agent panel: streaming replies with Markdown, tool rows, approval cards,
      slash commands with a menu, prompt history, stop/cancel
- [x] Agent tools: `run_command` (in the live shell), `command_status`,
      `send_input`, `read_terminal`, `read_file`, `write_file`, `edit_file`
- [x] Autonomy levels: ask first / auto read-only / autopilot, with a
      destructive-command check that always asks
- [x] Providers: OpenAI-compatible (Ollama, OpenAI, others) and Anthropic,
      streaming with tool calls; `/model` picker fed by the providers
- [x] 14 themes with live preview; a theme that follows the host terminal's colors
- [x] Config file plus remembered in-app choices
- [x] Headless test client (`debug-snapshot`)

What slice 1 verified, and what it left for the rest of the wave:

| Area | Status |
| --- | --- |
| Tabs, mouse, scrollback, selection, vim, resize, detach/reattach, session end | Tested with the headless client and through a real pseudo-terminal |
| Agent end to end (approvals, edit/decline, autopilot checks, long-running and interactive commands, file tools, cancel) | Tested against Ollama with `gemma4:31b-cloud` and `deepseek-v4.1-flash:cloud` |
| zsh and bash (3.2) integration | Tested |
| Throughput | About 30 MB/s of output through full emulation; 0% CPU idle |
| Real terminal apps: key handling, `Ctrl+Space`, clipboard, look | Tried by hand in slice 2 (results below) |
| Server surviving the terminal *app* quitting on macOS | Confirmed by hand in slice 2 |
| Anthropic provider | Run live in slice 3 |
| Amazon Bedrock provider | Run live in slice 3 |
| fish integration | Run in slice 4 (fish 3.6 on Linux) |
| Linux | Built and tested in slice 4 (arm64; x86-64 not yet built) |

### Slice 2: real-terminal shakedown — done

- [x] Scripted end-to-end tests that run the real binary on a pseudo-terminal:
      raw keys, mouse reports, resize, hang-up, detach / reattach, and the
      agent flow against a stand-in model server
- [x] The client restores the terminal when it is killed, not only on a normal exit
- [x] Tried by hand on macOS in Ghostty, a libghostty-based terminal, WezTerm,
      iTerm2 and the built-in Terminal. The first three worked and looked
      right; the last two each showed a problem, fixed below
- [x] Fixed: garbled colors in terminals without 24-bit color (the built-in
      macOS Terminal on older systems). Each client now reports whether its
      terminal supports 24-bit color, and those that do not are sent the
      nearest colors from the 256-color palette. `truecolor = true/false` in
      the config overrides the detection
- [x] Fixed: the view not filling the window when the session was also open in
      another, smaller terminal. The session now takes the size of the
      terminal used most recently; other attached terminals show as much of
      the view as fits
- [x] Both fixes covered by scripted end-to-end tests
- [x] Decided: `Ctrl+Space` stays the agent key (changeable with `agent_key`
      in the config)
- [x] Decided: the tab bar and status bar stay visible by default, so
      everything is discoverable and clickable (the status bar can be turned
      off with `status_bar = false`)
- [x] Decided: "ask first" stays the default autonomy level
- [x] Confirmed: sessions survive quitting the terminal app, not just closing a window
- [x] Both fixes confirmed by hand in iTerm2 and the built-in Terminal

### Slice 3: provider completeness

- [x] Amazon Bedrock through the Converse API, so every Bedrock model with
      streaming and tools works: request signing, API-key auth, credential
      lookup (environment, `~/.aws` profiles, single sign-on through the AWS
      CLI), binary stream decoding and model listing, all in-tree with no AWS SDK
- [x] Bedrock verified offline: signing against the published reference
      vectors, stream decoding, and the full agent flow against a stand-in server
- [x] Bedrock run against the live service (us-west-2, a profile with
      temporary credentials): model listing, and full agent turns with tool
      calls on Claude Haiku 5.5, Claude Sonnet 5.5 and Amazon Nova 2 Lite.
      Nothing needed fixing; the model list is now sorted so the regional
      variants of a model sit together. API-key and single sign-on
      credentials have not been tried live
- [x] Anthropic provider run against the live API: model listing, and agent
      turns with tool calls on Claude Haiku 5.5, Sonnet 5.5, Opus 5.5 and
      Fable 5.2, including a declined command and a follow-up turn. Thinking
      summaries stream into the status line and thinking is replayed correctly
      after a tool call. The provider needed no changes; the reasoning preview
      no longer lingers on the status line once a reply has ended
- [x] Clear guidance when a provider has no credentials: the model picker
      marks its models "needs an API key" and names providers it could not
      reach, and using one says which environment variable to set

### Slice 4: release prep, then the PR

- [x] Linux: builds, and the unit and end-to-end tests pass (Debian 12, arm64, in a container)
- [x] fish: the integration tracks the working directory and command boundaries (fish 3.6)
- [ ] Linux on x86-64, and the clipboard on a Linux desktop, are still untried
- [x] Changelog for v0.1.0 (`CHANGELOG.md`; its 0.1.0 section doubles as the release notes)
- [x] README pass: install, quick start, troubleshooting
- [x] Release date set in the changelog
- [x] Pull request from `wave-1` into `main`
- [x] After the merge: tag `v0.1.0` on `main` and publish the release with
      the changelog's 0.1.0 section as its notes

## Wave 2 → v0.2.0: agent depth — released

### Slice 1: conversations and context — done

- [x] Conversations persist across server restarts; `/resume`, `/conversations`.
      Each conversation is a file in the data directory, written as it
      changes; a turn that was cut off is closed out when it is reopened.
      `/resume` prefers the conversation from the shell's current directory;
      `/conversations` lists them to reopen or delete. Conversations unused
      for 90 days are deleted (`keep_conversations_days`)
- [x] Context management: `/compact`, automatic compaction near the window
      limit. The model writes a handover summary that takes the
      conversation's place; it runs on request, at 80% of the model's context
      or 200,000 tokens if that is less (mid-task included), and as one retry
      when a provider refuses a request as too long
- [x] Project and user rules (`AGENTS.md`, `~/.config/astrum/AGENTS.md`),
      read at the start of every turn, the user's first and the nearest
      project file last
- [x] Token display per conversation: context fill and tokens in, cached, out
      and in total in the panel header, `/usage` for the breakdown. A model's
      context size comes from `[models."id"]` in the config file, then from
      the provider where it reports one, then a cautious default. Cost was built and then dropped: it needs a price
      list that goes stale, so Astrum counts tokens and leaves prices to the
      provider's own usage page

What slice 1 verified, and what it did not:

| Area | Status |
| --- | --- |
| Saving, `/resume`, `/conversations` (reopen, delete), an interrupted turn | Scripted end-to-end tests against the stand-in model server; restart and resume also run live against Ollama (`deepseek-v4.1-flash:cloud`) |
| `/compact` | End-to-end tests; run live against Ollama, including a follow-up answered from the summary after a restart |
| Automatic compaction, and the retry after a provider's refusal | End-to-end tests only, with a deliberately tiny context window and a stand-in refusal. Not yet seen at a real model's real limit, and the wording providers use for "too long" is matched from their documented errors, not observed |
| Rules files | Unit and end-to-end tests; followed live by the Ollama model |
| Token totals | End-to-end tests; live against Ollama, which reports cached tokens |
| `/resume` choosing by directory | End-to-end test, including a directory reached through a symbolic link |
| Deleting conversations unused for 90 days | Unit and end-to-end tests |
| Learning a model's context size from the provider | Ollama: end-to-end test against the stand-in, and live (262,144 tokens reported for `gemma4:31b-cloud`). Anthropic: only the reading of its documented reply is tested; not run live. Whether Ollama serves a locally run model with less context than it reports is not something that could be checked here (no local models installed), which is why that figure is not used |
| Anthropic and Amazon Bedrock with any of the above | Not run live in this slice (no credentials were used). Their cache-token accounting and their replies to a summary request are covered only by the shared code paths |
| The new screens in a real terminal app | Not tried by hand; seen through the headless client and the scripted tests |

### Slice 2: asking without switching — done

- [x] Ask from the shell prompt (`# question`), optional natural-language
      detection. Enter on a line that starts with `# ` sends it to the agent
      and leaves the keyboard in the shell; `natural_language = true` does the
      same for lines that read as plain language. What was typed is known
      from the keys, or read from the screen for a line edited along the way,
      so no shell needs its prompt or key bindings changed
- [x] "Explain this" / "fix this" on the last failed command: offered in the
      status bar when a command fails (click, `Ctrl+B e`, `Ctrl+B f`), and as
      `/explain` and `/fix`
- [x] Type-ahead while the agent works: a message sent mid-turn is held and
      handed to the model at its next step, with the results of what it was
      doing, or continues the turn if it was about to finish
- [x] Attach the agent to a command the user started themselves: `watch` in
      the status bar while a command runs (`Ctrl+B o`, `/watch`); the agent
      follows it and reports, and never interrupts it

What slice 2 verified, and what it did not:

| Area | Status |
| --- | --- |
| Type-ahead: mid-step, at the end of a turn, and returned to the prompt on stop | Scripted end-to-end test; run live against Ollama (`gemma4:31b-cloud`) while the agent waited on a command |
| `# question` at the prompt | End-to-end tests in bash; live in zsh with plain typing and with a line edited using the cursor keys |
| Plain-language detection | Unit tests of the rules and an end-to-end test in bash. It is a guess by design and off by default; not tried on real day-to-day input |
| Explain, fix | End-to-end test (click and keys); explain run live in zsh. Fix not run live |
| Watch | End-to-end test against the stand-in; live in zsh, with the agent waiting on an 8-second command |
| fish | Not run in this slice; run in slice 4 (fish 3.6, in a container) |
| Prompts that redraw themselves, right-hand prompts, vi mode | Not tried. An edited line is only recognized when the prompt text is unchanged since typing began; otherwise it goes to the shell as usual |
| Keys typed before a prompt has appeared | Known limit: such a line is not recognized as a question and goes to the shell (seen live when typing during zsh's startup) |
| How the line is taken back from the shell | Changed in slice 4: with the line editor's erase keys, after Ctrl+C was found to hang bash 3.2 now and then |

### Slice 3: tools and safety — done

- [x] Search tools (grep, glob) and a unified diff view for edits with
      per-hunk approval. `find_files` and `search_files` walk the tree
      in-process and run without asking. A file change is worked out first
      and shown as a diff; with several hunks they can be applied or skipped
      one at a time
- [x] Per-user allow and deny lists for commands; secret redaction before
      sending. `allow` and `deny` in the config file match commands by their
      opening words, deny first and seen through `sudo`, `xargs`, `sh -c`.
      Keys, tokens and passwords in what the agent collects are replaced
      with a note before the model sees them
- [x] Pager defusal for agent commands; process-liveness in status
      snapshots. A pager the agent's command stops in is closed after its
      first screen. A still-running report names the foreground program and
      says when it last printed and how much processor time it has used
- [x] API keys via the OS keychain; providers reloadable without a restart.
      `/key` stores a key through the system's own tool (`security`,
      `secret-tool`); `astrum reload` and `/reload` re-read providers, model
      settings and keys in a running session
- [x] Added along the way: keys typed while an approval question pops up
      are not taken as its answer

What slice 3 verified, and what it did not:

| Area | Status |
| --- | --- |
| Search tools | Unit and end-to-end tests; used unprompted by `deepseek-v4.1-flash:cloud` (through Ollama) in a live run |
| Diff view and per-hunk approval | Unit tests of the diff and its partial application; end-to-end test (scroll, review each, approve whole, decline, no-op, autopilot); the card seen live with a real model's edit |
| Allow and deny lists | Unit and end-to-end tests. It matches the commands it can see in a line; it is a guard rail for a cooperating agent, not a sandbox |
| Secret redaction | Unit tests per pattern, including that ordinary code is left alone; end-to-end test that no request carries the secret. A safety net, not a guarantee: a secret that looks like an ordinary word in ordinary code gets through |
| Pager closing | End-to-end test with `less`. `man` and `more` prompts are recognized by their wording but were not run |
| Process liveness | macOS: unit and end-to-end tests. The Linux code (`/proc`) first ran in slice 4, where the same tests pass |
| Stored keys (`/key`) | End-to-end tests against a file-backed stand-in for the password store. **The real macOS keychain and the Linux keyring have not been used**: the `security` and `secret-tool` commands are written from their documentation, and only `security`'s reading of commands from standard input was checked (with its help command) |
| Reload | End-to-end test: new provider, key variable from the calling shell, `/reload`, unreadable config, session not running. An `astrum reload` sent to a 0.1.0 server is expected to be refused with a message; not tried |
| Linux, fish | Not in this slice; both run in slice 4 |

### Slice 4: release prep, then the PR

- [x] Linux: builds, and the unit and end-to-end tests pass (Debian 12,
      arm64, in a container), which also runs the Linux-only process
      inspection for the first time
- [x] fish 3.6: the shell integration, the explain / fix offer, and
      `# question` at the prompt, including a line corrected mid-way
- [x] Builds with Rust 1.88 as well as the current toolchain; the release
      build links nothing beyond the system's own libraries
- [x] Upgrading tried both ways: a 0.2.0 client with a 0.1.0 server and the
      reverse. `astrum reload` against a 0.1.0 server is refused with a
      message
- [x] An independent review of everything the wave changed. It found twelve
      defects, all fixed, each with a test where one could be written:
      - a key being typed for `/key` could be left in the prompt as plain
        text, and `/key` repeated its arguments back
      - on autopilot the agent could type a command at the shell's prompt,
        past the deny list and the destructive-command check
      - the deny list missed subshells, options before a subcommand
        (`git -C repo push`), wrapper options with values (`sudo -u x`),
        and `bash -lc`
      - redaction missed the context lines of a search, paths with spaces,
        diff lines, and a private key whose end was out of view
      - the typing guard did not cover keys typed in the shell
      - a new empty file was reported as unchanged instead of created
      - the pager rescue could close a pager the user had open themselves,
        and stopping the agent after `/watch` did not stop its own command
      - the client's exit watchdog misread a terminal opened as `/dev/tty`
      - a `# question` corrected mid-line was cut off at the cursor
      - compaction could repeat at every step when it could not help
- [x] Found while testing those fixes: sending Ctrl+C to drop the line of a
      `# question` could leave bash 3.2 stuck for good (about one time in
      twelve when the line arrived in a burst). The line is now erased with
      the shell's own editing keys. And in bash, Enter on an empty prompt
      was counted as a command (a 0.1.0 bug in the shell integration)
- [x] Version 0.2.0; changelog grouped by what changed for the user, with
      upgrade notes and known limitations
- [x] README pass: configuration, troubleshooting, source layout
- [x] Release date set in the changelog
- [x] Pull request from `wave-2` into `main`
- [x] After the merge: tag `v0.2.0` on `main` and publish the release with
      the changelog's 0.2.0 section as its notes
- [x] Decided after the release:
      - `Ctrl+B o` stays the key for watch (`w` already closes a tab)
      - plain-language detection stays as it is: off by default, a guess
      - a key stored with `/key` ranks above the environment variable
      - a command on the allow list still asks when it looks destructive
      - the search tools keep their fixed list of skipped directories
      - compacting by itself shows one line, with `/summary` for the rest;
        `/compact` shows the summary at once
- [ ] Still untried: the real macOS keychain and Linux keyring; the
      Anthropic and Amazon Bedrock providers with this wave's changes; Linux
      on x86-64; the new screens in a real terminal app by hand

## Wave 3 → v0.3.0: multiplexer depth — released

### Slice 1: panes and tabs — done

- [x] Split panes (click-and-drag borders), zoom. A tab holds a tree of
      splits; `Ctrl+B |` and `Ctrl+B -` split, `Ctrl+B` with an arrow or a
      click moves between panes, `Ctrl+B z` zooms, `Ctrl+B x` closes. The
      agent is bound to one pane for the length of a turn and follows the
      keyboard otherwise
- [x] Drag to reorder tabs; right-click menus for tabs and panes. Also
      `Ctrl+B <` and `Ctrl+B >` for the keyboard
- [x] Agent panel docked to the side on wide terminals (140 columns and up
      by default; `agent_panel` in the config file to fix it either way)

What slice 1 verified, and what it did not:

| Area | Status |
| --- | --- |
| Splitting both ways, nested; focus by key and by click; zoom; dragging a divider; closing a pane by key and by its shell exiting | Unit tests of the layout tree; scripted end-to-end test in bash; looked at in a rendered screenshot |
| The agent with several panes | End-to-end test: its command runs in the pane it started in while the user works in another, and it follows the keyboard afterwards. Not run against a live model |
| Reordering tabs, right-click menus | End-to-end test (drag, keys, mouse and keyboard in the menus) |
| Panel beside the shell | End-to-end test (wide, dragged, narrowed, fixed by config); looked at in a rendered screenshot |
| Everything that was there before | The whole earlier suite passes unchanged on top of the pane refactor |
| Tried by hand | By the owner on the day it was built, in a real terminal and mostly with the mouse: splitting, resizing by dragging, zoom, and watch. All worked |
| Not tried | On Linux; in fish; mouse-using programs (vim, htop) inside a split; very small windows beyond what the layout tests cover; tab dragging, the right-click menus and the side panel have only been through the scripted tests |
| Left for slice 2 | Pane layouts are not saved: a restarted session starts with one pane per tab |

### Slice 2: scrollback and persistence — done

- [x] Search in scrollback; keyboard copy mode. `Ctrl+B /`, the status-bar
      menu or a right-click opens a search bar on the pane with buttons for
      the mouse; `Ctrl+B [` gives the keyboard a cursor to select and copy with
- [x] Restore tabs, directories and scrollback after a reboot. Also the
      pane layout of each tab, tab names, and the conversation each tab had
      open. Written out as the session goes, so a crash is covered too.
      Closing the last shell ends a session for good; `astrum kill --forget`
      discards one; `restore = all | layout | off` chooses how much is kept
- [x] Optional launchd / systemd user service so sessions survive logout:
      `astrum service install | uninstall | status`. On Linux, with
      lingering on, the session runs through a logout. On macOS a logout
      ends every process of the user's, so the service starts the session
      at login and it comes back restored
- [x] Added along the way: a `≡ menu` button on the status bar listing
      every `Ctrl+B` action, and `Ctrl+B` hints that can be clicked and stay
      for ten seconds

What slice 2 verified, and what it did not:

| Area | Status |
| --- | --- |
| Search: finding as you type, stepping by key and by the bar's buttons, wrapping round, case, the three ways in, closing | End-to-end test; looked at in a rendered screenshot |
| Copy mode: moving, selecting, copying, a search from inside it, its keys staying out of the shell | End-to-end test |
| Restore: tabs, names, pane layout, directories, scrollback with colors, the front tab and the focused pane | Unit test of saving and replaying a screen; end-to-end test in bash; tried by hand in zsh |
| Restore after a crash (server killed outright) and after the shells are killed from outside | End-to-end test. A real reboot or logout has not been tried |
| A session whose last shell is closed is forgotten; `--forget`; `restore = layout` and `off` | End-to-end test |
| A restored tab's conversation | End-to-end test with the stand-in model |
| The service definitions | Unit tests; the launchd one also passes the system's own checker (`plutil`) |
| A server started as a service: waits for a session already running, takes over when it stops | End-to-end test |
| Linux | The whole suite (86 unit, 54 end-to-end) passes on Debian 12 arm64 in a container |
| The systemd service | Tried for real in a Debian 12 container running systemd: installed, ran with no login session (lingering on), restarted by systemd after `astrum kill` with its tab restored, uninstalled |
| Tried by hand | By the owner, in a real terminal: a session with split panes was stopped and started again, and the splits came back |
| Not tried | Linux x86-64; `astrum service install` on macOS itself (it adds a login item to the real machine, so it waits for the owner's say); a macOS logout or reboot with the service in place; fish; a pane that is in a full-screen program at the moment of saving (by design it keeps the scrollback saved before the program started) |

### Slice 3: terminal fidelity — done, except inline images

- [x] Each attached terminal gets a fully independent view, with its own
      active tab: its own menus, prefix, pointer and notices, drawn at its
      own size. A tab has one size, so two terminals on the same tab share
      it, sized for the one that used it last; the other sees it at that
      size, with a note, until it types or clicks in it
- [x] Pass enhanced (unambiguous) key reporting through to inner programs:
      the kitty keyboard protocol, with repeats and releases, every key as
      an escape code, and associated text, each where a program asks for it
- [x] Report the host terminal's real colors to inner programs (dark/light
      detection): asked of the terminal when a client attaches; the theme's
      colors when `theme_terminal` is on
- [x] Hyperlinks (OSC 8) with Ctrl+click. Also web addresses in plain text;
      a right-click menu with Open link and Copy link, for the mouse and for
      terminals that keep Ctrl+click to themselves; the target shown in the
      status bar on hover
- [ ] Inline images. Not built. Astrum draws every frame itself as a grid
      of characters, and the terminal library it uses for emulation drops
      image data. Showing images means keeping them beside the grid,
      following them as output scrolls, and re-sending them to each attached
      terminal in whichever of three incompatible image protocols it
      understands, around menus and split panes. That is a subsystem of its
      own, and whether it looks right can only be judged on a real terminal.
      It needs a slice to itself, and is now slice 3 of wave 4
- [x] Working-directory tracking without shell integration (process cwd):
      the foreground shell's directory, asked of the system; also covers a
      shell started inside the pane's own

What slice 3 verified, and what it did not:

| Area | Status |
| --- | --- |
| Independent views | End-to-end test with two terminals of different sizes: own frames, own tabs, own menus and prefix, a shared tab taken over by typing and by clicking and not by looking, a tab closing under both, detaching and returning. Every earlier test passes unchanged on top of it |
| Enhanced keys | Unit tests of the encoding against the protocol's forms; end-to-end test of a program asking, checking, receiving, and letting go |
| Terminal colors | Unit test of reading a terminal's answers; end-to-end test with a stand-in terminal that answers, and with `theme_terminal` |
| Links | End-to-end test: hover, Ctrl+click, the menu's Open and Copy, a marked link whose text differs from its target, a link that is refused |
| Directory without integration | Unit test on this process; end-to-end test with a plain `sh` and with a shell inside bash |
| Linux | The whole suite (89 unit, 58 end-to-end) passes on Debian 12 arm64 in a container, including the directory lookup through `/proc` |
| zsh | A short run by hand in an isolated session: a split, a second terminal of another size with its own tab |
| Tried by hand | By the owner, in a real terminal: two windows on one session, with the "in use in another window" note showing and working as described |
| Not tried | By hand: links, the terminal's colors, enhanced keys, and the directory lookup. In particular: what a real terminal answers when asked its colors (only a stand-in has been asked); a real program that uses enhanced keys (Neovim, Helix, fish 4) rather than a script; Ctrl+click in the owner's terminal, which may keep it for itself; three or more terminals at once; Linux x86-64 |

### Slice 4: release prep, then the PR

- [x] An independent review of everything the wave changed, by two
      reviewers. Eighteen findings; seventeen fixed, each with a test where
      one could be written, and one recorded as a limitation:
      - narrowing a pane while a search was open could bring the server
        down, shells and all
      - a link to a file was handed to the system to open, which can mean
        running it; only web and mail links are opened now
      - a tab's right-click menu acted on a position, so it could close the
        wrong tab when another terminal changed the tabs meanwhile
      - a session could be forgotten at shutdown if its shells ended by
        themselves just before the server was told to stop, and could be
        kept when everything was closed soon after a shell had been killed
      - a split too small for both halves could hide the pane the keyboard
        was in
      - a second terminal of the same size on a shared tab had its first
        click land in the wrong pane, and pointer movement over a tab laid
        out for another terminal was passed to programs at the wrong cells
      - page up and page down in copy mode moved up to two pages
      - removing or replacing the login service from inside the session it
        runs cut the command off half-way; the launchd log was under
        `/tmp`, which is emptied at start-up; a dollar sign in a systemd
        environment value was doubled
      - closing another pane moved an agent that was still following a
        command of its own
      - enhanced keys: Enter, Tab and Backspace reported releases they
        should not, and asking for releases alone changed how keys were
        spelled
      - the count of matches could disagree with the highlighted match;
        blanks with a background color were dropped from saved scrollback;
        a malformed color answer could overflow; saved files were not
        flushed before replacing the old ones; looking for a link under the
        pointer scanned a very long line whole
      - recorded, not fixed: a program that asks for every key as an escape
        code is not told when plain letter keys are let go, or about
        modifier keys by themselves, and alternate key values are not sent
- [x] Found while testing those fixes: one of the new tests ran `astrum
      service uninstall` expecting a refusal that did not come, and so
      reached the real service manager of the machine the tests ran on. It
      did nothing there (it asked to unload a service that did not exist),
      but an install would have. `ASTRUM_SERVICE_MANAGER=none` now keeps
      the service commands from running anything, and the tests cannot
      turn it off
- [x] Upgrading tried both ways: a 0.3.0 client with a 0.2.0 server and the
      reverse (attach, type, new tab, list, reload, stop)
- [x] A live agent turn in a split pane (Ollama, `deepseek-v4.1-flash:cloud`):
      the command ran in the pane it was asked from
- [x] Type-checks with Rust 1.88 as well as the current toolchain; no new
      packages in the build; the release build links only the system's
      own libraries
- [x] Linux: the whole suite (91 unit, 62 end-to-end) passes on Debian 12,
      arm64, in a container, at the last code commit
- [x] The systemd service, for real, in a Debian 12 container running
      systemd: installed; a second install changes nothing; removing it
      from inside its own session is refused; it runs with no login
      session; Stopped session `default`. has systemd start it again with its tab
      restored; uninstalled
- [x] fish 4.0.2 (Debian 13), a real program that asks for enhanced key
      reports: editing keys, interrupting a command, the directory, search,
      a split, and stopping and coming back all work, and fish's own key
      reader names Shift+Enter as a key of its own, which it can only do
      with the enhanced reports
- [x] Version 0.3.0; changelog grouped by what changed for the user, with
      upgrade notes and known limitations; README pass
- [x] Inline images moved to wave 4 as a slice of their own
- [x] Release date set in the changelog
- [x] Pull request from `wave-3` into `main`
- [x] After the merge: tag `v0.3.0` on `main` and publish the release with
      the changelog's 0.3.0 section as its notes
- [x] Decided after the release:
      - a new theme, McDermott, built around `#ff0068` for long hours in a
        dark room
      - out of the box Astrum uses the terminal's own colors, and a chosen
        theme colors what programs draw as well (`theme_terminal` on)
- [ ] Still untried: `astrum service install` on macOS itself, and a macOS
      logout or reboot with it in place; a real reboot; links, the
      terminal's colors and enhanced keys by hand in a real terminal; three
      or more terminals at once; Linux on x86-64

## Wave 4 → v0.4.0: polish and distribution — released

### Slice 1: settings and customization — done

- [x] First-run walkthrough: four short cards on what is where, shown the
      first time Astrum is used on a machine (no config or state file
      yet), with buttons, and again on request from the settings
- [x] In-app settings screen: the common settings as rows to click (the
      menu, `Ctrl+B .`, `/settings`). A change applies at once and is kept
      in `state.toml`, which now holds only what was chosen inside Astrum
- [x] Config hot reload: the file is looked at once a second and applied
      to the running session when it changes; a file with a mistake in it
      changes nothing and the mistake is shown
- [x] Fully remappable keys: every action has a name, and a `[keys]` table
      gives it other keys, after the prefix or without it. `astrum keys`
      lists them; the hint line, menu and help show the keys as set
- [x] User-defined themes in TOML: `[themes.NAME]`, any colors, on top of
      a theme named in `based_on`
- [x] Follow the host's light/dark setting: the default theme is the
      terminal's own colors, which follows by itself; for the others,
      `theme_light` names the theme for a terminal whose background is
      light, read when a terminal attaches
- [x] Before the slice, by the owner's request: the McDermott theme, and
      the defaults changed to the terminal's own colors with a chosen
      theme coloring programs too

What slice 1 verified, and what it did not:

| Area | Status |
| --- | --- |
| Keys | Unit tests of reading keys, the defaults and overrides; end-to-end test with a changed keymap (a direct key, a prefix key, a freed key, the hint line, the menu, `astrum keys`) |
| Themes of the user's own; light and dark | Unit test of building on a theme and of what is reported; end-to-end test with a dark and a light stand-in terminal, the theme list, and what is saved |
| Hot reload | End-to-end test: a theme, a key and the prefix changed under a running session; a broken file; a file with an oddity |
| Settings screen | End-to-end test: opened three ways, rows changed by mouse and keys, saved, kept over a restart and over a config change, forgotten; looked at in a rendered screenshot |
| Walkthrough | End-to-end test: shown on a first run, clicked and keyed through, not shown again, shown from the settings, not shown to someone with a config file |
| Linux | The whole suite (96 unit, 68 end-to-end) passes on Debian 12 arm64 in a container |
| Not tried | Any of it by hand in a real terminal; a real terminal switching between light and dark while attached (the theme follows at the next attach, not at once); an editor that saves by renaming, on Linux |

### Slice 2: distribution — done

Installing Astrum should not take a Rust toolchain. A release is built by
CI and installed with one command.

- [x] Release workflow: pushing a version tag has CI check that the tag,
      `Cargo.toml` and the changelog agree, run the tests, build the
      binaries, and attach them with a `SHA256SUMS` file to a draft release
      whose notes are that version's changelog section. The draft is looked
      over and published by hand. A push to a wave branch that changes the
      workflow or the install script rehearses all of it without making a
      release
- [x] Binaries for macOS on Apple silicon, and Linux on x86-64 and ARM64.
      The Linux ones fully static (musl), so that one file runs on any
      distribution
- [x] `install.sh` in the repository, run as `curl … | sh`: picks the file
      for this machine, downloads it and `SHA256SUMS` from the release,
      verifies the SHA-256 checksum and that the program runs and reports
      the expected version, and only then moves it into `~/.local/bin`. No
      `sudo`, no change to `PATH`, and a failed download never replaces a
      working copy. A version and a directory can be given
- [x] CI on every push and pull request: build and the test suite on macOS
      and both Linux architectures, the static build, the install script
      through `shellcheck`, and a build with the oldest Rust supported
- [x] README: installing from a release first, building from source second;
      how to check a download by hand
- [x] Shell completions (`astrum completions bash|zsh|fish`) and a manual
      page (`astrum man`), kept in step with the commands by a test
- [ ] Later, if wanted: a Homebrew formula; a macOS build for Intel

What slice 2 verified, and what it did not:

| Area | Status |
| --- | --- |
| The install script | Tests that run it for real against a release laid out in a directory: a good install, a wrong checksum, a missing or doubled entry, a file that does not run or is something else, a wrong version, and requests it should refuse. On macOS (bash as `sh`) and on Debian 12 (dash), where it is also clean under `shellcheck` |
| A static Linux binary | Built for ARM64 in a Debian 12 container: one file, statically linked, runs a session, and was installed by the script for an ordinary user, manual page included |
| Completions and the manual | A test that each names every command and option; bash completing real command lines; the zsh and fish scripts parse in those shells; the manual renders with `man` |
| The oldest Rust | 1.88 builds it; 1.85, 1.86 and 1.87 do not (the README had said 1.85) |
| Found on the way | A terminal taking over a tab laid out for another ran its first command at the old size; fixed |
| The workflows on GitHub | Both pass on the wave branch. CI: the tests on macOS (Apple silicon) and on Linux x86-64 and ARM64, the static build, the script check, the oldest Rust. The release rehearsal: all three binaries built and tested, the Linux ones static, the macOS one running on macOS 11 and later, `SHA256SUMS` written, and the x86-64 binary installed from those files by the install script |
| What the first runs turned up | The macOS 14 runner image had been retired days before, so the macOS jobs never started: the workflows now use the current image, and the release build states the oldest macOS it runs on and checks the binary agrees. `file` calls the x86-64 static binary "static-pie linked", not "statically linked". Two tests expected bash's own "command not found", where Ubuntu says "Command 'how' not found". One test typed for a fixed time around a question and failed on a slow runner; it now types until the question is on screen. What it had shown was real: typing that ran on for more than 1.2 seconds past a question could answer it. Keys are now ignored for as long as the typing continues, an answer needs a pause of a second, and Ctrl+C always stops. A later run failed on a resize the session never saw: the event reader drops a change of size that arrives together with input, which a split window does to a real terminal. The client now asks the terminal its size each time round, and a test resizes and sends a focus report together 150 times. The run after that failed in the test that had failed twice before for no known reason: its marker, `e2e-42`, is also in the name of the scratch directory whenever the process number starts with 42. Running four copies of the suite at once then found three more tests that counted on the machine's speed (a position measured before the screen had cleared, `exit` typed a fixed number of times on a timer, a command sent before the agent's turn was over); all now wait for what they need. One is left as it is: the test of shells ending at shutdown depends on the 400 ms the server allows for being told to stop, and can miss it on a machine many times overloaded |
| Not tried | Drafting a release, which happens only for a version tag: the first will be 0.4.0. Installing from a real release with the one-line command, which needs that release |

### Slice 3: inline images — done

- [x] Pictures that programs send are taken out of their output before
      the emulator, which drops them: iTerm2's file sequence (in one piece
      or several), kitty's graphics commands (sent whole or in chunks,
      placed, and deleted) and sixel
- [x] A picture is kept by its pane and given room in the grid. The cells
      it covers are marked, so the emulator itself carries it along: it
      scrolls, is cleared, wraps and goes into the history with the text
      around it, and nothing follows it separately
- [x] Each attached terminal is sent a picture in a way it has, where
      there is one without decoding the picture: a file as the file it is,
      a PNG also in kitty's way, raw pixels also as a PNG that is written
      without compressing, sixel only as sixel. Elsewhere a faint block of
      the same size says what the picture is
- [x] Drawn whole or not at all (a terminal cannot be asked for part of a
      picture): not while partly off its pane or under a menu, and only
      once it has been still for a moment, so that scrolling output does
      not send it again for every line
- [x] The client asks its terminal what it can show when it attaches;
      `ASTRUM_IMAGES` overrides the answer, and `images = false` turns
      pictures off
- [x] Programs are told what they ask: kitty's query, sixel in the answer
      to "what are you", and the size of a cell in pixels (which was never
      answered before)
- [x] What a program sent is checked to be data and nothing else before
      it goes into a sequence for the user's terminal. A file or shared
      memory a program names is not read. Limits on how much is kept
- [x] Judged by eye on real terminals: the owner tried it in Ghostty,
      WezTerm and iTerm2, and it works. The built-in Terminal, which shows
      no pictures, was not reported on
- [ ] Later, if wanted: decoding, so that a JPEG reaches a terminal with
      only kitty's way and a picture can be shown in part; pictures that
      change many times a second; kitty's placements inside text

What slice 3 verified, and what it did not:

| Area | Status |
| --- | --- |
| Reading the three kinds | Unit tests: each kind ended either way, cut at every possible point between reads, cut short by another sequence, too large; everything that only looks like a picture is handed on unchanged and in order |
| Sizes | Unit tests: PNG, GIF and JPEG sizes read from the file; sixel measured from its bands; the cells a picture takes for each way of asking, and when it has to shrink |
| Sending on | Unit tests of the bytes for each kind of terminal, of a large picture in pieces, and of the PNG written around raw pixels (its structure and checksums, not by opening it in a viewer) |
| In a session | End-to-end tests with a stand-in terminal that says what it can show: a picture drawn in the right cells, drawn again where scrolling took it, gone when partly off screen, back when looking through the history; taken away under a menu; two terminals each getting what it can show; kitty's query, placement, move without sending again, and delete; sixel and its cursor; the saved session and the agent's view free of the marks |
| A real program | `wezterm imgcat` run inside a session: it asked for the cell size, which showed that question was unanswered (it crashed), and with the answer its picture took the right room |
| On real terminals | Tried by the owner in Ghostty, WezTerm and iTerm2: it works. Which programs and which kinds of picture were used was not recorded |
| Not tried | The built-in Terminal, where a line should stand in for each picture. `kitten icat`, `img2sixel` and a file manager with previews (not installed here). Pictures in two terminals of different cell sizes at once |

### Slice 4: quality and speed — done

- [x] Emulation conformance tests, run in CI with the rest. The same bytes
      go to a pane and straight to an emulator of the same kind, and what
      the terminal Astrum draws on ends up showing is compared with it
      cell by cell: character, colors, style, cursor. A table of cases,
      each also held to what the screen should say; and long runs of
      anything at all from fixed seeds, checked after every burst
- [x] Scripted UI tests in CI: the end-to-end suite, since slice 2
- [x] A way to measure: the session counts what it spends on reading
      output and on drawing (`astrum debug-work`), and a test reports that
      and how long a key takes to reach the screen
- [x] Keys before output. What terminals send has a line of its own, taken
      first; the line for program output is short; output is taken in
      bulk only until a frame is due
- [x] Nothing is sent to a terminal when nothing it shows has changed, and
      only a frame that was sent counts toward the pace of frames
- [x] A terminal that is not taking what it is sent gets no more until it
      has: one frame, of how things are by then
- [x] Damage-tracked rendering. A pane keeps the cells it was last drawn
      as; only the rows the emulator says were written to are worked out
      again. Rows of the frame that are the same as last time are passed
      over when finding what to send
- [x] The measurement runs in CI on every push, with its numbers in the
      run's summary and loose limits that fail the run if one is far out

What slice 4 measured (a release build on the development Mac, a terminal
of 220 by 60, the previous build and the new one run in turn):

| | Before | After |
| --- | --- | --- |
| A key at an idle prompt, to the screen | 8.0 ms (95th: 9.7) | 2.0 ms (95th: 3.8) |
| The same with the window in four panes | 7.9 ms | 2.0 ms |
| A key while another pane pours out text | 57 ms; 31 ms on a quieter machine | 6.8 ms (95th: 8.0) |
| Frames queued for a terminal that stopped reading for 2.5 s | 172 frames, 5.6 MB | at most 3 frames |
| A frame while typing: the pane's rows kept, and not | 630 to 695 µs to draw | 270 to 305 µs |
| Two megabytes of output pouring past | about 410 ms | about 370 ms |
| A full screen repainted 200 times | about 1.3 s | about 1.3 s |

What slice 4 verified, and what it did not:

| Area | Status |
| --- | --- |
| Found by the conformance tests | Three faults with double-width characters, all older than this slice: half of one at the last column of a pane spilled onto the divider or the next row; one parted from its other half by an insert or delete could lose the character after it; and the second half of one stayed on the terminal as a colored blank when another was drawn a cell to its left. A frame now says what each such character does on a terminal. And one fault in the emulator library, recorded as a test: erasing from the start of the screen with the cursor on the second row leaves the first row |
| Found by measuring | The 8 ms: each key had an empty frame sent for it at once, and the frame with the echo waited out the pace. The first way of timing a key (any frame after it) hid this, and showed 1.3 ms |
| The kept rows | 80 random runs of the conformance test since they went in, checked after every burst, with none out of step. They are not used while there is a selection, a search or the history on screen |
| On Linux | The whole suite and the measurement in a Debian 12 container on ARM64: a key at an idle prompt 3.3 ms, beside a flood 9.3 ms |
| In CI | The whole suite on macOS and both Linux runners, and the speed job on GitHub's x86-64 Linux runner: a key at an idle prompt 3.6 ms, beside a flood 7.6 ms, a frame while typing 0.36 ms, well inside its limits (40 ms, 80 ms, 6 ms) |
| Not tried | A terminal on a slow connection for real: the stand-in is a client that is stopped. Latency as a person sees it, which adds the terminal's own drawing and the screen |
| Left as it is | Converting every cell of a full repaint, which nothing short of the program writing less can avoid; and the first, empty drawing after a key, which costs time only when the shell answers faster than a frame is drawn |

### Slice 5: release prep, then the PR

- [x] An independent review of everything the wave changed, by two
      reviewers. Twenty-six findings. Twenty-three fixed, each with a test
      where one could be written; one was wrong; two are recorded as
      limitations:
      - a sixel picture was given the room it declared, not the room it
        draws in: one declaring a pixel and drawing a screenful painted
        over everything
      - the marks a picture leaves in the grid are a program's to write,
        and one that wrote them by hand could have a picture drawn over
        the tab bar or another pane; a picture is now looked for only
        inside the pane that holds it
      - a change of theme left rows nothing had written to in the old
        colors, and a theme of your own edited in the config file took
        effect only if its background or text color changed
      - autopilot set by the config file could not be taken away by it,
        and "Forget the choices made here" left autopilot on
      - after passing through "its tabs only", panes that stayed quiet
        were not written out again and came back empty
      - sessions overwrote each other's choices in `state.toml`
      - keys: two actions swapping keys were reported as a conflict;
        `shift` was accepted and dropped where a terminal does not report
        it; `ctrl+backslash` and its like did not fire where a terminal
        reports them as `ctrl+4`; the prefix followed by a key with Ctrl
        still held did nothing; the status bar's help key and one hint
        ignored the bindings
      - the sample config had `shell` below its example tables, where
        uncommenting it made it part of one
      - a walkthrough put away by a click outside it came back; turning
        "ask from the shell prompt" off and on replaced a prefix of your
        own; in a short window the last settings could not be reached
        with the mouse
      - pictures: every one past the eighth looked through the whole
        history on the server's one loop; one sent again under a number in
        use left the old one in place; one reaching the last column was
        spoiled by the next character written
      - a file full of bell characters was a frame apiece; keys in a
        pane's search box, and keys other than letters in the agent's
        prompt, did not count as typing for a question that appeared next
      - the installer refused an Apple silicon Mac whose shell runs under
        Rosetta; running the release workflow again for a published
        release replaced its files; `astrum ls` removed the socket of a
        session that was slow to answer
      - wrong: that the release step would fail on Linux for the way one
        `sed` command is written. Tried with GNU sed in a container, it
        works
      - recorded, not fixed: the size of the terminal's cells is learned
        when attaching, so a change of font size is not seen until the
        next attach; a picture's placement number in kitty's way is not
        followed
- [x] Upgrading tried both ways: a 0.4.0 client with a 0.3.0 server and
      the reverse (attach, type, new tab, list, reload, stop)
- [x] A live agent turn (Ollama, `deepseek-v4.1-flash:cloud`): the agent
      ran a command that printed a picture and reported a 40 by 40 PNG,
      which it can only know from what Astrum tells it in the picture's
      place
- [x] Type-checks with Rust 1.88 as well as the current toolchain; no new
      packages in the build since 0.3.0; the release build links only the
      system's own libraries
- [x] The release workflow's own checks run by hand against this version:
      the tag, `Cargo.toml` and the changelog agree, and the notes it cuts
      from the changelog are the 0.4.0 section
- [x] Version 0.4.0; changelog with upgrade notes and known limitations;
      README pass; release date set
- [x] Linux: the whole suite (112 unit, 87 end-to-end, 5 of the
      installer), the static build, and the installer putting 0.4.0 in
      place for an ordinary user, on Debian 12 (ARM64, in a container) at
      the last code commit
- [x] Pull request from `wave-4` into `main`. One check failed on its
      first run: a test that asked its next question before the agent's
      turn was over, on a hosted runner slow enough to show it. The test
      now waits; every check passed on the commit that was merged
- [x] After the merge: `v0.4.0` tagged on `main`. The tag had CI test and
      build the three binaries and draft the release with the changelog's
      0.4.0 section as its notes: the first release made that way, and it
      worked the first time. Published
- [x] The one-line install from the README, run against the published
      release on an Apple silicon Mac: it downloaded the binary, verified
      the checksum, and installed 0.4.0; the file is the one in the
      release's `SHA256SUMS`
- [ ] Still untried: the one-line install on Linux from the real release
      (the script and the same binaries were tried there from a
      directory); the built-in Terminal with pictures; a terminal on a
      slow connection for real; a picture drawn by a program that forges
      the marks (the fix is reasoned, not tested)

## Wave 5 → v0.5.0: remote machines — released

Decided during wave 4: working on remote machines comes first in this wave,
in two slices, in this order. The two live side by side afterwards: the
first for an SSH session started by hand, on any server; the second for
remote tabs opened on purpose that should outlast the connection.

### Slice 1: the agent over an SSH session you opened — done

- [x] When a pane is in `ssh`, the status bar offers "take the agent in"
      (also `Ctrl+B i`, the menu, `/here`). Astrum types the marks it
      follows a shell by into the shell that was reached: a line that asks
      what shell it is, a line that has it read one more without showing
      it, and the marks themselves. What was typed is cleared from the
      pane when it has done its work. Nothing is installed on the remote,
      and it lasts as long as that shell
- [x] The agent then runs commands there the way it does locally, with the
      model and the keys still on this machine. It is told which machine
      it is on, and has only the shell there: the tools that read and write
      this machine's files are not offered, so it reads and changes files
      through commands
- [x] The same for a shell reached another way: through a jump host, after
      `sudo -s`, a plain shell started inside another, and a shell inside
      that. Leaving one puts the agent back in the one outside it
- [x] The status bar shows whose shell it is and its directory there; the
      pane's own directory stays what it was, for new tabs and for
      restoring
- [x] The shell there has a secret of its own for its marks, typed in with
      them. The pane's own secret is never sent
- [x] A command the agent runs while `ssh` has the pane and it has not
      been taken in still runs on this machine in a background shell, and
      it is now told so plainly
- [x] Known, and said in the README: bash, zsh and fish only; the session
      ends when the connection does; no diff to approve before a file
      changes there; a remote machine that is not trusted could feed the
      agent false reports of what a command did
- [x] Tried by the owner over SSH to a real server: it worked

What slice 1 verified, and what it did not:

| Area | Status |
| --- | --- |
| The lines typed | Unit tests: each is one line, plain characters, under the shortest keyboard line a system takes (1024 bytes); the three shells are told apart; what a shell says of itself is cleaned before it is shown |
| Whose mark is whose | Unit tests of marks from the pane's own shell and from shells inside it, a secret nobody vouched for, and going back out |
| In a session, bash | End-to-end tests with a shell started inside the pane's own: offered and taken in by a click; the typing cleared; a command run by the agent there and its result; the directory; no file tools, and a refusal if one is asked for all the same; back out; two shells deep and out again; a shell that is none of the three; a program that never answers; a command while not taken in |
| zsh | The same end-to-end test on macOS (zsh 5.9), and over SSH on Debian 12 |
| fish | Over SSH on Debian 12 (fish 3.6); the end-to-end test runs where fish is installed, which is not this Mac |
| Real SSH | In a Debian 12 container running `sshd`: accounts whose login shells are bash, zsh and fish, `sudo -s`, and `ssh -J` through a jump host. Each was taken into, used (a command, a directory change, an exit status), and left |
| A live model | Ollama (`deepseek-v4.1-flash:cloud`), taken into a shell inside the pane's own: asked to change a port in a file there, it read the file, changed the one line with `sed`, showed the result, and said it was not on the user's own machine |
| On a real server | Tried by the owner over SSH: it worked. Which shell and system the server has was not recorded |
| Not tried | A slow link; a remote macOS or BSD; a container (`docker exec`, `kubectl exec`); `mosh`; a remote bash with its own DEBUG trap or prompt framework (starship, oh-my-zsh); clicking "take the agent in" at a password or host-key prompt, which would type the first line as the answer |

### Slice 2: sessions that live on the remote — done

- [x] A remote tab, opened from Astrum over the user's own `ssh`: `≡ menu`
      → New tab on another machine…, `Ctrl+B R`, or `/ssh host`. Whatever
      is typed for the machine is given to `ssh` as it is (a name, options,
      a jump host), so keys, config and jump hosts apply unchanged. `ssh`
      gets a terminal of its own for its questions, which the pane shows
      and answers; what passes between the two Astrums goes through pipes
      beside it
- [x] Astrum's own program on the remote (`astrum __hold`, reached through
      `astrum __link`) keeps the shells, so they and what runs in them
      outlast a dropped connection. This machine draws them as ordinary
      tabs and panes: splits open on the same machine over the same
      connection, and the tab and the status bar say which machine it is
- [x] Reconnecting: by itself after 1, 3, 8 and 20 seconds, then every
      minute, or at once on Enter or a click. The pane continues from the
      byte it had reached while the last 4 MB the shell wrote covers the
      gap; past that, or for a session that was restarted and has nothing,
      the program there sends the screen as it now stands, with its
      history, colors, a full-screen program's screen and the shell's
      beneath it. A connection that stalls without closing is given up
      after 35 seconds of silence, and never holds the shell up
- [x] Saved with the session: after a crash or a restart of this machine
      the tab finds its shells again. `astrum kill` ends them; the tab
      still comes back, in a new shell where the old one was
- [x] If the program is not on the remote, Astrum asks first, then copies
      the release build for that machine over the SSH connection that is
      already open into `~/.local/bin`, its SHA-256 checksum verified on
      this machine before a byte is sent. It is run once there before it
      replaces anything. One file in the home folder: no root, no package
      manager, and the remote needs no internet access. `download_base`
      names a mirror or a folder in place of GitHub
- [x] The agent stays here, with the model and the keys. Its commands are
      typed into the shell there; its file tools, the diff before a
      change, a command run beside a busy shell and the project's
      `AGENTS.md` are carried out there by that program. It is told which
      machine it is on, and told plainly when the connection is down
- [x] The rule for two versions: each side says the number of the link
      language it speaks (now 1), which changes only when one side could
      not make sense of the other; messages may gain fields without it
      changing. The same number works together whatever the versions. An
      older one there is replaced only on a yes, a newer one never, and
      each number has a socket of its own so that two can run side by side
- [x] Kept running through a logout on Linux: where lingering is on (the
      switch the login service of wave 3 relies on), the program is
      started under the user's own systemd; otherwise as a program of its
      own session, which outlasts a logout unless the system is set to
      end a user's programs then, and Astrum says so when it is
- [x] Where it cannot be used is said in the README: a machine that does
      not let you run or keep a program of your own, a system there is no
      build for, and an account whose `ssh` forces a command. The first
      slice covers those
- [x] Builds of this branch call themselves 0.5.0-dev, so that they are
      never taken for a release there is a build to download of

What slice 2 verified, and what it did not:

| Area | Status |
| --- | --- |
| The link | Unit tests: frames there and back; a message or a frame of a kind this version does not know is passed over, not an error; a frame cut short; the one line run on the remote has nothing in it a login shell other than `sh` reads differently; what a login prints before it is passed over, and nothing but the exact word is taken for it |
| The screen as it stands | Unit tests that draw on one emulator, take its screen, draw that on another and compare every cell: colors and styles, history, lines that ran on (and rejoin when the pane is made wider), wide characters, a colored background to the end of a line, a full-screen program with the shell's screen beneath it, what the keys and the mouse were asked to send, and forty long random runs. The first random run found two faults, both fixed |
| Copying | Unit tests of the checksum list and of a build that does not match it. End to end: asked first and nothing there until the answer; copied, identical, nothing left beside it, one connection for all of it; a no; a wrong checksum (nothing sent); an older Astrum replaced on a yes; an older and a newer link number |
| In a session | End-to-end tests with a stand-in for `ssh` that runs the far side on the same machine in folders of its own: opened with the mouse and with the keyboard; a password asked for and answered in the pane, wrong and then right; a machine that cannot be reached, and Try again; a connection killed and found again with the shell's state and what it wrote meanwhile; a connection that stalls while 2.7 MB is written; more written than is kept; a pager found as it was by a restarted session; a split; closing; a killed session; a stopped one |
| The agent | End to end with the stand-in model: reads that machine's file and not this one's of the same name; runs a command there after the usual question; a change shown as a diff and made there; search; the project's rules from there beside the user's own; told when the connection is down, and works again when it is back |
| Both systems | The whole suite (136 unit, 106 end-to-end, 5 install) on macOS (Apple silicon) and on Debian 12 (arm64, in a container). Type-checks with Rust 1.88 |
| Real SSH, Linux to Linux | A Debian 12 container running systemd and `sshd` (OpenSSH 9.2): a machine without Astrum asked about, copied to, and the copy's checksum the same on both sides; the `sshd` serving the connection killed while a job ran, reconnected by itself to the same shell with the job's output; this side's server killed outright and the restored tab finding the same shell; `astrum kill` ending the shells and the program there gone twenty seconds later; accounts whose login shells are zsh and fish (the one line runs under both); a password asked in the pane, wrong and then right; `-J` through a jump host, and a split over that one connection |
| Logging out, on systemd | The same container with `KillUserProcesses=yes`: without lingering the warning is shown, the program is in the login's own scope and ends with it; with `loginctl enable-linger` it is started as a unit of the user's own systemd (`user@.service/app.slice/astrum-hold-…`), is still there after the logout, and the shell with it |
| Real SSH, Mac to Linux | From this Mac to that container: the Linux ARM64 build picked from what the machine said of itself, copied and identical; a tab used; the connection cut and found again with what a job wrote meanwhile; a split; stopped. With a key made for the test and `-F /dev/null`, so nothing of the owner's `ssh` setup was used |
| A live model | Ollama (`deepseek-v4.1-flash:cloud`) in that tab from the Mac: asked to change a port in a file there, it read the file with `read_file`, changed it with `edit_file`, showed it with `cat` in the shell there, followed the `AGENTS.md` of the project on that machine, and said it was working on the Linux machine and not the user's own |
| Not tried | A real network between the two machines (a slow or lossy link, a laptop going to sleep, a change of network): only killed and stalled connections. The static musl builds a release carries (the far side ran a build made in the container; CI builds and tests the static ones). Downloading from a release on GitHub, which cannot exist before 0.5.0 is released: the folder route was used throughout. A Mac as the far machine over real `ssh`. A second factor or a new host's fingerprint typed in the pane (a password was). An account with `ForceCommand`. Two sessions of this machine on one far machine at once. Many shells, or megabytes a second, over one connection for hours |

### Slice 3: nothing tested twice — done

Asked for by the owner during the 0.4.0 release: code that has passed its
tests is not tested again while it is the same code. That release tested
one state of the code four times: the push to the branch, the pull request
of the same commit, the merge into `main`, and the release build, on three
machines each time.

What counts as the same code is its files: every one as it stands, the
tests and the workflows among them, whatever commit, branch or tag they
are reached by. The merge of 0.4.0 and the last commit of its branch are
two commits and the same files. The roadmap and the changelog are left out,
since nothing built or tested reads them: a note that a slice is done is
not a change to the code.

- [x] A name for a state of the code, made from its files
      (`.github/scripts/code-key.sh`). A run of CI that passes leaves a
      note under it (an artifact, `tests-passed-<key>`, kept thirty days).
      The first job of every run asks whether there is one, and the others
      run only if not
- [x] One CI run for a commit, not two: a pull request from a branch whose
      pushes are tested, and which merged is exactly that branch, is left
      to the run the push started. One whose base has moved is different
      code and is tested as the merge it is; so is one from a fork
- [x] No second run on `main` for a merge that brings in exactly what was
      tested: that code has its note already
- [x] None at all for a push that changes only the roadmap or the changelog
- [x] The release build does not run the suite again for a tag on code
      that has passed: it builds, checks the binaries and drafts. A tag on
      code with no note is still tested first. A rehearsal on a branch
      never is, since the push that started it has a run of CI of its own
- [x] The same by hand: `scripts/test.sh` runs the suite unless this exact
      code, uncommitted changes included, has passed here or in CI
- [x] Whenever it cannot tell (GitHub does not answer, or answers
      something that is not the number of a run) the code is tested, and
      the run says what GitHub said. Only a note left by this repository's
      own runs counts: a fork's workflow could leave one of any name.
      Asking by hand tests everything regardless: Actions → CI → Run
      workflow, or running a finished run again

What slice 3 verified, and what it did not:

| Area | Status |
| --- | --- |
| The decision | Eleven tests (`tests/ci.rs`) that run the scripts for real in repositories made for them, with stand-ins for `gh`, `cargo` and `rustc`: code that has not passed and code that has; a merge and a tag as the same code; a note in the roadmap or the changelog as no change, and the README, a file that only looks like the roadmap, and a file removed as changes; a pull request that is its branch, one whose base moved, one from a fork, one from a branch whose pushes are not tested; no answer and a wrong answer from GitHub; a run asked for by hand |
| By hand | In those tests: once per state; an edit, a new file, a commit of what was tested, an ignored file, another compiler; a failing run not remembered; part of the suite never taken for the whole; the index left alone. And on this repository: the suite ran once (257 tests), and the second time was not run |
| The scripts | `shellcheck` (0.9, in a container) finds nothing in any of them; the name comes out the same under `dash` with GNU `grep` on Debian as under `sh` with BSD `grep` on macOS; the deciding one runs with no `gh` at all, and says to test |
| On GitHub, the first push | CI ran in full on code it had not seen: the first job said so, all seven jobs after it passed, and the last left the note, which the list of artifacts then showed with thirty days to run. The release rehearsal the same push started built and checked all three binaries with its test step skipped |
| On GitHub, a second run of the same code | A release rehearsal started by hand a few minutes later asked the same question and was answered "Not run again: this code passed in" the CI run above. (It was cancelled there: what it would have built had just been built.) |
| On GitHub, the same run made again | Tested everything again: it did not find the note it had itself left a minute earlier, though that note was in the list. So running a finished run again is a way of asking for a full run, and the workflow and the README now say so |
| On GitHub, the second push | The commit that left the roadmap and the changelog out of the name: CI ran in full once more (the name was new), every job passed, and the note was left under the name this Mac works out for the same commit, so the runner and a machine here agree on it. The rehearsal again built all three binaries without the suite |
| On GitHub, a push of the roadmap alone | The commit recording the row above: its run took seven seconds. The first job said "Not run again: this code passed in" the run before, every other job was skipped, and the run as a whole reads as passed. No release rehearsal was started. (A skipped job with a matrix is listed under its unfilled name, `Tests (${{ matrix.runner }})`: how GitHub shows it, and harmless) |
| Not verified | The three cases that only a release goes through: a pull request left to its push, the merge into `main` not tested again, and a tag built without the suite. Their decisions are tested in `tests/ci.rs`, and the lookup they rest on was seen to work on GitHub, for a push among others, but none of the three has happened yet. A run whose jobs were skipped reads as passed; that a pull request's page does too, where it is merged "when green", has not been seen |

### Slice 4: release prep, then the PR

- [x] An independent review of everything the wave changed, by two
      reviewers. Nineteen findings (one made by both). Fifteen fixed, with
      a test for the most serious; four recorded as limitations:
      - a yes given after the connection had gone, while the question was
        still showing, ran the agent's command on this machine in place
        of the one the tab is on, or typed it into nothing; a file tool
        approved the same way would have read or written this machine's
        files. Where the work is done is now asked again at the moment it
        is done, and a yes to doing it there is not a yes to doing it here
      - a change to a file approved after the connection had gone left
        the agent's turn waiting for ever for an answer nobody would send
      - "take the agent in", clicked on an `ssh` that was then refused,
        had this machine's own shell read what was typed for the far one,
        answer it, and have its own marks replaced: the agent then
        believed it was on another machine until that shell ended
      - two machines sharing a home folder were one owner to a far
        machine, and each ended the other's shells there
      - the screen of a full-screen program started from the middle of a
        line (an editor opened by `git commit`) was drawn from that column
      - two keepers started in the same moment took each other's socket
        away, leaving shells that could not be reached; one keeper at a
        time is now settled by a lock
      - the keeper never noticed a connection that had stopped without
        closing, so nothing answered what programs asked of the terminal;
        one that falls behind is now answered there too
      - a shell asked for and started, whose answer was lost with the
        connection, was asked for again, refused, and ended
      - a screen larger than a frame could never be sent (it now goes in
        pieces); a copy cut short by the connection was run before its
        length was looked at; Enter, pressed a moment after a password,
        counted as yes to copying Astrum over; keys typed while a copy
        was under way piled up in `ssh`'s terminal; the keeper stopped
        listening for good after one refused connection; the buttons of a
        waiting pane did nothing while the keyboard was in the agent's
        panel; a turn begun while the machine was down looked for the
        project's rules on this one
      - CI: a pull request from a branch named like `wave-5/fix` was left
        to a push run that such a branch never gets
      - recorded, not fixed: what names the code in CI does not include
        the compiler, so a note left under one Rust stands for up to
        thirty days under the next (by hand it is included); the
        checksum of a copied build shows it arrived whole, not who made
        it, as for the install script; some of a terminal's state is not
        carried when a screen is sent as it stands (now listed in
        `screen.rs`); after `astrum kill`, shells on a far machine are
        given under half a second to be told
- [x] Upgrading tried both ways with the released 0.4.0: a 0.5.0 `astrum`
      with a session 0.4.0 started and the reverse (attach, type, new
      tab, list, reload, stop). The line run on a far machine reports the
      released 0.4.0 there as one from before tabs on other machines
- [x] The static Linux build as the far side, which slice 2 had not
      tried: CI's own build of this branch, copied from this Mac over real
      `ssh` to Alpine 3.24 (musl, busybox, `ash`) and to Debian 12. On
      each: identical checksum, a tab used, the connection cut and found
      again with what a job wrote meanwhile, shells ended by `astrum kill`
- [x] A test for the agent's command run beside a busy shell on the other
      machine, which nothing covered
- [x] The release workflow's own checks run by hand against this version:
      the tag, `Cargo.toml` and the changelog agree, and the notes it
      would cut from the changelog are the 0.5.0 section
- [x] Version 0.5.0; changelog with upgrade notes and known limitations;
      README pass; release date set. No packages added since 0.4.0
- [x] Pull request from `wave-5` into `main`. Its own run was left to the
      run the push had started, every job skipped, and the pull request
      still read as green and mergeable (15 checks passing, 6 skipped).
      Every check passed on the commit that was merged
- [x] After the merge: the run on `main` was not tested again (ten
      seconds: "this code passed in" the branch's run), and the merged
      code is the branch's, file for file. `v0.5.0` tagged on `main`: the
      release build built and checked all three binaries with its test
      step skipped, and drafted the release with the changelog's 0.5.0
      section as its notes. Published. One state of the code was tested
      once, where 0.4.0's was tested four times
- [x] Astrum copied to a far machine from the release on GitHub: from an
      Apple silicon Mac over real `ssh` to Debian 12 (ARM64, in a
      container), with nothing set to say where the build is. It was
      downloaded, its checksum matched the release's `SHA256SUMS`, it was
      kept for next time, and the tab was used, cut off and found again
- [ ] Still untried: a real network between two machines (a slow or
      lossy link, a laptop going to sleep); a Mac as the far machine over
      real `ssh`; a second factor or a new host's fingerprint typed in the
      pane; an account with `ForceCommand`

### After those

Taken up in wave 6: the MCP client, skills, and agents across tabs.

## Wave 6 → v0.6.0: the agent's reach, and a website — released

Decided at the start of the wave: what wave 5 left for later (an MCP
client, skills, agents across tabs), and a website with the full user
documentation, made and published as part of each release's prep. Agent
tasks that run by themselves were looked at and put in the parking lot at
the end of this file.

### Slice 1: MCP servers — done

- [x] MCP servers named in the config file, `[mcp.<name>]`: a program on
      this machine (`command`, `args`), talked to over its input and
      output, or an address on the network (`url`), reached the way the
      protocol calls Streamable HTTP. A server elsewhere is reached over
      https only. A token a server needs is typed hidden with `/mcp key`
      and kept in the system's password store, as API keys are
- [x] Their tools are offered to the agent beside its own, by server
      (`files__read_text_file`), with what each server says of itself in
      the system prompt. A call to one is asked about as a command is, its
      arguments shown in full, unless that tool is in the server's `allow`
      or autopilot is on; `tools` limits which are offered at all. What a
      server says of its own tool (that it only reads) is not taken on
      trust. A call missing a required argument is not sent
- [x] What a tool returns goes through the same hiding of secrets and the
      same clipping as everything else the model is shown; the servers'
      tokens are among the secrets hidden. Pictures and files a tool
      returns are named, not passed on
- [x] `/mcp`: how each server is doing, its tools (offered or not, asked
      about or not), what a program last wrote to its error output, and
      starting one again or turning it off and on for the session. The
      settings screen has a row for the servers, where choosing one turns
      it off or on (or signs in to it), with the mouse
- [x] A hosted server that signs in with OAuth: `/mcp signin` finds where
      to sign in from what the server said when it turned Astrum away,
      registers Astrum where the authorization server lets clients do that
      (or uses the `client_id` given), opens the browser with PKCE, and
      takes the browser's return on this machine. Used over SSH, the
      address the browser ended at is given to `/mcp paste`. The sign-in
      is kept in the password store, renewed when it runs out or is
      refused, and forgotten with `/mcp signout`
- [x] Servers run on this machine, where the keys are, whatever machine a
      tab is on; the agent is told so when its shell is elsewhere
- [x] A program gets an environment of its own: what finding and running
      things needs, and what `env` gives it (`${NAME}` from Astrum's own);
      not the providers' keys. It runs in a process group of its own, which
      is ended with it
- [x] Servers start the first time the agent is asked something, not
      with the session; a turn waits up to twenty seconds for those still
      starting. One that ends after running a while is started again, up
      to three times
- [x] No new packages in the build

What slice 1 verified, and what it did not:

| Area | Status |
| --- | --- |
| The protocol | Unit tests against a stand-in server that is a shell script (`tests/mcp/stand-in.sh`): reached, its tools listed and called; a tool that fails; one that takes too long, given up on and the server told; its tools changing; a program that ends, one that prints something else and ends, one that is not there. What a server sends is answered or passed on (pings, requests Astrum does not offer, answers to nothing asked) |
| Results, names | Unit tests: text, pictures, files and links a tool returns; structured content; names made for providers' rules (at most 64 characters, letters, digits, `_`, `-`, no two alike); schemas providers refuse made acceptable |
| The network | Unit tests of the event stream taken apart and of which addresses are this machine. End to end against a stand-in server on the network with its own authorization server: turned away, signed in through a stand-in browser that follows where it is sent (discovery, registration, PKCE checked by the server, the browser's return), the session and protocol version sent back, answers as JSON and as an event stream with something else first, a sign-in run out and renewed; a server that wants a plain token, given one hidden |
| In a session | End to end with the stand-in program: asked first with the arguments shown, nothing called before the answer, declined, missing arguments refused unasked, a tool that fails, `/mcp`, off for the session and no longer offered; `allow` and `tools`; a server that will not start, with what it said; the settings row and list with the mouse; servers not started until something needs them; the program not given the providers' keys |
| A real server | The reference filesystem server (`@modelcontextprotocol/server-filesystem`, by `npx` inside a container that sees one folder), with a live model (Ollama, `deepseek-v4.1-flash:cloud`): it listed the folder and read a file unasked (both in `allow`), changed the file after the question, and said which tools it used. The container ended with the session |
| Both systems, Rust 1.88 | The whole suite (153 unit, 11 of the CI scripts, 113 end-to-end, 5 install) on macOS at the last commit. On Debian 12 (ARM64, in a container): the end-to-end tests at the last commit, the rest at the one before (the last changed only what the end-to-end tests cover). The Linux run found a wave 5 bug, fixed: what `ssh` wrote as it gave up ("Permission denied") could be dropped when its end was noticed first. Type-checks with Rust 1.88 |
| Not done | A server's resources and prompts (only tools are used); what a server on the network sends outside an answer (so a change to its tools is heard only when it is reached again); the older HTTP-with-SSE way of reaching a server; a client registered by a metadata document (the 2025-11 way) |
| Not tried | Signing in to a real hosted server; a real authorization server; many servers, or a server with hundreds of tools, at once |

### Slice 2: skills — done

- [x] A skill is a folder with a `SKILL.md` in it: front matter with a
      name and a line saying when it is of use, then the instructions, and
      any scripts or files they need. The layout other agents already use,
      so skills written for them work here unchanged: other keys of the
      front matter (`license`, `metadata`, `allowed-tools`) are passed
      over, and none of them grants anything
- [x] Found in the config directory (`skills/`), for every project; in
      folders the config file names (`skill_dirs`); and in a project's
      `.agents/skills/` or `.astrum/skills/`, from the working directory up
      to the top of the repository, as `AGENTS.md` is. The closest of a
      name wins
- [x] The agent is shown each skill's name and line, and reads the rest
      (`use_skill`) only when one fits the task, and the skill's other files
      the same way, never one outside its folder: many skills cost little
      of the context
- [x] `/name` in the panel uses one on purpose (the panel shows what was
      typed; the model is given the skill with it), and the slash menu
      offers them; `/skills` lists them and where each came from, and
      turns one off or on; so does a row of the settings screen, with the
      mouse. Turning one off is remembered
- [x] A skill's scripts are run as any command is: in the shell, where
      you watch, after the usual question
- [x] A tab on another machine: the user's own skills are offered and read
      here, and a script one brings is put there by Astrum's program
      (`~/.cache/astrum/skills/` on that machine) when the agent asks for
      it. With the agent taken into an `ssh`, it is told to write the
      script there itself

What slice 2 verified, and what it did not:

| Area | Status |
| --- | --- |
| Reading skills | Unit tests: front matter as skills write it (quoted, folded, run on, Windows line ends, a `metadata` table with a `name` in it), none at all; where they are found and which of a name wins; a folder that is not a usable name; a skill's files listed, and a file outside its folder refused however it is written |
| In a session | End to end with the stand-in model: shown by name and description and not by its instructions; loaded, with its files; a file read; one outside refused; a skill that is not there; its script run after the question. `/name` with a request, the slash menu offering it, the panel showing what was typed; `/skills`; off and remembered, and no longer shown; on again from the settings with the mouse |
| Another machine | End to end in a tab on another machine: only the user's own skills offered (not the local project's), told how its scripts reach that machine, and a script put there |
| A live model | Ollama (`deepseek-v4.1-flash:cloud`) with a release-notes skill, asked for release notes in a repository: it loaded the skill unprompted, ran its script (with `bash` when the file turned out not to be executable), grouped the commits as the skill said, and ended with the line it asked for |
| Both systems, Rust 1.88 | The whole suite (157 unit, 11 of the CI scripts, 116 end-to-end, 5 install) on macOS and on Debian 12 (ARM64, in a container) at the same commit; type-checks with Rust 1.88 |
| Not done | A project's skills when the project is on another machine (only your own are offered there) |
| Not tried | A published collection of skills; many skills at once |

### Slice 3: every agent at a glance — done

Each tab has an agent of its own, and they can already work at the same
time; but only the one in the tab in front could be seen, and the others
showed the same spinner whether they were busy or waiting for an answer.

- [x] One screen with every tab's agent: what it is doing (asking, at work
      and on which command or tool, for how long, following a command it
      started, finished, stopped, stopped by you), with which model, and
      the tokens it has spent. A click goes to that tab's agent; a
      question can be answered yes from there. `Ctrl+B A`, `≡ menu`,
      `/agents`, or a click on the status bar
- [x] A tab whose agent is asking is marked `?`, one whose agent is at work
      keeps its spinner, and one whose agent finished (`✓`) or stopped
      (`✗`) while the tab was not in front is marked until it is looked at.
      The status bar says how many agents in other tabs are asking or at
      work
- [x] A terminal that does not have the tab in front is told when its
      agent asks something, finishes or stops: with a notification where
      the terminal is known to show one (OSC 9 in iTerm2, WezTerm and
      Ghostty; kitty's own; foot's), a bell elsewhere. `ASTRUM_NOTIFY`
      chooses. Nothing is said to a terminal that has the tab in front

What slice 3 verified, and what it did not:

| Area | Status |
| --- | --- |
| In a session | End to end with the stand-in model: an agent asking in a tab not in front marks the tab, is counted on the status bar, and is announced as a notification; the list, opened from the status bar with the mouse, shows the question and what would be run, and the other tab; **Yes** there answers it and the command runs; the list then says it finished, with the model; a click goes to it and the mark goes. A turn ending in a tab not in front marks it ✓ and rings where no notification was asked for; `Ctrl+B A` and Enter go to it. Nothing announced for the tab in front; `/agents` |
| Both systems, Rust 1.88 | The whole suite (157 unit, 11 of the CI scripts, 119 end-to-end, 5 install) on macOS and on Debian 12 (ARM64, in a container); type-checks with Rust 1.88 |
| Not tried | A notification as each terminal shows it (only the bytes sent were checked); several terminals on one session, each with its own tab in front, being told apart |

### Slice 4: the website — done

- [x] A site on GitHub Pages, served from a `gh-pages` branch that holds
      only the built site, with no history from `main`. It is checked out
      beside this repository as a worktree, `../astrum-site`
- [x] A generator in the repository (`site/build.mjs`), with the pages it
      is made from: each page holds only its own content, and the
      generator adds the header, the documentation menu, the links to the
      pages before and after, the list of what is on the page, and the
      footer. It needs Node and no packages; nothing it needs goes into
      Astrum's build
- [x] It builds into any folder for checking and previewing (`--serve`
      shows it as GitHub Pages would), and into the `gh-pages` worktree
      only with `--publish`, after checking that is what the folder is.
      Every local link, anchor and picture is checked, and a broken one
      fails the build
- [x] A front page that says what Astrum is in a few lines and pictures,
      with the one-line install; an install page; a page for a link that
      leads nowhere
- [x] The full user documentation, seventeen pages: getting started,
      install, tabs and panes, the mouse and the keys, sessions that come
      back, the login service, tabs on other machines, the agent,
      providers and models, rules and skills, MCP servers, several agents
      at once, settings, themes, troubleshooting, the manual page and the
      changelog. Every key, setting and theme, the manual page and the
      changelog are made from Astrum itself (`astrum keys --json`,
      `astrum themes --json`, the starter file, `astrum man`), and a test
      checks that every setting Astrum reads is in the starter file with
      a word on what it does
- [x] Screenshots made by Astrum, in a light and a dark version, the page
      showing the one that matches it: ten scripted sessions in a sandbox
      with a stand-in model and stand-in MCP servers, drawn headlessly and
      photographed by headless Chrome (`site/capture/`). The README shows
      the logo and three of them; a click on one on the site shows it full
      size
- [x] Nothing loaded from elsewhere when a page is viewed; readable on a
      phone, light and dark, with a switch between them; a search over the
      documentation; the build checks headings, picture descriptions,
      button names and the contrast of the site's colors (4.5 to 1)
- [x] A README for the site (`site/README.md`): how to change a page, add
      a screenshot, build, preview and publish
- [x] The site is built in the test suite (`tests/site.rs`) against the
      binary under test, where Node is present, so a setting without a
      description or a broken link fails CI

What slice 4 verified, and what it did not:

| Area | Status |
| --- | --- |
| The site | Built with every check passing: 20 pages, 3,600 lines of documentation. Looked at in a browser at desktop and phone widths, light and dark: no sideways scrolling, the search finds across pages, the screenshots follow the theme |
| Screenshots | All ten scenes and the picture for shared links taken from scratch in one run; the text of every scene checked for paths or names from this machine (none). Runs give the same pictures except for the timers in the list of agents ("for 7s", "4s ago"); that two runs match was not compared byte for byte |
| Not tried | The site served by GitHub Pages itself (it is published with the release); a screen reader |

### Slice 5: release prep, then the PR — done

- [x] An independent review of everything the wave changed, by two
      reviewers (the MCP client; everything else). Twenty-three findings,
      all fixed, most with a test, and two more found while fixing them:
      - the list of agents offered a yes for a command it showed only the
        start of, and for one with a warning; and a yes went to whatever
        question was waiting when it arrived, not the one drawn
      - a stored MCP sign-in or token was sent to whatever address the
        entry named, even after it changed
      - an MCP server could make Astrum read without end (an error body,
        its error output), messages to it had no time limit, and a server
        whose error output was not text was cut off from it
      - the approval of an MCP tool cut its arguments short, so what was
        agreed to could be out of sight
      - a sign-in was not renewed while in use; one the password store
        could not keep was useless; one in progress was lost if its server
        restarted; `/mcp paste` reached no sign-in at all
      - discovery while signing in followed whatever addresses the server
        gave, redirects were followed, an address like
        `http://evil.example\@localhost` counted as this machine, and any
        visit to the loopback address ended the sign-in
      - MCP tokens were not hidden from the model on the turn that started
        the servers; `/mcp log` was empty after a server failed
      - a `SKILL.md` that was a link to `/dev/zero` froze the session, and
        one to `~/.netrc` put that file before the model; a project's
        `AGENTS.md` could do the same
      - a skill or rules file was looked for in folders above the home
        folder, such as `/tmp`, that anyone can write to
      - a file a skill copies to another machine could be written outside
        the skill's folder there, or cut short and still run
      - a project's skills could crowd out the user's own, and the slash
        menu did not say where one came from
      - notifications were sent as escape sequences inside a terminal
        multiplexer, which drops them
      - the site's search could break what it marked, and its preview
        server could read the folder beside it
- [x] Found while writing the website: a provider table of your own under
      a built-in's name replaced it entirely, so a Bedrock API key in
      `AWS_BEARER_TOKEN_BEDROCK` was never read. It now keeps the built-in
      address and key variable where it sets none
- [x] Upgrading tried both ways with the released 0.5.0: each attaches to,
      lists, reloads and stops a session the other started
- [x] Version 0.6.0; changelog with the website, the changes, upgrade
      notes and known limitations; README: where a link opens, what "Yes,
      don't ask again this session" does, when the list of agents offers a
      yes
- [x] The screenshots taken again with the release build, and the site
      built for 0.6.0; it is built into the `gh-pages` worktree and pushed
      once the release is out

What slice 5 verified, and what it did not:

| Area | Status |
| --- | --- |
| Both systems | The whole suite: 176 unit, 11 of the CI scripts, 124 end-to-end (2 measurements left out, as always), 5 install and the site's build, on macOS; the same on Debian 12 (ARM64, in a container), where the site is not built (no Node there) |
| Upgrading | 0.5.0 (the released build) and 0.6.0, each with a session the other started |
| Not tried | A hosted MCP server with real OAuth; how each terminal shows a notification; the site as GitHub Pages serves it before it is published |

## 0.6.1: the git branch in the status bar — released

A release between waves: one addition asked for after 0.6.0, too small to
be a wave of its own, and a fix CI found on the way.

- [x] In a git repository, the status bar shows the branch beside the
      folder (`git:main`, spelled out: a symbol for a branch is missing from
      many fonts), then what has changed: staged, changed and not staged,
      untracked, in conflict, and commits ahead of the upstream and behind
      it. A merge or rebase stopped half way is named
      - the branch is read from the repository's own files (`HEAD`, and the
        `.git` file of a worktree or submodule), so it shows without git
      - the counts come from `git status --porcelain=v2`, away from the
        server's loop, with a three-second limit, without the repository's
        lock, and with fsmonitor off so nothing a repository's own config
        names is run; a repository too slow for it shows its branch alone
        for a minute before git is asked again; on a Mac without the
        developer tools, `/usr/bin/git` is not run (it would offer to
        install them)
      - looked up when a prompt comes back, when the folder changes, and
        every ten seconds or so for the shell in front; only for shells on
        this machine
      - on a narrow terminal the folder is shortened first, then the counts
        give way, then the branch; `git_status = false`, or Settings → Show
        the git branch beside the folder, turns it off
- [x] Found by CI on Linux: when an MCP server's program ended, the last
      line of its log was given as the reason, and with its output and its
      error output read apart, which line came last was chance. Its last
      three lines are given, as for a program that fails to start
- [x] Version 0.6.1; changelog; README and the site's pages; the
      screenshots taken again with the release build, and the site built
      for 0.6.1

## Wave 7 → v0.7.0: knowing what needs you, and getting back to it — released

Planned on 2026-11-15, after 0.6.1. Every pane, not only the agent, can
say it needs you; and from what is on screen, from a session you come back
to, or from the git branch, the next step is a click away. Slices 1 to 3
are the first five ideas of the [Future](#future) list, moved here with
their designs; slice 4 is new. Developed on the `wave-7` branch.

### Slice 1: everything that needs you — done

Today a tab's mark (`?` asking, `✓` finished, `✗` stopped), the status bar's
count, the overview and the terminal notification all follow agents only.
They would follow every pane:

- [x] **What counts.** A pane can be *working*, *needs you*, *done* or
      *failed*, learned from:
      - shell integration: a command that ran for at least
        `done_after_secs` (default 10) and finished while its pane was not
        in front is *done*, or *failed* with its exit code
        (`Mark::CmdEnd` in `src/osc.rs`; `PaneEvent::CommandFinished`,
        handled in `on_pty` in `src/server/mod.rs`); a command running
        longer than that is *working*
      - the bell: *needs you* (today it only sets `Tab::activity`)
      - a program's own desktop notification, which Astrum ignores today
        (it only sends its own): OSC 9 (`ESC ] 9 ; text BEL`, but not the
        `9;4` progress or `9;9` directory forms), OSC 777
        (`ESC ] 777 ; notify ; title ; body BEL`) and kitty's OSC 99
        (metadata, then the text): *needs you*, with the text
      - the program-status sequence that coding-agent command-line tools,
        some build tools and plain scripts have started to send:
        `ESC ] 7501 ; key=value:key=value ESC \` (or ending in BEL), with
        `state` = `idle`, `working`, `done`, `blocked` (needs you), `error`
        (failed) or `clear`; `kind` with `blocked` = `permission`,
        `question` or `auth`; `progress` 0 to 100; `msg` (base64, up to
        2048 bytes decoded); `title` (base64, up to 192 bytes); `app` (up to
        32 characters); `id` (several tasks from one pane, such as
        `deploy/eu-west`, up to 8 parts). `ESC ] 7501 ; ? ESC \` asks what
        is understood and is answered with
        `ESC ] 7501 ; ?:states=idle,working,done,blocked,error:kinds=permission,question,auth ESC \`.
        With it, an agent run as a program in a pane shows in the overview
        beside Astrum's own
- [x] **Where it shows.** The tab bar's marks and the status bar's count
      (`? 2 need you`), as for agents now; the overview of every agent
      becomes the overview of everything that needs you, each row with its
      pane, state, message and progress, and a click goes to it. The
      terminal notification goes out as now (`ASTRUM_NOTIFY`); where the
      outer terminal understands the program-status sequence, the most
      urgent state can be passed up to it as well.
- [x] **Rules.** Nothing for the pane in front, which you can see. A
      full-screen program (the alternate screen) and the line being typed
      are never *working*. Looking at the pane clears *done*, *failed* and
      *needs you*. The pane's right-click menu has "Don't tell me about
      this pane". Panes on other machines work the same way: their output,
      sequences included, reaches this machine's emulator. The `msg` and
      `title` texts come from programs: control characters are removed and
      lengths capped before they are drawn or reach the agent.
- [x] **Tests.** An end-to-end test with a stand-in that sends each kind
      of signal from a tab not in front.
- [ ] Notifications seen by hand in the terminals at hand on this Mac:
      how each shows one has not been seen since 0.6.0 ("Not tried" in
      wave 6), and this slice changes when they are sent. For the owner:
      it needs someone at the screen

How slice 1 turned out, where it differs from the plan above:

- **A program's own state lasts.** A program that says it is at work or
  waiting for you (`working`, `blocked`) stays marked when you look at its
  pane, and is marked even in the pane in front, so that the tab still says
  so when you look away. It goes when the program says something else, or
  ends and the shell is back at its prompt. What is news (a bell, a
  notification, a long command's end, a program's `done` or `error`) is
  only kept for a pane nobody can see, and goes when it is seen.
- **Not news twice.** A long command that rang the bell or sent a
  notification while it ran is not also told of when it ends; the same
  thing said again is not told again; and no pane is told of more than once
  in two seconds.
- **All numbered OSC 9 forms are left alone**, not only `9;4` and `9;9`:
  the family they belong to has a dozen, none of them a notification.
- **The list** keeps a row for every tab, but a tab with no conversation
  whose panes have something to say shows only their rows. Its name is now
  "Agents and panes"; `≡ menu`, the key and `/agents` are unchanged.
- **The status bar** counts what needs you (`? 2 need you`); agents at work
  are counted as before. A command that has been running a while is marked
  on its tab and listed, but not counted there.
- **Not done: passing the state up** to an outer terminal that understands
  the program-status sequence. Astrum would have to ask the terminal and
  pick its answer out from among the keys, and no terminal at hand
  understands the sequence to try it against. In the Future list below.
- **"Don't tell me about this pane"** lasts as long as the pane; it is not
  saved with the session.
- `done_after_secs` is in the config file only, not on the settings screen.

### Slice 2: from what a pane shows to the right place — done

Two ideas that share one new piece: opening your editor in a pane, at a
line.

#### File paths you can click

A web address can be followed today (the pattern is `addresses` in
`src/pane.rs`; the status bar shows where it goes). File paths would be too:

- [x] **What is found.** `path`, `path:line`, `path:line:col` and
      `path(line,col)`, the forms compilers, test runners and `grep -n`
      print, and only where the file exists relative to the pane's folder,
      checked when the pointer is over it, not on every frame.
- [x] **How.** Pointing at one shows it in the status bar, as a link is
      shown. Ctrl+click opens it; right-click offers Open in editor and
      Copy path. It opens in `$VISUAL`, else `$EDITOR`, else `vi`, at the
      line (`+42 file` for most editors, `-g file:42` for an editor that
      takes it that way), in a new pane beside this one in the pane's
      folder, which closes when the editor ends.
- Later, not in this wave: a pane on another machine, whose files are
  there, so the editor would have to open in a pane there.

#### More from what shell integration records

Each command, its exit code and its output are known (`Block`, `Mark` in
`src/osc.rs`).

- [x] **Copy a command's output.** Right-click in a command's output →
      "Copy this command's output" (or "with the command"). The copied
      region flashes. The text comes from the scrollback between the
      command's marks, not from `Block::output`, which keeps only the
      first and last 30 lines; so the rows where each command's marks fell
      have to be remembered.
- [x] **Jump between prompts.** In copy mode, `[` and `]` go to the
      previous and next prompt; scrolled back with the mouse, the same
      from the pane's right-click menu.
- [x] **Open the scrollback in your editor.** Right-click → "Open the
      history in my editor": the pane's history as plain text goes to a
      file only you can read, which is opened in your editor at the line
      you were looking at, in a pane zoomed over this one; it is deleted
      when the editor ends.

How slice 2 turned out, where it differs from the plan above:

- **Which editor.** The terminal's client sends the `$VISUAL` or `$EDITOR`
  of the shell `astrum` was started from (a session started by the login
  service has none of its own), else the session's, else `vi`. It is run
  directly, not through a shell, split at spaces (`code --wait` works; a
  quoted argument does not). `-g file:42:7` is for VS Code and editors made
  from it, `file:42:7` for Sublime Text, Zed and Helix, `+42 file` for the
  rest.
- **What is found.** Also `a/` and `b/` in front of a path, as `git diff`
  prints it. Only a file, not a folder. The status bar shows the path as
  written; it is looked for once for each word the pointer comes to, not
  on each frame.
- **Rows of commands** are counted from the first row the pane ever had,
  whatever has scrolled or dropped off the top of the history since (see
  release prep, where a first way of doing it was found wanting). A pane
  that changes width rewraps its lines, and loses the rows of the commands
  before; a `clear` that empties the history takes theirs with it.
- **The history file** is in Astrum's runtime folder, readable only by
  you, and goes with the pane, however the pane ends (its editor quits, it
  is closed, the session stops).
- **Marks are taken in step with what is drawn.** The terminal is now
  given what came before each mark, and then the mark is seen to; before,
  a piece of output with a command's marks and what it printed together
  was drawn whole first, which put the command's rows at its end (seen
  only when the machine was busy, in a full run of the tests).

### Slice 3: sessions, and coming back to them — done

Both are about the moment you come back to work: which session, and what
was running in it.

#### Sessions inside Astrum, by mouse

Today another session is reached only with `astrum -s` from a shell.

- [x] **How it opens.** A click on the session's name at the right of the
      tab bar (shown for any session but `default`; it would then show for
      that one too), `≡ menu` → Sessions, or a key after the prefix.
- [x] **What it shows.** Running sessions (tabs, terminals attached, how
      long up, as `astrum ls` says) and stopped ones that would come back.
      Sessions whose tabs are in the folder or git repository you are in
      are listed first.
- [x] **What it does.** A click switches this terminal to that session:
      the client lets go of this session's socket and attaches to the
      other's in the same terminal, and the session it left keeps running.
      An entry that switches back to the last session, "New session…" (a name
      and a folder), stop (with a question first, as `astrum kill -s`),
      and bring back a stopped one. Renaming is a later step: the socket
      and the saved session's folder are both named after it.
- [x] **What changes.** The server tells the client which session to
      switch to (a new server message); `src/client.rs` reattaches. Only
      the terminal that asked switches; others looking at the session
      stay.
- Later, not in this wave: a preview of the selected session's front
  tab, as text, asked of its server.

#### Restart what was running, after a restore

A restored pane has its screen and folder back but a fresh shell
(`SavedPane` in `src/server/restore.rs` keeps only `cwd`, `host` and `key`).

- [x] **What it would save.** The command line running in each pane, as
      shell integration saw it typed (`ShellState::Running { cmd }` in
      `src/pane.rs`), which has its arguments; the process table's name
      (`Job` in `src/procinfo.rs`) only where there is no integration. A
      command line the secret filter would hide (a token in it) is not
      saved.
- [x] **How it comes back.** Under the restored screen and above the fresh
      prompt, a line says `was running: npm run dev`, and the status bar
      offers **run again**, the same kind of offer as `explain` and `fix`
      (with a key after the prefix too). It types the command at the fresh
      prompt in the restored folder and presses Enter. Nothing ever runs
      by itself. The offer goes away once anything else is typed there.

How slice 3 turned out, where it differs from the plan above:

- **Its own list, not a picker,** so that it can be used by mouse
  throughout: each running session's row has a **Stop** button and each
  stopped one's a **Forget** button (what it saved is deleted), each asking
  Yes or No in the row first. `Del` does the same from the keyboard.
- **The keys** are `Ctrl+B S` for the list (`s` stays the theme) and
  `Ctrl+B !` to run again. `≡ menu` has Sessions…; the help screen lists
  the key.
- **The name shows for every session**, `default` too, with `▾` after it.
- **The session you are in** cannot be stopped from its own list (close
  its tabs, or `astrum kill` from outside); its row says so.
- **A terminal whose `astrum` is older** than this is told to run
  `astrum -s name` itself: it would not understand being sent elsewhere.
- **The folders listed first** are those of the pane with the keyboard in
  each tab; running sessions now say theirs when asked (`SessionInfo`).
- **`≡ menu`** leaves out Watch the running command, and Take the agent
  into this shell, when nothing is running that they could apply to: with
  Sessions… added, the menu no longer fitted a terminal 24 rows high.
- **What is offered again** is also given up when anything starts running
  in the pane (the agent's commands included), not only when a key is
  typed. A tab on another machine offers nothing: its shells were kept
  there, still running.
- **Only with `restore = "all"`** (found in release prep): the command
  line is kept with what was on screen, and `layout` keeps none of that.
- Later, not in this wave: a way for a program to say how it should be
  restarted (an agent resuming its own conversation), through the
  program-status sequence's `app` or through the command-line control in
  the [Future](#future) list.

### Slice 4: the git chip does something — done

Since 0.6.1 the status bar shows `git:main +2 *3` beside the folder. It is
only shown; it would do what is most often done next in a repository.

- [x] **A click on it** (or a key after the prefix) opens a small menu:
      - **Show the changes**: `git diff`, and `git diff --staged` when
        something is staged, in a new pane beside this one, in the
        repository's folder, through the pager the user's git is set to use
      - **Ask the agent to review my changes**: the agent panel opens with
        that request; the agent reads the diff with its own tools, as for
        any question
      - **Draft a commit message**: the agent reads what is staged (or
        everything, if nothing is, and says so), writes a message in the
        style of the repository's `git log`, and proposes `git commit` as a
        command. It is always asked about, even on autopilot: a commit
        started from a click is seen before it is made
- [x] **The branch of a shell on another machine.** A pane there shows no
      branch today, because the repository's files are there. Astrum's own
      program runs on that machine and keeps the shell; it would look the
      branch and the counts up there, with the same code (`src/git.rs`),
      and send them over the connection the tab already has
- [x] **Tests.** End-to-end: a click on the chip opens the diff pane; the
      stand-in model receives the review request; a commit is proposed and
      waits for approval on autopilot; a stand-in for another machine sends
      its branch

How slice 4 turned out, where it differs from the plan above:

- **One diff, not two.** A pager shows one command's output, so with both
  staged and unstaged changes the pane shows `git diff HEAD` (everything
  since the last commit); with only staged ones, `git diff --staged`.
  Files git does not track are not in a diff. The pane stays when the diff
  ends (git's pager quits at once on a short one), and Enter closes it.
- **The key** is `Ctrl+B g`.
- **On another machine** the menu offers the agent's two entries, not the
  diff: the files are there. The branch and counts come with what the
  keeper there already says of each shell (`Down::Doing` gains `git`, a
  field an older Astrum leaves out and ignores, so `LINK` stays 1); it
  looks again when the folder changes or a command ends, at most every two
  seconds, away from its own loop.
- **The commit is asked about** by its command: in a turn started from
  "Draft a commit message", a command with `git commit` in it is asked
  about, whatever the autonomy. `git::Info` now goes over the connection,
  so what a merge or rebase is doing is a `String`.

### Slice 5: release prep, then the PR — done

- [x] An independent review of everything the wave changed, by two
      reviewers. Nineteen findings: eighteen fixed, one recorded as a
      limitation:
      - **a command's rows, once the history is full**, were counted as it
        began and as it ended against a top that had moved between, so the
        end came out early: its output could not be copied, or only part
        of it; two identical command lines could be taken for each other;
        and a right-click looked through the whole history once for each
        command remembered (most of a second, with a long history). Rows
        are now counted exactly, by where the emulator's bottom row goes
        as it scrolls, which needs no looking for anything
      - **"a commit is always asked about first"** could be gone round
        (`git -C . commit`, an alias, a script, `send_input`, an MCP
        tool): in a turn asked for from Draft a commit message, the agent
        now runs only what only looks, and asks about every tool of an MCP
        server, whatever the autonomy and the allow lists
      - the command offered again after a restore could be one run in a
        shell inside the pane (over `ssh`, or as `sudo -s`), offered to run
        on this machine; it is no longer kept from such a shell
      - in bash, a command typed with a space in front, which bash leaves
        out of its history (`ignorespace`), was taken for the one before
        it; the command line is now left unknown
      - **run again** went on working after a paste, and from the key with
        no prompt in front; it now wants an empty prompt
      - a stopped session asked about in the list was kept by its row, so
        a list that changed meanwhile could stop, or forget, another; it
        is kept by its name
      - a program's last state, or a bell, in the same piece of output as
        the shell's next prompt was seen after it, and kept (the same
        caught on Linux, where a bell was then not told of)
      - a pane in front with no terminal attached counted as seen: what it
        said while you were away was dropped
      - a restore wrote the session out at once without what it offered
        to run again; a second stop lost it
      - with `restore = "layout"` the command line was saved, where
        nothing of the screen is; and a password given as a word
        (`PGPASSWORD=…`, `--password x`) passed the filter
      - a pane opened beside (an editor, the changes) took the agent with
        it, and closing it ended the agent's turn
      - the keeper on another machine could keep a slower, older lookup of
        the branch over a newer one, ran `git status` with the git chip
        turned off, and would end if a thread could not be had
      - an empty `$VISUAL` hid `$EDITOR`; an editor that opens a window and
        returns at once (`code`, `subl`, `zed`) found the history file gone
        (it is now told to wait); Vim read settings from inside the
        history (it is now told not to)
      - recorded: `git status` and the diff are run in the folder a pane
        is in, and a repository's own settings there can name programs git
        runs, as they would for `git status` typed there (true of the
        status bar since 0.6.1)
- [x] Version 0.7.0; changelog with the changes, upgrade notes and known
      limitations; README and the site's pages
- [x] The screenshots taken again with the release build, three of them
      new (what needs you, the git chip's menu, the list of sessions), and
      the site built for 0.7.0 into the `gh-pages` worktree, to be pushed
      once the release is out
- [x] The pull request into `main`: PR 11, merged as `963bc8e`, tagged
      `v0.7.0`

What release prep checked:

| Area | How |
| --- | --- |
| The suite | `scripts/test.sh` on macOS, and the same on Linux (Debian 12, ARM64) in a container, after the fixes |
| Upgrading | 0.6.1 built from its tag: its client with the 0.7.0 server and the other way round (list, attach, type, stop), and each restoring what the other saved |
| Pictures | Every scene taken again with the release build; none shows a real user name, host or path |
| Not tried | How a terminal shows a notification, by hand; a coding agent that really sends the program-status sequence (a script stood in for one); Linux x86-64 (CI runs it) |

## Wave 8 → v0.8.0: upgrading without stopping anything — released

A wave of its own: it changes how the session server starts and hands over
to a new version, and is better not mixed with other work. Moved here from
the [Future](#future) list with its design.

### Slice 1: moving a running session onto a new version — done

An upgrade now needs `astrum kill`, which ends every program in the session:
getting 0.6.1 into a session that had been up for days meant stopping it.
The most valuable of the ideas looked at after 0.6.1, and the riskiest.

- [x] **How it would be asked for.** `astrum upgrade`, and an offer when
      a client finds the installed program newer than the session's
      server: "A new Astrum is installed. Move this session onto it,
      keeping everything running?"
- [x] **How it would work.** The server writes everything it holds to a
      file only you can read: what `restore` writes now, plus each pane's
      full terminal state and shell-integration state. It clears
      close-on-exec on each local pane's terminal (the pty master) and on
      its listening socket, and replaces itself with the new program
      (`exec`, the same process, so the shells stay its children), passing
      the file and the descriptors. The new server rebuilds every pane
      around the terminal it was handed instead of starting a shell, then
      sends each full-screen program a resize so that it draws its screen
      again. Clients are told the server is upgrading, wait for the
      socket, and attach again; a client older than the server starts the
      new program in its place, with the same arguments.
- [x] **What to get right.** The old server first asks the new program
      whether it can read the state it is about to write, and does not
      exec otherwise. Wait for an agent turn to end, or ask. Connections
      to other machines and MCP servers are started again; the far side
      keeps its shells, so a tab there reconnects as it does after a drop.
      Linux and macOS, as now.
- [x] **Tests.** Upgrade between two builds with a `sleep` and a
      full-screen program running, and check both survive with their
      screens.

How slice 1 turned out, where it differs from the plan above:

- **Onto the program that asks.** `astrum upgrade` is run with the new
  Astrum, and the session moves onto that very program (the path it was
  run from); the offer on the status bar (`⬆ 0.8.1 installed · upgrade`,
  then a menu with "Not now") uses the program of the terminal it is
  clicked in. The server never has to work out where a new version was
  put. `--all` moves every running session, `--force` one that already
  runs that version (which is how the tests move a session, twice over).
- **Nothing a program writes is lost on the way.** Each shell's reader
  waits for output without taking it (`poll`), and once a move begins
  takes no more: what is written meanwhile waits in the terminal for the
  next server. A loop printing a line every few hundredths of a second
  through a move loses none and repeats none (tested).
- **Terminals come back by the message they already know.** The server
  stops taking connections, tells each attached terminal to go to the
  same session again (`ServerMsg::Switch`, from wave 7), and leaves the
  socket listening across the change, so they wait on it until the new
  server answers. A terminal whose `astrum` is 0.7.0 comes back too; an
  older one is told to run `astrum` again. Nothing has to start the new
  program in the server's place.
- **Asked twice whether it can.** Before anything is disturbed the new
  program is asked whether it takes sessions over at all, and in which
  form it reads the state (`astrum __takes`); then, with reading held and
  the state written, whether it can read that very file. Only then does
  the server become it. If any step fails, reading and connections start
  again and the session says why it carries on as it was. What is on disk
  for `restore` is written first, should the new program fail after all.
- **An agent at work is not waited for:** the move is refused, saying
  which tab, and asked for again when it has finished.
- **What is carried:** tabs, names, splits, zoom, focus, the pane the
  agent works in; each pane's screen and scrollback with their colors,
  the full-screen program's screen and the shell's beneath it, the title,
  the modes programs asked for; shell integration's secret and state (at
  the prompt, or running what, for how long), the shells inside a pane
  that the agent was taken into, the last commands and their output (for
  explain and fix); each tab's conversation; "Don't tell me about this
  pane"; what was offered to run again.
- **What is not,** each being the old server's own: pictures in the
  scrollback; the rows of earlier commands (their output cannot be copied
  whole afterwards); what panes had said that needed you; each terminal's
  own view (all come back on the tab that was in front); autopilot given
  for the session; connections to MCP servers and to other machines,
  which are made again as they are needed (the shells there are their
  keeper's, and are found as after a drop).
- **Not tried yet:** a session run by launchd or systemd (the process
  stays the same, so the service manager should notice nothing); a move
  between two different versions, which waits for a build after 0.8.0
  (slice 3).

### Slice 2: a terminal that only watches — done

Moved here from the [Future](#future) list at the start of the wave: small,
and nothing in it is state the upgrade has to carry.

- [x] `astrum -s work --watch`: a terminal that sees the session and sends
      nothing to it, for showing a session to someone safely. It can
      change the tab it looks at; the status bar says
      `watching · read only`. Nothing from it reaches a shell or the
      agent, and it does not size the tabs it looks at.
- [x] **Tests.** A watching terminal's keys, pastes and clicks change
      nothing in the session; it sees what the other terminal does.

How slice 2 turned out, where it differs from the plan above:

- **It does not scroll.** A pane's place in its history is the pane's,
  not a terminal's: a watcher scrolling it would scroll it for whoever is
  working there. So it can go from tab to tab (a click on a tab, the keys
  for the next, the previous and a numbered tab) and leave, and that is
  all. Scrolling of its own would need a view of the history for each
  terminal.
- **It is nobody as far as the session goes:** never the terminal in the
  lead (whose colors, pictures and editor are used), never the one a tab
  is sized for, and not counted as having seen what a tab had to tell.
  `astrum ls` counts it among the terminals attached.
- **It starts nothing,** and refuses a session older than 0.8.0, whose
  server would take it for an ordinary terminal.
- A watcher stays through a move onto a new Astrum, as other terminals do.

### Slice 3: release prep, then the PR — done

- [x] An independent review of everything the wave changed, by two
      reviewers. Fourteen findings: thirteen fixed, one recorded as a
      limitation. The claim that nothing a watching terminal sends reaches
      the session held. What was found:
      - **a move that failed at the very last step** (the new program gone
        by the time the server would become it) left the server set to be
        ended by the next broken pipe, a terminal closing while it is
        written to, and every shell with it. That is put right, and the
        step now has a test
      - after the change of program, a failure before the shells were
        taken (the shells' own files not writable on a full disk, the
        socket not usable) ended the new server, and the shells with it;
        now only having no state to read stops it
      - the shells' terminals were open to whatever the new server started
        before it had taken them all (`ssh` to another machine, first);
        they are closed to it before anything else
      - a reader holding the last of a program's output while the line to
        the server loop was full could lose it; a move now waits until no
        reader has anything in hand
      - a terminal that came in the last moment of a move was dropped
        without a word; it is told as the others were
      - `astrum upgrade` could say a session had moved when it had not
        answered beforehand, and moved a session onto an older Astrum
        unasked; that now needs `--force`
      - a failed move had already let go of the MCP servers and marked
        shells on other machines to be kept; nothing is done to either
        before the move now
      - a watcher left alone in a session took over the view it was left
        with, so the owner came back to the tab the watcher had gone to
      - a watcher's colors and pictures could be used when no other
        terminal was there; it was sent what you copied, bells and
        notifications; it saw a tab nobody had drawn since a move at the
        wrong size, and was told it could bring a tab over; and it could
        start an empty server if its session went away
      - recorded: programs the server started itself (`ssh`, MCP servers)
        end with the old program and are left for the new one, which does
        not know them, to be cleared away only when it exits
- [x] Version 0.8.0; changelog; README and the site's pages; the
      screenshots and the site
- [x] The upgrade from 0.8.0 to a build after it tried by hand, with a
      session that has programs running in it
- [x] The pull request into `main`: PR 13, merged as `b75eed0`, tagged
      `v0.8.0`

What release prep checked:

| Area | How |
| --- | --- |
| The suite | `scripts/test.sh` on macOS, and the same on Linux (Debian 12, ARM64) in a container, after the fixes |
| 0.7.0 and 0.8.0 together | 0.7.0 built from its tag: each one's client with the other's server (list, attach, type, stop), each restoring what the other saved; `astrum upgrade` against a 0.7.0 session says it cannot be moved and leaves it running; a 0.7.0 client attaches to a session after it was moved |
| A move between versions | The 0.8.0 release build and a build made as 0.8.1: a session with a background job and `less` in a second tab, moved with `astrum upgrade`; the server is the same process and the new program, the job never stopped, `less` kept its screen and took keys, the shell kept its variables; the older program does not take it back unasked |
| Pictures | Every scene taken again with the release build; none shows a real user name, host or path. No new scenes: a watching terminal and the offer to upgrade need a second terminal or a newer version than the one being pictured |
| Not tried | A session run by launchd or systemd through a move; a move on Linux x86-64 (CI runs the tests there); a terminal app's own behavior when its `astrum` is told to come back |

## Wave 9 → v0.9.0: the workspace: scripts, layouts and a floating pane — released

Planned on 2026-11-15, after 0.8.0: the first three ideas of the
[Future](#future) list, which belong together. Control comes first,
because the other two stand on it: a layout opens panes and runs commands
in them the way a script would, and a floating pane is one more place a
command can be run. Since 0.8.0, whatever a session newly holds has to
come through `astrum upgrade` and a restore; each slice says how. Developed
on the `wave-9` branch.

### Slice 1: a running session, from the command line — done

Commands that reach a running session over its socket, which only you can
open. Run inside a session they act on that session, and on the pane they
are run in, unless told otherwise.

- [x] `astrum run [--new-tab | --split right|down] [--wait] [--keep] -- CMD ARGS`
      opens a pane running the command, in the folder it is run from, and
      prints the pane's id. `--wait` waits for it to end and exits with
      its exit code; `--keep` leaves the pane up when the command ends,
      until Enter. The keyboard stays where it was unless `--focus`.
- [x] `astrum send [--pane ID] [--enter] TEXT` types into a pane.
- [x] `astrum capture [--pane ID] [--history]` prints what a pane shows.
- [x] `astrum list [--json]`: tabs and panes, with id, folder, command and
      state (at the prompt, running, and what it says it needs: wave 7).
- [x] `astrum status STATE [MESSAGE]`: what the program-status sequence
      says, for a script that would rather run a command than print one.
- [x] **Pane ids.** Each shell has `ASTRUM_PANE` in its environment beside
      `ASTRUM_SESSION`, so a script can address the pane it runs in.
- [x] **What it must not do.** Answer the agent's questions or approve its
      commands: those stay with a person at a terminal. What is sent goes
      to a pane's program, never to the agent's panel; and a command of
      the agent's own that uses these is asked about like any other that
      changes something.
- [x] **Tests.** Each command end to end; a `send` while the agent waits
      for an answer leaves the question unanswered.

How slice 1 turned out, where it differs from the plan above:

- **`run` opens a tab by default,** and leaves the keyboard where it was
  (`--focus` moves it): a script that opens panes does not take the
  keyboard from whoever is typing. `--float` waits for slice 3.
- **The command is run as given,** not through a shell, in the folder
  `astrum run` was run from and with the session's environment; the pane
  closes when it ends, unless `--keep`, which says how it ended and waits
  for Enter. With both `--wait` and `--keep`, the wait is for the pane.
- **`status`** takes `--progress` and `--kind` as well, and what it sets
  ends when the shell is back at its prompt, as for a program that says it
  with the sequence: a script says it while it runs.
- **The session** is the one the command is run in, unless `-s` names
  another; the pane likewise (`ASTRUM_PANE`; `ASTRUM_TAB` in a shell
  started before 0.9.0, which holds the same number).
- **Not answering the agent** needed no rule of its own: what is sent goes
  to a pane's terminal, and the agent's panel is not one. A test sends
  everything that would say yes while a question waits, and the question
  waits on. The agent's own use of these commands is asked about in "ask
  first" and "auto read-only" as any command that is not known to only
  look; on autopilot it is as free to use them as to run anything else.
- **Through an upgrade and a restore:** a pane opened by `run` is a pane
  like any other and is carried through `astrum upgrade`; a restore starts
  a shell in its place, as for any program. A `--wait` in progress when
  the session is moved loses its connection and says so.

### Slice 2: layouts, to open a project the same way every time — done

- [x] **The file.** `~/.config/astrum/layouts/<name>.toml`: tabs, each
      with a name and a folder, split into panes as a tree (direction and
      size in percent), each pane with a folder and, if wanted, a command:

      ```toml
      [[tab]]
      name = "web"
      cwd = "~/src/shop"
      split = "right"
      panes = [{ command = "nvim ." }, { size = 35, command = "npm run dev" }]
      ```

- [x] **Opening one.** `≡ menu` → Open a layout…, a key after the prefix,
      or `astrum -s shop --layout web`. It opens as new tabs in the
      session. Commands are typed into a fresh shell, so that aliases,
      `PATH` and the shell's own setup apply.
- [x] **Saving one.** A tab's right-click menu → "Save this tab as a
      layout…", with its splits, folders, and the commands running now.
- [x] **Tests.** A layout opened from the menu and from the command line;
      one saved and opened again.
- Not in this wave: a project's own layout file, which runs commands that
  came with a repository (in the [Future](#future) list).

How slice 2 turned out, where it differs from the plan above:

- **The tree** is written as parts within parts: a tab, or a pane, with
  `split` and `panes` is split again. Sizes are percent of the split a
  pane is in; panes that give none share what is left. A pane's folder,
  when not given in full, is inside its tab's.
- **Commands wait for the prompt.** A pane's command is typed a moment
  after its shell says it is at its first prompt (shell integration), or
  after two and a half seconds for a shell that never says.
- **`--layout` on a session that is not running** makes the layout's tabs
  its only tabs; on one that is, they are added. `astrum layouts` lists
  them. The key is `Ctrl+B l`; the menu has Open a layout… once there is
  one (and leaves out Next and Previous tab with a single tab, to go on
  fitting a small terminal).
- **Saving adds to a layout** of the same name: the tab joins its tabs, or
  takes the place of the one with its name, so a layout of several tabs is
  saved a tab at a time. The command saved is the one shell integration
  saw typed.
- **Limits:** 20 tabs and 40 panes a layout, and a key the file should
  not have is an error that names it, so that a slip is not a surprise.
- **Through an upgrade and a restore:** what a layout opens are ordinary
  tabs and panes. A command still waiting to be typed when a session is
  moved (a matter of the first seconds) is not typed.

### Slice 3: a floating pane — done

- [x] A pane drawn over the tab's own, for a quick command without
      disturbing the splits. The pane's right-click menu: "Open a floating
      pane", "Float this pane", "Put it back". Drag its title to move it,
      its edge or corner to resize it. Its `✕` hides it, still running;
      the tab's right-click menu or a key after the prefix shows it again.
      A click outside it goes to the pane clicked, and it stays in view.
      One per tab, about 60% of the tab and centred to start with.
- [x] `astrum run --float` opens the command in it.
- [x] **What to get right.** What is drawn under it, pictures included, is
      cut where it covers; clicks and the wheel go to it where it covers;
      the cursor is its own while it has focus; the agent can read it;
      zoom works as before. Its place is remembered, restored with the
      session, and carried through `astrum upgrade`.
- [x] **Tests.** Opened, moved, resized, hidden and shown by mouse; a
      session with one stopped and restored, and moved onto a new Astrum.

How slice 3 turned out, where it differs from the plan above:

- **It is one of the tab's panes** in every way but being in no split:
  listed, read, signalled for, saved and handed over like the others. Its
  place is kept in thousandths of the tab's space, so it keeps its place
  as the terminal changes size.
- **Sized by its corner** (`◢`), not by any edge; moved by anywhere on its
  title. The key is `Ctrl+B F`: it opens one, puts it away, or brings it
  back with the keyboard in it. The tab's menu, and any pane's, show or
  hide it.
- **What is under it** is simply drawn over. A picture it covers part of
  is shown as a picture's place is when it cannot be drawn whole, since a
  terminal draws a picture over everything.
- **Closing the last pane of the splits** while one floats makes the
  floating pane the tab's own.
- **A terminal looking at a tab laid out for another** (two windows on a
  session, at different sizes) does not draw the floating pane.
- **`astrum run --float`** leaves the keyboard where it was unless
  `--focus`, and is refused if the tab in front has a floating pane.

### Slice 4: release prep, then the PR — done

- [x] An independent review of everything the wave changed, by two
      reviewers. Twelve findings, all fixed. That nothing sent from the
      command line can answer the agent held. What was found:
      - **`astrum run` with a program that could not be started never
        answered**, and the script that ran it waited for good; it now
        says the program could not be started
      - `run --float` ran in the folder of the pane in front, not the one
        it was run from
      - a folder that is not there was quietly made the home folder, and a
        layout's command (`rm -rf build`, say) run in it; such a pane now
        opens without its command, and says so, and `astrum run` from a
        folder that has gone is refused
      - saving a tab into a layout file that could not be read replaced
        the file; it is now left as it is, and a layout is not saved past
        the tabs it may have
      - a layout's command was typed after two and a half seconds whether
        or not the shell had reached its prompt, and after anything typed
        there first; a shell that says when it is at its prompt is now
        waited for much longer, and typing in the pane calls the command off
      - a layout's folders that are not given in full were taken from the
        pane in front, not from where `astrum --layout` was run
      - `--layout` with `--watch` did nothing and said nothing; they now
        cannot be given together
      - the agent did not follow the keyboard into the floating pane, or
        out of it when it was put away, until its next turn
      - zoom could be turned on with one pane in the splits and one
        floating, and then not off again
      - going to a floating pane from the overview dropped the zoom under
        it; and a view of a tab laid out for another terminal kept room
        for a floating pane it does not draw
- [x] Version 0.9.0; changelog; README and the site's pages (two new:
      Layouts, and Scripts and the command line); the screenshots, two of
      them new (a floating pane, a layout), and the site
- [x] 0.8.0 and 0.9.0 together both ways, and a 0.8.0 session moved onto
      0.9.0 with `astrum upgrade`
- [x] The pull request into `main`: PR 15, merged as `5ab2b61`, tagged
      `v0.9.0`. CI's macOS runner found one more thing on the way: where
      `git status` was too slow the first time, a shell on another machine
      showed its branch and never what had changed; it is asked again now

What release prep checked:

| Area | How |
| --- | --- |
| The suite | `scripts/test.sh` on macOS, and the same on Linux (Debian 12, ARM64) in a container, after the fixes |
| 0.8.0 to 0.9.0 | The released 0.8.0 built from its tag: a session it started, with a background job and `less` in a second tab, moved onto 0.9.0 with `astrum upgrade`. The same process, the new program; the job never stopped, `less` kept its screen and took keys, the shell kept its variables. Before the move the new commands say the session is too old for them; after it `astrum list` works, and a shell from before the move reaches its own session and pane. The older program lists the session and does not take it back unasked |
| Pictures | Every scene taken again with the release build; none shows a real user name, host or path |
| Not tried | The floating pane, layouts and the new commands by hand in a terminal app (they have been through the scripted tests and the pictures); Linux x86-64 (CI runs it) |

## Wave 10 → v0.10.0: upgrading in one command, and panes that move — released

Not planned ahead: three things the owner ran into using 0.9.0, done as
they came up on 2026-11-15 on the `wave-10` branch, and released together.

### Slice 1: `astrum upgrade` fetches the release — done

- [x] The owner ran `astrum upgrade` with 0.8.0 installed, expecting
      0.9.0, and was told the session already ran 0.8.0. The command
      moved sessions onto whatever was installed and never looked further
- [x] It now looks for a newer release first (where the address of "the
      latest release" leads says its version; `curl`, six seconds at
      most). At a terminal it asks; `--fetch` installs without asking;
      `--no-fetch` does not look; from a script it is only mentioned
- [x] The install is the install script's, built into the program
      (`include_str!`) and fed to `sh`: the same https, checksum and
      try-before-replacing as a first install. It goes where the program
      that was run really is (a link is followed), or `ASTRUM_INSTALL_DIR`
- [x] The program installed is then run in this one's place to move the
      sessions, so what they move onto is the new one and not a file that
      has been replaced under the old
- [x] Nothing built for testing asks the network: there the latest
      version is what `ASTRUM_TEST_LATEST` says

### Slice 2: panes that move — done

- [x] A pane floated out of the splits and put back went to the right of
      its neighbour whatever it had been (the owner's report). A pane
      taken out now remembers its seat: side by side or stacked, which
      half, the share, and the panes of the other half. It goes back
      beside the smallest part of the tree that still holds those panes
- [x] Panes are moved with the mouse: right-click → Move this pane… (or
      `Ctrl+B M`) holds one; a click in the middle of another changes
      their places, one in the outer quarter of another gives the held
      pane that half of its space. Frames show the pane held and where it
      would go
- [x] Click then click, not a drag: a drag in a pane selects text, or
      belongs to the program in it
- [x] The seat is kept with the session and through `astrum upgrade`
      (`Float.seat`, absent in older files)

### Slice 3: release prep, then the PR — done

- [x] An independent review of the three changes, by one reviewer. Six
      findings, all fixed; nothing found in the float fix or in how the
      download is made. What was found:
      - **end of input at the install question counted as yes** (Ctrl+D,
        or a terminal that went away, installed the release)
      - the program's own path was not followed through a link: on macOS
        the link would have been replaced by a file, and what it led to
        left old. A folder that cannot be written is now said before
        anything is asked
      - the button that put a pane down came up in the pane's program,
        as a release with no press
      - a pane that closed while it was held stayed held, and the next
        click did nothing and said nothing
      - a key still held, or repeating, let go of the pane at once
      - a session whose name begins with `-` broke the hand-over to the
        newly installed program, after the install
- [x] Version 0.10.0, the changelog, a picture of a pane being moved, and
      every picture taken again
- [x] The website built for 0.10.0

Recorded, not changed: a pane split off a neighbour while the other
floats is not one the floating pane "sat beside", so A|B, float A, split
B downwards, put A back gives A beside B over C, not A beside the pair.

What release prep checked:

| Area | How |
| --- | --- |
| The suite | `scripts/test.sh` on macOS after the fixes; CI ran it on Linux for the three changes before the review, and runs it again for this |
| The real download | A copy of this code that calls itself 0.8.99, in a throwaway folder: `astrum upgrade` from a script found 0.9.0 on GitHub and only said so; `--fetch`, run through a link, downloaded 0.9.0, verified its checksum and replaced the program where it really was, the link left a link |
| 0.9.0 to 0.10.0 | A session started by that released 0.9.0, with a split, a floating pane and a background job, moved onto 0.10.0: the same process, the job never stopped, the floating pane still floating. The release build's own lookup found nothing newer than itself |
| The question | At a terminal: yes, no, and end of input (which is no) |
| Pictures | Every scene taken again with the release build; none shows a real user name, host or path |
| After the release | The one-line install gives 0.10.0. A copy of this code that calls itself 0.8.99, with a session running: `astrum upgrade --fetch` downloaded the published 0.10.0, verified it, installed it and moved the session onto it, the same process, its background job never stopped |
| Not tried | Moving panes by hand in a terminal app (scripted tests and the picture); the install question answered yes against GitHub itself (yes was tried against a folder, the download against GitHub with `--fetch`); Linux arm64 by hand |

## Wave 11 → v0.11.0: how hard the model thinks, and calls that are tried again — released

Planned on 2026-11-16. The owner had no complaint about the agent and
asked for it to be read again as a whole: the provider clients, the turn
loop, the system prompt and the tools. The design stands, and nothing
here reworks it. Three gaps were found, and they are this wave; smaller
ideas from the same reading are under [Future](#future), on running tools
together, continuing a turn and reading a web page.

What the reading found:

- **Nothing says how hard the model should think.** No request carries
  an effort level, so each model runs at its provider's own. For Claude
  that is `high` on most models and `medium` on Opus 5.5 and Haiku 5.5;
  an OpenAI-compatible server decides for itself.
- **One refused call ends the turn.** A rate limit, an overloaded
  provider or a connection that drops fails the whole turn, however many
  steps in (`check()` in `src/agent/llm.rs` and in `bedrock.rs`).
- **Bedrock is behind the Anthropic path.** Its requests mark nothing to
  be cached, so every step of a turn pays for the whole conversation
  again, and they ask for no thinking, so none is shown on the newer
  Claude models (`request_body` in `src/agent/bedrock.rs`).

### Slice 1: how hard the model thinks — done

- [x] **Levels.** `default`, `low`, `medium`, `high`, `xhigh`, `max`.
      `default` sends nothing, which is what Astrum did before, so
      nothing changes for anyone who never touches it
- [x] **With the mouse.** A chip beside the model on the status bar
      shows the level (`◔ effort` until one is chosen); a click opens the
      levels this model takes, the present one marked. `≡ menu` has the
      same, `/effort` opens the list and `/effort high` sets it; an action
      `effort` can be given a key
- [x] **Remembered for each model.** Kept in `state.toml` by provider
      and model, since the right level differs from one model to the
      next: choosing a model brings back its level. `[models."id"]` in
      the config file takes `effort = "high"` as the level to start from.
      Sessions that save the file keep one another's levels
- [x] **What is sent** differs by provider, and so do the levels a
      model is offered: the table under this list
- [x] **A server that refuses the level.** A request with a level that
      comes back as a bad request is asked once more without it, and a
      note says this model did not take the level. Not when the refusal
      is that the conversation is too long: that is compaction's
- [x] **What a change costs.** With Claude, the request after a change
      is not read from the provider's cache; the ones after it are. The
      documentation says so. (There is a way to change the level and keep
      the cache; it is in beta and not used.)
- [x] The level is shown where the model is named (the overview of every
      agent, `/usage`). Compacting a conversation sends no level
- [x] Tests: the stand-in model sees `reasoning_effort` when a level is
      chosen, refuses `high` and is asked again without; the Anthropic
      and Bedrock request bodies are built by functions a unit test
      reads; the chip and its list end to end, with the mouse
- [x] Documentation: Providers and models, the settings reference, the
      commands, the status bar's table, the README, the config file's
      own comments

Not as planned:

- A model with no levels shows no chip, where the plan had the chip say
  so. `/effort` and the menu say it.
- No row on the settings screen. It was tried: the screen is exactly as
  tall as a 26-row terminal, and one more row cut off its last two.
- The manual page names no agent commands, so it is unchanged.
- Nothing was sent to a real provider by the agent that built it. The
  owner tried it with their own keys the same day: Anthropic took the
  levels; OpenAI refused every request, level or no level, with "Function
  tools with reasoning_effort are not supported for … in
  /v1/chat/completions. To use function tools, use /v1/responses".

Found by the owner, and fixed in this slice:

- [x] **OpenAI's own models are asked through its Responses API.** Its
      newer models think unless told not to, and take tools while
      thinking only there. A provider at `api.openai.com` is asked that
      way and every other address through chat completions, as before;
      `api = "responses"` or `"chat"` in a provider's table says which
      where the address does not
- [x] Nothing is kept at OpenAI (`store: false`): the conversation is
      sent whole, and what the model put out (its thinking, sealed, among
      it) is passed back as it came. Tools go with `strict: false`, since
      their arguments are not all required. The level goes as
      `reasoning.effort`
- [x] A summary of the thinking is asked for and shown. An account or a
      model that refuses the request for that is asked again without,
      and not asked for one again while the session runs
- [x] Tests: a stand-in that speaks Responses, end to end (a tool call,
      the thinking passed back, the refused summary); the request and
      what a stream adds up to, in unit tests
- Not tried against OpenAI itself by the agent that built it: the event
  names come from the documentation. The owner then tried it: OpenAI
  answers and uses tools, and Bedrock takes the levels too

Asked for by the owner while this was being tried:

- [x] **OpenRouter built in.** `openrouter`, at
      `https://openrouter.ai/api/v1`, with its key in `OPENROUTER_API_KEY`
      or given with `/key openrouter`. Until it has a key none of its
      models is listed (it lists them to anyone, and there are hundreds).
      A model's context length is read from its list of models. A level
      goes as `reasoning.effort`, its one form for every model it carries
- Not tried against OpenRouter itself by the agent that built it. The
  owner then tried it with their own key: it works

What is sent for a level:

| Provider | Field | Levels offered |
| --- | --- | --- |
| Anthropic | `output_config.effort` | `low` to `max`; no `xhigh` on the 4.6 models; none on models from before adaptive thinking |
| Amazon Bedrock, Claude models | `additionalModelRequestFields.output_config.effort` | as Anthropic |
| Amazon Bedrock, other models | nothing | the chip says the model has no levels |
| OpenAI itself (Responses) | `reasoning.effort` | `low`, `medium`, `high` |
| OpenRouter | `reasoning.effort` | `low`, `medium`, `high` |
| OpenAI-compatible | `reasoning_effort` | `low`, `medium`, `high` |

### Slice 2: calls that are tried again, and Bedrock brought level — done

- [x] **Trying again.** A call that fails with 429, 500, 502, 503, 504
      or 529, that cannot connect, or whose stream ends before the reply
      began, is made again: up to four times, waiting 2, 4, 8 and 16
      seconds (a little varied), or as long as the provider's
      `retry-after` says, up to a minute. The panel says what it waits
      for, counting down ("Rate limited: trying again in 8 s"), and
      stopping the turn stops the wait. Bedrock's throttling and its
      errors inside the stream count as the same, and so do Anthropic's
      (`overloaded_error`, `rate_limit_error`, `api_error`)
- [x] **A stream that drops mid-reply** is asked again once, and the
      part already shown is taken back. Nothing is run twice: a tool
      call runs only once its reply has arrived whole
- [x] **Not tried again:** a wrong key, an unknown model, a request the
      provider calls bad, a declined request. These say what they say
      today
- [x] **Bedrock caches the prompt.** A `cachePoint` after the tools,
      after the system prompt and after the newest message (three of the
      four a request may carry), for Claude models from 3.5 Haiku and
      3.7 Sonnet on. The usage Bedrock reports for the cache was already
      read and shown
- [x] **Bedrock shows its thinking.** Claude models there are asked for
      adaptive thinking with a summary, as on the Anthropic path
- [x] Tests: the stand-in model answers 429 and then answers; a stream
      cut before and after the reply began; stopping during the wait;
      the Bedrock body with its cache points

Not as planned, and found on the way:

- **A reply that simply ends** used to be taken as finished: a connection
  closed without error left half a reply standing as the whole. Each
  client now knows whether the provider said the reply was over (`[DONE]`
  or a finish reason, `message_stop`, `response.completed`, `messageStop`),
  and one that did not is a dropped connection
- **A server on this machine that cannot be reached is not waited for.**
  It is most likely not running, and half a minute of trying would only
  keep that from being said
- **What Bedrock refuses is left out.** Whether Converse takes the request
  for a summary, and what it does with a cache point on a model that keeps
  nothing, the documentation does not say. So a request refused in words
  about `display`, thinking or caching goes again without that (the
  summary first, then the thinking; or the cache points), and the model
  is not asked for it again while the session runs
- Compacting a conversation makes its one call without trying again
- Tried against Bedrock itself the same day, with the owner's word and
  their `astrum` profile:
  - Converse takes the request for a summary of the thinking
    (`thinking: {type: adaptive, display: summarized}`), on Haiku 5.5
    and Opus 4.6, with and without a level
  - a cache point on a prompt below the model's minimum is accepted and
    nothing is kept: no error
  - a model from before adaptive thinking refuses it in the words the
    fallback looks for ("adaptive thinking is not supported on this
    model"); Astrum does not ask those for it to begin with
  - a turn through Astrum on Haiku 5.5 at `high`, two commands one after
    the other: three requests, 6.8k of 10.5k input tokens read from the
    cache, the thinking passed back between the tool calls without
    complaint
  - the owner saw cached tokens on a second prompt with a model on
    Bedrock that is not Claude's, which Bedrock keeps by itself
- The first Claude 4 models (`claude-sonnet-4-2025…`) were offered effort
  levels they do not take: no longer

### Slice 3: tables in the agent's replies — done

Asked for by the owner on 2026-11-16, on seeing a comparison of five
countries shown as rows of `|` that wrapped in the middle of a cell.

- [x] **A table is drawn as one.** The panel's own Markdown reader
      (`ui/text.rs`) knows one more block: a row of cells, then a row of
      dashes, then the rows. Each column is as wide as its widest cell;
      the lines are the ones Astrum draws its borders with, the header is
      bold, and `:---:` and `---:` align a column. Bold and `code` inside
      a cell work as they do elsewhere, and a `|` inside code or after a
      backslash is not the end of a cell
- [x] **Wider than the panel:** the widest columns are narrowed and
      their cells wrapped inside the column, with a rule between rows
      once any cell takes more than a line
- [x] **No room even for that** (a column would be under eight wide):
      each row is a short list, the heading of each column and then its
      cell
- [x] **Nothing new is asked of the terminal:** text and line characters
- [x] A table still arriving is drawn as far as it has come, a last row
      cut short and all. Wide characters count two columns. Rows of `|`
      in a code block stay code, and without the row of dashes they stay
      text. `/copy` gives the reply as the model wrote it, as it did
- [x] Tests: the reader's own, and one end to end with the stand-in
      model answering in a table, in a wide panel and a narrow one
- Seen by the owner in their own terminal the same day, with a real
  model's table: drawn as meant

### Slice 4: release prep, then the PR — done

- [x] An independent review of the three slices, by one reviewer. Eight
      findings, all fixed:
  - a reply from OpenAI cut off while it was still thinking was kept as
    the provider put it out and sent back with the next request, which
    OpenAI refuses: every request after it failed. What a provider put
    out is now kept only from a reply that ended as it should
  - what one OpenAI model put out (its thinking, sealed) was sent back to
    whichever model the conversation went on with. It now goes back only
    to the same model at the same address; to another, the conversation
    goes in plain terms
  - failures that waiting cannot mend were waited for: an account out of
    credit (a 429 all the same), a model that would not load on a server
    on this machine (a 500), a name that leads nowhere, a certificate
    that is not believed
  - a reply lost after minutes of thinking and no text yet was asked for
    up to four times; thinking now counts as the reply having begun, and
    it is asked for once
  - any bad request made with a level was taken for a refusal of the
    level. Only one that names it is; the new asking is inside the same
    loop as the other tries; and a model that refused a level goes back
    to `default`, where before it was asked, refused and asked again at
    every turn
  - a `[models."provider/model"]` entry that says nothing of the level
    hid the level of the entry for the model alone
  - one level name in `state.toml` that this Astrum does not know (from a
    later version, or written by hand) lost the whole file: the model
    chosen, the walkthrough seen. It now costs that one entry
  - the request to OpenAI for the sealed thinking had no way back if a
    model refuses it; it has the same one as the summary
- [x] Each provider tried for real: Anthropic, OpenAI, OpenRouter and
      Amazon Bedrock by the owner, Bedrock's cache points and thinking
      with the owner's word. Not tried: Ollama with a level
- [x] Version 0.11.0, the changelog, a picture of the levels a model
      takes, every picture taken again
- [x] The website built for 0.11.0
- [x] Released on 2026-11-16: the pull request merged after CI passed on
      macOS and Linux (the first run of the wave on Linux), the tag
      `v0.11.0`, the release published as the latest. The one-line
      install gives 0.11.0, checksum verified. The website for 0.11.0 is
      live

Known and left:

- An OpenRouter model named `openai/gpt-5` is also matched by a
  `[models."openai/gpt-5"]` entry meant for the provider `openai` and its
  model `gpt-5`. The entry for the provider and model together
  (`[models."openrouter/openai/gpt-5"]`) is looked at first
- Whether OpenAI refuses the request for sealed thinking from a model
  that does not think was not tried: the way back is there if it does

To be found by trying, since the documentation does not say (what
Bedrock does was found in slice 2, above):

- which OpenAI-compatible servers refuse `reasoning_effort` outright.
  Ollama documents it and falls back to the model's own level for a name
  it does not know
- whether "off" belongs among the levels for OpenAI-compatible servers
  (`none` there turns thinking off on some models and not on others)

Needs the owner's word before it is done: any call made with the owner's
keys or cloud accounts, each time.

## Wave 12 → v0.12.0: a port on another machine, used from this one — released

Planned on 2026-11-16, from the owner's idea. Experimental: it may not
reach a release, depending on how it goes.

The idea: working on a server should feel as if it were this machine. A
development server started there listens on that machine's own
`localhost`; its address, clicked here, should open in the browser here,
with whatever forwarding that takes done out of sight. A command
(`/forward 3000`) is the simpler thing to build first, and the click
comes after it. A port already taken here is said, and another used.

What was looked at before anything was built:

- **A tab on another machine already has a line of its own.** Astrum's
  program there and the session here talk in frames over the user's
  `ssh`. A connection can be carried in those frames: this machine
  listens, the program there connects to its own port. No second `ssh`,
  nothing signed in to again, nothing the server's `ssh` has to allow, and
  it survives a dropped connection as the shells do. It can be tested
  whole with the stand-in for `ssh` the tests already have.
- **An `ssh` typed in an ordinary tab has nothing of the kind.** Astrum
  sees only the process. Adding a forward to a running `ssh` is switched
  off by default in current OpenSSH (the `~C` escape), sharing its
  connection is off by default too and means changing how the user's
  `ssh` runs, and a second connection has to sign in again. Put aside
  for now under [Future](#future), on forwarding a port for an ordinary `ssh`.

So this wave is for tabs on other machines.

### Slice 1: `/forward` — done

- [x] **Carried in the link.** Three messages and one kind of frame more
      (`Dial`, `Took`, `End`, `Drop`; `src/remote/ports.rs`). The number of
      the common language stays at 1: a keeper says in its greeting that
      it carries ports, and one that does not is from before
- [x] **Neither end gets ahead of the other.** Each may be 256 KB ahead
      of what the other has written to its socket, per connection, and
      the program there reads no more for its ports while 256 KB is
      waiting to go: a download slows down, and neither machine's memory
      nor the shells pay for it
- [x] **`/forward 3000`.** Opens the port here, for this machine only
      (both loopback addresses), and says the address. `/forward 3000
      8080` chooses the port here, `/forward` lists, `/forward 3000 stop`
      ends one. An address is taken in place of a number
- [x] **The port here by name.** `/forward 8888:80`, in the order
      `ssh -L` has them (asked for by the owner, with port 80 in mind).
      A port below 1024, which takes root to open here, already became
      its stand-in (8080 for 80); the reason given was that it was in
      use, and is now the true one
- [x] **A port taken here.** Found by trying it (a port can be opened
      beside one that listens on every address), then the next twenty,
      then any; 80 becomes 8080. It is said, and the status bar shows
      both numbers
- [x] **With the mouse.** `≡ menu` → Forward a port from this machine…
      in a tab on another machine; `⇄ 3000` on the status bar, where a
      click opens it, copies its address, stops it or forwards another
- [x] **Nothing listening yet** is said, and the port is open all the
      same
- [x] **A dropped connection** closes what was being carried; the port
      stays and works again once the machine is reached. The last tab on
      a machine closing ends its ports
- [x] **An older Astrum there** is said, with what to do
- [x] **A machine reached from itself.** Found by the tests, where the
      other machine is this one: a port forwarded to its own number leads
      back to itself without end. Each side now says what machine it is
      (this boot and network on Linux, the hardware on a Mac), the same
      number is never used when they are one, and no more than 256
      connections are carried for a machine at a time, so that a loop
      that got past that comes apart
- [x] Tests: the carrying both ways at once and past the limit, a port
      nothing listens on, the whole of it end to end through the stand-in
      (a megabyte and a half each way, eight connections at once, a
      dropped connection, stopping), the mouse, and the machine reached
      from itself
- [x] Tried by the owner on 2026-11-16, from a Mac to a Linux server and
      from the Linux machine back to the Mac: it worked both ways

### Slice 2: a click on an address — done

- [x] In a tab on another machine, opening a link to that machine itself
      (`http://localhost:5173`, `127.x.x.x`, `0.0.0.0`, `[::1]`, `[::]`,
      a name under `.localhost`; without a number, the scheme's own port)
      forwards the port if it is not forwarded and opens the browser at
      the address here. The path and the rest stay; the port is the one
      here; `0.0.0.0` and the like become `localhost`. Both ways of
      opening a link do it: the right-click menu and Ctrl and a click
- [x] The right-click menu says what will happen: `Open link (forwards
      port 5173)`, or `Open link (port 5174 here)` for one forwarded
      already at another number
- [x] A port that had to move is said (the link opening is seen anyway)
- [x] A link to anywhere else, and every link in a tab on this machine,
      is opened as it stands. An address with a name and password in it
      is left alone
- [x] Tests: which addresses are the machine's own and what they become,
      and the whole of it through the stand-in

### Slice 3: release prep — done


- [x] An independent review of the two slices, by one reviewer. Five
      findings, all fixed:
  - the limit on how far one end may be ahead of the other was kept by
    the sender only. A program there that did not keep to it could fill
    this machine's memory through a connection made to it. The receiving
    end now counts, and lets go of a connection that goes over
  - closing a machine's last tab left the connections carried to it
    alive, and with them the way there and the `ssh` under it
  - stopping a port closed the port and left what was using it running.
    The connections in use now end with it, at both ends
  - `/forward 3001 stop` could stop the port that was *at* 3001 here in
    place of port 3001 there. The port there is meant first
  - `8888:80` typed in the menu's box lost the 8888; `/forward ::1`
    forwarded port 1; a port already forwarded, asked for at another
    port here, did not say that it stays where it is
- [x] Found clean by the same review: who may have a port dialed there
      (only the session that said who it is, and only that machine's own
      `localhost`), the port here on loopback only, nothing the agent can
      reach, the accounting of the limit, and no panic on what comes
      over the line or is typed
- [x] Version 0.12.0 and the changelog
- [x] The documentation gone over: a picture of the address's menu, the
      `⇄` chip and the link on the mouse page, a troubleshooting entry
      (`A forwarded port does not work`), the front page
- [x] Every picture taken again, with a current model as the example
      (`claude-haiku-5-5`, asked for by the owner on 2026-11-16) and the
      list of models to match. `astrum debug-snapshot` was given
      `rclick:` for the new picture
- [x] The website built for 0.12.0
- [x] Released on 2026-11-16: the pull request merged after CI passed,
      the tag `v0.12.0`, the release published as the latest. The
      download for a Mac gives 0.12.0, checksum verified. The website
      for 0.12.0 is pushed

Put aside on 2026-11-16, by the owner: **offering a port when a server
says where it is** (the status bar offering `forward 5173` when a
program in such a tab prints an address of its own machine). Since slice
2 the address itself can be clicked, which does more; what is left is a
port wanted without a browser, and an address that has scrolled away.
Against it: every line printed would be read for addresses, logs and
help text name ports nothing listens on, and the status bar is full. To
be looked at again if use shows the need.

Known and left:

- A session that is restarted does not bring its ports back
- The agent cannot forward a port, by design for now: a port open here is
  reachable by every program and browser page on this machine
- Connections share the line with the shells, one after the other. The
  limits keep typing from waiting long behind a download; a slow line
  will still feel it
- TCP only
- `localhost` in a link is taken to be the tab's machine. A shell there
  that has gone on to a third machine, or into a container with its own
  network, prints addresses that are not: they are not reached
- Links in the agent's replies are not clickable at all, so an address
  the agent reports has to be forwarded by command
- A different port here breaks programs that insist on their own number
  (a sign-in that redirects, some hot reloading)
- Carrying a port in Astrum's own line works where the server's `ssh`
  forbids forwarding. Someone who runs the server may not expect that
- On a system that is neither Linux nor a Mac nothing says what machine
  a program is on, and only the limit of 256 stands between a machine
  reached from itself and a loop

## Wave 13 → v0.13.0: a file given to another machine, and its network used from this one — released

Planned on 2026-11-17, from two ideas of the owner's. Experimental, as
wave 12 was: either half may not reach a release, depending on how it
goes.

Where this is going: wave 12 made one thing of another machine usable
from this one, a port. The same line between the two can carry more,
and each thing it carries takes away a reason to stop and set something
up by hand. This wave takes the two the owner asked for; the others
that were found are under [Future](#future), on files, links, keys and ports.

What was looked at before anything was planned:

- **A dropped file is a paste.** A terminal that has a file dropped on
  it, or a file pasted into it, types the file's path, as a paste. Some
  write a pasted picture to a temporary file and type that path. In a
  tab on another machine the path means nothing there. Astrum sees the
  paste before the shell does, so it can send the file and paste where
  it now is.
- **How the path is written differs.** Spaces with a backslash before
  them, the whole in single quotes, or a `file://` address, depending on
  the terminal. All three have to be read.
- **A paste that is a path is not always a file to send.** `/etc/hosts`
  is on both machines and may be meant as written. And text copied from
  a page can hold a path (`~/.ssh/id_rsa`) the person pasting never
  looked at: sent without asking, that would put a private key on
  another machine. So it asks.
- **Many terminals paste nothing for a picture.** Astrum is then told
  nothing at all, and has to be asked (from the pane's menu) and read
  the clipboard itself, on the machine the terminal is on.
- **The link's connections can go anywhere the other machine can.**
  Wave 12's `Dial` names a port of the other machine itself. Naming a
  machine as well, to be found by name there, is one message more, and
  gives both `ssh -L`'s full form and a proxy (`ssh -D`'s work) with the
  limits, the reconnecting and the status bar that are there already.
- **A browser can be given a proxy without touching the system.**
  Chrome and its kin take one on the command line with a profile of
  their own, and look names up through a SOCKS5 proxy always. Nothing of
  the user's own browsing changes.
- **It has to be a new message.** An Astrum 0.12 on the other machine
  would read a `Dial` with a machine's name in it as a port of its own
  and connect to the wrong place. A message it does not know is passed
  over, and `Hello` says what the other side can do, as for ports.
- **Names are looked up by a program linked without the system's own
  library** (the Linux builds are static). It reads `/etc/resolv.conf`
  and `/etc/hosts`; names a machine knows only through a directory
  service may not be found. To be tried on the owner's gateway.

### Slice 1: a file pasted or dropped into a tab on another machine — done

- [x] **A paste that is nothing but the path of a file here** (or up to
      twenty), in a shell on another machine: read as it is written,
      with `\ `, in quotes of either kind, or as a `file://` address.
      Anything else is pasted as ever (`src/server/files.rs`)
- [x] **Asked first, at the pointer,** with the name and the size: send
      it and paste where it is there; always for this machine (kept in
      `state.toml`, taken back from `≡ menu`); or paste the text as it
      is. Putting the menu away pastes nothing. Not asked for a picture
      in a temporary folder. Asked whatever was said above 50 MB;
      nothing over 2 GB
- [x] **Sent in pieces, each a request that is answered** (64 KiB, four
      on their way at a time), not as a carried connection: a file is
      known by the SHA-256 of what is in it, so pieces may come in any
      order, nothing has to be remembered there of a file half sent, and
      one that is there already is found before anything is sent. Each
      sending has a name of its own for its pieces there, so that two
      of the same file at once, or one stopped and begun again, do not
      spoil each other (found by a test, before it was so). Three
      requests and one to give it up (`Have`, `Piece`, `Keep`, `Forget`);
      offered in `Hello`, and with an older Astrum there the path is
      pasted as it is, with a word on why (`src/remote/files.rs`)
- [x] **Checked before it is kept:** the size and the SHA-256, there.
      What did not come whole is thrown away
- [x] **Kept in `~/.cache/astrum/received/`,** which only the user can
      read, under the first of its checksum and its own name. The name
      loses what a shell would read as more than a letter, so the path
      is pasted as it stands. Cleared when not asked for in seven days
- [x] **The status bar says how far it has got** (`↑ 42% name`); a click
      stops it, and what came of it there is cleared away. A tab closed
      while a file is on its way gives it up quietly
- [x] **"Paste picture from clipboard"** in the pane's menu: written to
      a temporary file (`osascript` on a Mac, `wl-paste` or `xclip`
      elsewhere, or `ASTRUM_PICTURE_TOOL`), sent if the pane is on
      another machine, and its path pasted. On this machine too, where
      it costs nothing more
- [x] The agent cannot send a file: only a paste from a terminal does
- [x] Documented: a section of the page on other machines, the mouse
      page, the settings, the manual page, the README
- [x] Tests: the path read each way a terminal writes it; what is and is
      not sent unasked; a file in pieces out of order, kept once, private;
      what did not come whole; old files cleared. End to end against the
      stand-in for another machine: asked and sent, pasted as it is, put
      away, always and taken back, two files with one of three megabytes,
      a passing picture unasked, the clipboard's picture here and there,
      a file shown on its way, stopped, sent again, and given up with
      its tab
- [x] Tried by the owner against a real server on 2026-11-17: it worked

Not tried: reading a picture from a real clipboard on a Mac. The script
was run with no picture there, which it says as it should; with one
there it has only the tests' stand-in behind it. Nor a terminal other
than the tests' own.

Known and left:

- A folder is not sent
- Only a paste is seen. A terminal that types a dropped file's path as
  keys gives nothing to go by
- The Astrum panel's own agent is not given a file this way: the paste
  is looked at only when it goes to the shell
- Sending stops with the connection, and is not taken up again when it
  comes back: the file is pasted again. (What is there of it is not
  used either, though the way it is kept would allow it)
- A request to give a file up can come before a piece that was on its
  way: it is asked twice, and what is left after that goes with the old
  files, a day later
- On a Mac, a session started as a login service may be asked by the
  system for leave to read the Desktop or Downloads folder the first
  time a file from there is sent
- A program that can attach to the session can paste, as it can type
  (`astrum debug-snapshot`): nothing new, and such a paste is asked
  about like any other

### Slice 2: a port of any machine the other one can reach — done

- [x] **A new message, `Reach`:** a machine and a port, connected to
      from there, the name looked up there (the first four addresses it
      goes by are tried). `Reached` comes back when the connection is
      made, before a byte of it, and `Drop` with the reason when it is
      not; nothing here waits for `Reached` yet, the proxy will. Offered
      in `Hello`; with an older Astrum there it is refused in words, and
      nothing is opened
- [x] **`/forward 5432:db.internal:5432`,** `ssh -L`'s full form, and
      `db.internal:5432` alone; an address of a site is taken too. The
      menu's box takes the same. A container there is reached by its
      address. `localhost` and the machine's own addresses stay what
      they were: a port of the machine itself
- [x] **Where it leads is shown:** `⇄ db.internal:5432` on the status
      bar, in its menu, in the list and in what is said. The same number
      on the machine itself and on one beyond it are two ports
- [x] **Tried when it is forwarded,** from there: if it did not answer,
      that is said with the reason (a name not known there, refused).
      The port here is open all the same
- [x] **Whoever runs the other machine can forbid it:**
      `/etc/astrum/policy.toml` there, `forward = "any"`, `"local"` or
      `"none"`. Read by the program that makes the connections, each
      time one is asked for, so it holds from the moment it is written.
      It counts only if it is root's and nobody else can write it; one
      that is root's and cannot be read or understood allows nothing.
      Said in `Hello` as well, so that this side refuses in words before
      it opens anything; a no that comes later closes the port opened
      for it (`src/remote/policy.rs`)
- [x] `none` holds for wave 12's ports of the machine itself too
- [x] Documented: the page on other machines (the forms, and a part for
      whoever runs the machine), troubleshooting, the README
- [x] Tests: every form a word can take and what names nothing; the
      rule read, and a slip allowing nothing; a file that is not root's
      ignored. End to end: a port beyond used both ways and for more
      than a window, the list and the status bar, one that does not
      answer, the machine's own port of the same number beside it,
      stopped by name, the menu's box; the rule written while connected
      and kept from then on, each level, said in words after connecting
      anew, and no port left open for what was refused
- [x] Tried by the owner on 2026-11-17, through a real machine to one
      beyond it by its address: it worked
- [x] **The status bar says the port here first,** then where it leads
      (`2223→10.0.0.36:9393`, `3001→3000`): the way a connection goes,
      and the way `/forward` is given it. It was the other way round,
      as in 0.12.0, and the owner read the arrow, as anyone would, as
      the far port being sent to this one

Not tried: a name looked up there for real (the tests' stand-in for
another machine has this machine's network, and `127.1` stands for the
machine beyond). A name that is not known is only as the code reads.

Known and left:

- A website by another name than its own, or over `https`, may refuse a
  browser that asks for `localhost`: that is slice 3's reason
- The Linux builds look names up without the system's own library: what
  a machine knows only through a directory service may not be found
- The rule is for those who mean to keep it. It is kept by a program the
  user runs, and says so in the documentation
- A port of a machine beyond that leads back to this machine and its own
  port would go round until the limit of connections stops it, as wave
  12's did before the machine's mark; not looked for here

### Slice 3: `/proxy`, the other machine's network from this one — done

- [x] **`/proxy`** in a tab on another machine, and `≡ menu` → Use this
      machine's network from here (proxy)…: a SOCKS5 proxy on this
      machine only, at 1080 if that is free (`/proxy 1081` chooses).
      The connection for each machine asked for is made from the other
      machine, where its name is looked up (`src/server/proxy.rs`)
- [x] **The program that asked is answered when it is known:** slice
      2's `Reached` is waited for, and SOCKS5's own word given for why
      not (refused, not found, not allowed). Nothing is read from the
      program until then
- [x] **`CONNECT` on the same port,** as web proxies take it, for
      programs that know only `https_proxy`. No other request is passed
      on, whatever it asks for: `405`. That is what a page in a browser
      could send to a port on this machine; a page can neither send
      `CONNECT` nor begin with SOCKS5's first byte. Not one byte past a
      request's head is taken
- [x] **`⇄ proxy 1080` on the status bar,** and its menu: a browser
      through it, the setting for a shell, its address, closing it
- [x] **"Open Brave through build-box",** and so for each of Chrome,
      Chromium, Brave, Edge and Vivaldi that is found (asked for by the
      owner on 2026-11-17, whose Chrome is managed by an organization).
      Whether one is managed is not guessed at: it was, from the
      files such settings are kept in, and was wrong for the owner's
      Edge, managed some other way; the documentation says what a
      managed browser may do. The one chosen is kept, listed
      first, and is the one a link is opened in. Each is started with
      the proxy, with a profile of
      its own under Astrum's data folder. It opens at a page of
      Astrum's own that says which machine the window goes through.
      Started by the terminal's own `astrum`, as links are opened. `ASTRUM_BROWSER_TOOL` names another (`src/browser.rs`)
- [x] **A link in the pane** to a machine that is not the other one
      itself: Open link through build-box, in such a browser (the proxy
      is opened first if there is none). A link to the machine itself
      is a port, as in wave 12
- [x] **"Copy the setting for a shell on this machine":**
      `ALL_PROXY=socks5h://…` and `HTTPS_PROXY=http://…`
- [x] **Counted apart:** a port has 256 connections at a time, each
      port its own; a proxy 512
- [x] **The rule of slice 2 forbids it** (`forward = "local"`): said
      in words here, and to the program that asks, as SOCKS5's "not
      allowed" or `403`
- [x] Closing it ends what was going through it; it goes with the
      machine's last tab; the agent cannot open one
- [x] Documented: the page on other machines, the agent's commands, the
      mouse page, the settings, the manual page, troubleshooting, the
      README
- [x] Tests: SOCKS5 as far as connecting, by name, address and address
      with colons, and each thing refused; `CONNECT`, and every other
      request refused with nothing that lets a page read the answer;
      what a program is told; how a browser is started. End to end: by
      name through the stand-in for another machine, more than a
      window, twelve at once, nothing answering, `CONNECT`, a page's
      request, the menus, a browser started with the proxy and at a
      link, the setting copied, a link to the machine itself still a
      port, closed with a connection in use, opened from the menu; and
      the rule, while connected and after
- [x] Tried by the owner on 2026-11-18, with a browser: working well

Tried with a real Chrome (157) and a real `curl` on 2026-11-17,
without a window, through the proxy and a stand-in for another machine
on this one: a page by SOCKS5 with the name sent to the proxy, by
`CONNECT`, and an ordinary request refused. The owner's first try with
a window had Chrome open under a warning that it was unsafe: that was
`--host-resolver-rules`, given so that no name would be looked up
here, which Chrome flags. It is gone (`--dns-prefetch-disable` in its
place, which Chrome does not flag), and the window now opens at a page
that says what it is. A real Brave (157) sends names to a proxy it is started
with in the same way. Tried by the owner with `curl` through the
gateway: it worked, and then with a browser.

Known and left:

- Firefox and Safari are not started: neither takes a proxy on its
  command line. Firefox could be given a profile of its own with the
  proxy written into it; Safari goes by the system's settings, which
  Astrum leaves alone
- SOCKS4 is not spoken, nor SOCKS5 with a sign-in, nor UDP
- An ordinary `http_proxy` (a request passed on as it is) is refused on
  purpose, so a program that knows only that reaches `https` sites and
  no others
- A browser left open after the proxy is closed shows errors until it
  is opened again at the same port
- The profile kept for each machine is not cleared away

### Slice 4: release prep, then the PR — done

- [x] An independent review of the three slices, by two reviewers, one
      for files and one for ports beyond, the rule and the proxy.
      Nineteen findings, all fixed. Of sending files:
  - **a program in a pane can put text on the clipboard** (terminals
    let programs do that), and so a program on the other machine could
    name a file of the user's it wanted. With "always" said for that
    machine, the next paste there sent it without a word. What a pane
    put on the clipboard is now remembered, and a paste of it is asked
    about whatever was said before, and said to be what it is
  - **a picture in a temporary folder** was told from the words of its
    path. `/tmp/../home/…/passport.jpg` passed, and so did `x.png` in
    `/tmp` that is a link to a private key. It is now the file itself
    that has to be one, where it really is
  - **the question opened with "send" marked,** so a paste followed by
    Enter, out of habit, sent the file. The one that sends nothing is
    marked; a paste asked about in a menu since put away is not kept
  - a file with nothing in it could not be sent at all
  - the clipboard's picture was written to the folder every user of the
    machine shares, readable by them, under a name that could be
    guessed, and never cleared. It has a folder of the user's own now
  - looking for the files a paste names could hold up every tab on a
    disk that has stopped answering: it is given a third of a second
  - a sending that failed left its pieces there; a file that grew while
    it was sent was blamed on the pieces
  - "always", taken back in one session, was kept by another that was
    running, and put back by it. The state file is read each time
  - where the file is was said to be pasted when the shell was out of
    reach and it was not
  - what the other machine answers is pasted into a shell: it has to be
    the very path that was asked for, with nothing in it a terminal
    acts on
- [x] Of ports beyond, the rule and the proxy:
  - **a rule in a file that others than root could write was passed
    over** (a careless mode on it, or a file laid down by another
    account): `forward = "none"` that forbade nothing. The thought had
    been that such a file is not the administrator's word; but a rule
    can only shut, so there is nothing to gain by forging one. It is
    kept whoever the file belongs to
  - **a proxy's port was given to another machine's** once it was free:
    a browser window that says it goes through one machine, left open,
    went through the next. A machine's proxy has its port for as long
    as the session lasts
  - programs that connect to the proxy and say nothing were not counted
  - a connection given up from here before it was made was left waiting
    for; one waited for when the link went was cut off without a word
  - this side gave up waiting (45 s) before the other had finished
    trying (50 s at worst): the other now takes 30 s in all
  - a profile named `..` was the folder above the browsers'
  - a rule made looser was not heard of until the next connection: it
    is asked for anew when something is refused, and said
  - the terminal's `astrum` ran the path it was sent for a browser: it
    is sent the browser's name, and finds it itself
- [x] Found clean by the same reviews: the keeper's side of files (no
      way out of its folder, private, nothing followed), every other
      way a paste could be made to happen, the reading of pasted paths,
      what the proxy passes on (nothing a page can send), who may ask
      for a connection, the reading of what is forwarded, and how a
      browser is started with a link
- [x] Version 0.13.0 and the changelog
- [x] The documentation gone over for what the review changed
- [x] Two pictures more, the question a pasted file is asked with and
      the proxy's menu, and every picture taken again
- [x] The website built for 0.13.0
- [x] Released on 2026-11-18: the pull request merged after CI passed
      (two of the wave's own tests had typed on after Ctrl+C before
      the shell was ready, on the Linux runners: they wait now), the
      tag `v0.13.0`, the release published as the latest. The download
      for a Mac gives 0.13.0, checksum verified. The website for
      0.13.0 is pushed

Known before it starts:

- It is for tabs on other machines, as ports are. A gateway that lets no
  program of the user's run cannot be used this way. For that, Astrum
  running `ssh -D` itself and looking after it was thought of: it would
  work wherever `ssh` does and keep to what the server allows, and it
  signs in a second time. It belongs with the port forwarded for an
  ordinary `ssh` under [Future](#future)
- A proxy carried in Astrum's own line works where the server's `ssh`
  forbids forwarding. For one port of the machine itself that was a note
  in wave 12; for a network it is why slice 2 has a switch for whoever
  runs the machine
- Everything shares one line with the shells. Pages will do; a large
  download will be slower than over a connection of its own
- TCP only
- A tab on a machine behind a gateway is already one step with
  `ProxyJump` in the user's `ssh` config. To be said in the
  documentation, whatever else is done

## Wave 14 → v0.14.0: the first contributions from outside — released

Not planned: it came. On 2026-11-28 Dirk Petersen
([@dirkpetersen](https://github.com/dirkpetersen)), who runs Astrum on
servers he reaches with `ssh -A` and under WSL, sent two pull requests,
and with them a list of things he had run into. This wave is his work,
reviewed and finished here, and that list.

How a contribution is taken in, as it was done here and is to be done
again: the pull request is pointed at the wave's branch and merged there
as it is, so that its author stays the author of his commits; what the
review finds is fixed in commits of our own after it; the wave is merged
to `main` with a merge commit, never squashed, so those commits arrive
with their author; and the changelog and the release notes name him.

The rule the owner set for all of it: nothing may get worse for anyone
Astrum already works for. Each change acts only where something was
missing or did not work, and is tested for leaving the rest alone.

### Slice 1: the SSH key agent, after the connection is made again — done

[#23](https://github.com/robert-mcdermott/astrum/pull/23), by Dirk Petersen.

- [x] A session's shells are given one path for `SSH_AUTH_SOCK` that
      does not change, a link beside the session's socket, which the
      server points at the agent of the terminal that attached last, and
      at another's when that one leaves
- [x] Review. One thing changed: the link was given to every shell,
      also in a session started with no agent at all, where a shell
      startup file that starts `ssh-agent` on finding none then started
      none. A server that was given no agent variable now gives none
      either, as before 0.14
- [x] An end-to-end test of the link: it follows the newest login, is
      left alone by a terminal that only watches and by one with no
      agent, goes back when the newest leaves, stays when none is left

### Slice 2: Claude Code, given its own conversation back — done

[#24](https://github.com/robert-mcdermott/astrum/pull/24), by Dirk Petersen.

- [x] A pane where Claude Code was running is saved with that
      instance's conversation id, read from the file Claude Code keeps
      for each instance that runs, and after a restart
      `claude --resume <id>` is what **run again** types there
- [x] Review. Four things changed:
  - **it typed the command by itself, by default,** in every pane, and
    told each conversation that had been at work to go on: also one
    started with its permission checks off, also in a session a service
    manager starts with nobody there. `resume_claude` is `"ask"` unless
    set; `"auto"` is as it was sent
  - an option of Claude Code's not known here, with a word after it,
    was kept without that word. Both are left out now, and the command
    is then only offered
  - without the id, any command line starting with `claude` was taken
    for a conversation and told to go on. Only one that talks in the
    terminal is, `claude --continue` is only offered, and it is told
    nothing
  - a file left behind by an instance that ended without taking it away
    could be taken for another program's, once the process number had
    been given out again. A file last written before the process was
    started is passed over
- [x] An end-to-end test with a stand-in `claude`
- Astrum needs nothing of Claude Code, and does none of this where it
  is not installed. It does lean on a file of Claude Code's that is not
  documented: if that changes, the conversation is not found, and what
  was typed is offered as for any program

### Slice 3: smaller things asked for — done

All from Dirk Petersen's list.

- [x] `/key` on a machine with no keyring (`secret-tool: The name is not
      activatable`): the key is kept in a file only its owner can read
- [x] A key variable set after the session started is taken from the
      terminal that attaches, by a provider that has no key
- [x] `~` on the status bar for a folder in a shell reached from a pane
- [x] Links under WSL, where there is no `xdg-open`
- [x] A pane resized by key: the prefix, then Alt and an arrow. (Asked
      for as Alt+Shift with an arrow by itself. Shift is not told apart
      on an arrow here, and Alt with an arrow by itself is the shell's;
      a key of one's own can be given in `[keys]`)
- [x] Paste on a pane's menu, where the terminal's machine can have its
      clipboard read. Not over `ssh`: the clipboard is not there
- [ ] Microsoft Foundry as a provider. Waiting on a try of it as a
      provider of kind `anthropic` with its own address and key
      variable, which may be all it takes

### Slice 4: release prep, then the PR — done

- [x] Two of the suite's tests made steady: both had failed, once each,
      on the slowest runner (a click on a tab while the tab bar was
      still being named; a Ctrl+C at a prompt with nothing typed at it)
- [x] The tests' sandbox no longer passes on the developer's own key
      agent or Claude Code folder
- [x] Version 0.14.0 and the changelog
- [x] The documentation, in the README and on the website, gone over
      for all of it
- [x] Every picture taken again, and the website built for 0.14.0
- [x] Released on 2026-11-29: the pull request merged with a merge
      commit after CI passed, so both of Dirk Petersen's commits are on
      `main` under his name; the tag `v0.14.0`; the release published as
      the latest, its notes naming him. The download for a Mac gives
      0.14.0, checksum verified. The website for 0.14.0 is pushed
- Not tried before it went out, and to be heard about from those who
  use it there: links and Paste under a real WSL, `/key` on a real
  Linux with no keyring, and the resume against the real Claude Code.
  Each was tested with a stand-in

## Wave 15 → v0.15.0: getting text out, getting things back, and finding them — released

Planned on 2026-12-08, after 0.14.2. It began with a look at what other
terminals have gained this year, held against what Astrum has, and with
one thing the owner had been missing every day: text in the agent's panel
could not be selected. What was chosen from that look is here; the rest
of what it turned up is in the [Parking lot](#parking-lot), each with why
it waited.

The rule for all of it is the one from wave 14: nothing may get worse for
anyone Astrum already works for. What changes how a window looks (the list
of tabs at the side, dimmed panes) is off until it is asked for. What a
session newly holds has to come through `astrum upgrade` and a restore;
each slice says how. Developed on the `wave-15` branch.

### Slice 1: text out of the agent's panel — done

Asked for by the owner: "I can't select or copy any text in the agent
window." Until now `/copy` gave the last reply whole, and that was all.

- [x] **Drag to select** in the panel, as in a pane: what is selected is
      copied when the button comes up (where "Copy text as soon as it is
      selected" is on), a double-click takes a word and a triple-click a
      line, and dragging past the top or bottom scrolls
- [x] **What reaches the clipboard is the text, not its drawing.** A line
      the panel folded to fit is one line again, and the panel's own
      margin is left out, so a long command pastes as one line
- [x] **Right-click in the panel** for a menu: copy the selection, copy
      the reply under the pointer as the model wrote it, and, on a block
      of code or a command, copy it or type it at the prompt (typed, not
      run)
- [x] Each terminal attached has its own selection, as it has its own
      menus
- [x] Tests: a drag copies what it covers; a folded line comes back whole;
      a click still brings the keyboard to the panel; the wheel still
      scrolls it; a question's choices can still be clicked

### Slice 2: a closed tab or pane, brought back — done

- [x] **A tab or pane closed by hand is kept for a minute** before its
      shell is ended: closed with its `✕`, a middle-click, the menu or
      the key. The status bar says `closed "npm" · undo`; a click there,
      or `≡ menu` → Bring back what was closed, puts it back where it
      was, with everything in it still running
- [x] **What is not kept:** a shell that ended by itself (`exit`), the
      last tab of a session (closing it ends the session, as before), a
      tab or pane on another machine (closed at once, as before: the
      machines a session reaches are worked out from its tabs, and one
      put aside would be lost sight of when a connection is made again),
      and anything at all once the session is stopped or moved onto a new
      Astrum
- [x] `undo_close_secs` in the config file: 60 unless set, and `0` closes
      at once, as before 0.15
- [x] Tests: a closed tab comes back with its shell and what it showed; a
      closed pane goes back into its tab; after the time is up the shell
      has ended; with `0` it ends at once
- What is kept goes on running for that minute: a tab closed to stop
  what runs in it stops when the time is up, not at once. `astrum run
  --wait` hears of the close at once, as before. The key is the prefix,
  then `u`; the hint line after the prefix names it only while there is
  something to bring back, so that line is otherwise as it was

### Slice 3: what was run, and what it printed — done

- [x] **A history of commands** (it was the first of the Future list,
      and this is its design). For each command that ends at a prompt: its line, folder,
      machine, exit code, when it started and how long it ran. Kept in
      `~/.local/share/astrum/history/`, readable only by you, for
      `history_days` (90). Not its output. A line with a secret in it is
      kept with the secret taken out; a line typed with a space before
      it is not kept, as shells have it (bash now tells of that space as
      zsh and fish did, so this holds there too)
- [x] `≡ menu` → History of commands…, or the prefix then `H`, or `/ran
      words` in the agent's panel (`/history` was already the saved
      conversations, and still is): a list filtered as you type, the
      newest first, each command once. Choosing one types it at the
      prompt, and does not run it
- [x] The agent can search it (`search_history`, which only reads): "what
      did I run to deploy last time?" has an answer
- [x] Settings → Keep a history of commands (`history = false` turns it
      off and keeps what there is); `astrum history` prints it, `astrum
      history words` what has those words, and `astrum history --forget`
      deletes it
- [x] **Ask the agent about this.** Right-click a selection → Ask the
      agent about the selection; right-click a command or its output →
      Ask the agent about this command. The panel opens with the text
      attached, shown above the prompt and removable (its ✕, or Backspace
      with nothing typed), for the question to be typed under. The panel
      shows the question and what went with it in a line, not the text
      over again
- [x] **Save a command and what it printed.** Right-click it → Save this
      command and its output…: as text, or as a web page that keeps the
      colors. Secrets are taken out as they are for the model. The file
      goes to `save_dir` (the Downloads folder where there is one, else
      the home folder), and its path is copied
- [x] Tests for each, and that a history turned off writes nothing
- The settings had one row more than a window of 26 rows shows. They
  already went on with the wheel and the arrow keys in a short window;
  now the frame says so too, with `▼ more` and `▲ more` to click

### Slice 4: finding anything, and a list of tabs at the side — done

- [x] **Find anything.** `≡ menu` → Find anything… (or the prefix, then
      `P`): one list, filtered as you type, of what the keys do (with
      their keys), the tabs, the layouts, the settings, the themes and
      the saved conversations. Choosing one does it or goes there; a
      setting opens the settings at its row. Words narrow a list in any
      order now, here and in every other list that filters
- [x] **Tabs in a list at the side,** by choice: Settings → Tabs are
      shown (`tabs = "side"`). A column at the left takes the place of
      the tab bar's row: each tab with its number, its mark, its name and
      its `✕`, and under it what it is doing (what its agent is asking or
      doing, what a pane of it says, or else its folder or what runs
      there, and how many panes). The session's name is at the top and
      `+ new tab` under the last tab. `tabs_width` (24) is its width
- [x] The list folds to five columns that keep the numbers and the
      marks: a click on `«` at its top, and on `»` to open it
      (`tabs_folded`, remembered). In a window narrower than 70 columns
      the tab bar is shown as before. With many tabs each takes one row,
      and in a window too short for them all, those around the one in
      front are shown
- [x] Until it is chosen nothing changes: `tabs = "top"` is the default,
      and every window is drawn cell for cell as it was
- [x] Tests: with the list on, a click on a row goes to that tab, its `✕`
      closes it, the shell has the list's columns less and the bar's row
      more, and what is dragged across in a pane is what is copied. (With
      it off, every other test is the test that a frame is what it was)
- The agent's panel goes beside the shell by itself (`agent_panel =
  "auto"`) from 140 columns of what the list leaves, not of the window

### Slice 5: looks — done

- [x] **Panes the keyboard is not in can be dimmed.** Settings → Dim the
      panes the keyboard is not in (`dim_panes = true`). Off unless set.
      With a theme that colors what programs print, each color goes part
      of the way to the background; with the terminal's own colors the
      text is drawn faint. Pictures are left as they are
- [x] **A color for a tab.** Right-click a tab → Color…: red, yellow,
      green, blue or one of the theme's two own colors, or none. Shown as
      a bar where the space before the tab's number was (nothing else
      moves), in the list at the side too, and kept with the session
- [x] **Code in the agent's replies in color.** A block of code that
      names its language is no longer one color throughout: comments,
      strings, numbers and the common words of the language; a diff's
      lines by their sign; the names in JSON, YAML and TOML. Colors only:
      not one character moves, and a block that names no language (or
      one not known here) is drawn as it was
- A window of settings has two rows more for these (and one for the
  history): 21 rows of them now, which a window of fewer than 31 rows
  goes through with `▼ more`, the wheel or the arrow keys

### Slice 6: careful machines, and a skill for other agents — done

- [x] **A machine to be careful on.** Right-click a tab on another
      machine (or whose shell has reached one) → Be careful on this
      machine, or `careful = ["prod-*"]` in the config file (`*` stands
      for anything; a machine is known by the name it was given to `ssh`,
      with or without the user, and by the name it gives itself). Its
      tabs have their numbers in red and the status bar says CAREFUL
      while the keyboard is there (a click on it says what that means);
      and the agent there asks before every command and every change to
      a file, whatever it may do elsewhere: autopilot does not apply, nor
      the list of commands that need no asking, and "don't ask again this
      session" is not among the answers. The agent is told so too.
      Looking is still not asked about
- [x] The mark comes off where it went on: Stop being careful on…; one
      made in the config file is the file's to take off, and the menu
      says so
- [x] **A skill for other agents.** `astrum skill` prints a SKILL.md that
      teaches an agent run in a pane to use the panes around it: `astrum
      list`, `run` (beside it, floating, waited for), `capture`, `send`
      and `status`, which pane it is in (`ASTRUM_PANE`), and manners
      (type into and stop only what it opened; never the session's own
      commands). `astrum skill --install DIR` writes it as
      `DIR/astrum/SKILL.md`
- [x] Tests: on a machine marked careful a command and a file change are
      asked about on autopilot while a tab on this machine runs unasked;
      and what the skill teaches is done from inside a pane

### A read of the whole wave by a second pair of eyes, and what it found — done

- [x] **The main menu had outgrown a window of 24 rows** (two entries
      more, and its last ones were cut off where they could not be
      clicked). A menu too long for its window now shows what fits, with
      `▲ more` and `▼ more` on its frame to click; the wheel and the
      arrow keys go through it too
- [x] **Careful, more surely.** A pane that is simply running `ssh` to a
      marked machine is careful too (known from the command line, with
      no need to take the agent in); the tools of MCP servers are asked
      about there, whatever the server's own `allow` lets by elsewhere;
      and a mark is every session's: made in one it holds in the others
      at once, another session saving a choice of its own does not take
      it off, and nor does "Forget the choices made here". A pattern of
      many stars is matched in one pass
- [x] A command saved as a web page keeps its colors when what it
      printed ends in an empty line; and no secret from the command line
      gets into the file's name
- [x] What is attached to a message typed while the agent works waits as
      the question and the name of what is attached, never as the text
      sent with it; and taken back to the prompt (Backspace, or when the
      agent is stopped) it is again a question with something attached
- [x] The history of commands: letting go of the old keeps every line as
      it was written (a later Astrum may have put more in it), loses
      nothing another session adds meanwhile, and keeps to the most that
      are kept with `history_days = 0` as well; a command that ends in a
      tab closed by hand and still kept is written down
- [x] The agent's panel is resized by its edge as it is drawn: under the
      shell in a window with no room for it at the side, wherever it was
      asked for
- [ ] Left as it was: with `HISTIGNORE` set, bash reports the line before
      for a command it was told to ignore (so that one is written down a
      second time, the ignored one never)

### Slice 7: release prep, then the PR — done

- [x] Version 0.15.0 and the changelog
- [x] The documentation, in the README and on the website: the pages on
      tabs and panes, the mouse and the keys, the agent, several agents,
      scripting, settings, other machines and troubleshooting, and a new
      page, Finding things, for the list of everything and the history
      of commands
- [x] The pictures taken again, and four new ones: the tabs down the
      side, the history of commands, Find anything, and a machine to be
      careful on. The website built
- Writing the pages against the program turned up two things, put right:
  the line under a tab's name in the list at the side said "agent asks:"
  and the first line of a diff, and now says what is asked (the file, or
  the command itself) and what the agent is running; and Be careful on
  this machine was only on the menu of the tab in front, and is on any
  tab's now
- [x] Tried by the owner before it went out, the list of tabs at the
      side among the rest: each of them works
- [x] Released on 2026-12-09: the pull request merged with a merge
      commit after CI passed on a Mac and on both kinds of Linux; the
      tag `v0.15.0`; the release published as the latest. The download
      for a Mac gives 0.15.0, checksum verified. The website for 0.15.0
      is pushed, and shows it
- CI's first run failed on both kinds of Linux, on one new test: it
  typed `astrum` by its name in a pane, which found the one installed on
  the machine it was written on, and none on a machine with none. The
  test runs the Astrum being tested now, and the suite was run once more
  here with none installed

## Priorities after 0.15.0

From a review of the code and tests on 2026-12-13, read again on
2026-12-21, when its main findings were tried on the build of 0.15.0:

- A token in a command reached the model, and the saved conversation, in
  the label of "Ask the agent about this command". The text attached
  under it was filtered
- A session stopped and started again while its other machine could not
  be reached: what the pane there had shown was gone from the disk about
  a second later, and from the screen for good after one more restart
- A `session.json` cut short, and one of a later version, were each
  replaced by a new, empty session, and nothing was said
- A command that had run in a folder since deleted was offered again,
  and a click ran it in the home folder
- After a restore the panes are numbered from 1 again, and their files
  are named by number: the third tab's text went into the file that had
  held the second's
- A tab closed by hand, its conversation resumed in another and the
  close undone: two tabs writing to one conversation
- Five servers started at once for one name: in 2 tries of 120, more
  than one stayed

One more was found by reading the code and has not been tried yet: the
agent, given a file with its secrets hidden, can write the whole file
back with the note `[redacted: secret]` where the real value was.

For each possible loss of work, start with a test that shows what
happens today. What is small and can lose work or give away a secret
goes out in 0.15.1. Wave 16 begins with measuring, so that what its
changes cost can be told from what was there before.

| Priority | What to do | Release | Slice |
| --- | --- | --- | --- |
| 1 | Keep secrets out of labels and layouts, and the real ones in their files | v0.15.1 | 1 |
| 2 | Offer no command again where its folder has gone | v0.15.1 | 2 |
| 3 | Keep a save that cannot be read, and a waiting pane's text | v0.15.1 | 3 |
| 4 | Measure responsiveness before the way of saving changes | v0.16.0 | 1 |
| 5 | Keep the last good save through a failed save or restore | v0.16.0 | 2 |
| 6 | Type a command by itself only at the prompt it was meant for | v0.16.0 | 3 |
| 7 | Keep two tabs or sessions from overwriting the same conversation | v0.16.0 | 4 |
| 8 | Have just one server for each named session | v0.16.0 | 5 |
| 9 | Keep command history reliable across sessions and long uptimes | v0.16.0 | 6 |
| 10 | Search and reuse commands from the whole history | v0.17.0 | 1 |
| 11 | See what happened while you were away | v0.17.0 | 2 |
| 12 | Close a tab or pane and stop it immediately, by choice | v0.17.0 | 3 |

The [six principles](#principles) apply to all three releases. Keep the
usual shell, keys and appearance, the single binary and the choice of
model. Give each new action a place in a menu and a way to reach it by
keyboard. Keep the agent's permissions as they are and measure what the
changes cost while typing and scrolling.

## 0.15.1: keeping secrets out of saved commands, and what a restore must not lose — released

A release between waves: six small fixes, each with a test of its own.
All can be checked with the stand-ins for a model, for Claude Code and
for another machine in `tests/e2e.rs`.

### Slice 1: secrets, neither given away nor lost

- [x] **Ask the agent about this command.** The text attached to the
      question went through the secret filter, but the label took the
      first 40 columns of the command as it was typed. The whole command
      is now filtered before it is shortened for the label, which is the
      one in the panel, the message to the model and the saved
      conversation, even when the question waits behind another. The
      same goes for what Explain, Fix and Watch say they are about
- [x] **Save this tab as a layout.** A command that has a
      secret in it is left out, and the program and its folder are
      named. The folder, the split and the other panes' commands are
      kept. A replacement such as `[redacted]` never becomes part of a
      command that the layout runs. The tab is then saved under its
      folder's name: what it calls itself can be a piece of the command
- [x] The check for a layout is narrower than the one **run again** has.
      That one goes by words alone (`auth`, `pass`, `token`), which is
      right for an offer nobody asked for; a layout is saved on purpose,
      and would lose `npm run dev:auth` and `gh auth status`, which it
      keeps today. For a layout: what the filter finds, and a value given
      to a name that says secret (`PGPASSWORD=…`, `--password …`,
      `--token …`). A value that is a variable (`--token $TOKEN`) is no
      secret and stays
- [x] **A real secret is not written over with a note.** When the
      agent changes a file that has a secret in it, and the new text
      has more of the filter's notes than the file had, nothing is
      changed and the agent is told why: the value was hidden from it,
      so it is to edit around that line, or leave it to the user. This
      goes for the whole file written anew and for an edit, at every
      autonomy level (autopilot writes without showing the change
      first), and for files on another machine. A file that has such
      notes already can still be changed, and one with no secret in
      it, or a new one, is written, with a word on what the note is.
      Tried before the change: on autopilot the agent did replace a
      real `.env` with the notes, and reported success
- [x] Try a made-up secret at the start of a command and one crossing
      the cut in the label. Check the request the model receives, the
      conversation on disk and the layout saved and opened again, and
      that the ordinary commands above are still saved. Have the agent
      read a `.env` file and write it back whole, and edit another line
      of it, on autopilot and with approval: the secret must still be
      there after each
- Not covered: a command of the agent's that writes such a file itself
  (`cat > .env`). What a command will write cannot be told beforehand
- Looked at, with nothing to do: the history of commands and what is
  saved as text or as a web page are filtered already, titles and file
  names with them

### Slice 2: a folder that has gone

- [x] If a restored pane's folder has gone, open the shell at home as
      today, keep its scrollback where enabled and say which folder was
      missing and what was running there. Withhold **run again** and the
      resuming of Claude Code, as wave 9 already does for a layout's
      command
- [x] A program that went to another machine (`ssh`) says it is in a
      folder of that one's, which is not here and has not gone. So the
      folder a command was started in is saved as well, and the shell
      starts there; and a command that goes to another machine is
      offered again as before, one saved by 0.15.0 too
- [x] Try it with `resume_claude` set to each of `ask`, `auto` and
      `off`, and a restore with every folder in place, which must be as
      it was

### Slice 3: what a restore must not lose

- [x] **A save that cannot be read,** or is of a version this Astrum
      does not know. Put it aside, under a name no session can have,
      and say so and where it is, in the new session's first pane,
      where it stays to be read. Before, the new one was written over
      it. `astrum kill --forget` and `restore = "off"` clear away what
      was put aside as well
- [x] This goes out before wave 16 because wave 16 may change what is
      saved: whoever goes back from 0.16 to 0.15.1 must find their
      session kept, if not opened
- [x] **A pane whose machine has not answered yet.** Until it does, what
      is saved for the pane is the text it had, not the empty screen it
      shows while it waits. If the old shell turns out to be alive, its
      own screen is used, and if a fresh one takes its place the text is
      put back once, both as before. The text also comes through a move
      onto a new Astrum, which lost it
- [x] Try a save cut short, one of a later version, and two restarts
      with the other machine out of reach

### Slice 4: release prep, then the PR

- [x] Check an upgrade from 0.15.0 and a restore of what it saved, and
      go back to 0.15.0 with what 0.15.1 saved. Run the suite once here
      with no `astrum` installed
- [x] Run the suite on macOS and both kinds of Linux (on the PR)
- [x] Version 0.15.1, changelog, README and website, including what a
      saved layout leaves out, why a command may not be offered again,
      why the agent may be refused a change to a file with a secret in
      it and where a save that could not be read is kept
- [x] Released on 2026-12-21: the pull request merged with a merge
      commit after CI passed on a Mac and on both kinds of Linux; the
      tag `v0.15.1`; the release published as the latest. The download
      for a Mac gives 0.15.1, checksums verified. The website for 0.15.1
      is pushed, and shows it
- CI's first run failed on the Mac, on a test from 0.15.0: it typed its
  next line before the settings had closed, which a slow machine shows.
  The test now waits for that

## Wave 16 → v0.16.0: keeping a session safe across interruptions and several windows — planned

Planned for `wave-16`. A session may be running for weeks, several
windows may open it at once, and the machine may go down again while
it is coming back. The first slice measures; each of the others covers
one way that can go wrong.

### Slice 1: what a key costs while other work goes on

First, because a save is written on the server's own loop, the one that
answers keys, and slices 2 and 4 make it do more there. Without figures
from before, a pause could not be told from one that was always there.

- [ ] Extend wave 4's measurements in a release build. Report the
      median, 95th and 99th percentiles for a key to show, and how fast
      output scrolls, alongside the existing checks in CI
- [ ] Type during a save with full scrollback, a long agent conversation,
      a file transfer and a busy forwarded port. Time opening and
      filtering a full command history
- [ ] Measure idle CPU and memory with 20 to 40 panes and look for
      growth over repeated detaches and reattachments
- [ ] Establish repeatable figures before setting limits, and write them
      down here. Move work off the server loop where they show a pause

### Slice 2: keep the last good save

- [ ] **No number used twice.** A pane's file is named by its number, and
      a restored session counts from 1 again, so its first save writes
      one pane's text over another's. Count on from the highest number
      in the save instead. Every pane brought back then has a file name
      of its own, and what the old layout names stays as it was until
      the new layout is in place
- [ ] **In this order:** the panes' text, then `session.json`, then the
      files nothing names any more are removed. If any of it could not
      be written, nothing is removed. (The order is of no use without
      the numbers above: it would write over the old panes sooner.)
- [ ] Then interrupt it, and see if that is enough. A pane's file a
      little newer than the layout does no harm, being that pane's own.
      Only if the tests show something still lost: whole saves kept side
      by side, with a switch from one to the next
- [ ] If only some panes could be opened, preserve the others' saved
      work before writing the smaller session back
- [ ] Say when saving keeps failing and when it works again, without
      a notice at every attempt. Give the time of the last good save.
      Today it is said only in the server's log
- [ ] **The same care for the rest.** A conversation is put in place of
      the old one without being forced to the disk first, as a session
      is, so a power cut can leave it empty. A layout is written over
      where it lies. Bring both to what a session's files have; a layout
      that is a link (into a folder of dotfiles, say) stays one
- [ ] Read sessions saved by 0.15.x. Keep every copy private and honor
      `restore = "layout"`, `restore = "off"`, closing the last shell
      and `astrum kill --forget` across all copies
- [ ] Interrupt a save at each step, simulate a full disk, fail to start
      one of several shells and restart twice. Check each pane's own
      text, folder and position. Then measure again, against slice 1

### Slice 3: typed only at the prompt it was meant for

- [ ] Before Claude Code is resumed unasked, check that the shell is at
      an empty prompt in the intended folder: a startup file may have
      gone elsewhere. If it is not, offer it and leave the decision to
      the user. Typing or pasting first still calls it off
- [ ] In bash, zsh and fish, which say when they are at a prompt, time
      passing must never by itself send a command: a shell silent for
      that long may be asking for a password. Offer it instead. The same
      for a layout's command
- [ ] A shell that never says so keeps the wait it has. Time is all there
      is to go by there, and taking it away would end what works for
      its users today
- [ ] Try a startup file that changes folder, a shell waiting for input
      before its first prompt, a slow one, a shell without the
      integration and a normal restore, with `resume_claude` set to each
      of `ask`, `auto` and `off`

### Slice 4: one writer for a conversation

- [ ] First within a session, which is a small thing: a tab that was
      closed and can still be brought back counts as having its
      conversation open. Today only the tabs in the row are looked at
- [ ] Then across named sessions: reserve a saved conversation while it
      is open, in a way that ends by itself with the server that holds
      it. Respect that reservation when deleting or clearing out old
      conversations too
- [ ] When it is open elsewhere, say where. Offer **Go to conversation**
      (or bring back the closed tab) and **Continue in a copy**. The
      copy gets its own file and takes no approvals or running work
      with it
- [ ] Try two sessions opening the same conversation at once, a close
      followed by `/resume` in another tab and then undo, and a copy
      continued on both sides. Check that an upgrade keeps ownership
      and a crash or the end of the undo time releases it

### Slice 5: one server for a named session

- [ ] Settle which server owns the name before removing a stale socket,
      by a lock held for as long as the server lives, as the keeper on
      another machine does in `src/remote/hold.rs`.
      A second launch joins the one starting. Listing sessions must
      never remove a socket another server has just taken
- [ ] Keep ownership through `astrum upgrade`, including a move that
      fails. A login service waiting for a session started by hand
      should still take its turn when that session ends
- [ ] Start several terminals together on a stopped session, with and
      without the service. Check that all see the same server and shell,
      and that another session can start independently

### Slice 6: command history across sessions

- [ ] Coordinate appending, pruning and `astrum history --forget` across
      sessions. A command finishing during cleanup must survive exactly
      once. Cleanup already under way must never put back deleted lines
- [ ] Check `history_days` and the 50,000-command limit periodically
      in a long-running session as well as at startup. Do the cleanup
      away from the input loop. Keep the single JSONL file, its private
      permissions and fields written by a later version
- [ ] Try simultaneous writers, two cleanups and a deletion during a
      cleanup. Advance the clock with a session still running. Check
      `history_days = 0`, history turned off and commands meant to be
      left out

### Slice 7: release prep, then the PR

- [ ] Review the changes together. Try a live upgrade from 0.15.1,
      a failed upgrade and a restart from disk with local and remote
      panes, a watcher and more than one named session
- [ ] Run the suite on macOS and both kinds of Linux. Record the speed
      results beside those of slice 1, what was tried and what remains
      untried. Go back from 0.16 to 0.15.1 and see the session kept
- [ ] Version 0.16.0, changelog, README, manual and website, including
      how to recover a session and how to continue a conversation in a copy

## Wave 17 → v0.17.0: finding past work, catching up and managing panes — planned

Planned for `wave-17`. Build on the history and undo of wave 15 and the
overview of wave 7. Keep the prompt free for typing when a terminal
attaches. None of these actions needs a model.

### Slice 1: finding and reusing a command

- [ ] **History of commands…** (`Ctrl+B H` or `/ran words`). Search the
      whole retained history, including later lines of a command. Apply
      the filters before taking the newest of each command and limiting
      how many matches to show. Today only the latest 2,000 distinct
      commands reach the list
- [ ] Offer **This folder and below**, **This machine**, **Failed** and
      a date range, using the same history as `search_history`. Show
      when and where a command ran, how long it took and how it ended
- [ ] Copy just the command from the list or a completed command's menu.
      Choosing it for reuse puts it at the prompt for editing. Only the
      person at the prompt runs it. Keep the clipboard fallback where
      the shell cannot take several lines safely
- [ ] Try a match older than 2,000 other commands and one that failed
      here and later succeeded elsewhere. Check both mouse and keys,
      and measure typing with a full history as in wave 16
- Consider pinning frequently used commands only if the filters leave
  a need for it. A pin must respect expiry and `astrum history --forget`

### Slice 2: while you were away

- [ ] When the last interactive terminal leaves, keep a short list in
      memory of what finishes, fails or needs an answer. Use the pane
      and agent signals already collected, and include file transfers.
      Respect muted panes and keep no extra copy of terminal output
- [ ] On return, show a count such as **4 updates since you left** only
      when there is news. Click it or choose **While you were away**
      from the menu to open the list.
      Show the time and tab. Click a row or press Enter to go there.
      Dismiss it without losing a still-pending question
- [ ] Take the list before drawing the first view clears the pane's
      news. A `--watch` terminal neither ends the absence nor clears
      the list. Test a quiet return, a second window, repeated events,
      a pane that has since closed and an approval still waiting

### Slice 3: close and stop now

- [ ] Keep the usual close and `undo_close_secs` as they are. Where
      undo is available, offer **Close and stop now** on the tab or
      pane's menu, for instance to free a development server's port
- [ ] Offer **Stop now** alongside **Undo** for the item just closed.
      Name what will end and act only on that item, even if another
      terminal closes something else while the menu is open
- [ ] Check that the port is free, other closed panes can still be
      brought back and `astrum run --wait` gets one reply. Check the last
      tab, remote panes and `undo_close_secs = 0` still close as before

### Slice 4: panes made the same size

- [ ] Double-click a divider to give each side half the room, or choose
      the same action from the pane's menu with the mouse or keys.
      Leave other dividers, focus and the floating pane alone
- [ ] Try nested splits and a small window. Respect minimum sizes and
      keep the new proportions through an upgrade and a restore

### Slice 5: release prep, then the PR

- [ ] Check the menus and keys in narrow and wide windows, with tabs
      above and at the side. Check the ordinary close, undo, attach
      and history actions still work as they did in 0.16.0
- [ ] Run the suite on macOS and both kinds of Linux, compare the speed
      figures with wave 16 and try a live upgrade and a restore
- [ ] Version 0.17.0, changelog, README, manual, help, updated pictures
      and the website built with the new release

Use these releases in everyday work before choosing the next wave.

## Future

Ideas for after wave 17, in order of priority. When one is chosen, its
design moves with it into a slice.

- **1. Letting every key through.** For a program inside a pane that
  needs `Ctrl+B` or `Ctrl+Space` all the time, or a multiplexer run
  inside one. (Pressing the prefix twice already sends it once.) A
  key after the prefix lets every key through until it is turned off.
  While on, the status bar shows a lock chip at all times, and a click
  on it turns it off, so there is always a way out without a key.

- **2. A file brought back.** The menu of a path in a tab on another
  machine: save it to this machine, or open it here. The other direction
  of wave 13's first slice.

- **3. A turn that stops at a limit goes on.** A turn ends after 60
  steps, and a reply cut off at the output limit fails the turn with
  what was written. The step limit could be a setting
  (`agent.max_steps`), and both stops could keep what there is and offer
  a Continue button in the panel in place of typing "continue".

- **4. An Intel Mac release binary.** Releases have macOS on Apple silicon
  and Linux on x86-64 and ARM64; an Intel Mac builds from source, a known
  limitation since 0.4.0. The release workflow's macOS job could also
  build for `x86_64-apple-darwin` on the same runner (`rustup target add`,
  `cargo build --target`), published as `astrum-darwin-amd64` beside the
  others, with the install script choosing it by `uname -m`. It could be
  tested on the runner under Rosetta only. Worth doing only if someone
  with an Intel Mac would use Astrum.

- **5. Passing what needs you up to the terminal.** Since wave 7, panes
  say they need you (`src/signal.rs`); a terminal that itself understands
  the program-status sequence (`ESC ] 7501`) could be told the most urgent
  state of the whole session, to show on its own tab or window.
  - **How.** The client asks the terminal at start (`ESC ] 7501 ; ? ESC \`)
    and reads its answer, if one comes, from among the keys, as it already
    reads the answer about colors; the server then sends the state as it
    changes, to each terminal that answered.
  - **What to get right.** A terminal that does not answer must cost no
    wait at start; nothing a program says reaches the terminal unchecked
    (the texts are cleaned as they are for the list). Untried until a
    terminal at hand understands the sequence.

- **6. Tools asked for together, run together.** A model often asks for
  several files or searches in one reply; they are run one after the
  other. Those that only read (`read_file`, `find_files`,
  `search_files`) could run at the same time, their results given back
  in the order asked. Anything that asks for approval, changes a file or
  uses the shell stays in turn. Measure the time saved on real
  turns and the cost to typing in another pane before taking this on.

- **7. Reading a web page.** The agent cannot look something up unless
  an MCP server gives it the means. A read-only tool that fetches one
  address and gives back its text, clipped like any other output.
  - **What to get right.** A page is somebody else's text and may try to
    give the agent orders: it is marked as such, as command output is.
    Asked about before the first fetch from each site, by the same rules
    as commands. An address is a place a secret could leak to, so the
    secret filter reads it before it is sent.

- **8. A port forwarded for an `ssh` typed in an ordinary tab.** Wave 12
  does it for tabs on other machines. For a plain `ssh` the way would be
  a second connection made from the pane's own `ssh` command line, shown
  in a floating pane when it has to ask for a password; or an offer to
  open the machine as a tab of its own. Looked at before wave 12 and put
  aside: see there for why it is the harder case.

- **9. A link or a sign-in started on another machine opens here.**
  Looked at for wave 13. Programs there that open a browser (`gh auth
  login`, `aws sso login`, a notebook) have none to open, and the address
  they wait at afterwards is that machine's own. Shells there would be
  given a `BROWSER` that tells Astrum here; the link opens in the browser
  here, and the port it comes back to is forwarded first. Builds on wave
  12's ports. To watch for: a program there could then open any link
  here, so it is shown and asked, or limited to shells of a tab that is
  in front.

- **10. The user's keys, in shells on another machine.** Such shells
  belong to no one connection and so have no agent forwarding: `git
  push` from there needs a key there. Astrum could carry the key agent
  over the link while it is connected. By choice, a machine at a time,
  and said on the status bar: whoever is root there can use the keys for
  as long as it is on.

- **11. A port chosen from those that are listening.** "Forward a port…"
  shows what is listening there now, to click. (Not the offer made
  unasked that was put aside in wave 12: a list the user opens.)

- **12. Ports that come back.** Ports written down for a machine and
  forwarded when its tab opens, and those of a session forwarded again
  when it is restarted (left undone in wave 12).

- **13. A port here, used from there.** `ssh -R`'s work: a model server
  or a database on this machine, for a program on the other.

### Deferred

These three need a closer look at where commands can run or who can
read a pane before they are taken into a wave.

- **14. A project's own layout.** A `.astrum/layout.toml` in a project
  (layouts themselves are in wave 9). When a shell enters the folder, the
  status bar offers to open it. Before its commands run the first time, a
  card shows the file and asks: run once, always for this file, or never.
  Trust is kept by the file's path and a SHA-256 of its contents, so any
  change asks again. A file not owned by you, writable by others, or
  larger than 64 KiB is refused. Left out of wave 9 on purpose: it runs
  commands that came with a repository, and its rules want a review of
  their own.

- **15. Typing into several panes at once.** The same command on several
  machines, or in several panes of one tab. A shell may be at a prompt
  while another is asking for a password or running a program. Even a
  pane that was ready when chosen can have changed since.
  - Start, if wanted, with one command shown for review alongside the
    panes and machines chosen to receive it. Check each prompt again
    before inserting the line for editing. Keep the agent panel out of
    it and honor machines marked careful.
  - Leave continuous broadcasting for a separate decision. The original
    idea was to select panes from a menu or with Ctrl+click, give each
    a warning border and show a count and a stop button at all times.

- **16. A running session as an MCP server.** What `astrum list` and
  `astrum capture` give (wave 9), read-only, for agents outside Astrum.
  Even a read-only connection would share what is on screen. Decide
  first which panes a user can share and how to end that access.

## Parking lot

Ideas looked at and put aside, so that they are not forgotten. Each says
what it would give, and why it waited.

- **Agent tasks that run by themselves** (looked at for wave 6). Work
  handed to the agent that it does in a shell of its own while nobody is
  watching: started and left, or on a schedule (every morning, every
  quarter of an hour during a deploy), which the session server could do
  since it keeps running with no terminal attached. What it would add to
  what Astrum has: only work done while you are away. Working in another
  tab while one agent is busy is already possible, `watch` follows a long
  command, and the overview of wave 6 shows every agent at once. What it
  would cost: an agent acting unattended needs permissions set beforehand
  and a limit on what it may spend, and is a larger risk than one you
  watch. The owner prefers to see the agent at work in the terminal.
- **Agents that share out a job** (looked at for wave 6). One agent
  splitting a task between agents in several tabs and gathering what they
  find. Much larger than the overview, and riskier; nothing asked for it
  yet.
- **Native Windows** (looked at after 0.6.0). A Windows build, so that
  Astrum runs in Windows Terminal with PowerShell, not only inside WSL2.
  Much of it would carry over: the pseudo-terminals, the drawing, the
  terminal emulator, the agent's providers and the MCP client already
  work on Windows. What would not: the session server is reached over
  Unix sockets (named pipes there), it detaches and stops programs with
  Unix calls (setsid, signals, process groups), a pane's directory and
  foreground program are read from `/proc` or the macOS process table,
  the shell integration knows only bash, zsh and fish (PowerShell would
  need its own), the agent's command rules assume POSIX commands, and the
  keychain, the login service and the installer are each made for macOS
  and Linux (Credential Manager, Task Scheduler and a PowerShell installer
  there). A wave of its own. Until then WSL2 is the way on Windows; the
  install page says so, and it has not been tried yet.
- **Typing shown before the far side echoes it** (looked at after 0.6.0).
  On a slow link to another machine, each key appears only when the shell
  there has echoed it back; drawing it at once, as a guess, would make
  typing feel local. The guesses could be checked against the copy of the
  screen this machine already keeps for a remote pane, and taken back
  when the far side draws something else. Shell integration would keep it
  to typing at the prompt, never while a command runs (a password asked
  for, a full-screen program). The rules it would need: only plain
  characters, backspace and left and right; after Enter or any wrong
  guess, nothing shown until the far side has confirmed a key; guesses
  only drawn, never in the screen the agent reads, the scrollback, find,
  copying or what is restored; none while the connection is down (what is
  typed then is thrown away); each client's guesses its own; none for
  what the agent types; and guesses not yet confirmed drawn so that they
  can be told apart. Why it waited: it helps only on links slow enough to
  feel, and without those rules it could show a password or text the far
  side never got.
- **A key agent for a session started without one** (looked at for
  wave 14). A session started where there is no SSH key agent (a login
  service at boot) gives its shells no `SSH_AUTH_SOCK`, so a terminal
  that attaches later with an agent cannot lend it to them. Tabs opened
  after such a terminal has attached could be given the session's link,
  by setting the variable for each shell as it is started. Why it
  waited: giving it to every shell from the start, which is what would
  also reach the tabs restored at boot, stops shell startup files that
  start `ssh-agent` on finding none; and nobody has asked for the half
  that is safe.
- **Paste on a pane's menu over `ssh`** (looked at for wave 14). The
  menu's Paste reads the clipboard of the machine the terminal's
  `astrum` runs on, and over `ssh` that is not the machine in front of
  the user. A terminal can be asked for its clipboard (OSC 52, as a
  question), which would work from anywhere. Why it waited: most
  terminals refuse the question or ask the user each time, since a
  program reading the clipboard unasked is how passwords leak; and the
  terminal's own paste already works there.
- **Saying so when a link could not be opened** (noticed in wave 14).
  When no program opens a link, nothing is said. The terminal's
  `astrum` could tell the session, which could say what to set. Small;
  nobody has been caught by it since links under WSL were seen to.
- **From the look at other terminals before wave 15** (2026-12-08). What
  that look turned up and wave 15 did not take. None was turned down;
  each waits for the wave before it to be lived with, or for someone to
  ask.
  - **Filter one command's output.** Show only the lines that match
    some text. Wave 17 takes copying and reusing the command and showing
    when it ran and for how long. Filtering what it printed can wait
    until the changes to the menu have been tried.
  - **The command that printed what is on screen, kept in view.** While
    a long output is scrolled through, its command line stays on the
    pane's top row; a click goes to where it starts. Waited: it draws
    over a row of the pane, which wants a setting and a careful look at
    full-screen programs.
  - **Taking back what the agent changed.** An `undo` beside each file
    the agent has written in a conversation, which puts back what was
    there (Astrum has the old text: it showed it as a diff). Not for
    commands. To get right: a file changed again since, by the user or a
    program, is not overwritten unasked.
  - **A tab on a new branch.** From the git chip: a new tab in a new
    worktree of the repository, on a branch of its own, so that two
    agents do not work in the same files; closing the tab offers to
    remove a worktree with nothing uncommitted in it. Waited: it creates
    and removes folders beside a repository, and wants its rules written
    first.
  - **Comments on a change, sent to the agent.** In the changes the git
    chip shows: a click on a hunk to say something about it or to put it
    back as it was; what was said goes to the tab's agent together, or
    is typed into an agent running as a program in another pane. The
    largest of these: a view of its own.
  - **A list of steps in the panel.** For a long piece of work the agent
    keeps a short list of what it means to do, shown in the panel with
    what is done ticked. Waited: it is a tool the model has to use well,
    and wants trying with small models first.
  - **A program that says how to start it again.** Some programs can
    tell the terminal the command that brings them back as they were
    (a sequence of their own, signed for the pane). Honoring it would
    make **run again** right for any of them, as it is for Claude Code
    since 0.14. Waited: no program at hand sends it yet.
  - **Choosing what the status bar shows.** It is crowded while an agent
    works in a narrow window. A row in the settings for each thing on
    it. Waited: what gives way first is already chosen with care, and a
    setting for each chip is a lot of settings.
  - **"Tell me when…"** On a pane's menu: tell me when this pane prints
    some text, or has printed nothing for a while; and, if wanted, what
    the agent is to do then. `watch` grown from one command to a pane.
  - **Naming a file or a pane to the agent, and showing it a picture.**
    `@` in the panel offers the files of the folder and the panes of
    the tab; a picture pasted or dropped there goes to a model that can
    see. The other half of wave 15's "ask the agent about this". Waited:
    pictures are sent differently to each kind of provider, and saved
    conversations would have to hold them.
