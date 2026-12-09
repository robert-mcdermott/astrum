//! A skill for other agents: what a coding agent that runs in a pane of
//! Astrum needs to know to use the panes around it. `astrum skill` prints
//! it, and `astrum skill --install DIR` writes it as `DIR/astrum/SKILL.md`,
//! where an agent that reads skills from `DIR` finds it.
//!
//! (Astrum's own agent has no use for it: it works in the terminal
//! directly. This is for whatever else is started in a shell here.)

use std::path::{Path, PathBuf};

pub const SKILL: &str = r#"---
name: astrum
description: Use when you are running inside Astrum, a terminal multiplexer (the environment has ASTRUM=1), and want something to run beside your own work or to see what another pane shows: a dev server, a test watcher, a long build, a second shell, a log. Covers opening panes, reading what they show, typing into them, and telling the person at the terminal how you are doing, all with the `astrum` command.
---

# Working in Astrum

You are in a pane of Astrum when `$ASTRUM` is `1`. Then:

- `$ASTRUM_PANE` is the id of the pane you run in, and `$ASTRUM_SESSION` the name of the session.
- The person you work for sees every pane. What you open appears on their screen, so open what is useful to watch and say what it is for.
- Every command below acts on the session you are in. None of them asks a question; each prints its result, or one line saying why not, and exits non-zero when it could not be done.

If `$ASTRUM` is not set you are not in Astrum: do not use these commands.

## See what is there

```sh
astrum list           # tabs and panes: id, folder, what runs there, which has the keyboard (*)
astrum list --json    # the same, to read by program
```

## Run something beside you

```sh
astrum run --split right -- npm run dev      # a pane to the right of yours; prints its id
astrum run --split down -- cargo watch -x test
astrum run --float -- htop                   # a pane floating over the tab
astrum run -- make docs                      # a tab of its own (the default)
```

- The id printed is how you refer to the pane afterwards: keep it.
- The command is run as given, not through a shell. For a pipeline or `&&`, give a shell: `astrum run --split down -- sh -c 'make && ./run-tests'`.
- A pane goes away when its command ends. `--keep` leaves it up until Enter is pressed, so that what it printed can be read.
- `--wait` does not return until the command has ended, and exits with its exit code:

```sh
astrum run --split down --wait --keep -- cargo test    # run, wait, know how it went
```

- Leave `--focus` out unless you were asked to move the keyboard: the person may be typing.

## Read what a pane shows

```sh
astrum capture --pane 12             # what is on its screen now
astrum capture --pane 12 --history   # everything it has kept
```

Read a pane before you decide what it is doing; a server that has printed "listening on" is ready, one that printed a stack trace is not.

## Type into a pane

```sh
astrum send --pane 12 --enter "rs"       # text, then Enter
astrum send --pane 12 $'\x03'            # Ctrl+C, to stop what runs there
astrum send --pane 12 q                  # a key a program is waiting for
```

What is sent goes to the program in that pane, exactly as typed.

## Say how you are doing

The tab's marker and the list of what needs attention show this to the person, who may be looking at another tab:

```sh
astrum status working "running the migration" --progress 40
astrum status blocked "Drop the old table?" --kind question    # you need them (also: permission, auth)
astrum status done "migrated 3 tables"
astrum status error "the migration failed at step 2"
astrum status clear
```

Say `blocked` when you are waiting for the person, and `done` or `error` when a long piece of work ends. Do not say `working` for something that takes a few seconds.

## Manners

- Type into, and stop, only the panes you opened yourself. The person's own panes are theirs: read them with `capture` if it helps, and leave them alone otherwise, unless you are asked.
- Stop what you started when you no longer need it (`send` it Ctrl+C or its quit key); do not leave servers running behind you without saying so.
- Prefer a split beside your own pane to a new tab, and one pane to many.
- Never run `astrum kill`, `astrum upgrade`, `astrum service` or `astrum reload`: the session is the person's.
- Astrum has an agent of its own in a panel. Nothing you send reaches it, and its questions are answered by the person, not by you.
"#;

/// Write the skill as `dir/astrum/SKILL.md`, and say where it is.
pub fn install(dir: &Path) -> std::io::Result<PathBuf> {
    let folder = dir.join("astrum");
    std::fs::create_dir_all(&folder)?;
    let file = folder.join("SKILL.md");
    std::fs::write(&file, SKILL)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::SKILL;

    #[test]
    fn the_skill_names_only_commands_and_options_there_are() {
        // What it starts with, as skills are found by.
        assert!(SKILL.starts_with("---\nname: astrum\ndescription: "));
        // Each `astrum` command in it is one of those it is about.
        for line in SKILL.lines().filter(|l| l.starts_with("astrum ")) {
            let word = line.split_whitespace().nth(1).unwrap_or("");
            assert!(["list", "run", "capture", "send", "status"].contains(&word), "{line}");
        }
    }
}
