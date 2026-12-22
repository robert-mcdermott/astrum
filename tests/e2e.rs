//! End-to-end tests: run the real `astrum` binary on a pseudo-terminal, type
//! at it the way a terminal app would (raw key bytes, SGR mouse reports,
//! window resizes), and check what ends up on screen.
//!
//! Every test gets its own HOME, config directory and runtime directory, so
//! nothing touches the developer's sessions or settings. The shell is bash
//! with an empty HOME, which gives a predictable prompt everywhere.

use alacritty_terminal::event::VoidListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config as TermConfig, Term};
use alacritty_terminal::vte::ansi::Processor;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_astrum");
static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct Dims(usize, usize);

impl Dimensions for Dims {
    fn total_lines(&self) -> usize {
        self.1
    }
    fn screen_lines(&self) -> usize {
        self.1
    }
    fn columns(&self) -> usize {
        self.0
    }
}

/// An isolated place for one test's sessions and settings.
struct Sandbox {
    root: PathBuf,
    runtime: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let tag = format!("{}-{n}", std::process::id());
        let root = std::env::temp_dir().join(format!("astrum-e2e-{tag}"));
        // Socket paths are short-limited, so the runtime dir lives in /tmp.
        let runtime = PathBuf::from(format!("/tmp/astrum-e2e-{tag}"));
        std::fs::create_dir_all(root.join("home")).unwrap();
        std::fs::create_dir_all(root.join("cfg")).unwrap();
        // A fixed prompt, whatever the machine's own bash setup looks like.
        std::fs::write(root.join("home").join(".bash_profile"), "PS1='ready$ '\n").unwrap();
        // Not a first run: the walkthrough is for the test that asks for it.
        std::fs::write(root.join("cfg").join("state.toml"), "welcomed = true\n").unwrap();
        Sandbox { root, runtime }
    }

    fn env(&self) -> Vec<(&'static str, String)> {
        vec![
            ("HOME", self.root.join("home").to_string_lossy().into_owned()),
            ("ASTRUM_CONFIG_DIR", self.root.join("cfg").to_string_lossy().into_owned()),
            ("ASTRUM_RUNTIME_DIR", self.runtime.to_string_lossy().into_owned()),
            // Stored keys go to a file here, never to the developer's real keychain.
            ("ASTRUM_KEYCHAIN_FILE", self.root.join("keychain.json").to_string_lossy().into_owned()),
            // What a test copies stays off the developer's real clipboard,
            // and a link a test follows does not open their browser.
            ("ASTRUM_CLIPBOARD_TOOL", "none".to_string()),
            ("ASTRUM_OPEN_TOOL", "none".to_string()),
            // Nor is a picture read from their clipboard.
            ("ASTRUM_PICTURE_TOOL", "none".to_string()),
            // Nor is a browser of theirs started.
            ("ASTRUM_BROWSER_TOOL", "none".to_string()),
            // And nothing a test does reaches the real service manager.
            ("ASTRUM_SERVICE_MANAGER", "none".to_string()),
            ("SHELL", "/bin/bash".to_string()),
            ("BASH_SILENCE_DEPRECATION_WARNING", "1".to_string()),
            ("TERM", "xterm-256color".to_string()),
        ]
    }

    fn write_config(&self, text: &str) {
        std::fs::write(self.root.join("cfg").join("config.toml"), text).unwrap();
    }

    /// Run a non-interactive astrum subcommand and return its output.
    fn run(&self, args: &[&str]) -> String {
        self.run_with(args, &[])
    }

    /// The same, with extra environment, as if run from a shell that has it.
    fn run_with(&self, args: &[&str], extra: &[(&str, &str)]) -> String {
        let mut cmd = Command::new(BIN);
        cmd.args(args).env_remove("ASTRUM").env_remove("XDG_CONFIG_HOME").env_remove("XDG_DATA_HOME");
        // (Nor is the developer's key agent a session's here, or their Claude Code looked at.)
        cmd.env_remove("SSH_AUTH_SOCK").env_remove("CLAUDE_CONFIG_DIR");
        for (k, v) in self.env() {
            cmd.env(k, v);
        }
        // (Last, so that a test can set what is cleared above. The sandbox's
        // own settings are not for overriding: they keep tests off the real machine.)
        for (k, v) in extra.iter().copied().filter(|(k, _)| !["HOME", "ASTRUM_SERVICE_MANAGER", "ASTRUM_RUNTIME_DIR", "ASTRUM_CONFIG_DIR"].contains(k)) {
            cmd.env(k, v);
        }
        let out = cmd.output().unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
    }

    fn attach(&self, session: &str, cols: u16, rows: u16) -> Client {
        self.attach_env(session, cols, rows, &[])
    }

    /// Attach with extra environment for the client, e.g. what a particular
    /// terminal app would set.
    fn attach_env(&self, session: &str, cols: u16, rows: u16, extra: &[(&str, &str)]) -> Client {
        // Cells of 10 by 20 pixels, as far as anything that asks is told.
        let pair = native_pty_system().openpty(PtySize { rows, cols, pixel_width: cols * CELL_PX.0, pixel_height: rows * CELL_PX.1 }).unwrap();
        let mut cmd = CommandBuilder::new(BIN);
        cmd.arg("-s");
        cmd.arg(session);
        // (TEST_WATCH: a terminal that only watches.)
        if extra.iter().any(|(k, _)| *k == "TEST_WATCH") {
            cmd.arg("--watch");
        }
        // (TEST_LAYOUT: a layout to open with it.)
        if let Some((_, name)) = extra.iter().find(|(k, _)| *k == "TEST_LAYOUT") {
            cmd.arg("--layout");
            cmd.arg(name);
        }
        // Start from a plain 256-color terminal, whatever runs the tests.
        for var in ["ASTRUM", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "ZDOTDIR", "PROMPT_COMMAND", "COLORTERM", "TERM_PROGRAM", "LC_TERMINAL", "ASTRUM_IMAGES", "SSH_AUTH_SOCK", "CLAUDE_CONFIG_DIR"] {
            cmd.env_remove(var);
        }
        for (k, v) in self.env() {
            cmd.env(k, v);
        }
        for (k, v) in extra {
            cmd.env(k, v);
        }
        cmd.cwd(self.root.join("home"));
        let child = pair.slave.spawn_command(cmd).unwrap();
        drop(pair.slave);

        let screen = Arc::new(Mutex::new(Screen {
            term: Term::new(TermConfig::default(), &Dims(cols as usize, rows as usize), VoidListener),
            parser: Processor::new(),
            raw: Vec::new(),
        }));
        let writer = Arc::new(Mutex::new(pair.master.take_writer().unwrap()));
        let mut reader = pair.master.try_clone_reader().unwrap();
        let (shared, answer) = (screen.clone(), writer.clone());
        // The background this "terminal" says it has: pale, unless the test
        // asks for another with TEST_TERMINAL_BG.
        let background = extra.iter().find(|(k, _)| *k == "TEST_TERMINAL_BG").map_or("fafa/f0f0/e6e6", |(_, v)| *v).to_string();
        // What this "terminal" says of pictures when it is asked: with
        // TEST_TERMINAL_SHOWS naming `kitty`, it answers a question put in
        // kitty's graphics; naming `sixel`, it lists that among what it is.
        let shows = extra.iter().find(|(k, _)| *k == "TEST_TERMINAL_SHOWS").map_or("", |(_, v)| *v).to_string();
        std::thread::spawn(move || {
            let mut buf = [0u8; 16384];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let chunk = &buf[..n];
                // Answer the device-attributes query like a terminal would,
                // so the client's capability probe returns immediately.
                // (And say what colors this "terminal" has: dark text on a pale background.)
                if chunk.windows(6).any(|w| w == b"\x1b]10;?") {
                    let _ = answer.lock().unwrap().write_all(b"\x1b]10;rgb:1010/2020/3030\x07");
                }
                if chunk.windows(6).any(|w| w == b"\x1b]11;?") {
                    let _ = answer.lock().unwrap().write_all(format!("\x1b]11;rgb:{background}\x07").as_bytes());
                }
                if shows.contains("kitty") && chunk.windows(8).any(|w| w == b"\x1b_Gi=31,") {
                    let _ = answer.lock().unwrap().write_all(b"\x1b_Gi=31;OK\x1b\\");
                }
                if chunk.windows(3).any(|w| w == b"\x1b[c") {
                    let kind: &[u8] = if shows.contains("sixel") { b"\x1b[?62;4;22c" } else { b"\x1b[?62;c" };
                    let _ = answer.lock().unwrap().write_all(kind);
                }
                let mut s = shared.lock().unwrap();
                let s = &mut *s;
                s.raw.extend_from_slice(chunk);
                s.parser.advance(&mut s.term, chunk);
            }
        });
        Client { master: pair.master, writer, child, screen }
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = self.run(&["kill", "--all"]);
        let _ = std::fs::remove_dir_all(&self.root);
        let _ = std::fs::remove_dir_all(&self.runtime);
    }
}

struct Screen {
    term: Term<VoidListener>,
    parser: Processor,
    raw: Vec<u8>,
}

struct Client {
    master: Box<dyn MasterPty + Send>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    child: Box<dyn Child + Send + Sync>,
    screen: Arc<Mutex<Screen>>,
}

impl Client {
    fn send(&self, bytes: &[u8]) {
        let mut w = self.writer.lock().unwrap();
        w.write_all(bytes).unwrap();
        w.flush().unwrap();
    }

    fn lines(&self) -> Vec<String> {
        let s = self.screen.lock().unwrap();
        let (cols, rows) = (s.term.columns(), s.term.screen_lines());
        let mut grid = vec![vec![' '; cols]; rows];
        for cell in s.term.grid().display_iter() {
            let (r, c) = (cell.point.line.0, cell.point.column.0);
            if r >= 0 && (r as usize) < rows && c < cols && !cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                grid[r as usize][c] = if cell.c == '\0' { ' ' } else { cell.c };
            }
        }
        grid.into_iter().map(|row| row.into_iter().collect::<String>().trim_end().to_string()).collect()
    }

    /// How the cell at a place is drawn: its text color, and what else
    /// it has (bold, faint and so on).
    fn look(&self, col: usize, row: usize) -> (String, Flags) {
        use alacritty_terminal::index::{Column, Line};
        let s = self.screen.lock().unwrap();
        let cell = &s.term.grid()[Line(row as i32)][Column(col)];
        (format!("{:?}", cell.fg), cell.flags)
    }

    fn text(&self) -> String {
        self.lines().join("\n")
    }

    /// Everything the client has written, including after it left the
    /// alternate screen (its goodbye line).
    fn raw(&self) -> String {
        String::from_utf8_lossy(&self.screen.lock().unwrap().raw).into_owned()
    }

    #[track_caller]
    fn wait_until(&self, what: &str, mut ok: impl FnMut(&Client) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if ok(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        panic!("timed out waiting for {what}.\n--- screen ---\n{}\n--------------", self.text());
    }

    #[track_caller]
    fn wait_for(&self, needle: &str) {
        self.wait_until(&format!("`{needle}` on screen"), |c| c.text().contains(needle));
    }

    /// Click the left button on a cell (zero-based), as an SGR mouse report.
    fn click(&self, col: usize, row: usize) {
        self.send(format!("\x1b[<0;{};{}M\x1b[<0;{};{}m", col + 1, row + 1, col + 1, row + 1).as_bytes());
    }

    /// Click the right button on a cell.
    /// Move the pointer to a cell, no button held.
    fn hover(&self, col: usize, row: usize) {
        self.send(format!("\x1b[<35;{};{}M", col + 1, row + 1).as_bytes());
    }

    fn ctrl_click(&self, col: usize, row: usize) {
        self.send(format!("\x1b[<16;{};{}M", col + 1, row + 1).as_bytes());
        self.send(format!("\x1b[<16;{};{}m", col + 1, row + 1).as_bytes());
    }

    fn right_click(&self, col: usize, row: usize) {
        self.send(format!("\x1b[<2;{};{}M\x1b[<2;{};{}m", col + 1, row + 1, col + 1, row + 1).as_bytes());
    }

    /// Where `needle` first appears on screen: zero-based column and row.
    fn position_of(&self, needle: &str) -> Option<(usize, usize)> {
        self.lines().iter().enumerate().find_map(|(row, line)| line.find(needle).map(|byte| (line[..byte].chars().count(), row)))
    }

    /// Press the left button on one cell, move to another, and let go.
    fn drag(&self, from: (usize, usize), to: (usize, usize)) {
        self.send(format!("\x1b[<0;{};{}M", from.0 + 1, from.1 + 1).as_bytes());
        self.send(format!("\x1b[<32;{};{}M", to.0 + 1, to.1 + 1).as_bytes());
        self.send(format!("\x1b[<0;{};{}m", to.0 + 1, to.1 + 1).as_bytes());
    }

    /// The rightmost zero-based column at which `needle` appears on screen, on whichever row.
    fn column_of(&self, needle: &str) -> Option<usize> {
        self.lines().iter().filter_map(|line| line.rfind(needle).map(|byte| line[..byte].chars().count())).max()
    }

    /// The leftmost such column.
    fn first_column_of(&self, needle: &str) -> Option<usize> {
        self.lines().iter().filter_map(|line| line.find(needle).map(|byte| line[..byte].chars().count())).min()
    }

    /// Zero-based column of the first occurrence of `needle` on a row.
    fn find_on_row(&self, row: usize, needle: &str) -> Option<usize> {
        let line = self.lines().get(row)?.clone();
        line.find(needle).map(|byte| line[..byte].chars().count())
    }

    fn resize(&self, cols: u16, rows: u16) {
        self.screen.lock().unwrap().term.resize(Dims(cols as usize, rows as usize));
        self.master.resize(PtySize { rows, cols, pixel_width: cols * CELL_PX.0, pixel_height: rows * CELL_PX.1 }).unwrap();
    }

    /// Type `exit` at each shell until the session has ended and this
    /// client with it. Each one goes to whichever shell has the keyboard,
    /// and one typed while a shell is still on its way out is lost with it:
    /// so they are sent until there is nothing left, however long this
    /// machine takes over each.
    #[track_caller]
    fn close_every_shell(&mut self) {
        for _ in 0..40 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                break;
            }
            let _ = self.writer.lock().unwrap().write_all(b"exit\r");
            std::thread::sleep(Duration::from_millis(400));
        }
        self.wait_exit();
    }

    #[track_caller]
    fn wait_exit(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = self.child.try_wait() {
                // Let the reader thread drain the goodbye line.
                std::thread::sleep(Duration::from_millis(150));
                return;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        panic!("the client did not exit.\n--- screen ---\n{}", self.text());
    }
}

/// The size of a cell of the test terminal, in pixels.
const CELL_PX: (u16, u16) = (10, 20);

const CTRL_B: &[u8] = b"\x02";
const CTRL_SPACE: &[u8] = b"\x00";

#[test]
fn shell_tabs_mouse_and_detach() {
    let sb = Sandbox::new();
    let mut c = sb.attach("main", 90, 24);
    c.wait_for("ready$");
    // (Not a marker that could turn up in the scratch directory's name,
    // `astrum-e2e-<pid>-<n>`, which the status bar shows.)
    c.send(b"echo first-tab-$((20+22))\r");
    c.wait_for("first-tab-42");
    assert!(c.lines()[0].contains(" 1 "), "tab bar on the first row: {:?}", c.lines()[0]);
    assert!(c.lines()[23].contains("SHELL"), "status bar on the last row: {:?}", c.lines()[23]);

    // Prefix + c opens a second tab with a fresh shell.
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"c");
    c.wait_until("a second tab", |c| c.lines()[0].contains(" 2 "));
    c.wait_until("the new tab's empty screen", |c| !c.text().contains("first-tab-42"));
    c.wait_for("ready$");

    // Clicking the "+" opens a third; clicking tab 1 goes back to the first.
    let plus = c.find_on_row(0, " + ").expect("a + button") + 1;
    c.click(plus, 0);
    c.wait_until("a third tab", |c| c.lines()[0].contains(" 3 "));
    let tab1 = c.find_on_row(0, " 1 ").expect("tab 1") + 1;
    c.click(tab1, 0);
    c.wait_for("first-tab-42");

    // Prefix + d detaches: the client exits, the session stays.
    c.send(CTRL_B);
    c.send(b"d");
    c.wait_exit();
    assert!(c.raw().contains("detached"), "goodbye line: {:?}", c.raw().chars().rev().take(120).collect::<String>());
    let listing = sb.run(&["ls"]);
    assert!(listing.contains("main") && listing.contains("3 tabs") && listing.contains("detached"), "{listing}");

    // Reattach: same tabs, same screen contents.
    let mut c = sb.attach("main", 90, 24);
    c.wait_for("first-tab-42");
    assert!(c.lines()[0].contains(" 3 "));

    // Closing every shell ends the session.
    c.close_every_shell();
    assert!(c.raw().contains("session ended"));
    assert!(sb.run(&["ls"]).contains("No sessions"));
}

/// Is a process with this number still there?
fn alive(pid: &str) -> bool {
    std::process::Command::new("ps").args(["-p", pid.trim()]).output().map(|o| o.status.success()).unwrap_or(false)
}

/// Where the `✕` of the tab at a place in the bar (counting from one) is.
fn close_button(c: &Client, tab: usize) -> usize {
    let row = &c.lines()[0];
    row.char_indices().filter(|(_, ch)| *ch == '✕').nth(tab - 1).map(|(byte, _)| row[..byte].chars().count()).expect("a close button")
}

#[test]
fn a_command_that_ends_in_a_tab_closed_by_hand_and_still_kept_is_in_the_history() {
    let sb = Sandbox::new();
    let history = sb.root.join("home/.local/share/astrum/history/commands.jsonl");
    let c = sb.attach("main", 110, 24);
    c.wait_for("ready$");
    c.send(CTRL_B);
    c.send(b"c");
    c.wait_until("a second tab", |c| c.lines()[0].contains(" 2 "));
    c.wait_for("ready$");
    c.send(b"sleep 1; echo slept-$((1+1))\r");
    c.wait_until("it running", |c| c.text().contains("sleep 1"));
    c.click(close_button(&c, 2), 0);
    c.wait_until("one tab", |c| !c.lines()[0].contains(" 2 "));
    c.wait_for("undo");
    // It ends where nobody sees it: run all the same, and written down.
    c.wait_until("the command written down", |_| std::fs::read_to_string(&history).unwrap_or_default().contains("sleep 1; echo slept-"));
}

#[test]
fn a_tab_or_pane_closed_by_hand_is_kept_a_while_and_brought_back() {
    let sb = Sandbox::new();
    let c = sb.attach("main", 110, 24);
    c.wait_for("ready$");
    c.send(b"echo first-$((1+1))\r");
    c.wait_for("first-2");

    // A second tab, with a program in it that is waiting for a line.
    c.send(CTRL_B);
    c.send(b"c");
    c.wait_until("a second tab", |c| c.lines()[0].contains(" 2 "));
    c.wait_for("ready$");
    c.send(b"echo second-$((1+1)); cat\r");
    c.wait_for("second-2");

    // Its ✕: the tab is gone, and the status bar offers it back.
    c.click(close_button(&c, 2), 0);
    c.wait_until("one tab", |c| !c.lines()[0].contains(" 2 "));
    c.wait_for("first-2");
    c.wait_for("undo");
    assert!(c.lines()[23].contains("closed tab"), "{:?}", c.lines()[23]);
    assert!(sb.run(&["ls"]).contains("1 tab"), "it is not a tab of the session meanwhile");

    // A click on "undo": it is back in its place, in front, and what ran
    // in it is still running.
    c.click(c.find_on_row(23, "undo").unwrap() + 1, 23);
    c.wait_until("the tab again", |c| c.lines()[0].contains(" 2 "));
    c.wait_for("second-2");
    c.send(b"still-here\r");
    c.wait_until("the program it ran answering", |c| c.text().matches("still-here").count() >= 2);
    assert!(!c.lines()[23].contains("undo"), "nothing more to bring back: {:?}", c.lines()[23]);
    c.send(b"\x04");
    c.wait_for("ready$");

    // A pane, closed with the key and brought back with the key: it goes
    // back into its tab.
    c.send(CTRL_B);
    c.send(b"|");
    c.wait_until("two panes", |c| c.text().contains("│"));
    c.wait_until("a prompt in the new pane", |c| c.text().matches("ready$").count() >= 2);
    c.send(b"echo pane-$((2+2)); cat\r");
    c.wait_for("pane-4");
    c.send(CTRL_B);
    c.send(b"x");
    c.wait_until("one pane", |c| !c.text().contains("pane-4"));
    assert!(c.lines()[23].contains("closed pane"), "{:?}", c.lines()[23]);
    c.send(CTRL_B);
    c.send(b"u");
    c.wait_for("pane-4");
    c.send(b"pane-alive\r");
    c.wait_until("the pane's program answering", |c| c.text().matches("pane-alive").count() >= 2);

    // The menu says so only while there is something to bring back.
    c.send(CTRL_B);
    c.send(b" ");
    c.wait_for("New tab on another machine");
    assert!(!c.text().contains("Bring back what was closed"), "{}", c.text());
    c.send(b"\x1b");
}

#[test]
fn what_was_closed_is_ended_when_its_time_is_up_or_at_once_if_so_set() {
    let sb = Sandbox::new();
    sb.write_config("undo_close_secs = 1\n");
    let c = sb.attach("main", 110, 24);
    c.wait_for("ready$");
    c.send(CTRL_B);
    c.send(b"c");
    c.wait_until("a second tab", |c| c.lines()[0].contains(" 2 "));
    c.wait_for("ready$");
    c.send(b"echo $$ > ~/shell.pid; echo wrote-$((3+3))\r");
    c.wait_for("wrote-6");
    let pid = std::fs::read_to_string(sb.root.join("home").join("shell.pid")).unwrap();
    c.click(close_button(&c, 2), 0);
    c.wait_for("undo");
    assert!(alive(&pid), "kept: its shell is still running");
    // A second later it is let go of: nothing to bring back, and the shell has ended.
    c.wait_until("the offer gone", |c| !c.lines()[23].contains("undo"));
    c.wait_until("its shell ended", |_| !alive(&pid));

    // With 0, a tab closed is closed, as it always was.
    sb.write_config("undo_close_secs = 0\n");
    c.wait_for("Settings reloaded");
    c.send(CTRL_B);
    c.send(b"c");
    c.wait_until("a second tab", |c| c.lines()[0].contains(" 2 "));
    c.wait_for("ready$");
    c.send(b"echo $$ > ~/shell.pid; echo wrote-$((4+4))\r");
    c.wait_for("wrote-8");
    let pid = std::fs::read_to_string(sb.root.join("home").join("shell.pid")).unwrap();
    c.click(close_button(&c, 2), 0);
    c.wait_until("one tab", |c| !c.lines()[0].contains(" 2 "));
    c.wait_until("its shell ended", |_| !alive(&pid));
    assert!(!c.lines()[23].contains("undo"), "{:?}", c.lines()[23]);
}

#[test]
fn commands_are_kept_from_session_to_session_and_typed_again_from_the_list() {
    let sb = Sandbox::new();
    let mut c = sb.attach("main", 110, 30);
    c.wait_for("ready$");
    c.send(b"echo kept-$((40+2))\r");
    c.wait_for("kept-42");
    c.send(b"ls /no/such/place-$((1+1))\r");
    c.wait_for("place-2");
    // A line with a space in front is not one to remember; a key in a line is taken out.
    c.send(b" echo aside-$((5+5))\r");
    c.wait_for("aside-10");
    c.send(b"export DEPLOY_TOKEN=abcd1234efgh5678ijkl; echo exported-$((3+3))\r");
    c.wait_for("exported-6");
    c.wait_for("ready$");

    let listed = sb.run(&["history"]);
    assert!(listed.contains("echo kept-$((40+2))") && listed.contains("ls /no/such/place") && listed.contains("exit "), "{listed}");
    assert!(!listed.contains("aside"), "typed with a space in front: {listed}");
    assert!(listed.contains("export DEPLOY_TOKEN=") && !listed.contains("abcd1234efgh5678ijkl"), "{listed}");
    assert!(sb.run(&["history", "KEPT"]).contains("kept-") && !sb.run(&["history", "KEPT"]).contains("place"));
    // Only its owner reads it.
    use std::os::unix::fs::PermissionsExt;
    let file = sb.root.join("home/.local/share/astrum/history/commands.jsonl");
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    // Stop the session: what was run is still known to the next one.
    sb.run(&["kill", "-s", "main", "--forget"]);
    c.wait_exit();

    let c = sb.attach("other", 110, 30);
    c.wait_for("ready$");
    // The menu, with the mouse: the list, the newest first.
    c.send(CTRL_B);
    c.send(b" ");
    c.wait_for("History of commands");
    let (col, row) = c.position_of("History of commands").unwrap();
    c.click(col + 2, row);
    c.wait_for("without running it");
    assert!(c.text().contains("echo kept-$((40+2))") && c.text().contains("exit "), "{}", c.text());
    // Typing narrows it; Enter types the command at the prompt, and does not run it.
    c.send(b"kept");
    c.wait_until("the list narrowed", |c| !c.text().contains("/no/such/place"));
    c.send(b"\r");
    c.wait_until("the command at the prompt", |c| c.lines().iter().any(|l| l.contains("ready$ echo kept-$((40+2))")));
    assert!(!c.text().contains("kept-42"), "it was not run: {}", c.text());
    c.send(b"\r");
    c.wait_for("kept-42");

    // `astrum history --forget` deletes it; with `history = false` nothing more is kept.
    assert!(sb.run(&["history", "--forget"]).contains("deleted"));
    assert!(sb.run(&["history"]).contains("No commands are kept yet"));
    sb.write_config("history = false\n");
    c.wait_for("Settings reloaded");
    c.send(b"echo unkept-$((6+1))\r");
    c.wait_for("unkept-7");
    c.wait_for("ready$");
    assert!(sb.run(&["history"]).contains("No commands are kept yet"));
    c.send(CTRL_B);
    c.send(b"H");
    c.wait_for("No history of commands is kept");
}

#[test]
fn the_agent_searches_the_history_of_commands_without_asking() {
    let (sb, bodies) = agent_sandbox("ask");
    let c = sb.attach("main", 110, 30);
    c.wait_for("ready$");
    c.send(b"echo deploy-$((7+7)) production\r");
    c.wait_for("deploy-14");
    c.send(b"echo other-$((1+2))\r");
    c.wait_for("other-3");
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    ask_for_tool(&c, "search_history", serde_json::json!({"query": "deploy production"}));
    c.wait_for("Verdict: the tool answered.");
    assert!(c.text().contains("Searched the history of commands") && !c.text().contains("Run this command?"), "{}", c.text());
    let found = tool_result_in(&bodies.lock().unwrap()[1]);
    assert!(found.starts_with("1 command, the newest first") && found.contains("echo deploy-$((7+7)) production") && !found.contains("other-"), "{found}");
}

#[test]
fn a_saved_page_keeps_its_colors_past_an_empty_last_line_and_no_secret_names_the_file() {
    let sb = Sandbox::new();
    let home = sb.root.join("home");
    let c = sb.attach("main", 120, 30);
    c.wait_for("ready$");
    // What it prints ends in an empty line, as much does; and the line begins with a secret.
    c.send(b"API_TOKEN=abcd1234efgh5678ijkl printf '\\033[1;32mgreen-%d\\033[0m done\\n\\n' $((1+1))\r");
    c.wait_for("green-2 done");
    c.wait_until("the prompt again", |c| c.text().matches("ready$").count() >= 2);
    let (col, row) = c.position_of("green-2").unwrap();
    c.right_click(col + 2, row);
    c.wait_for("Save this command and its output");
    let (x, y) = c.position_of("Save this command and its output").unwrap();
    c.click(x + 2, y);
    c.wait_for("Save it as a web page");
    let (x, y) = c.position_of("Save it as a web page").unwrap();
    c.click(x + 2, y);
    c.wait_for("Saved to ~/astrum-");
    // (The note that says where; the line itself is still there as it was typed.)
    let note = c.text().split("Saved to").nth(1).unwrap().lines().next().unwrap().to_string();
    assert!(note.contains("~/astrum-api-token") && !note.contains("abcd1234"), "{note}");
    let pages: Vec<std::path::PathBuf> = std::fs::read_dir(&home).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "html")).collect();
    assert_eq!(pages.len(), 1, "{pages:?}");
    let name = pages[0].file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with("astrum-api-token") && !name.contains("abcd1234"), "{name}");
    let html = std::fs::read_to_string(&pages[0]).unwrap();
    assert!(html.contains("font-weight:700;\">green-2</span> done") && !html.contains("abcd1234efgh5678ijkl"), "{html}");
    assert!(clipboard(&c).iter().all(|t| !t.contains("abcd1234")), "{:?}", clipboard(&c));
}

#[test]
fn a_command_and_what_it_printed_is_saved_to_a_file_or_put_to_the_agent() {
    let (sb, bodies) = agent_sandbox("ask");
    let home = sb.root.join("home");
    let c = sb.attach("main", 120, 30);
    c.wait_for("ready$");
    c.send(b"printf '\\033[1;31mfailed-%d\\033[0m plain\\n' $((3+4)); echo DEPLOY_TOKEN=abcd1234efgh5678ijkl\r");
    c.wait_for("failed-7 plain");
    c.wait_until("the prompt again", |c| c.text().matches("ready$").count() >= 2);
    let (col, row) = c.position_of("failed-7").unwrap();

    // Right-click on what it printed → saved as a web page, in the home
    // folder where there is no Downloads: the colors kept, the secret not.
    c.right_click(col + 2, row);
    c.wait_for("Save this command and its output");
    let (x, y) = c.position_of("Save this command and its output").unwrap();
    c.click(x + 2, y);
    c.wait_for("Save it as a web page");
    let (x, y) = c.position_of("Save it as a web page").unwrap();
    c.click(x + 2, y);
    c.wait_for("Saved to ~/astrum-printf");
    let saved = |dir: &std::path::Path, ext: &str| std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == ext) && p.file_name().unwrap().to_string_lossy().starts_with("astrum-printf"));
    let page = saved(&home, "html").expect("a web page in the home folder");
    let html = std::fs::read_to_string(&page).unwrap();
    assert!(html.contains("font-weight:700;\">failed-7</span> plain") && html.contains("color:"), "{html}");
    assert!(html.contains("ready$ printf") && html.contains("DEPLOY_TOKEN=") && !html.contains("abcd1234efgh5678ijkl"), "{html}");
    assert!(clipboard(&c).iter().any(|t| *t == page.to_string_lossy()), "its path is copied: {:?}", clipboard(&c));

    // As text, into Downloads now that there is one.
    std::fs::create_dir_all(home.join("Downloads")).unwrap();
    c.right_click(col + 2, row);
    c.wait_for("Save this command and its output");
    let (x, y) = c.position_of("Save this command and its output").unwrap();
    c.click(x + 2, y);
    c.wait_for("Save it as text");
    let (x, y) = c.position_of("Save it as text").unwrap();
    c.click(x + 2, y);
    c.wait_for("Saved to ~/Downloads/astrum-printf");
    let text = std::fs::read_to_string(saved(&home.join("Downloads"), "txt").expect("a text file in Downloads")).unwrap();
    assert!(text.starts_with("ready$ printf") && text.contains("\nfailed-7 plain\n") && !text.contains("abcd1234efgh5678ijkl"), "{text}");

    // Ask the agent about this command: it is attached above the prompt,
    // and goes with the question.
    c.right_click(col + 2, row);
    c.wait_for("Ask the agent about this command");
    let (x, y) = c.position_of("Ask the agent about this command").unwrap();
    c.click(x + 2, y);
    c.wait_for("AGENT");
    c.wait_for("and what it printed (2 lines)");
    // The ✕ takes it off again; so does Backspace with nothing typed.
    let (x, y) = c.position_of("and what it printed (2 lines)").unwrap();
    let close = c.lines()[y].chars().skip(x).position(|ch| ch == '✕').unwrap() + x;
    c.click(close, y);
    c.wait_until("it taken off", |c| !c.text().contains("and what it printed (2 lines)"));
    assert_eq!(bodies.lock().unwrap().len(), 0, "nothing was sent");

    // A selection, by the same road.
    c.send(CTRL_SPACE);
    c.wait_for("SHELL");
    let (col, row) = c.position_of("failed-7").unwrap();
    c.drag((col, row), (col + 13, row));
    c.right_click(col + 2, row);
    c.wait_for("Ask the agent about the selection");
    let (x, y) = c.position_of("Ask the agent about the selection").unwrap();
    c.click(x + 2, y);
    c.wait_for("1 line selected in the terminal");
    c.send(b"\x7f");
    c.wait_until("it taken off", |c| !c.text().contains("1 line selected in the terminal"));

    c.send(CTRL_SPACE);
    c.wait_for("SHELL");
    let (col, row) = c.position_of("failed-7").unwrap();
    c.right_click(col + 2, row);
    c.wait_for("Ask the agent about this command");
    let (x, y) = c.position_of("Ask the agent about this command").unwrap();
    c.click(x + 2, y);
    c.wait_for("and what it printed (2 lines)");
    c.send(b"what went wrong here\r");
    c.wait_until("the question sent", |_| !bodies.lock().unwrap().is_empty());
    let sent = messages_of(&bodies.lock().unwrap()[0]).last().and_then(|m| m["content"].as_str().map(str::to_string)).unwrap_or_default();
    assert!(sent.contains("what went wrong here") && sent.contains("<attached from=\"the user's terminal\"") && sent.contains("failed-7 plain"), "{sent}");
    assert!(!sent.contains("abcd1234efgh5678ijkl"), "the secret is not sent: {sent}");
    // The panel shows the question and what went with it, not all of the text again.
    c.wait_until("the question in the panel", |c| c.text().contains("what went wrong here") && c.text().contains("❏"));
}

#[test]
fn anything_is_found_in_one_list_and_done_from_it() {
    let sb = Sandbox::new();
    let c = sb.attach("main", 110, 34);
    c.wait_for("ready$");
    c.send(b"echo first-$((1+1))\r");
    c.wait_for("first-2");
    c.send(CTRL_B);
    c.send(b"c");
    c.wait_until("a second tab", |c| c.lines()[0].contains(" 2 "));
    c.wait_for("ready$");

    // From the menu, with the mouse: what the keys do is in it, with the keys.
    c.send(CTRL_B);
    c.send(b" ");
    c.wait_for("Find anything");
    let (col, row) = c.position_of("Find anything").unwrap();
    c.click(col + 2, row);
    c.wait_for("Type what you are after");
    assert!(c.text().contains("New tab") && c.text().contains("^B c"), "{}", c.text());
    // Words in any order narrow it; a click on a row does it.
    c.send(b"right split");
    c.wait_until("the list narrowed", |c| c.text().contains("Split right") && !c.text().contains("New tab"));
    let (col, row) = c.position_of("Split right").unwrap();
    c.click(col + 2, row);
    c.wait_until("a divider down the middle", |c| !c.text().contains("Find anything") && c.lines()[10].contains('│'));

    // A tab is gone to.
    c.send(CTRL_B);
    c.send(b"P");
    c.wait_for("Type what you are after");
    c.send(b"go to tab 1");
    c.wait_until("the tab in the list", |c| c.text().contains("Go to tab 1:"));
    c.send(b"\r");
    c.wait_for("first-2");

    // A setting opens the settings, at its row; a theme is put on.
    c.send(CTRL_B);
    c.send(b"P");
    c.wait_for("Type what you are after");
    c.send(b"history keep");
    c.wait_until("the setting in the list", |c| c.text().contains("Setting: Keep a history of commands"));
    c.send(b"\r");
    c.wait_until("the settings", |c| c.text().contains("╭ Settings") && c.text().contains("A stopped session comes back with"));
    c.send(b"\x1b");
    c.wait_until("the settings closed", |c| !c.text().contains("╭ Settings"));
    c.send(CTRL_B);
    c.send(b"P");
    c.wait_for("Type what you are after");
    c.send(b"theme: dracula");
    c.wait_until("the theme in the list", |c| c.text().contains("Theme: Dracula"));
    c.send(b"\r");
    c.wait_until("the list closed", |c| !c.text().contains("Type what you are after"));
    assert!(std::fs::read_to_string(sb.root.join("cfg/state.toml")).unwrap().contains("theme = \"dracula\""));
}

#[test]
fn the_tabs_can_be_a_list_down_the_side_that_folds() {
    let sb = Sandbox::new();
    let mut c = sb.attach("main", 120, 36);
    c.wait_for("ready$");
    c.send(b"echo size-$(tput cols)x$(tput lines)\r");
    c.wait_for("size-120x34");
    assert!(c.lines()[0].starts_with(" ✦  1 "), "the tab bar, as it always was: {:?}", c.lines()[0]);

    // Settings → Tabs are shown: in a list down the side.
    c.send(CTRL_B);
    c.send(b".");
    c.wait_for("Tabs are shown");
    assert!(c.text().contains("in a bar along the top"));
    let (col, row) = c.position_of("Tabs are shown").unwrap();
    c.click(col + 2, row);
    c.wait_for("in a list down the side");
    c.send(b"\x1b");
    // (The list is there while the settings are still open over it. What is
    // typed before they have closed would go to them: Esc and a letter that
    // arrive together are Alt and that letter.)
    c.wait_until("the settings closed, the list at the left", |c| !c.text().contains("╭ Settings") && c.lines()[0].starts_with(" ✦ main ▾") && c.lines()[1].starts_with(" 1 "));
    assert!(std::fs::read_to_string(sb.root.join("cfg/state.toml")).unwrap().contains("tabs = \"side\""));
    // The shell has the row the bar had, and the columns the list leaves it.
    c.send(b"clear; echo size-$(tput cols)x$(tput lines)\r");
    c.wait_for("size-96x35");
    // The mouse still lands in the cell it is over: what is dragged across is what is copied.
    let (col, row) = c.lines().iter().enumerate().find_map(|(row, l)| l.find("│size-96x35").map(|byte| (l[..byte].chars().count() + 1, row))).unwrap();
    c.drag((col, row), (col + 9, row));
    c.wait_until("the text copied", |c| on_clipboard(c, "size-96x35"));

    // Its "+" opens a tab; a click on a row goes to it; under each name, what the tab is doing.
    let (col, row) = c.position_of("+ new tab").unwrap();
    c.click(col + 1, row);
    c.wait_until("a second tab in the list", |c| c.lines().iter().any(|l| l.starts_with(" 2 ")));
    c.wait_for("ready$");
    c.send(b"cd /tmp\r");
    c.wait_until("the shell there", |c| c.lines()[35].contains("/tmp"));
    c.send(b"echo there-$((1+1)); sleep 30\r");
    c.wait_for("there-2");
    c.click(4, 1);
    c.wait_for("size-96x35");
    // (The tab is named after what runs in it; under the name, where.)
    c.wait_until("what the other tab is doing", |c| {
        let rows = c.lines();
        rows.iter().position(|l| l.starts_with(" 2 ") && l.contains("echo")).is_some_and(|at| rows[at + 1].trim_start().starts_with("/tmp"))
    });

    // « folds it to a few columns: numbers and marks. The shell is wider for it.
    let fold = c.find_on_row(0, "«").expect("the fold button");
    c.click(fold, 0);
    c.wait_until("the list folded", |c| c.lines()[0].starts_with(" » ") && c.lines()[1].starts_with(" 1 ") && !c.lines()[1].contains("✕"));
    c.send(b"clear; echo size-$(tput cols)x$(tput lines)\r");
    c.wait_for("size-115x35");
    assert!(std::fs::read_to_string(sb.root.join("cfg/state.toml")).unwrap().contains("tabs_folded = true"));
    // A click on a number goes to that tab; » opens the list out again.
    c.click(1, 2);
    c.wait_for("there-2");
    c.click(2, 0);
    c.wait_until("the list opened out", |c| c.lines()[0].starts_with(" ✦ main ▾"));

    // Its ✕ closes a tab, which can be brought back as from the bar.
    let row = c.lines().iter().position(|l| l.starts_with(" 2 ")).unwrap();
    let close = c.find_on_row(row, "✕").unwrap();
    c.click(close, row);
    c.wait_until("one tab", |c| !c.lines().iter().any(|l| l.starts_with(" 2 ")));
    c.wait_for("undo");

    // A window too narrow for a list has the bar along the top again.
    c.resize(64, 30);
    c.wait_until("the tab bar", |c| c.lines()[0].starts_with(" ✦  1 "));
    c.resize(120, 36);
    c.wait_until("the list again", |c| c.lines()[0].starts_with(" ✦ main ▾"));
}

#[test]
fn the_list_at_the_side_says_what_a_tabs_agent_asks_and_runs() {
    let (port, _bodies) = mock_model();
    let sb = Sandbox::new();
    sb.write_config(&format!(
        "tabs = \"side\"\n\n[agent]\nprovider = \"mock\"\nmodel = \"mock-model\"\nautonomy = \"ask\"\n\n[providers.mock]\nkind = \"openai\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\n"
    ));
    let c = sb.attach("main", 120, 30);
    c.wait_for("ready$");
    // The line under the first tab's name, as far as the list's own edge.
    let under = |c: &Client| -> String {
        let rows = c.lines();
        let at = rows.iter().position(|l| l.starts_with(" 1 ")).expect("the first tab in the list");
        rows[at + 1].split('│').next().unwrap_or("").trim().to_string()
    };
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");

    // A command it asks to run: the command itself, not "Run this command?".
    ask_for_tool(&c, "run_command", serde_json::json!({"command": "printf asked-%d 7"}));
    c.wait_for("Run this command?");
    c.wait_until("the command under the tab's name", |c| under(c).starts_with("printf asked-%d"));
    assert!(c.lines().iter().any(|l| l.starts_with(" 1 ? ")), "and the mark that it asks: {}", c.text());
    c.send(b"y");
    c.wait_until("the answer taken", |c| !c.text().contains("Run this command?") && c.text().contains("Ask anything"));

    // A file it asks to make: what is asked, with the end of the path, which is its name.
    ask_for_tool(&c, "write_file", serde_json::json!({"path": "a-folder-with-a-long-name/of-notes/fresh.txt", "content": "hello\n"}));
    c.wait_for("Create ");
    c.wait_until("the file under the tab's name", |c| under(c).starts_with("Create …") && under(c).ends_with("fresh.txt?"));
    c.send(b"n");
}

#[test]
fn the_panes_the_keyboard_is_not_in_are_dimmed_only_if_asked() {
    let sb = Sandbox::new();
    let c = sb.attach("main", 120, 36);
    c.wait_for("ready$");
    c.send(CTRL_B);
    c.send(b"|");
    c.wait_until("two panes", |c| c.text().matches("ready$").count() >= 2);
    let prompts = |c: &Client| -> Vec<(usize, usize)> {
        let row = c.lines().iter().position(|l| l.matches("ready$").count() == 2).expect("both prompts on a row");
        let line = c.lines()[row].clone();
        line.match_indices("ready$").map(|(byte, _)| (line[..byte].chars().count(), row)).collect()
    };
    let faint = |c: &Client, at: (usize, usize)| c.look(at.0, at.1).1.contains(Flags::DIM);
    let at = prompts(&c);
    // Not unless it is asked for: both as they always were.
    std::thread::sleep(Duration::from_millis(300));
    assert!(!faint(&c, at[0]) && !faint(&c, at[1]), "nothing is dimmed by default");

    // Settings → Dim the panes the keyboard is not in.
    c.send(CTRL_B);
    c.send(b".");
    c.wait_for("Dim the panes the keyboard is not in");
    let (col, row) = c.position_of("Dim the panes the keyboard is not in").unwrap();
    c.click(col + 2, row);
    c.wait_until("it turned on", |c| c.lines().iter().any(|l| l.contains("Dim the panes") && l.trim_end().trim_end_matches('│').trim_end().ends_with("on")));
    c.send(b"\x1b");
    // The keyboard is in the right pane (the new one): the left is faint.
    c.wait_until("the left pane faint", |c| !c.text().contains("╭ Settings") && faint(c, at[0]) && !faint(c, at[1]));
    assert!(std::fs::read_to_string(sb.root.join("cfg/state.toml")).unwrap().contains("dim_panes = true"));
    // A click in the left pane: now the right one is.
    c.click(at[0].0 + 10, at[0].1 + 3);
    c.wait_until("the right pane faint", |c| !faint(c, at[0]) && faint(c, at[1]));

    // With a theme that colors what programs print, the colors themselves go fainter.
    sb.write_config("theme = \"astrum\"\n");
    c.wait_for("Settings reloaded");
    c.wait_until("the right pane in fainter colors", |c| c.look(at[0].0, at[0].1).0 != c.look(at[1].0, at[1].1).0 && !faint(c, at[1]));
}

#[test]
fn a_tab_is_given_a_color_that_is_kept_with_the_session() {
    let sb = Sandbox::new();
    let mut c = sb.attach("main", 110, 30);
    c.wait_for("ready$");
    assert!(c.lines()[0].starts_with(" ✦  1 "), "{:?}", c.lines()[0]);
    let tab = c.find_on_row(0, " 1 ").unwrap() + 1;
    c.right_click(tab, 0);
    c.wait_for("Color…");
    let (col, row) = c.position_of("Color…").unwrap();
    c.click(col + 1, row);
    c.wait_for("The theme's second color");
    assert!(!c.text().contains("No color"), "it has none to take away yet");
    let (col, row) = c.position_of("Red").unwrap();
    c.click(col + 1, row);
    // A bar of that color where the space before the number was: nothing else moves.
    c.wait_until("the bar", |c| c.lines()[0].starts_with(" ✦ ▎1 "));
    let bar = c.find_on_row(0, "▎").unwrap();
    // (Red, as the terminal's own palette has it: its color 1.)
    assert_eq!(c.look(bar, 0).0, "Indexed(1)");

    // Stopped and started again: it has its color still.
    c.send(b"echo before-$((2+2))\r");
    c.wait_for("before-4");
    assert!(sb.run(&["kill", "-s", "main"]).contains("Stopped"));
    c.wait_exit();
    let c = sb.attach("main", 110, 30);
    c.wait_until("the tab back with its color", |c| c.lines()[0].starts_with(" ✦ ▎1 "));

    // And it can be taken away.
    c.right_click(c.find_on_row(0, "▎1").unwrap() + 1, 0);
    c.wait_for("Color…");
    let (col, row) = c.position_of("Color…").unwrap();
    c.click(col + 1, row);
    c.wait_for("No color");
    assert!(c.lines().iter().any(|l| l.contains("Red") && l.contains("✓")), "the one it has is marked: {}", c.text());
    let (col, row) = c.position_of("No color").unwrap();
    c.click(col + 1, row);
    c.wait_until("the bar gone", |c| c.lines()[0].starts_with(" ✦  1 "));
}

#[test]
fn the_skill_for_other_agents_is_printed_and_written_where_asked() {
    let sb = Sandbox::new();
    let printed = sb.run(&["skill"]);
    assert!(printed.starts_with("---\nname: astrum\ndescription: ") && printed.contains("astrum run --split right") && printed.contains("$ASTRUM_PANE"), "{printed}");
    let dir = sb.root.join("home/skills");
    let said = sb.run(&["skill", "--install", &dir.to_string_lossy()]);
    assert!(said.contains("Wrote") && said.contains("astrum/SKILL.md"), "{said}");
    assert_eq!(std::fs::read_to_string(dir.join("astrum/SKILL.md")).unwrap(), printed);

    // What it teaches is so: a pane opened from inside one, read, typed into, and told of.
    let c = sb.attach("main", 110, 30);
    c.wait_for("ready$");
    // (`astrum` by its name, as the skill has it: the one being tested, and
    // not one that may be installed on this machine, or none at all.)
    let built = std::path::Path::new(BIN).parent().expect("the folder of the binary").to_string_lossy().into_owned();
    c.send(format!("PATH='{built}':$PATH; clear; echo path-$((1+1))\r").as_bytes());
    c.wait_for("path-2");
    c.send(b"echo in-$ASTRUM-pane-$ASTRUM_PANE; id=$(astrum run --split right -- sh -c 'echo beside-$((5+5)); read line; echo got-$line; sleep 30')\r");
    c.wait_for("beside-10");
    c.send(b"astrum send --pane $id --enter typed-$((6+6)); sleep 0.5; astrum capture --pane $id | grep got\r");
    c.wait_until("what the other pane shows, read back", |c| c.text().matches("got-typed-12").count() >= 2);
    assert!(c.text().contains("in-1-pane-"), "{}", c.text());
    c.send(b"astrum list\r");
    c.wait_until("both panes listed", |c| c.text().contains("  pane 1 ") && c.text().contains("  pane 2 "));
}

#[test]
fn the_panel_under_the_shell_is_resized_by_its_edge_wherever_it_was_asked_for() {
    let sb = Sandbox::new();
    // Asked for at the side, with the tabs in a list there too: in a window
    // of 96 columns the list leaves no room for the two, and it is under the shell.
    sb.write_config("agent_panel = \"side\"\ntabs = \"side\"\n");
    let c = sb.attach("main", 96, 40);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    let edge = |c: &Client| c.lines().iter().position(|l| l.contains("Astrum agent")).unwrap();
    let before = edge(&c);
    assert!(c.lines()[before].contains("──"), "under the shell: {}", c.text());
    // Dragged up by its top edge: it grows.
    c.drag((40, before), (40, before - 8));
    c.wait_until("the panel to grow", |c| edge(c) + 6 <= before);
}

#[test]
fn a_menu_too_long_for_the_window_can_be_gone_through_with_the_mouse() {
    let sb = Sandbox::new();
    // An ordinary terminal: 80 by 24, with two tabs and a split.
    let c = sb.attach("main", 80, 24);
    c.wait_for("ready$");
    c.send(CTRL_B);
    c.send(b"c");
    c.wait_until("a second tab", |c| c.lines()[0].contains(" 2 "));
    c.send(CTRL_B);
    c.send(b"|");
    c.wait_until("two panes", |c| c.text().matches("ready$").count() >= 2);
    let (col, row) = c.position_of("≡ menu").unwrap();
    c.click(col + 2, row);
    c.wait_for("New tab on another machine");
    // Its first entries are there; its last are a click away, and can be clicked.
    assert!(c.text().contains("▼ more") && !c.text().contains("▲ more") && !c.text().contains("Detach (keep"), "{}", c.text());
    let (col, row) = c.position_of("▼ more").unwrap();
    c.click(col + 2, row);
    c.wait_until("the end of the menu", |c| c.text().contains("▲ more") && c.text().contains("Detach (keep") && c.text().contains("Help"));
    let (col, row) = c.position_of("Help").unwrap();
    c.click(col + 1, row);
    c.wait_for("Astrum keys");
    c.send(b"q");

    // In a window with room for it all, there is nothing more to go to.
    c.resize(110, 40);
    c.wait_until("the larger window", |c| c.lines().len() == 40 && c.lines()[39].contains("≡ menu"));
    let (col, row) = c.position_of("≡ menu").unwrap();
    c.click(col + 2, row);
    c.wait_for("Detach (keep");
    assert!(c.text().contains("New tab on another machine") && !c.text().contains("▼ more") && !c.text().contains("▲ more"), "{}", c.text());
}

#[test]
fn agent_key_toggles_and_layout_follows_resize() {
    let sb = Sandbox::new();
    let c = sb.attach("main", 80, 24);
    c.wait_for("ready$");

    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.wait_for("Astrum agent");
    c.send(CTRL_SPACE);
    c.wait_until("focus back on the shell", |c| c.lines()[23].contains("SHELL"));
    // The panel stays open until dismissed; Escape from the agent closes it.
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"\x1b");
    c.wait_until("the panel to close", |c| !c.text().contains("Astrum agent"));

    // A smaller window: the status bar moves to the new last row and the
    // shell is told the new size.
    c.resize(60, 14);
    c.wait_until("the status bar on row 13", |c| c.lines().len() == 14 && c.lines()[13].contains("SHELL"));
    c.send(b"echo size=$(tput cols)x$(tput lines)\r");
    c.wait_for("size=60x12");
}

#[test]
fn session_survives_the_terminal_going_away() {
    let sb = Sandbox::new();
    let mut c = sb.attach("keep", 80, 20);
    c.wait_for("ready$");
    c.send(b"echo still-here-$((1+1))\r");
    c.wait_for("still-here-2");

    // Closing a terminal window hangs up whatever runs in it. The client
    // goes away; the server, in a session of its own, must not.
    let pid = c.child.process_id().expect("client pid") as libc::pid_t;
    unsafe { libc::kill(pid, libc::SIGHUP) };
    c.wait_exit();
    drop(c);
    std::thread::sleep(Duration::from_millis(300));
    let listing = sb.run(&["ls"]);
    assert!(listing.contains("keep") && listing.contains("detached"), "{listing}");

    let c = sb.attach("keep", 80, 20);
    c.wait_for("still-here-2");

    assert!(sb.run(&["kill", "-s", "keep"]).contains("Stopped"));
    assert!(sb.run(&["ls"]).contains("No sessions"));
}

#[test]
fn the_client_exits_when_its_terminal_disappears() {
    use std::os::unix::process::CommandExt;
    let sb = Sandbox::new();

    // A pseudo-terminal held by this test alone, so that closing our end is
    // what closing a terminal window is to the client: its terminal is gone.
    let (mut master, mut slave) = (0, 0);
    assert_eq!(unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) }, 0);
    let size = libc::winsize { ws_row: 24, ws_col: 80, ws_xpixel: 0, ws_ypixel: 0 };
    unsafe { libc::ioctl(master, libc::TIOCSWINSZ as _, &size) };
    let mut cmd = Command::new(BIN);
    cmd.args(["-s", "gone"]).current_dir(sb.root.join("home"));
    for var in ["ASTRUM", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "ZDOTDIR", "PROMPT_COMMAND", "COLORTERM", "TERM_PROGRAM"] {
        cmd.env_remove(var);
    }
    cmd.envs(sb.env());
    unsafe {
        cmd.pre_exec(move || {
            // The client's own session, with the pseudo-terminal as its terminal.
            libc::setsid();
            libc::ioctl(slave, libc::TIOCSCTTY as _, 0);
            for fd in 0..3 {
                libc::dup2(slave, fd);
            }
            libc::close(slave);
            libc::close(master);
            Ok(())
        });
    }
    let mut child = cmd.spawn().unwrap();
    unsafe { libc::close(slave) };

    // Play the terminal until the shell's prompt has been drawn.
    let mut seen = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !String::from_utf8_lossy(&seen).contains("ready$") {
        assert!(Instant::now() < deadline, "no prompt: {}", String::from_utf8_lossy(&seen));
        let mut fds = libc::pollfd { fd: master, events: libc::POLLIN, revents: 0 };
        if unsafe { libc::poll(&mut fds, 1, 100) } <= 0 {
            continue;
        }
        let mut buf = [0u8; 8192];
        let n = unsafe { libc::read(master, buf.as_mut_ptr().cast(), buf.len()) };
        assert!(n > 0, "the client went away early");
        let chunk = &buf[..n as usize];
        if chunk.windows(3).any(|w| w == b"\x1b[c") {
            let answer = b"\x1b[?62;c";
            unsafe { libc::write(master, answer.as_ptr().cast(), answer.len()) };
        }
        seen.extend_from_slice(chunk);
    }
    assert!(sb.run(&["ls"]).contains("attached"));

    // The terminal goes away. The client must notice and leave promptly,
    // not stay behind reading from a terminal that is no longer there.
    unsafe { libc::close(master) };
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut exited = false;
    while Instant::now() < deadline && !exited {
        exited = matches!(child.try_wait(), Ok(Some(_)));
        std::thread::sleep(Duration::from_millis(50));
    }
    if !exited {
        let _ = child.kill();
        let _ = child.wait();
    }
    assert!(exited, "the client was still running 5 seconds after its terminal closed");

    // The session itself carries on, as it should.
    let listing = sb.run(&["ls"]);
    assert!(listing.contains("gone") && listing.contains("detached"), "{listing}");
}

#[test]
fn panes_split_take_focus_zoom_resize_and_close() {
    let sb = Sandbox::new();
    // 101 columns: two panes of 50 with a divider between. Rows 1 to 22 are the panes.
    let mut c = sb.attach("main", 101, 24);
    c.wait_for("ready$");
    c.send(b"echo left-$((1+1))\r");
    c.wait_for("left-2");

    // Split side by side: a divider appears, and a new shell in the right half has the keyboard.
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"|");
    c.wait_until("a divider down the middle", |c| c.lines()[10].chars().nth(50) == Some('│'));
    c.wait_until("a prompt in the new pane", |c| c.column_of("ready$").is_some_and(|col| col > 50));
    c.send(b"echo right-$(tput cols)x$(tput lines)\r");
    c.wait_for("right-50x22");
    assert!(c.column_of("right-50x22").unwrap() > 50 && c.text().contains("left-2"));

    // Prefix and an arrow moves the keyboard back; a click moves it too.
    c.send(CTRL_B);
    c.send(b"\x1b[D");
    c.send(b"echo back-$(tput cols)\r");
    c.wait_for("back-50");
    assert!(c.first_column_of("back-50").unwrap() < 50);
    c.click(75, 15);
    c.send(b"echo clicked-$((2+2))\r");
    c.wait_for("clicked-4");
    assert!(c.column_of("clicked-4").unwrap() > 50);

    // Split the right pane again, this time one above the other.
    c.send(CTRL_B);
    c.send(b"-");
    c.wait_until("a divider across the right half", |c| c.lines()[12].chars().nth(75) == Some('─'));
    c.send(b"echo lower-$(tput cols)x$(tput lines)\r");
    c.wait_for("lower-50x10");

    // Zoom gives the pane the whole tab; again puts the others back.
    c.send(CTRL_B);
    c.send(b"z");
    c.wait_for("zoomed · 1 of 3 panes");
    c.send(b"echo zoomed-$(tput cols)x$(tput lines)\r");
    c.wait_for("zoomed-101x22");
    assert!(!c.text().contains('│'));
    c.send(CTRL_B);
    c.send(b"z");
    c.wait_until("the other panes back", |c| c.lines()[5].chars().nth(50) == Some('│') && !c.text().contains("zoomed ·"));

    // Dragging the divider resizes the panes on both sides of it.
    c.drag((50, 5), (30, 5));
    c.wait_until("the divider where it was dropped", |c| c.lines()[5].chars().nth(30) == Some('│'));
    c.send(b"echo wider-$(tput cols)\r");
    c.wait_for("wider-70");

    // Closing a pane hands its space to its neighbour; so does its shell ending.
    c.send(CTRL_B);
    c.send(b"x");
    c.wait_until("two panes left", |c| !c.text().contains('─'));
    c.send(b"echo tall-$(tput lines)\r");
    c.wait_for("tall-22");
    c.send(b"exit\r");
    c.wait_until("one pane left", |c| !c.text().contains('│'));
    c.send(b"echo alone-$(tput cols)\r");
    c.wait_for("alone-101");
    assert!(c.text().contains("left-2"), "the first pane is the one that remains");
    // The last pane takes the tab, and here the session, with it.
    c.send(b"exit\r");
    c.wait_exit();
    assert!(c.raw().contains("session ended"));
}

#[test]
fn a_pane_is_resized_by_key_as_by_dragging_its_divider() {
    let sb = Sandbox::new();
    // (One of them given a key of its own as well, which needs no prefix.)
    sb.write_config("[keys]\nresize_right = [\"prefix alt+right\", \"alt+l\"]\n");
    let c = sb.attach("main", 100, 24);
    c.wait_for("ready$");
    let divider = |c: &Client| c.lines()[10].chars().position(|ch| ch == '│');
    c.send(CTRL_B);
    c.send(b"|");
    c.wait_until("two panes side by side", |c| divider(c).is_some());
    let at = divider(&c).unwrap();
    // The keyboard is in the pane on the right: the divider on its left is the one to move.
    c.send(CTRL_B);
    c.send(b"\x1b[1;3D");
    c.wait_until("the divider four columns to the left", |c| divider(c) == Some(at - 4));
    c.send(CTRL_B);
    c.send(b"\x1b[1;3C");
    c.wait_until("the divider back", |c| divider(c) == Some(at));
    c.send(b"\x1bl");
    c.wait_until("the divider four columns to the right, by the key of its own", |c| divider(c) == Some(at + 4));
    // Up and down have nothing to move here, and move nothing.
    c.send(CTRL_B);
    c.send(b"\x1b[1;3A");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(divider(&c), Some(at + 4));
    // Without the prefix, the key is the program's in the pane, as it always was.
    c.send(b"\x1b[1;3D");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(divider(&c), Some(at + 4));
}

#[test]
fn a_panes_menu_pastes_from_the_clipboard_where_the_terminal_can_read_it() {
    let sb = Sandbox::new();
    // A stand-in for the program that prints the clipboard.
    let tool = sb.root.join("clipboard.sh");
    std::fs::write(&tool, "#!/bin/sh\nprintf 'echo pasted-$((2+3))'\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    let item = |c: &Client| c.lines().iter().enumerate().find_map(|(row, l)| l.find("Paste").filter(|at| !l[*at..].starts_with("Paste picture")).map(|at| (l[..at].chars().count(), row)));

    let mut c = sb.attach_env("main", 100, 24, &[("ASTRUM_PASTE_TOOL", &tool.to_string_lossy())]);
    c.wait_for("ready$");
    c.right_click(30, 10);
    c.wait_for("Split right");
    let (col, row) = item(&c).expect("Paste on the menu");
    c.click(col + 1, row);
    // It arrives as a paste does: at the prompt, for the user to send off.
    c.wait_until("the text at the prompt", |c| c.lines().iter().any(|l| l.ends_with("echo pasted-$((2+3))")));
    assert!(!c.lines().iter().any(|l| l == "pasted-5"), "{}", c.text());
    c.send(b"\r");
    c.wait_until("it to have run", |c| c.lines().iter().any(|l| l == "pasted-5"));
    c.send(CTRL_B);
    c.send(b"d");
    c.wait_exit();

    // A terminal that cannot read its clipboard is not offered what would do nothing.
    let c = sb.attach("main", 100, 24);
    c.wait_for("pasted-5");
    c.right_click(30, 10);
    c.wait_for("Split right");
    assert!(item(&c).is_none() && c.text().contains("Paste picture from clipboard"), "{}", c.text());
}

#[test]
fn tabs_move_by_drag_and_key_and_right_click_opens_a_menu() {
    let sb = Sandbox::new();
    let c = sb.attach("main", 100, 24);
    c.wait_for("ready$");
    // Three named tabs: alpha, beta, gamma.
    for (i, name) in ["alpha", "beta", "gamma"].iter().enumerate() {
        if i > 0 {
            c.send(CTRL_B);
            c.send(b"c");
            c.wait_until("the new tab", |c| c.lines()[0].contains(&format!(" {} ", i + 1)));
        }
        c.send(CTRL_B);
        c.send(b",");
        c.wait_for("Rename tab");
        c.send(format!("{name}\r").as_bytes());
        c.wait_until("the name on the tab", |c| c.lines()[0].contains(name));
    }
    let order = |c: &Client| {
        let bar = c.lines()[0].clone();
        let mut names = vec!["alpha", "beta", "gamma"];
        names.retain(|n| bar.contains(n));
        names.sort_by_key(|n| bar.find(n).unwrap());
        names.join(" ")
    };
    assert_eq!(order(&c), "alpha beta gamma");

    // The keyboard moves the tab in front; it stays in front.
    c.send(CTRL_B);
    c.send(b"<");
    c.wait_until("gamma before beta", |c| order(c) == "alpha gamma beta");
    // Dragging carries a tab along the bar.
    let (from, to) = (c.find_on_row(0, "alpha").unwrap(), c.find_on_row(0, "beta").unwrap());
    c.drag((from + 1, 0), (to + 1, 0));
    c.wait_until("alpha at the end", |c| order(c) == "gamma beta alpha");

    // Right-click on a tab: a menu for that tab. Clicking an entry does it.
    let beta = c.find_on_row(0, "beta").unwrap();
    c.right_click(beta + 1, 0);
    c.wait_for("Move left");
    let menu = c.text();
    assert!(menu.contains("Rename") && menu.contains("Move right") && menu.contains("New tab") && menu.contains("Close tab"), "{menu}");
    let (col, row) = c.position_of("Close tab").unwrap();
    c.click(col + 1, row);
    c.wait_until("beta closed", |c| order(c) == "gamma alpha");
    assert!(!c.text().contains("Move left"), "the menu is gone");

    // Right-click in a pane: split from the menu with the mouse, then with the keyboard.
    c.right_click(40, 10);
    c.wait_for("Split right");
    let (col, row) = c.position_of("Split right").unwrap();
    c.click(col + 1, row);
    c.wait_until("a divider down the middle", |c| c.lines()[10].contains('│'));
    c.right_click(20, 10);
    c.wait_for("Split down");
    c.send(b"\x1b[B\r");
    // (The menu's own border is drawn with the same line: it has to be gone.)
    c.wait_until("a divider across the left pane", |c| !c.text().contains("Split down") && c.text().contains('─'));
    assert!(c.column_of("─").unwrap() < 50, "the pane that was right-clicked is the one that split");

    // Escape closes a menu without doing anything.
    c.right_click(20, 5);
    c.wait_for("Close pane");
    c.send(b"\x1b");
    c.wait_until("the menu to close", |c| !c.text().contains("Close pane"));
}

#[test]
fn what_the_prefix_key_offers_can_be_clicked() {
    let sb = Sandbox::new();
    // Wide enough for the whole hint line.
    let mut c = sb.attach("main", 280, 24);
    c.wait_for("ready$");

    // The hint line outlasts a slow reader, and each entry is a button.
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    let hints = c.lines()[23].clone();
    for entry in ["c new tab", "R remote tab", "A agents", "| split right", "- split down", "z zoom", "x close", ", rename", "d detach", "? help", "1-9 tab · arrows pane"] {
        assert!(hints.contains(entry), "{entry:?} in {hints:?}");
    }
    std::thread::sleep(Duration::from_secs(4));
    assert!(c.lines()[23].contains("PREFIX"), "the hint line is still there after four seconds");
    let (col, row) = c.position_of("split right").unwrap();
    c.click(col + 2, row);
    c.wait_until("a divider down the middle", |c| c.lines()[10].contains('│'));
    c.wait_until("the hint line to go", |c| !c.text().contains("PREFIX"));

    // A click somewhere else lets go of the prefix: the next key goes to the shell.
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.click(120, 10);
    c.wait_until("the hint line to go", |c| !c.text().contains("PREFIX"));
    c.send(b"echo typed-$((2+3))\r");
    c.wait_for("typed-5");
    assert!(c.lines()[0].contains(" 1 ") && !c.lines()[0].contains(" 2 "), "no tab was opened: {:?}", c.lines()[0]);

    // The menu button on the status bar lists the same things, without the prefix key.
    let (col, row) = c.position_of("≡ menu").unwrap();
    assert_eq!(row, 23);
    c.click(col + 2, row);
    c.wait_for("Split down");
    let menu = c.text();
    for entry in ["New tab", "Split right", "Zoom pane", "Close pane", "Rename tab", "Talk to the agent", "Find in scrollback", "Choose a theme", "Detach", "^B c", "^B ?"] {
        assert!(menu.contains(entry), "{entry:?} in the menu:\n{menu}");
    }
    assert!(c.lines()[23].contains("SHELL"), "the menu sits above the status bar");
    let (col, row) = c.position_of("Zoom pane").unwrap();
    c.click(col + 2, row);
    c.wait_for("zoomed · 1 of 2 panes");
    assert!(!c.text().contains("Split down"), "the menu is gone");

    // Open again: the entry now undoes the zoom, and a key picks an entry too.
    let (col, row) = c.position_of("≡ menu").unwrap();
    c.click(col + 2, row);
    c.wait_for("Unzoom pane");
    c.send(b"z");
    c.wait_until("the zoom to end", |c| !c.text().contains("zoomed"));
    let (col, row) = c.position_of("≡ menu").unwrap();
    c.click(col + 2, row);
    c.wait_for("New tab");
    let (col, row) = c.position_of("New tab").unwrap();
    c.click(col + 2, row);
    c.wait_until("a second tab", |c| c.lines()[0].contains(" 2 "));

    // On a narrow terminal the hint line shows what fits and offers the rest.
    c.resize(80, 24);
    c.wait_until("the status bar at the new width", |c| c.lines()[23].trim_end().ends_with("≡ menu") && c.lines()[23].chars().count() <= 80);
    c.send(CTRL_B);
    c.wait_for("≡ more");
    assert!(c.lines()[23].contains("c new tab") && !c.lines()[23].contains("? help"), "{:?}", c.lines()[23]);
    let (col, row) = c.position_of("≡ more").unwrap();
    c.click(col + 2, row);
    c.wait_for("Choose a model");
    assert!(!c.text().contains("PREFIX"));
    let (col, row) = c.position_of("Detach").unwrap();
    c.click(col + 2, row);
    c.wait_exit();
    let listing = sb.run(&["ls"]);
    assert!(listing.contains("main") && listing.contains("2 tabs") && listing.contains("detached"), "{listing}");
}

/// Was this text put on the clipboard (as the client asks its terminal to)?
fn on_clipboard(c: &Client, text: &str) -> bool {
    use base64::Engine;
    c.raw().contains(&format!("52;c;{}", base64::engine::general_purpose::STANDARD.encode(text)))
}

/// Every text the client asked its terminal to put on the clipboard.
fn clipboard(c: &Client) -> Vec<String> {
    use base64::Engine;
    c.raw()
        .split("52;c;")
        .skip(1)
        .filter_map(|rest| base64::engine::general_purpose::STANDARD.decode(rest.split(['\x07', '\x1b']).next()?).ok())
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .collect()
}

/// A stand-in editor: it says what it was asked to open and shows the
/// start of it, then waits for Enter.
fn stand_in_editor(sb: &Sandbox) -> String {
    use std::os::unix::fs::PermissionsExt;
    let editor = sb.root.join("editor.sh");
    std::fs::write(&editor, "#!/bin/sh\necho \"opened $*\"\nfor a; do last=$a; done\nhead -n 3 \"$last\" | sed 's/^/| /'\nread x\n").unwrap();
    std::fs::set_permissions(&editor, std::fs::Permissions::from_mode(0o755)).unwrap();
    editor.to_string_lossy().into_owned()
}

#[test]
fn a_file_a_pane_names_opens_in_the_editor_at_its_line() {
    let sb = Sandbox::new();
    let editor = stand_in_editor(&sb);
    let c = sb.attach_env("main", 120, 30, &[("EDITOR", &editor)]);
    c.wait_for("ready$");
    c.send(b"mkdir -p src && printf 'one\\ntwo\\nthree\\n' > src/lib.rs && clear && echo src/lib.rs:2:5: warning\r");
    c.wait_until("the line printed", |c| c.lines().iter().any(|l| l.starts_with("src/lib.rs:2:5: warning")));
    let (col, row) = c.position_of("src/lib.rs:2:5: warning").unwrap();
    // Pointing at it says which file, and where in it.
    c.hover(col + 3, row);
    c.wait_until("the file in the status bar", |c| c.lines()[29].contains("src/lib.rs:2:5") && c.lines()[29].contains("to open"));
    // A word that is no file is nothing.
    c.hover(col + 16, row);
    c.wait_until("the status bar back", |c| !c.lines()[29].contains("to open"));
    // Ctrl+click: the editor, beside it, at the line.
    c.ctrl_click(col + 3, row);
    c.wait_for("opened +2 ");
    c.wait_for("| one");
    assert!(c.text().contains("src/lib.rs") && c.lines()[5].contains('│'), "{}", c.text());
    // Its pane closes when it ends.
    c.send(b"\r");
    c.wait_until("the editor's pane to close", |c| !c.text().contains("opened +2"));
    // The right-click menu opens it too, or copies its path.
    c.right_click(col + 3, row);
    c.wait_for("Open in editor");
    let (mc, mr) = c.position_of("Copy path").unwrap();
    c.click(mc + 1, mr);
    c.wait_until("the path copied", |c| clipboard(c).iter().any(|t| t.ends_with("/home/src/lib.rs")));
}

#[test]
fn a_commands_output_is_copied_whole_and_prompts_are_gone_between() {
    let sb = Sandbox::new();
    let editor = stand_in_editor(&sb);
    let c = sb.attach_env("main", 100, 24, &[("EDITOR", &editor)]);
    c.wait_for("ready$");
    c.send(b"printf 'alpha\\nbeta\\ngamma\\n'\r");
    c.wait_until("the output", |c| c.lines().iter().any(|l| l == "gamma"));
    let row = c.lines().iter().position(|l| l == "beta").unwrap();
    c.right_click(2, row);
    c.wait_for("Copy this command's output");
    let (mc, mr) = c.position_of("Copy this command's output").unwrap();
    c.click(mc + 1, mr);
    c.wait_until("the output copied", |c| clipboard(c).iter().any(|t| t.trim_end() == "alpha\nbeta\ngamma"));
    c.wait_for("(3 lines)");
    c.right_click(2, row);
    c.wait_for("Copy it with the command");
    let (mc, mr) = c.position_of("Copy it with the command").unwrap();
    c.click(mc + 1, mr);
    c.wait_until("the command and its output copied", |c| clipboard(c).iter().any(|t| t.starts_with("ready$ printf") && t.trim_end().ends_with("gamma")));

    // From one prompt to the one before, with the mouse.
    c.send(b"seq 1 60\r");
    c.wait_until("the numbers", |c| c.lines().iter().any(|l| l == "60"));
    c.send(b"echo after\r");
    c.wait_until("the last command", |c| c.lines().iter().any(|l| l == "after"));
    c.right_click(30, 5);
    c.wait_for("Previous prompt");
    let (mc, mr) = c.position_of("Previous prompt").unwrap();
    c.click(mc + 1, mr);
    c.wait_until("the view at the prompt before", |c| c.lines()[1].contains("ready$ seq 1 60"));
    c.right_click(30, 5);
    c.wait_for("Next prompt");
    let (mc, mr) = c.position_of("Next prompt").unwrap();
    c.click(mc + 1, mr);
    c.wait_until("the view back at the end", |c| c.text().contains("ready$ echo after") && !c.lines()[1].contains("seq 1 60"));
    // And with the keyboard, in copy mode: `[` goes back a prompt at a time.
    c.send(CTRL_B);
    c.send(b"[");
    c.send(b"[[");
    c.wait_until("the prompt two back in view", |c| c.text().contains("ready$ seq 1 60"));
    c.send(b"q");
    c.wait_until("copy mode left", |c| c.text().contains("ready$ echo after"));

    // The whole history, in the editor, zoomed over the pane; the file is
    // only the user's, and goes with the editor.
    c.right_click(30, 5);
    c.wait_for("Open the history in my editor");
    let (mc, mr) = c.position_of("Open the history in my editor").unwrap();
    c.click(mc + 1, mr);
    c.wait_for("opened +");
    c.wait_for("| ready$ printf");
    let kept = |dir: &std::path::Path| std::fs::read_dir(dir).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("history-"))).collect::<Vec<_>>();
    let files = kept(&sb.runtime);
    assert_eq!(files.len(), 1, "{files:?}");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&files[0]).unwrap().permissions().mode() & 0o777, 0o600);
    c.send(b"\r");
    c.wait_until("the editor's pane to close", |c| !c.text().contains("opened +"));
    c.wait_until("the file to be gone", |_| kept(&sb.runtime).is_empty());
}

#[test]
fn scrollback_can_be_searched_and_copied_from_with_the_keyboard() {
    let sb = Sandbox::new();
    let c = sb.attach("main", 100, 24);
    c.wait_for("ready$");
    c.send(b"for i in $(seq 1 120); do echo \"row $i of Apples\"; done\r");
    c.wait_for("row 120 of Apples");

    // Prefix then / opens the search. It finds as you type, newest first:
    // row 1, rows 10 to 19 and rows 100 to 120 make 32.
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"/");
    c.wait_for("find:");
    c.send(b"row 1");
    c.wait_for("32 of 32");
    // Enter goes to the next older match, bringing it into view.
    for _ in 0..25 {
        c.send(b"\r");
    }
    c.wait_for("7 of 32");
    c.wait_for("row 15 of Apples");
    assert!(c.lines()[1].contains("find: row 1"), "the bar is on the pane's first row: {:?}", c.lines()[1]);
    assert!(!c.lines()[1].contains("row 15"), "the match is not hidden under the bar");
    // The arrows on the bar do the same with the mouse, and the arrow keys too.
    let newer = c.find_on_row(1, " ↓ ").unwrap() + 1;
    c.click(newer, 1);
    c.wait_for("8 of 32");
    let older = c.find_on_row(1, " ↑ ").unwrap() + 1;
    c.click(older, 1);
    c.wait_for("7 of 32");
    c.send(b"\x1b[B");
    c.wait_for("8 of 32");
    // Past the newest it starts again from the oldest.
    for _ in 0..25 {
        c.send(b"\x1b[B");
    }
    c.wait_for("1 of 32");

    // Small letters find capitals too; a capital in the text makes it exact.
    c.send(b"\x15apples");
    c.wait_for("of 121");
    c.send(b"\x15APPLES");
    c.wait_for("no match");
    // Escape closes the search and goes back to the newest output.
    c.send(b"\x1b");
    c.wait_until("the search to close", |c| !c.text().contains("find:"));
    c.wait_for("row 120 of Apples");
    c.send(b"echo back-$((3+4))\r");
    c.wait_for("back-7");

    // The same from the menu, with the mouse.
    let (col, row) = c.position_of("≡ menu").unwrap();
    c.click(col + 2, row);
    c.wait_for("Find in scrollback");
    let (col, row) = c.position_of("Find in scrollback").unwrap();
    c.click(col + 2, row);
    c.wait_for("find:");
    c.send(b"row 77");
    c.wait_for("1 of 1");
    c.wait_for("row 77 of Apples");
    let close = c.find_on_row(1, "✕").unwrap();
    c.click(close, 1);
    c.wait_until("the search to close", |c| !c.text().contains("find:"));
    // And from the pane's own menu.
    c.right_click(40, 10);
    c.wait_for("Find…");
    let (col, row) = c.position_of("Find…").unwrap();
    c.click(col + 1, row);
    c.wait_for("find:");
    c.send(b"\x1b");
    c.wait_until("the search to close", |c| !c.text().contains("find:"));

    // Copy mode: a cursor moved with the keyboard. Up one line from the
    // prompt, select the line and copy it.
    // (The word searched for further down is kept out of the command line
    // itself, so it is on screen exactly twice whatever `clear` leaves behind.)
    c.send(b"w=wo; clear; echo one t$w three; echo four five t$w\r");
    c.wait_for("four five two");
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"[");
    c.wait_for("COPY");
    c.send(b"k0v$y");
    c.wait_for("Copied 13 characters");
    assert!(on_clipboard(&c, "four five two"), "the line was copied");
    assert!(!c.text().contains("COPY"), "copying ends copy mode");

    // By words, with a search from inside copy mode: Enter keeps the
    // cursor on the match, and the selection runs from there.
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"[");
    c.wait_for("COPY");
    c.send(b"/two");
    c.wait_for("2 of 2");
    c.send(b"\rn");
    c.wait_for("1 of 2");
    c.send(b"n");
    c.wait_for("2 of 2");
    c.send(b"vey");
    c.wait_for("Copied 3 characters");
    assert!(on_clipboard(&c, "two"));

    // The keys of copy mode never reach the shell, and q leaves it.
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"[");
    c.wait_for("COPY");
    c.send(b"hjklwq");
    c.wait_until("copy mode to end", |c| !c.text().contains("COPY"));
    c.send(b"echo typed-$((4+5))\r");
    c.wait_for("typed-9");
    assert!(!c.text().contains("hjkl"), "{}", c.text());
}

/// The saved session of `name` in a sandbox: its directory.
fn saved_session(sb: &Sandbox, name: &str) -> PathBuf {
    sb.root.join("home/.local/share/astrum/sessions").join(name)
}

#[test]
fn a_stopped_session_comes_back_with_its_tabs_panes_and_scrollback() {
    let sb = Sandbox::new();
    let work = sb.root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let mut c = sb.attach("main", 101, 24);
    c.wait_for("ready$");
    // Tab 1: two panes side by side, each somewhere of its own, with output.
    c.send(format!("cd {} && printf '\\033[31mcrimson-%s\\033[0m\\n' text && seq 1 60\r", work.display()).as_bytes());
    c.wait_for("60");
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"|");
    c.wait_until("a prompt in the new pane", |c| c.column_of("ready$").is_some_and(|col| col > 50));
    c.send(b"cd / && echo right-$((5+5))\r");
    c.wait_for("right-10");
    // Tab 2, with a name.
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"c");
    c.wait_until("a second tab", |c| c.lines()[0].contains(" 2 "));
    c.wait_for("ready$");
    c.send(b"echo second-$((1+1))\r");
    c.wait_for("second-2");
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b",");
    c.send(b"notes\r");
    c.wait_until("the tab's new name", |c| c.lines()[0].contains("notes"));

    // Stopping the session keeps it on disk, for its owner only, and says so in the list.
    assert!(sb.run(&["kill", "-s", "main"]).contains("Stopped session `main`."));
    c.wait_exit();
    let dir = saved_session(&sb, "main");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
    assert_eq!(std::fs::metadata(dir.join("session.json")).unwrap().permissions().mode() & 0o777, 0o600);
    let listing = sb.run(&["ls"]);
    assert!(listing.contains("main") && listing.contains("2 tabs") && listing.contains("stopped") && listing.contains("brings them back"), "{listing}");

    // Started again, from somewhere else: the same tabs, the named one in front as it was.
    let mut c = sb.attach("main", 101, 24);
    c.wait_for("Restored 2 tabs");
    c.wait_until("both tabs", |c| c.lines()[0].contains(" 1 ") && c.lines()[0].contains("notes"));
    c.wait_for("second-2");
    c.wait_for("restored · as it was on");
    c.wait_for("ready$");
    // The first tab has its two panes, each where it was, with what it showed.
    let tab1 = c.find_on_row(0, " 1 ").unwrap() + 1;
    c.click(tab1, 0);
    c.wait_for("right-10");
    c.wait_until("a divider down the middle", |c| c.lines()[10].chars().nth(50) == Some('│'));
    assert!(c.column_of("right-10").unwrap() > 50, "the right pane is on the right");
    // The keyboard is in the right pane, as before, and its shell is in /.
    c.send(b"echo here-$PWD-$((2+2))\r");
    c.wait_for("here-/-4");
    // The left pane is in its directory with its scrollback: search finds
    // the first line, long since scrolled away, still in red.
    c.click(10, 10);
    c.send(b"echo left-$(basename $PWD)\r");
    c.wait_for("left-work");
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"/");
    c.wait_for("find:");
    c.send(b"crimson-text");
    c.wait_for("1 of 1");
    assert!(c.text().contains("crimson-text\n1\n2") || c.lines().iter().any(|l| l.starts_with("crimson-text")), "{}", c.text());
    c.send(b"\x1b");

    // Closing a tab is remembered too; closing the last shell ends the
    // session for good, and nothing of it is kept.
    assert!(sb.run(&["kill", "-s", "main"]).contains("Stopped"));
    c.wait_exit();
    let mut c = sb.attach("main", 101, 24);
    c.wait_for("Restored 2 tabs");
    c.wait_until("the restored shells", |c| c.text().matches("ready$").count() >= 1 && c.text().contains("restored ·"));
    c.close_every_shell();
    assert!(c.raw().contains("session ended"));
    assert!(!dir.exists(), "a session whose shells were all closed leaves nothing saved");
    assert!(sb.run(&["ls"]).contains("No sessions are running. Start one"));
    let c = sb.attach("main", 101, 24);
    c.wait_for("ready$");
    assert!(!c.text().contains("Restored") && !c.lines()[0].contains(" 2 "), "{}", c.text());
}

#[test]
fn restoring_can_be_limited_or_turned_off_and_saved_tabs_discarded() {
    // Layout only: the tabs come back, what was on screen does not, and none of it is on disk.
    let sb = Sandbox::new();
    sb.write_config("restore = \"layout\"\n");
    let mut c = sb.attach("main", 90, 24);
    c.wait_for("ready$");
    c.send(b"echo secret-$((40+2))\r");
    c.wait_for("secret-42");
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"c");
    c.wait_until("a second tab", |c| c.lines()[0].contains(" 2 "));
    assert!(sb.run(&["kill", "-s", "main"]).contains("Stopped"));
    c.wait_exit();
    let dir = saved_session(&sb, "main");
    let files: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(files, vec!["session.json".to_string()], "only the layout is kept");
    let mut c = sb.attach("main", 90, 24);
    c.wait_for("Restored 2 tabs");
    let tab1 = c.find_on_row(0, " 1 ").unwrap() + 1;
    c.click(tab1, 0);
    c.wait_for("ready$");
    assert!(!c.text().contains("secret-42") && !c.text().contains("restored ·"), "{}", c.text());

    // --forget stops the session and discards its tabs.
    let out = sb.run(&["kill", "-s", "main", "--forget"]);
    assert!(out.contains("Stopped session `main` and discarded its saved tabs."), "{out}");
    c.wait_exit();
    assert!(!dir.exists());
    // It also discards the tabs of a session that is not running.
    let mut c = sb.attach("main", 90, 24);
    c.wait_for("ready$");
    assert!(!c.text().contains("Restored"));
    assert!(sb.run(&["kill", "-s", "main"]).contains("Stopped"));
    c.wait_exit();
    assert!(dir.exists());
    let out = sb.run(&["kill", "-s", "main", "--forget"]);
    assert!(out.contains("Discarded the saved tabs of session `main`."), "{out}");
    assert!(!dir.exists());

    // Off: nothing is saved at all.
    let sb = Sandbox::new();
    sb.write_config("restore = \"off\"\n");
    let mut c = sb.attach("main", 90, 24);
    c.wait_for("ready$");
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"c");
    c.wait_until("a second tab", |c| c.lines()[0].contains(" 2 "));
    assert!(sb.run(&["kill", "-s", "main"]).contains("Stopped"));
    c.wait_exit();
    assert!(!saved_session(&sb, "main").exists());
    let c = sb.attach("main", 90, 24);
    c.wait_for("ready$");
    assert!(!c.lines()[0].contains(" 2 ") && !c.text().contains("Restored"));
}

/// The number printed after `label` on screen, e.g. a process id. Waits
/// for it: the label is on screen as soon as the command is typed, the
/// number only once the command has run.
fn number_after(c: &Client, label: &str) -> i32 {
    let find = |text: &str| -> Option<i32> {
        text.rmatch_indices(label).find_map(|(at, _)| {
            let digits: String = text[at + label.len()..].chars().take_while(|ch| ch.is_ascii_digit()).collect();
            digits.parse().ok()
        })
    };
    c.wait_until(&format!("a number after {label}"), |c| find(&c.text()).is_some());
    find(&c.text()).unwrap()
}

#[test]
fn another_session_is_reached_from_inside_one_by_mouse() {
    let sb = Sandbox::new();
    let c = sb.attach("main", 120, 30);
    c.wait_for("ready$");
    let other = sb.attach("main", 120, 30);
    other.wait_for("ready$");
    let click_on = |c: &Client, text: &str| {
        c.wait_for(text);
        let (col, row) = c.position_of(text).unwrap();
        c.click(col + 1, row);
    };
    // The session's name on the tab bar opens the list of sessions.
    click_on(&c, "main ▾");
    c.wait_for("main (this one)");
    // A new one, by name: this terminal goes there.
    click_on(&c, "New session…");
    c.wait_for("Its name, and a folder");
    c.send(b"other\r");
    c.wait_until("this terminal in the new session", |c| c.lines()[0].contains(" other ▾") && c.text().contains("ready$"));
    // Only the terminal that asked has gone; the session it left is still running.
    std::thread::sleep(Duration::from_millis(300));
    assert!(other.lines()[0].contains(" main ▾"), "{}", other.lines()[0]);
    let listing = sb.run(&["ls"]);
    assert!(listing.contains("main ") && listing.contains("other "), "{listing}");
    // And back, from the list.
    click_on(&c, "other ▾");
    click_on(&c, "Back to main");
    c.wait_until("back in main", |c| c.lines()[0].contains(" main ▾"));
    // Stopping one is asked about first; one that is stopped can be forgotten.
    c.send(CTRL_B);
    c.send(b"S");
    c.wait_until("the other session listed, running", |c| c.text().contains("detached · up"));
    click_on(&c, " Stop ");
    c.wait_for("Stop other?");
    click_on(&c, " Yes ");
    c.wait_until("the other session stopped and saved", |c| c.text().contains("stopped ·") && c.text().contains(" Forget "));
    let listing = sb.run(&["ls"]);
    assert!(listing.lines().any(|l| l.starts_with("other ") && l.contains("stopped")), "{listing}");
    click_on(&c, " Forget ");
    c.wait_for("Forget other?");
    click_on(&c, " Yes ");
    c.wait_until("it to be gone from the list", |c| !c.text().contains("stopped ·"));
    c.send(b"\x1b");
    c.wait_until("the list closed", |c| !c.text().contains("New session…"));
}

#[test]
fn what_was_running_is_offered_again_after_a_restore() {
    let sb = Sandbox::new();
    let mut c = sb.attach("main", 110, 24);
    c.wait_for("ready$");
    c.send(b"echo ran >> runs.txt; sleep 300\r");
    c.wait_until("it to be running", |c| c.text().contains("sleep 300"));
    // A command line with a secret in it is not kept.
    c.send(CTRL_B);
    c.send(b"c");
    c.wait_until("a second tab", |c| c.lines()[0].contains(" 2 "));
    c.send(b"sleep 300 --token=ghp_0123456789abcdefghij0123456789abcdef\r");
    c.wait_until("that one running too", |c| c.text().contains("--token="));
    std::thread::sleep(Duration::from_millis(300));
    assert!(sb.run(&["kill", "-s", "main"]).contains("Stopped session `main`."));
    c.wait_exit();
    let saved = std::fs::read_to_string(saved_session(&sb, "main").join("session.json")).unwrap();
    assert!(saved.contains("\"running\": \"echo ran >> runs.txt; sleep 300\"") && !saved.contains("ghp_"), "{saved}");

    // Started again: it says what was running, and offers it; nothing runs by itself.
    let c = sb.attach("main", 110, 24);
    c.wait_for("Restored 2 tabs");
    let runs = || std::fs::read_to_string(sb.root.join("home/runs.txt")).unwrap_or_default().lines().count();
    let tab1 = c.find_on_row(0, " 1 ").unwrap() + 1;
    c.click(tab1, 0);
    c.wait_for("was running: echo ran >> runs.txt; sleep 300");
    c.wait_for("run again");
    assert_eq!(runs(), 1);
    let (col, row) = c.position_of("run again").unwrap();
    c.click(col + 2, row);
    c.wait_until("it to have run again", |_| runs() == 2);
    c.wait_until("the offer gone", |c| !c.lines()[23].contains("run again"));
    // The other tab offers nothing.
    let tab2 = c.find_on_row(0, " 2 ").unwrap() + 1;
    c.click(tab2, 0);
    c.wait_for("ready$");
    std::thread::sleep(Duration::from_millis(300));
    assert!(!c.text().contains("was running") && !c.lines()[23].contains("run again"), "{}", c.text());
}

#[test]
fn claude_code_is_offered_its_own_conversation_again_and_resumed_unasked_only_when_told_to() {
    let sb = Sandbox::new();
    let home = sb.root.join("home");
    // A stand-in for Claude Code: it keeps the file the real one keeps
    // while it runs, and notes what it was started with.
    std::fs::create_dir_all(home.join("bin")).unwrap();
    let script = r#"#!/bin/sh
id="conv-${S:-idle}"; prev=
for a in "$@"; do [ "$prev" = --resume ] && id=$a; prev=$a; done
mkdir -p "$CLAUDE_CONFIG_DIR/sessions"
printf '{"pid":%d,"sessionId":"%s","status":"%s","kind":"interactive"}' $$ "$id" "${S:-idle}" > "$CLAUDE_CONFIG_DIR/sessions/$$.json"
echo "started: $*" >> "$HOME/claude-runs.txt"
echo "claude is up as $id"
sleep 300
"#;
    std::fs::write(home.join("bin/claude"), script).unwrap();
    std::fs::set_permissions(home.join("bin/claude"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    std::fs::write(home.join(".bash_profile"), "PS1='ready$ '\nexport PATH=\"$HOME/bin:$PATH\"\n").unwrap();
    let config = home.join(".claude").to_string_lossy().into_owned();
    let env = [("CLAUDE_CONFIG_DIR", config.as_str())];
    let runs = || std::fs::read_to_string(home.join("claude-runs.txt")).unwrap_or_default().lines().map(str::to_string).collect::<Vec<_>>();
    let tab = |c: &Client, n: usize| c.click(c.find_on_row(0, &format!(" {n} ")).unwrap() + 1, 0);

    // Two of them in the same directory: one at work, one waiting for its user.
    let mut c = sb.attach_env("main", 140, 24, &env);
    c.wait_for("ready$");
    c.send(b"S=busy claude --model opus 'do the work'\r");
    c.wait_for("claude is up as conv-busy");
    c.send(CTRL_B);
    c.send(b"c");
    c.wait_until("a second tab", |c| c.lines()[0].contains(" 2 "));
    c.wait_for("ready$");
    c.send(b"claude\r");
    c.wait_for("claude is up as conv-idle");
    std::thread::sleep(Duration::from_millis(300));
    assert!(sb.run(&["kill", "-s", "main"]).contains("Stopped session `main`."));
    c.wait_exit();
    let saved = std::fs::read_to_string(saved_session(&sb, "main").join("session.json")).unwrap();
    assert!(saved.contains("conv-busy") && saved.contains("conv-idle"), "{saved}");

    // Started again: each is offered its own conversation, and nothing runs by itself.
    let mut c = sb.attach_env("main", 140, 24, &env);
    c.wait_for("Restored 2 tabs");
    // (The second tab is in front, as it was. It is not clicked: its place
    // on the bar moves while the tabs before it are still being named.)
    c.wait_for("was running: claude --resume conv-idle");
    tab(&c, 1);
    c.wait_for("was running: claude --model opus --resume conv-busy");
    c.wait_for("run again");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(runs().len(), 2, "{:?}", runs());
    // Taken up, the one that was at work is told to go on.
    let (col, row) = c.position_of("run again").unwrap();
    c.click(col + 2, row);
    c.wait_until("it to have been resumed", |_| runs().len() == 3);
    assert_eq!(runs().last().unwrap(), "started: --model opus --resume conv-busy The system was interrupted. Please continue with the previous work.");

    // Told to resume by itself: both come back unasked, each with its own,
    // the one not taken up before as well. The one that now waits is told nothing.
    std::thread::sleep(Duration::from_millis(300));
    assert!(sb.run(&["kill", "-s", "main"]).contains("Stopped session `main`."));
    c.wait_exit();
    sb.write_config("resume_claude = \"auto\"\n");
    let c = sb.attach_env("main", 140, 24, &env);
    c.wait_for("Restored 2 tabs");
    c.wait_until("both resumed", |_| runs().len() == 5);
    let mut last: Vec<String> = runs()[3..].to_vec();
    last.sort();
    assert_eq!(last, ["started: --model opus --resume conv-busy", "started: --resume conv-idle"]);
}

#[test]
fn a_running_session_moves_onto_a_new_astrum_with_everything_still_running() {
    let sb = Sandbox::new();
    std::fs::write(sb.root.join("home/notes.txt"), (1..=200).map(|n| format!("note line {n}\n")).collect::<String>()).unwrap();
    let mut c = sb.attach("main", 110, 150);
    c.wait_for("ready$");
    // Tab 1: a shell with something only it knows, and a job counting in
    // the background, a line every few hundredths of a second, all through
    // the move. Tab 2: a full-screen program. A third pane beside it.
    c.send(b"kept=only-this-shell; echo shell-$$\r");
    c.wait_until("the shell's number", |c| c.lines().iter().any(|l| l.starts_with("shell-")));
    let shell = c.lines().iter().find(|l| l.starts_with("shell-")).unwrap().clone();
    c.send(CTRL_B);
    c.send(b"c");
    c.wait_until("a second tab", |c| c.lines()[0].contains(" 2 "));
    c.send(b"less notes.txt\r");
    c.wait_for("note line 40");
    c.send(CTRL_B);
    c.send(b"|");
    c.wait_until("a pane beside it", |c| c.column_of("ready$").is_some_and(|col| col > 40));
    c.send(b"cd /tmp && echo right-pane\r");
    c.wait_until("the pane beside", |c| c.lines().iter().any(|l| l.ends_with("right-pane")));
    c.send(CTRL_B);
    c.send(b"1");
    c.wait_for(&shell);
    c.send(b"i=0; while [ $i -lt 120 ]; do i=$((i+1)); echo tick-$i-; sleep 0.025; done\r");
    c.wait_for("tick-20-");

    let before = sb.run(&["ls"]);
    let said = sb.run(&["upgrade", "-s", "main", "--force"]);
    assert!(said.contains("Session `main` now runs Astrum") && said.contains("kept running"), "{said}");
    // The terminal that was attached is attached again, by itself, to the
    // same session, and says what happened.
    c.wait_for("Everything in it kept running");
    c.wait_for("tick-120-");
    c.wait_until("the prompt back", |c| c.lines().iter().rev().find(|l| !l.is_empty() && !l.contains("SHELL")).is_some_and(|l| l.starts_with("ready$")));
    // Not a line the loop wrote was lost on the way, and none came twice.
    let ticks: Vec<String> = c.lines().iter().filter(|l| l.starts_with("tick-")).cloned().collect();
    let want: Vec<String> = (1..=120).map(|n| format!("tick-{n}-")).collect();
    assert_eq!(ticks, want, "{}", c.text());
    // The shell is the same shell: its number, and what only it knew.
    c.send(b"echo again-$kept-shell-$$\r");
    c.wait_for(&format!("again-only-this-shell-{shell}"));
    // The other tab: the full-screen program is still there, drawn, and takes keys.
    c.send(CTRL_B);
    c.send(b"2");
    c.wait_for("note line 40");
    assert!(c.text().contains("right-pane") && c.lines()[10].contains('│'), "{}", c.text());
    c.send(CTRL_B);
    c.send(b"\x1b[D");
    c.send(b"G");
    c.wait_for("note line 200");
    c.send(b"q");
    c.wait_until("less gone, its shell's prompt back", |c| !c.text().contains("note line 200"));
    // It is one session still, with its tabs; and it can be moved again.
    let after = sb.run(&["ls"]);
    assert_eq!(before.split("up").next(), after.split("up").next(), "{before}\n{after}");
    assert!(sb.run(&["upgrade", "-s", "main"]).contains("already runs Astrum"));
    let said = sb.run(&["upgrade", "-s", "main", "--force"]);
    assert!(said.contains("now runs Astrum"), "{said}");
    c.wait_for("Everything in it kept running");
    c.send(CTRL_B);
    c.send(b"1");
    c.send(b"echo third-$kept\r");
    c.wait_for("third-only-this-shell");
    // Nothing of the handover is left lying about.
    assert!(!std::fs::read_dir(&sb.runtime).unwrap().flatten().any(|e| e.file_name().to_string_lossy().ends_with(".handover")));
    assert!(sb.run(&["kill", "-s", "main", "--forget"]).contains("Stopped"));
    c.wait_exit();
}

#[test]
fn a_newer_astrum_installed_is_offered_and_taken_with_a_click() {
    let sb = Sandbox::new();
    // (This terminal's astrum says it is a newer one than the session runs.)
    let c = sb.attach_env("main", 130, 30, &[("ASTRUM_TEST_INSTALLED_VERSION", "99.0.0")]);
    c.wait_for("ready$");
    c.wait_for("99.0.0 installed");
    c.send(b"here=still\r");
    let click_on = |text: &str| {
        c.wait_for(text);
        let (col, row) = c.position_of(text).unwrap();
        c.click(col + 1, row);
    };
    click_on("upgrade");
    c.wait_for("Not now");
    click_on("Move this session onto Astrum 99.0.0");
    c.wait_for("Everything in it kept running");
    c.send(b"echo it-is-$here\r");
    c.wait_for("it-is-still");
    // Turned down, the offer goes.
    click_on("upgrade");
    click_on("Not now");
    c.wait_until("the offer gone", |c| !c.lines()[29].contains("installed"));
}

#[test]
fn a_session_is_not_moved_when_it_should_not_be() {
    let (sb, _) = agent_sandbox("ask");
    let c = sb.attach("main", 120, 30);
    c.wait_for("ready$");
    // Not while an agent is waiting for an answer.
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"TOOLCALL run_command {\"command\":\"true\"}\r");
    c.wait_for("Run this command?");
    let said = sb.run(&["upgrade", "-s", "main", "--force"]);
    assert!(said.contains("The agent in tab 1 is at work"), "{said}");
    // The session is as it was: the question is still there to answer.
    c.send(b"n");
    c.wait_for("What should the agent do instead?");
    // Nor a session that is not running.
    assert!(sb.run(&["upgrade", "-s", "nowhere"]).contains("is not running"));
    c.send(b"never mind\r");
    c.wait_for("Verdict: the tool answered.");
    c.send(CTRL_SPACE);
    c.wait_until("the shell again", |c| c.lines()[29].contains("SHELL"));
    c.send(b"mine=kept\r");
    // Nor onto a program that is not an Astrum that takes sessions over.
    let said = sb.run_with(&["upgrade", "-s", "main"], &[("ASTRUM_TEST_UPGRADE_EXE", "/bin/echo")]);
    assert!(said.contains("is not an Astrum that can take a running session over"), "{said}");
    // One that says it can, and then cannot read what the session wrote
    // down, is found out before anything is given up: the session carries
    // on as it was, its terminal attached again, and says so.
    use std::os::unix::fs::PermissionsExt;
    let liar = sb.root.join("liar.sh");
    std::fs::write(&liar, "#!/bin/sh\n[ $# = 1 ] && echo 'astrum-takes 1 99.0.0' || exit 1\n").unwrap();
    std::fs::set_permissions(&liar, std::fs::Permissions::from_mode(0o755)).unwrap();
    let said = sb.run_with(&["upgrade", "-s", "main"], &[("ASTRUM_TEST_UPGRADE_EXE", &liar.to_string_lossy())]);
    assert!(said.contains("could not be moved onto Astrum 99.0.0, and carries on as it was"), "{said}");
    c.wait_for("could not be moved onto the new Astrum");
    c.send(b"echo it-is-$mine\r");
    c.wait_for("it-is-kept");
    assert!(!std::fs::read_dir(&sb.runtime).unwrap().flatten().any(|e| e.file_name().to_string_lossy().ends_with(".handover")));
    // One that is gone by the time the session would become it (taken away
    // in the middle of an install, say): the same, at the very last step.
    let gone = sb.root.join("gone.sh");
    std::fs::write(&gone, "#!/bin/sh\nif [ $# = 1 ]; then echo 'astrum-takes 1 99.0.0'; else echo ok; rm \"$0\"; fi\n").unwrap();
    std::fs::set_permissions(&gone, std::fs::Permissions::from_mode(0o755)).unwrap();
    let said = sb.run_with(&["upgrade", "-s", "main"], &[("ASTRUM_TEST_UPGRADE_EXE", &gone.to_string_lossy())]);
    assert!(said.contains("could not be moved onto Astrum 99.0.0, and carries on as it was"), "{said}");
    c.wait_for("starting the new Astrum");
    // It is whole: a terminal that goes away without a word while the
    // session is writing to it does not take the session with it.
    c.send(b"i=0; while [ $i -lt 200 ]; do i=$((i+1)); echo line-$i; sleep 0.01; done\r");
    {
        let mut other = sb.attach("main", 100, 30);
        other.wait_for("line-");
        other.child.kill().unwrap();
    }
    c.wait_for("line-200");
    c.send(b"clear; echo whole-$mine\r");
    c.wait_for("whole-kept");
    // And after that it can still be moved for real.
    assert!(sb.run(&["upgrade", "-s", "main", "--force"]).contains("now runs Astrum"));
    c.wait_for("Everything in it kept running");
    c.send(b"echo once-more-$mine\r");
    c.wait_for("once-more-kept");
}

#[test]
fn a_terminal_that_only_watches_sees_everything_and_changes_nothing() {
    let sb = Sandbox::new();
    // There has to be a session to watch: watching starts none.
    let out = sb.run(&["-s", "main", "--watch"]);
    assert!(out.contains("needs to run in a terminal") || out.contains("nothing to watch"), "{out}");
    let mut nobody = sb.attach_env("main", 100, 30, &[("TEST_WATCH", "1")]);
    nobody.wait_exit();
    assert!(nobody.raw().contains("is not running: there is nothing to watch"), "{}", nobody.raw());
    assert!(!sb.run(&["ls"]).contains("main "), "watching started no session");

    let c = sb.attach("main", 120, 30);
    c.wait_for("ready$");
    c.send(b"echo typed-by-the-owner\r");
    c.wait_until("the owner's line", |c| c.lines().iter().any(|l| l == "typed-by-the-owner"));
    c.send(CTRL_B);
    c.send(b"c");
    c.wait_until("a second tab", |c| c.lines()[0].contains(" 2 "));
    c.wait_for("ready$");
    c.send(b"echo in-the-second-tab\r");
    c.wait_until("the second tab's line", |c| c.lines().iter().any(|l| l == "in-the-second-tab"));

    // A smaller terminal watches. It sees the tab in front, and says what it is.
    let mut w = sb.attach_env("main", 90, 24, &[("TEST_WATCH", "1")]);
    w.wait_for("in-the-second-tab");
    w.wait_for("watching · read only");
    // The owner's terminal is as it was: same size, still its own.
    std::thread::sleep(Duration::from_millis(300));
    assert!(drawn_at_width(&c, 120) && c.lines()[29].contains("SHELL"), "{}", c.text());
    // Nothing it types, pastes or clicks reaches the session.
    w.send(b"echo typed-by-the-watcher\r");
    w.send(b"\x1b[200~echo pasted-by-the-watcher\n\x1b[201~");
    w.send(CTRL_SPACE);
    w.send(b"hello agent\r");
    w.right_click(10, 5);
    w.click(10, 5);
    let (col, row) = w.position_of("+").unwrap();
    w.click(col, row);
    w.send(CTRL_B);
    w.send(b"c");
    std::thread::sleep(Duration::from_millis(400));
    assert!(!c.lines()[0].contains(" 3 ") && !w.lines()[0].contains(" 3 "), "no tab was opened: {}", c.lines()[0]);
    w.send(CTRL_B);
    w.send(b"x");
    w.resize(80, 20);
    std::thread::sleep(Duration::from_millis(600));
    for t in [&c, &w] {
        let text = t.text();
        assert!(!text.contains("watcher") && !text.contains("hello agent") && !text.contains("Split right"), "{text}");
        assert!(t.lines()[0].contains(" 2 ") && !t.lines()[0].contains(" 3 "), "{}", t.lines()[0]);
    }
    assert!(c.lines()[29].contains("SHELL") && !c.text().contains("Astrum agent"), "{}", c.text());
    // No shell was given the watcher's size, when it joined or when it changed.
    c.send(b"echo size-$(stty size | tr ' ' x)\r");
    c.wait_until("the shell's size", |c| c.lines().iter().any(|l| l.starts_with("size-")));
    assert!(c.lines().iter().any(|l| l == "size-28x120"), "{}", c.text());
    // What the owner copies does not go to the watcher's clipboard.
    c.send(b"printf '\\033]52;c;%s\\007' \"$(printf owners-secret | base64)\"\r");
    c.wait_until("the owner's clipboard", |c| on_clipboard(c, "owners-secret"));
    std::thread::sleep(Duration::from_millis(300));
    assert!(!on_clipboard(&w, "owners-secret"), "the watcher was sent the owner's clipboard");
    // It sees what the owner does, as it happens.
    c.send(b"echo both-see-this\r");
    w.wait_until("the owner's new line", |w| w.lines().iter().any(|l| l == "both-see-this"));
    // It can look at another tab, by a click or the keys, without moving the owner.
    let tab1 = w.find_on_row(0, " 1 ").unwrap() + 1;
    w.click(tab1, 0);
    w.wait_until("the first tab, for the watcher", |w| w.lines().iter().any(|l| l == "typed-by-the-owner"));
    std::thread::sleep(Duration::from_millis(200));
    assert!(c.lines().iter().any(|l| l == "both-see-this"), "the owner stays where it was:\n{}", c.text());
    // The owner leaves and comes back while the watcher looks at the other
    // tab: the owner is where it was, not where the watcher went, and its
    // shells are still its size.
    c.send(CTRL_B);
    c.send(b"d");
    let mut c = c;
    c.wait_exit();
    std::thread::sleep(Duration::from_millis(300));
    w.send(b"echo typed-by-the-watcher-alone\r");
    let c = sb.attach("main", 120, 30);
    c.wait_until("the owner back on its tab", |c| c.lines().iter().any(|l| l == "both-see-this"));
    assert!(c.lines()[29].contains("SHELL") && !c.text().contains("watcher"), "{}", c.text());
    c.send(b"clear; echo size-$(stty size | tr ' ' x)\r");
    c.wait_until("the shell's size still", |c| c.lines().iter().any(|l| l == "size-28x120"));
    w.send(CTRL_B);
    w.send(b"n");
    w.wait_until("the second tab again", |w| w.lines().iter().any(|l| l == "size-28x120"));
    // It stays, still only watching, through a move onto a new Astrum.
    assert!(sb.run(&["upgrade", "-s", "main", "--force"]).contains("now runs Astrum"));
    c.wait_for("Everything in it kept running");
    c.send(b"echo after-the-move\r");
    w.wait_until("the watcher, back and watching", |w| w.text().contains("watching · read only") && w.lines().iter().any(|l| l == "after-the-move"));
    w.send(b"echo typed-by-the-watcher\r");
    std::thread::sleep(Duration::from_millis(300));
    assert!(!c.text().contains("watcher"), "{}", c.text());
    // And leaves by itself.
    w.send(CTRL_B);
    w.send(b"d");
    w.wait_exit();
    assert!(w.raw().contains("stopped watching session `main`"), "{}", w.raw());
    c.send(b"echo still-here\r");
    c.wait_until("the session carries on", |c| c.lines().iter().any(|l| l == "still-here"));
}

#[test]
fn the_shells_key_agent_is_that_of_the_terminal_attached_last() {
    let sb = Sandbox::new();
    std::fs::create_dir_all(&sb.runtime).unwrap();
    // Three logins' key agents: a socket each, as `ssh -A` leaves one.
    let agent = |name: &str| {
        let path = sb.runtime.join(name);
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        (listener, path.canonicalize().unwrap(), path.to_string_lossy().into_owned())
    };
    let (first_agent, first, first_env) = agent("first.sock");
    let (_second_agent, second, second_env) = agent("second.sock");
    let (_third_agent, _, third_env) = agent("third.sock");
    let link = sb.runtime.join("main.agent");
    let points_at = || std::fs::read_link(&link).ok();

    // The shells are given the session's own path, which leads to the
    // agent of the login that started it.
    let c = sb.attach_env("main", 100, 24, &[("SSH_AUTH_SOCK", &first_env)]);
    c.wait_for("ready$");
    c.send(b"echo agent=$SSH_AUTH_SOCK\r");
    c.wait_for(&format!("agent={}", link.display()));
    assert_eq!(points_at(), Some(first.clone()));

    // Another login attaches: its agent is the one now.
    let mut d = sb.attach_env("main", 100, 24, &[("SSH_AUTH_SOCK", &second_env)]);
    d.wait_for("ready$");
    c.wait_until("the link at the second login's agent", |_| points_at() == Some(second.clone()));

    // One that only watches changes nothing, and neither does one without an agent.
    let w = sb.attach_env("main", 100, 24, &[("TEST_WATCH", "1"), ("SSH_AUTH_SOCK", &third_env)]);
    w.wait_for("watching · read only");
    let gone = sb.runtime.join("no-such.sock").to_string_lossy().into_owned();
    let n = sb.attach_env("main", 100, 24, &[("SSH_AUTH_SOCK", &gone)]);
    n.wait_for("ready$");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(points_at(), Some(second.clone()));

    // The second login goes away: back to the first, which is still there.
    let pid = d.child.process_id().expect("client pid") as libc::pid_t;
    unsafe { libc::kill(pid, libc::SIGHUP) };
    d.wait_exit();
    c.wait_until("the link back at the first login's agent", |_| points_at() == Some(first.clone()));

    // A new tab has the same path as the old one: nothing to start over.
    c.send(CTRL_B);
    c.send(b"c");
    c.wait_until("a second tab", |c| c.lines()[0].contains(" 2 "));
    c.wait_for("ready$");
    c.send(b"echo again=$SSH_AUTH_SOCK\r");
    c.wait_for(&format!("again={}", link.display()));

    // With no agent left to point at, the link is left as it is.
    drop(first_agent);
    std::fs::remove_file(&first).unwrap();
    let pid = n.child.process_id().expect("client pid") as libc::pid_t;
    unsafe { libc::kill(pid, libc::SIGHUP) };
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(points_at(), Some(first));

    // A session started where there is no agent at all gives its shells
    // none: what a startup file does on finding none is not got in the way of.
    let bare = sb.attach_env("bare", 100, 24, &[("SSH_AUTH_SOCK", "")]);
    bare.wait_for("ready$");
    bare.send(b"echo agent=[$SSH_AUTH_SOCK]\r");
    bare.wait_for("agent=[]");
}

/// Run an astrum subcommand in the sandbox: what it printed, and its exit code.
fn run_code(sb: &Sandbox, args: &[&str]) -> (String, i32) {
    let mut cmd = Command::new(BIN);
    cmd.args(args).env_remove("ASTRUM").env_remove("ASTRUM_SESSION").env_remove("ASTRUM_PANE").env_remove("ASTRUM_TAB");
    for (k, v) in sb.env() {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    (String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr), out.status.code().unwrap_or(-1))
}

#[test]
fn a_running_session_is_reached_from_the_command_line() {
    let sb = Sandbox::new();
    assert!(sb.run(&["list", "-s", "main"]).contains("is not running"));
    let c = sb.attach("main", 120, 30);
    c.wait_for("ready$");
    c.send(b"echo pane-is-$ASTRUM_PANE-\r");
    c.wait_until("the pane's id", |c| c.lines().iter().any(|l| l.starts_with("pane-is-") && l.len() > 9));
    let first = c.lines().iter().find(|l| l.starts_with("pane-is-")).unwrap().trim_start_matches("pane-is-").trim_end_matches('-').to_string();

    // What is typed from outside arrives in the pane, and Enter with it.
    assert_eq!(run_code(&sb, &["send", "-s", "main", "--enter", "echo sent-$((40+2))"]), (String::new(), 0));
    c.wait_until("what was sent, run", |c| c.lines().iter().any(|l| l == "sent-42"));
    // What the pane shows can be read; and everything it has kept.
    let (shown, _) = run_code(&sb, &["capture", "-s", "main", "--pane", &first]);
    assert!(shown.lines().any(|l| l == "sent-42") && shown.contains("ready$"), "{shown}");
    c.send(b"seq 1 80\r");
    c.wait_until("the numbers", |c| c.lines().iter().any(|l| l == "80"));
    let (screen, _) = run_code(&sb, &["capture", "-s", "main"]);
    let (history, _) = run_code(&sb, &["capture", "-s", "main", "--history"]);
    assert!(!screen.lines().any(|l| l == "3") && history.lines().any(|l| l == "3") && history.lines().any(|l| l == "80"), "{screen}");

    // A command in a pane of its own, beside this one: its id is printed,
    // it is listed, and the keyboard stays where it was.
    let (id, code) = run_code(&sb, &["run", "-s", "main", "--split", "right", "--pane", &first, "--", "sh", "-c", "echo in-the-new-pane; sleep 30"]);
    assert_eq!(code, 0, "{id}");
    let id = id.trim().to_string();
    assert!(id.parse::<u64>().is_ok() && id != first, "{id}");
    c.wait_until("the new pane, beside", |c| c.text().contains("in-the-new-pane") && c.lines()[5].contains('│'));
    c.send(b"clear; echo keyboard-stayed\r");
    c.wait_until("the keyboard still in the first pane", |c| c.lines().iter().any(|l| l.starts_with("keyboard-stayed")));
    let (json, _) = run_code(&sb, &["list", "-s", "main", "--json"]);
    let all: serde_json::Value = serde_json::from_str(&json).unwrap();
    let panes = all["tabs"][0]["panes"].as_array().unwrap();
    assert_eq!(panes.len(), 2, "{json}");
    assert!(panes.iter().any(|p| p["id"].to_string() == first && p["state"] == "prompt" && p["focused"] == true), "{json}");
    assert!(panes.iter().any(|p| p["id"].to_string() == id && p["focused"] == false), "{json}");
    let (text, _) = run_code(&sb, &["list", "-s", "main"]);
    assert!(text.contains("tab 1") && text.contains(&format!("pane {first}")) && text.contains("at the prompt"), "{text}");

    // Waited for, a command gives its exit code; and in a tab of its own
    // by default, which does not come to the front.
    let (out, code) = run_code(&sb, &["run", "-s", "main", "--wait", "--", "sh", "-c", "sleep 0.3; exit 7"]);
    assert_eq!((out.as_str(), code), ("", 7));
    assert!(c.lines().iter().any(|l| l.starts_with("keyboard-stayed")), "{}", c.text());
    // Kept, the pane stays when the command has ended, and says how.
    let (kept, _) = run_code(&sb, &["run", "-s", "main", "--keep", "--focus", "--", "sh", "-c", "echo kept-output; exit 3"]);
    c.wait_for("ended (exit 3)");
    assert!(c.text().contains("kept-output") && c.lines()[0].contains(" 2 "), "{}", c.text());
    c.send(b"\r");
    c.wait_until("the kept pane closed", |c| !c.lines()[0].contains(" 2 "));
    assert!(run_code(&sb, &["capture", "-s", "main", "--pane", kept.trim()]).0.contains("there is no pane"));

    // Inside the session, the session and the pane are the ones it is run
    // in: a script says it is waiting, from a tab that is then left.
    c.send(format!("clear; {BIN} status blocked 'Go ahead with the deploy?' --kind question; sleep 30\r").as_bytes());
    c.send(CTRL_B);
    c.send(b"c");
    c.wait_until("a second tab, and the first marked", |c| c.lines()[0].contains(" 2 ") && c.lines()[0].contains(" 1 ? "));
    c.wait_for("? 1 needs you");
    let (text, _) = run_code(&sb, &["list", "-s", "main"]);
    assert!(text.contains("needs-you") && text.contains("Go ahead with the deploy?"), "{text}");
    assert!(text.contains("running") && text.contains("sleep 30"), "{text}");
    assert_eq!(run_code(&sb, &["status", "-s", "main", "--pane", &first, "clear"]).1, 0);
    c.wait_until("the mark gone", |c| !c.lines()[0].contains(" 1 ? "));
    // A program that is not there is said so, at once: nothing waits for it.
    let (said, code) = run_code(&sb, &["run", "-s", "main", "--wait", "--", "no-such-program-here"]);
    assert!(code != 0 && said.contains("could not start `no-such-program-here`"), "{said}");
    // What cannot be done says why.
    let (said, code) = run_code(&sb, &["send", "-s", "main", "--pane", "99999", "x"]);
    assert!(code != 0 && said.contains("there is no pane 99999"), "{said}");
}

#[test]
fn what_is_sent_from_the_command_line_never_answers_the_agent() {
    let (sb, bodies) = agent_sandbox("ask");
    let c = sb.attach("main", 120, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"TOOLCALL run_command {\"command\":\"echo approved-and-ran\"}\r");
    c.wait_for("Run this command?");
    let asked = bodies.lock().unwrap().len();
    // Everything that would say yes at the question, sent from outside.
    for text in ["y", "a", "", "Y"] {
        assert_eq!(run_code(&sb, &["send", "-s", "main", "--enter", text]).1, 0);
    }
    std::thread::sleep(Duration::from_millis(800));
    // The question is still there, unanswered; nothing was run for the
    // agent, and the model has heard nothing. (The shell got the text.)
    assert!(c.text().contains("Run this command?") && !c.lines().iter().any(|l| l == "approved-and-ran"), "{}", c.text());
    assert_eq!(bodies.lock().unwrap().len(), asked);
    let (shown, _) = run_code(&sb, &["capture", "-s", "main"]);
    assert!(shown.contains("ready$ y") && !shown.lines().any(|l| l == "approved-and-ran"), "{shown}");
    // Only a person at the terminal answers it.
    c.send(b"y");
    c.wait_until("the command run once approved", |_| run_code(&sb, &["capture", "-s", "main"]).0.lines().any(|l| l == "approved-and-ran"));
}

#[test]
fn a_layout_opens_tabs_splits_and_commands_and_a_tab_is_saved_as_one() {
    let sb = Sandbox::new();
    let layouts = sb.root.join("cfg/layouts");
    std::fs::create_dir_all(&layouts).unwrap();
    std::fs::create_dir_all(sb.root.join("home/shop/api")).unwrap();
    std::fs::write(
        layouts.join("shop.toml"),
        "[[tab]]\nname = \"web\"\ncwd = \"~/shop\"\nsplit = \"right\"\npanes = [{ command = \"echo left-in-$(basename $PWD)\" }, { size = 30, cwd = \"api\", command = \"echo right-in-$(basename $PWD)\" }]\n\n[[tab]]\nname = \"notes\"\n",
    )
    .unwrap();
    assert!(sb.run(&["layouts"]).contains("shop") && sb.run(&["layouts"]).contains("2 tabs"));
    // Asked for with the terminal, on a session that does not exist yet:
    // the layout's tabs are the session's, with no empty one before them.
    let c = sb.attach_env("main", 120, 30, &[("TEST_LAYOUT", "shop")]);
    c.wait_until("the layout's tabs", |c| c.lines()[0].contains(" 1 web ") && c.lines()[0].contains(" 2 notes ") && !c.lines()[0].contains(" 3 "));
    // Each pane's command was typed at its shell, in its folder; the split is as the file says.
    c.wait_until("the left pane's command run", |c| c.lines().iter().any(|l| l.starts_with("left-in-shop")));
    c.wait_until("the right pane's command run", |c| c.lines().iter().any(|l| l.ends_with("right-in-api")));
    let divider = c.lines()[5].chars().position(|ch| ch == '│').unwrap();
    assert!((78..=88).contains(&divider), "the second pane has about 30%: {divider}\n{}", c.text());
    // The shells are still there when the commands have ended.
    c.send(b"echo typed-after\r");
    c.wait_until("the shell still there", |c| c.lines().iter().any(|l| l.starts_with("typed-after")));

    // A tab saved as a layout: its splits, folders, and what is running.
    c.send(CTRL_B);
    c.send(b"2");
    c.wait_until("the notes tab", |c| c.lines()[29].contains("SHELL") && !c.text().contains("left-in-shop"));
    c.send(CTRL_B);
    c.send(b"-");
    c.wait_until("a pane below", |c| c.text().contains('─'));
    c.send(b"cd shop\r");
    c.wait_until("the folder changed", |c| c.lines()[29].contains("/shop"));
    c.send(b"sleep 300\r");
    c.wait_until("something running there", |c| c.text().contains("sleep 300"));
    std::thread::sleep(Duration::from_millis(300));
    let tab = c.find_on_row(0, "notes").unwrap();
    c.right_click(tab + 1, 0);
    c.wait_for("Save this tab as a layout…");
    let (col, row) = c.position_of("Save this tab as a layout…").unwrap();
    c.click(col + 1, row);
    c.wait_for("The layout's name");
    c.send(b"mine\r");
    c.wait_for("Saved to layout `mine`");
    let saved = std::fs::read_to_string(layouts.join("mine.toml")).unwrap();
    assert!(saved.contains("name = \"notes\"") && saved.contains("split = \"down\"") && saved.contains("command = \"sleep 300\"") && saved.contains("/shop\"\n"), "{saved}");

    // And opened again, from the menu: a third tab like it, its command typed again.
    c.send(b"\x03");
    let (col, row) = c.position_of("≡ menu").unwrap();
    c.click(col + 2, row);
    c.wait_for("Open a layout…");
    let (col, row) = c.position_of("Open a layout…").unwrap();
    c.click(col + 2, row);
    c.wait_for("Open a layout");
    c.wait_for("mine");
    c.send(b"mine\r");
    c.wait_until("the saved tab opened", |c| c.lines()[0].contains(" 3 notes ") && c.text().contains('─') && c.text().contains("sleep 300"));
    // A layout that is not there, or is not one, says so; and saving a
    // tab into one that cannot be read leaves it as it is.
    std::fs::write(layouts.join("broken.toml"), "[[tab]]\ncolour = \"red\"\n").unwrap();
    let tab = c.find_on_row(0, " 1 ").unwrap();
    c.right_click(tab + 1, 0);
    c.wait_for("Save this tab as a layout…");
    let (col, row) = c.position_of("Save this tab as a layout…").unwrap();
    c.click(col + 1, row);
    c.wait_for("The layout's name");
    c.send(b"broken\r");
    c.wait_for("left as it is");
    assert_eq!(std::fs::read_to_string(layouts.join("broken.toml")).unwrap(), "[[tab]]\ncolour = \"red\"\n");
    // A pane whose folder is not there opens, but its command is not run elsewhere.
    std::fs::write(layouts.join("gone.toml"), "[[tab]]\nname = \"gone\"\ncwd = \"~/no-such-folder\"\ncommand = \"echo ran-in-the-wrong-place\"\n").unwrap();
    c.send(CTRL_B);
    c.send(b"l");
    c.wait_for("gone");
    c.send(b"gone\r");
    c.wait_for("there is no folder ~/no-such-folder");
    std::thread::sleep(Duration::from_millis(600));
    assert!(!c.text().contains("ran-in-the-wrong-place\n") && c.lines()[0].contains("gone"), "{}", c.text());
    c.send(CTRL_B);
    c.send(b"l");
    c.wait_for("broken");
    c.send(b"broken\r");
    c.wait_for("Layout `broken`:");
}

/// Where the floating pane's frame is on screen: its top left corner, and
/// its bottom right (where the corner to size it by is).
fn float_frame(c: &Client) -> Option<((usize, usize), (usize, usize))> {
    let lines = c.lines();
    let (top, left) = lines.iter().enumerate().skip(1).find_map(|(row, l)| l.chars().position(|ch| ch == '╭').map(|col| (row, col)))?;
    let (bottom, right) = lines.iter().enumerate().find_map(|(row, l)| l.chars().position(|ch| ch == '◢').map(|col| (row, col)))?;
    Some(((left, top), (right, bottom)))
}

#[test]
fn a_pane_floats_over_the_tab_and_is_moved_sized_hidden_and_kept() {
    let sb = Sandbox::new();
    let mut c = sb.attach("main", 120, 30);
    c.wait_for("ready$");
    c.send(b"echo under-the-float\r");
    c.wait_until("the pane under", |c| c.lines().iter().any(|l| l.starts_with("under-the-float")));
    // Opened from the pane's menu: a frame over the tab, the keyboard in it.
    c.right_click(10, 5);
    c.wait_for("Open a floating pane");
    let (col, row) = c.position_of("Open a floating pane").unwrap();
    c.click(col + 1, row);
    c.wait_until("the frame", |c| float_frame(c).is_some());
    c.send(b"echo typed-in-$((6*7))-float\r");
    c.wait_for("typed-in-42-float");
    let ((left, top), (right, bottom)) = float_frame(&c).unwrap();
    assert!(left > 10 && top > 2 && right < 110 && bottom < 27 && right - left > 50, "about 60% and in the middle: {:?}", float_frame(&c));
    let inside = c.lines().iter().position(|l| l.contains("typed-in-42-float")).unwrap();
    assert!(inside > top && inside < bottom, "{}", c.text());
    assert!(c.lines().iter().any(|l| l.starts_with("under-the-float")), "what is not covered is still there:\n{}", c.text());
    // A click outside it goes to the pane clicked; it stays in view.
    c.click(3, 2);
    c.send(b"echo typed-under\r");
    c.wait_until("the pane under has the keyboard", |c| c.lines().iter().any(|l| l.starts_with("typed-under")));
    assert!(float_frame(&c).is_some());
    // Dragged by its title it moves; by its corner it changes size, and its shell with it.
    c.drag((left + 20, top), (25, 4));
    c.wait_until("moved", |c| float_frame(c).is_some_and(|((l, t), _)| l == 5 && t == 4));
    let ((left, top), (right, bottom)) = float_frame(&c).unwrap();
    c.drag((right, bottom), (right - 20, bottom - 6));
    c.wait_until("smaller", |c| float_frame(c).is_some_and(|(_, (r, b))| r == right - 20 && b == bottom - 6));
    c.click(left + 3, top + 2);
    c.send(b"clear; echo size-$(stty size | tr ' ' x)\r");
    let want = format!("size-{}x{}", bottom - 6 - top - 1, right - 20 - left - 1);
    c.wait_for(&want);
    // Its ✕ puts it away, still running; the key brings it back as it was.
    c.send(b"sleep 300\r");
    let (col, row) = c.position_of("✕ ╮").unwrap();
    c.click(col, row);
    c.wait_until("put away", |c| float_frame(c).is_none());
    c.send(b"echo keyboard-back-under\r");
    c.wait_until("the keyboard back under", |c| c.lines().iter().any(|l| l.starts_with("keyboard-back-under")));
    c.send(CTRL_B);
    c.send(b"F");
    c.wait_until("shown again, as it was", |c| float_frame(c) == Some(((left, top), (right - 20, bottom - 6))) && c.text().contains(&want));
    // It is a pane like any other to the session: listed, and read.
    let (listed, _) = run_code(&sb, &["list", "-s", "main"]);
    assert!(listed.contains("running sleep 300"), "{listed}");
    // It comes through a move onto a new Astrum where it was, with what it showed.
    assert!(sb.run(&["upgrade", "-s", "main", "--force"]).contains("now runs Astrum"));
    c.wait_for("Everything in it kept running");
    c.wait_until("the float after the move", |c| float_frame(c) == Some(((left, top), (right - 20, bottom - 6))) && c.text().contains(&want));
    c.send(b"\x03");
    c.send(b"echo still-$((1+1))-floating\r");
    c.wait_for("still-2-floating");
    // And through a stop and a restore: a fresh shell, in the same place.
    assert!(sb.run(&["kill", "-s", "main"]).contains("Stopped"));
    c.wait_exit();
    let c = sb.attach("main", 120, 30);
    c.wait_for("Restored 1 tab");
    c.wait_until("the float restored", |c| float_frame(c) == Some(((left, top), (right - 20, bottom - 6))) && c.text().contains("still-2-floating"));
    // One a tab: a command asked to float where one does is refused; once
    // it is closed, the command gets a floating pane of its own.
    let (said, code) = run_code(&sb, &["run", "-s", "main", "--float", "--", "sh", "-c", "sleep 1"]);
    assert!(code != 0 && said.contains("has a floating pane already"), "{said}");
    c.send(b"exit\r");
    c.wait_until("closed with its shell", |c| float_frame(c).is_none());
    assert_eq!(run_code(&sb, &["run", "-s", "main", "--float", "--", "sh", "-c", "echo floated-by-command; sleep 30"]).1, 0);
    c.wait_until("the command, floating", |c| float_frame(c).is_some() && c.text().contains("floated-by-command"));
    // "Put it back" makes it a split.
    let ((left, top), _) = float_frame(&c).unwrap();
    c.right_click(left + 4, top + 3);
    c.wait_for("Put it back into the splits");
    let (col, row) = c.position_of("Put it back into the splits").unwrap();
    c.click(col + 1, row);
    c.wait_until("in the splits", |c| float_frame(c).is_none() && c.text().contains("floated-by-command") && c.lines()[10].contains('│'));
    // A pane that came out of the splits goes back as it was split: one
    // that was below its neighbour is below it again, not beside it.
    c.send(CTRL_B);
    c.send(b"-");
    c.wait_until("a pane below", |c| c.lines().iter().skip(13).any(|l| l.contains("│ready$")));
    c.send(b"echo the-lower-pane\r");
    c.wait_until("the pane below", |c| c.lines().iter().any(|l| l.ends_with("the-lower-pane")));
    let (col, row) = c.position_of("the-lower-pane").unwrap();
    c.right_click(col + 2, row + 3);
    c.wait_for("Float this pane");
    let (col, row) = c.position_of("Float this pane").unwrap();
    c.click(col + 1, row);
    c.wait_until("it, floating", |c| float_frame(c).is_some() && c.text().contains("the-lower-pane"));
    let ((left, top), _) = float_frame(&c).unwrap();
    c.right_click(left + 4, top + 5);
    c.wait_for("Put it back into the splits");
    let (col, row) = c.position_of("Put it back into the splits").unwrap();
    c.click(col + 1, row);
    c.wait_until("below its neighbour again", |c| float_frame(c).is_none() && c.position_of("the-lower-pane").is_some_and(|(col, row)| col > 50 && row > 12));
    assert!(c.lines()[10].contains('│'), "{}", c.text());
}

#[test]
fn a_pane_changes_places_with_another_and_is_moved_beside_one() {
    let sb = Sandbox::new();
    let c = sb.attach("main", 120, 30);
    c.wait_for("ready$");
    c.send(b"echo pane-one\r");
    c.wait_until("the first pane", |c| c.lines().iter().any(|l| l.starts_with("pane-one")));
    c.send(CTRL_B);
    c.send(b"|");
    c.wait_until("a pane beside it", |c| c.column_of("ready$").is_some_and(|col| col > 50));
    c.send(b"echo pane-two\r");
    c.wait_until("the second pane", |c| c.lines().iter().any(|l| l.ends_with("│pane-two")));
    // (Where a pane's line is: nowhere on screen counts as the far corner.)
    let at = |c: &Client, what: &str| c.position_of(what).unwrap_or((usize::MAX, usize::MAX));
    c.wait_until("side by side", |c| at(c, "pane-one").0 < 50 && (50..200).contains(&at(c, "pane-two").0));

    // From the pane's menu: it is held, the pointer shows where it would
    // go, and a click in the middle of another pane changes their places.
    c.right_click(90, 15);
    c.wait_for("Move this pane…");
    let (col, row) = c.position_of("Move this pane…").unwrap();
    c.click(col + 1, row);
    c.wait_for("moving this pane");
    c.hover(30, 15);
    c.wait_for("change places");
    c.click(30, 15);
    c.wait_until("places changed", |c| at(c, "pane-two").0 < 50 && (50..200).contains(&at(c, "pane-one").0));
    assert!(!c.text().contains("moving this pane") && c.lines()[10].contains('│'), "{}", c.text());
    // The keyboard went with it.
    c.send(b"echo typed-in-$((1+1))\r");
    c.wait_until("typed where it went", |c| c.position_of("typed-in-2").is_some_and(|(col, _)| col < 50));

    // Near an edge of a pane, it is given that half of the pane's space:
    // below the other one, here, across the whole tab.
    c.send(CTRL_B);
    c.send(b"M");
    c.wait_for("moving this pane");
    c.hover(90, 26);
    c.wait_for("put it here");
    c.click(90, 26);
    c.wait_until("below the other", |c| (13..30).contains(&at(c, "pane-two").1) && at(c, "pane-one").1 < 12 && !c.lines()[10].contains('│'));

    // Let go of with a key, or the other button: nothing moves.
    let before = c.text();
    c.send(CTRL_B);
    c.send(b"M");
    c.wait_for("moving this pane");
    c.send(b"\x1b");
    c.wait_until("let go", |c| !c.text().contains("moving this pane"));
    c.right_click(60, 5);
    c.wait_for("Move this pane…");
    let (col, row) = c.position_of("Move this pane…").unwrap();
    c.click(col + 1, row);
    c.wait_for("moving this pane");
    c.right_click(60, 20);
    c.wait_until("let go", |c| !c.text().contains("moving this pane"));
    assert!((13..30).contains(&at(&c, "pane-two").1) && at(&c, "pane-one").1 < 12, "{before}\n{}", c.text());
    // A pane that closes while it is held is let go of: nowhere is marked
    // as a place for it, and the next click is an ordinary one.
    c.click(60, 20);
    c.send(CTRL_B);
    c.send(b"M");
    c.wait_for("moving this pane");
    assert_eq!(run_code(&sb, &["send", "-s", "main", "--enter", "exit"]).1, 0);
    c.wait_until("the held pane gone", |c| !c.text().contains("pane-two"));
    c.hover(60, 12);
    c.wait_until("nothing marked", |c| !c.text().contains("moving this pane") && !c.text().contains("change places") && !c.text().contains("put it here"));
    c.click(60, 12);
    c.send(b"echo after-$((2+3))\r");
    c.wait_for("after-5");
}

#[test]
fn upgrade_says_when_a_newer_release_is_out_and_installs_it_when_told() {
    let sb = Sandbox::new();
    let c = sb.attach("main", 80, 24);
    c.wait_for("ready$");
    let this = env!("CARGO_PKG_VERSION");
    // Not at a terminal, nothing is asked: it is said, with how, and the
    // session is seen to as ever.
    let said = sb.run_with(&["upgrade", "-s", "main"], &[("ASTRUM_TEST_LATEST", "99.0.0")]);
    assert!(said.contains(&format!("Astrum 99.0.0 is out (this is {this})")) && said.contains("astrum upgrade --fetch") && said.contains("already runs Astrum"), "{said}");
    // Nothing newer, or not looked for: nothing about it.
    for (args, latest) in [(vec!["upgrade", "-s", "main"], this), (vec!["upgrade", "-s", "main", "--no-fetch"], "99.0.0"), (vec!["upgrade", "-s", "main"], "not a version")] {
        let said = sb.run_with(&args, &[("ASTRUM_TEST_LATEST", latest)]);
        assert!(!said.contains("is out") && said.contains("already runs Astrum"), "{said}");
    }
    let said = sb.run_with(&["upgrade", "-s", "main", "--fetch"], &[("ASTRUM_TEST_LATEST", this)]);
    assert!(said.contains(&format!("There is no release newer than this Astrum ({this})")) && said.contains("already runs Astrum"), "{said}");
    assert!(sb.run(&["upgrade", "-s", "main", "--fetch"]).contains("could not learn what the latest release is"));

    // Told to: the release is fetched, checked and put where this program
    // is kept, and the program installed is what then moves the sessions.
    // (A stand-in for a release, in a folder; it writes down what it is
    // asked to do.)
    use std::os::unix::fs::PermissionsExt;
    let (release, bin) = (sb.root.join("release"), sb.root.join("bin"));
    std::fs::create_dir_all(&release).unwrap();
    let asset = format!("astrum-{}-{}", if cfg!(target_os = "macos") { "darwin" } else { "linux" }, if cfg!(target_arch = "aarch64") { "arm64" } else { "amd64" });
    let stand_in = "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'astrum 99.0.0'; else echo \"$*\" > \"$(dirname \"$0\")/asked.txt\"; echo moved-by-the-new-one; fi\n";
    std::fs::write(release.join(&asset), stand_in).unwrap();
    let sums = |file: &std::path::Path| {
        let out = Command::new("sh").arg("-c").arg("if command -v sha256sum >/dev/null; then sha256sum \"$1\"; else shasum -a 256 \"$1\"; fi").arg("sh").arg(file).output().unwrap();
        String::from_utf8_lossy(&out.stdout).split_whitespace().next().unwrap().to_string()
    };
    std::fs::write(release.join("SHA256SUMS"), format!("{}  {asset}\n", sums(&release.join(&asset)))).unwrap();
    let base = format!("file://{}", release.display());
    let env = [("ASTRUM_TEST_LATEST", "99.0.0"), ("ASTRUM_DOWNLOAD_BASE", base.as_str()), ("ASTRUM_INSTALL_DIR", &*bin.to_string_lossy())];
    let said = sb.run_with(&["upgrade", "-s", "main", "--fetch", "--force"], &env);
    assert!(said.contains("Checksum verified") && said.contains("astrum 99.0.0") && said.contains("moved-by-the-new-one"), "{said}");
    // (The installer's own closing words are for a first install.)
    assert!(!said.contains("Start Astrum"), "{said}");
    assert_eq!(std::fs::read_to_string(bin.join("asked.txt")).unwrap().trim(), "upgrade --no-fetch --session=main --force");
    assert!(bin.join("astrum").metadata().unwrap().permissions().mode() & 0o111 != 0);

    // A download that is not what the release says it is replaces nothing,
    // and nothing is moved.
    std::fs::remove_file(bin.join("asked.txt")).unwrap();
    std::fs::write(release.join(&asset), stand_in.replace("99.0.0", "99.0.1")).unwrap();
    let said = sb.run_with(&["upgrade", "-s", "main", "--fetch"], &env);
    assert!(said.contains("checksum verification failed") && said.contains("Astrum 99.0.0 was not installed") && !said.contains("moved-by-the-new-one"), "{said}");
    assert!(!bin.join("asked.txt").exists());
    assert_eq!(std::fs::read_to_string(bin.join("astrum")).unwrap(), stand_in);
    c.send(b"echo still-$((40+2))\r");
    c.wait_for("still-42");
}

#[test]
fn a_tab_saved_as_a_layout_leaves_out_a_command_with_a_secret_and_no_other() {
    let sb = Sandbox::new();
    std::fs::create_dir_all(sb.root.join("home/shop")).unwrap();
    let c = sb.attach("main", 150, 30);
    c.wait_for("ready$");
    c.send(b"cd shop\r");
    c.wait_until("the folder changed", |c| c.lines()[29].contains("/shop"));
    // (Made up. Not in the shape of any known key: it is the name that says it.)
    c.send(b"DB_PASSWORD='and hunter2hunter' sleep 300\r");
    c.wait_until("it running", |c| c.text().contains("sleep 300"));
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"|");
    c.wait_until("a prompt in the new pane", |c| c.column_of("ready$").is_some_and(|col| col > 70));
    // One that only sounds like it, and a variable, which gives nothing away.
    c.send(b"sh -c 'sleep 300' dev:auth --token $TOKEN\r");
    c.wait_until("that running too", |c| c.text().contains("dev:auth"));
    // Back in the first pane, by which the tab is then called: a piece of
    // the secret, as a program's name is told from the words of a line.
    c.click(5, 10);
    c.wait_until("the tab called after it", |c| c.lines()[0].contains("hunter2"));
    std::thread::sleep(Duration::from_millis(400));
    c.right_click(c.find_on_row(0, " 1 ").unwrap() + 1, 0);
    c.wait_for("Save this tab as a layout…");
    let (col, row) = c.position_of("Save this tab as a layout…").unwrap();
    c.click(col + 1, row);
    c.wait_for("The layout's name");
    c.send(b"mine\r");
    c.wait_for("Saved to layout `mine`");
    c.wait_for("without a command that has a secret in it: `sleep` in shop");
    let saved = std::fs::read_to_string(sb.root.join("cfg/layouts/mine.toml")).unwrap();
    assert!(!saved.contains("hunter2") && !saved.contains("redacted") && !saved.contains("DB_PASSWORD"), "{saved}");
    assert!(saved.contains("dev:auth --token $TOKEN") && saved.contains("name = \"shop\"") && saved.contains("split = \"right\"") && saved.matches("/shop\"").count() == 2, "{saved}");
    // Opened again: both panes, in their folder, one with its command.
    c.send(CTRL_B);
    c.send(b"l");
    c.wait_for("Open a layout");
    c.send(b"mine\r");
    c.wait_until("the saved tab opened", |c| c.lines()[0].contains(" 2 ") && c.text().contains('│') && c.text().contains("dev:auth"));
    std::thread::sleep(Duration::from_millis(400));
    assert!(!c.lines()[1..].iter().any(|l| l.contains("hunter2")), "{}", c.text());
}

#[test]
fn nothing_is_run_again_in_a_folder_that_is_not_the_one_it_ran_in() {
    let sb = Sandbox::new();
    let home = sb.root.join("home");
    std::fs::create_dir_all(home.join("bin")).unwrap();
    std::fs::write(home.join("bin/claude"), "#!/bin/sh\nmkdir -p \"$CLAUDE_CONFIG_DIR/sessions\"\nprintf '{\"pid\":%d,\"sessionId\":\"conv-1\",\"status\":\"idle\",\"kind\":\"interactive\"}' $$ > \"$CLAUDE_CONFIG_DIR/sessions/$$.json\"\necho \"in $PWD\" >> \"$HOME/claude-runs.txt\"\necho claude is up\nsleep 300\n").unwrap();
    std::fs::set_permissions(home.join("bin/claude"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    std::fs::write(home.join(".bash_profile"), "PS1='ready$ '\nexport PATH=\"$HOME/bin:$PATH\"\n").unwrap();
    let config = home.join(".claude").to_string_lossy().into_owned();
    let env = [("CLAUDE_CONFIG_DIR", config.as_str())];
    let runs = || std::fs::read_to_string(home.join("claude-runs.txt")).unwrap_or_default().lines().count();
    let tab = |c: &Client, n: usize| c.click(c.find_on_row(0, &format!(" {n} ")).unwrap() + 1, 0);
    for (n, resume) in ["ask", "auto", "off"].iter().enumerate() {
        sb.write_config(&format!("resume_claude = \"{resume}\"\n"));
        let _ = std::fs::remove_dir_all(sb.root.join("home/.local/share/astrum/sessions"));
        for folder in ["gone", "stays"] {
            std::fs::create_dir_all(home.join(folder)).unwrap();
        }
        // Tab 1: Claude Code, in a folder that will not be there.
        let mut c = sb.attach_env("main", 140, 24, &env);
        c.wait_for("ready$");
        c.send(b"cd ~/gone\r");
        c.wait_until("the folder changed", |c| c.lines()[23].contains("/gone"));
        c.send(b"claude\r");
        c.wait_for("claude is up");
        // Tab 2: something else there, at work.
        c.send(CTRL_B);
        c.send(b"c");
        c.wait_until("a second tab", |c| c.lines()[0].contains(" 2 ") && !c.text().contains("claude is up"));
        c.wait_for("ready$");
        c.send(b"cd ~/gone; sleep 301\r");
        c.wait_for("sleep 301");
        // Tab 3: a program that says it is in a folder of another machine's,
        // as a shell reached with `ssh` does. It was started in one that stays.
        c.send(CTRL_B);
        c.send(b"c");
        c.wait_until("a third tab", |c| c.lines()[0].contains(" 3 ") && !c.text().contains("sleep 301"));
        c.wait_for("ready$");
        c.send(b"cd ~/stays\r");
        c.wait_until("the folder changed", |c| c.lines()[23].contains("/stays"));
        c.send(b"sh -c 'printf \"\\033]7;file://box/no/such/place\\007\"; echo there; sleep 302'\r");
        c.wait_until("it there", |c| c.lines().iter().any(|l| l == "there"));
        std::thread::sleep(Duration::from_millis(500));
        sb.run(&["kill", "-s", "main"]);
        c.wait_exit();
        std::fs::remove_dir_all(home.join("gone")).unwrap();

        let mut c = sb.attach_env("main", 140, 24, &env);
        c.wait_for("Restored 3 tabs");
        // The third is offered again, where it was started.
        c.wait_for("was running: sh -c");
        c.wait_for("run again");
        c.wait_for("ready$");
        c.wait_until("the folder it was started in", |c| c.lines()[23].contains("/stays"));
        // The others are not, and say why and what it was.
        for (at, what) in [(2, "sleep 301"), (1, "claude")] {
            tab(&c, at);
            c.wait_for("there is no folder ");
            c.wait_for("/gone now, so this shell");
            c.wait_until("what was running", |c| c.lines().iter().any(|l| l.contains("not run again") && l.contains(what)));
            c.wait_for("ready$");
            std::thread::sleep(Duration::from_millis(500));
            assert!(!c.lines()[23].contains("run again"), "{resume}: {}", c.text());
        }
        assert_eq!(runs(), n + 1, "{resume}: Claude Code was started once each time, by hand");
        sb.run(&["kill", "-s", "main", "--forget"]);
        c.wait_exit();
    }
}

#[test]
fn a_command_that_goes_to_another_machine_is_offered_again_wherever_that_was() {
    // As a version before this one saved it: the folder is the one the
    // shell on the other machine had said it was in, and is none of ours.
    let sb = Sandbox::new();
    let dir = saved_session(&sb, "main");
    std::fs::create_dir_all(&dir).unwrap();
    let pane = serde_json::json!({"id": 1, "cwd": "/srv/no-such-place/app", "running": "ssh -p 2222 deploy@box"});
    let tab = serde_json::json!({"layout": {"Leaf": 1}, "focus": 1, "panes": [pane]});
    std::fs::write(dir.join("session.json"), serde_json::json!({"version": 1, "saved": 1, "active": 0, "tabs": [tab]}).to_string()).unwrap();
    let c = sb.attach("main", 120, 24);
    c.wait_for("was running: ssh -p 2222 deploy@box");
    c.wait_for("run again");
    assert!(!c.text().contains("there is no folder"), "{}", c.text());
}

#[test]
fn a_saved_session_that_cannot_be_read_is_put_aside_and_not_written_over() {
    let env = [("ASTRUM_SAVE_AFTER_MS", "200")];
    let sessions = |sb: &Sandbox| sb.root.join("home/.local/share/astrum/sessions");
    // What is there of `main` besides the session itself.
    let kept = |sb: &Sandbox| -> Vec<PathBuf> {
        std::fs::read_dir(sessions(sb)).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("main."))).collect()
    };
    let has = |dir: &std::path::Path| std::fs::read_dir(dir).into_iter().flatten().flatten().any(|e| std::fs::read_to_string(e.path()).is_ok_and(|t| t.contains("weeks-of-work-42")));
    // Cut short, and as a later Astrum might write it.
    for (what, says) in [("cut short", "could not be read"), ("later", "a later version of Astrum")] {
        let sb = Sandbox::new();
        let mut c = sb.attach_env("main", 110, 24, &env);
        c.wait_for("ready$");
        c.send(b"echo weeks-of-work-$((6*7))\r");
        c.wait_for("weeks-of-work-42");
        let dir = saved_session(&sb, "main");
        c.wait_until("it written out", |_| has(&dir));
        sb.run(&["kill", "-s", "main"]);
        c.wait_exit();
        let file = dir.join("session.json");
        let good = std::fs::read_to_string(&file).unwrap();
        let bad = if what == "later" { good.replacen("\"version\": 1", "\"version\": 2", 1).replacen("\"tabs\"", "\"rows\"", 1) } else { good[..good.len() / 2].to_string() };
        assert_ne!(good, bad);
        std::fs::write(&file, &bad).unwrap();

        // Said in the new session's own pane, where it stays to be read.
        let mut c = sb.attach_env("main", 110, 24, &env);
        c.wait_for(says);
        c.wait_for("It is kept in");
        c.wait_for("ready$");
        c.send(b"echo new-$((1+1))\r");
        c.wait_for("new-2");
        c.wait_until("the new session written out", |_| std::fs::read_to_string(&file).is_ok_and(|t| t.contains("\"version\": 1")));
        let aside = kept(&sb);
        assert!(aside.len() == 1 && has(&aside[0]) && std::fs::read_to_string(aside[0].join("session.json")).unwrap() == bad, "{what}: {aside:?}");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&aside[0]).unwrap().permissions().mode() & 0o777, 0o700);
        // The new session is restored as any, and what was put aside is left alone.
        sb.run(&["kill", "-s", "main"]);
        c.wait_exit();
        let mut c = sb.attach_env("main", 110, 24, &env);
        c.wait_for("Restored 1 tab");
        assert_eq!(kept(&sb).len(), 1, "{what}");
        // Thrown away when that is asked for: with the session, or (it
        // being of no session that could be named) with all of them.
        if what == "later" {
            assert!(sb.run(&["kill", "-s", "main", "--forget"]).contains("discarded"));
        } else {
            sb.run(&["kill", "-s", "main"]);
            c.wait_exit();
            std::fs::remove_dir_all(&dir).unwrap();
            assert!(sb.run(&["kill", "--all", "--forget"]).contains("Discarded"));
        }
        assert_eq!(kept(&sb).len(), 0, "{what}");
    }
    // With nothing to be kept at all, neither is this.
    let sb = Sandbox::new();
    let dir = saved_session(&sb, "main");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("session.json"), "{\"version\":2}").unwrap();
    let mut c = sb.attach_env("main", 110, 24, &env);
    c.wait_for("It is kept in");
    sb.run(&["kill", "-s", "main"]);
    c.wait_exit();
    assert_eq!(kept(&sb).len(), 1);
    sb.write_config("restore = \"off\"\n");
    let c = sb.attach_env("main", 110, 24, &env);
    c.wait_for("ready$");
    assert_eq!(kept(&sb).len(), 0);
}

#[test]
fn a_session_that_crashes_or_is_killed_from_outside_can_still_be_restored() {
    // The session is written out as it goes, so a server that dies without
    // warning loses little.
    let sb = Sandbox::new();
    let mut c = sb.attach_env("main", 90, 24, &[("ASTRUM_SAVE_AFTER_MS", "300")]);
    c.wait_for("ready$");
    c.send(b"echo before-the-crash-$((6*7)); echo server-$PPID\r");
    c.wait_for("before-the-crash-42");
    let server = number_after(&c, "server-");
    let dir = saved_session(&sb, "main");
    c.wait_until("the session to be written out", |_| {
        std::fs::read_dir(&dir).is_ok_and(|d| d.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "txt")).any(|e| std::fs::read_to_string(e.path()).is_ok_and(|t| t.contains("before-the-crash-42"))))
    });
    unsafe { libc::kill(server, libc::SIGKILL) };
    c.wait_exit();
    let mut c = sb.attach("main", 90, 24);
    c.wait_for("Restored 1 tab");
    c.wait_for("before-the-crash-42");
    c.wait_for("ready$");

    // Shells killed from outside, as when the machine shuts down, end the
    // session; but it was not closed, so it is kept.
    c.send(b"echo shell-$$\r");
    c.wait_for("shell-");
    c.wait_for("ready$");
    let shell = number_after(&c, "shell-");
    unsafe { libc::kill(shell, libc::SIGKILL) };
    c.wait_exit();
    assert!(dir.join("session.json").exists(), "the session is still saved");
    let c = sb.attach("main", 90, 24);
    c.wait_for("Restored 1 tab");
    c.wait_for("before-the-crash-42");
}

#[test]
fn a_restored_tab_has_its_conversation_with_the_agent() {
    let (sb, bodies) = agent_sandbox("safe");
    let mut c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"what is six times seven?\r");
    c.wait_for("Verdict: the shell printed forty-two.");
    assert!(sb.run(&["kill", "-s", "main"]).contains("Stopped"));
    c.wait_exit();

    // The panel is open as it was, with the conversation in it, and the
    // model is sent the earlier messages when it goes on.
    let c = sb.attach("main", 100, 30);
    c.wait_for("Restored 1 tab");
    c.wait_for("Verdict: the shell printed forty-two.");
    assert!(c.text().contains("what is six times seven?"), "{}", c.text());
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    let before = bodies.lock().unwrap().len();
    c.send(b"and again?\r");
    c.wait_until("another request", |_| bodies.lock().unwrap().len() > before);
    let sent = bodies.lock().unwrap();
    assert!(sent.last().unwrap().contains("what is six times seven?") && sent.last().unwrap().contains("and again?"));
    drop(sent);
    assert_eq!(saved_conversations(&sb).len(), 1, "it carries on in the same file");
}

#[test]
fn a_session_can_be_run_by_a_service_manager() {
    let sb = Sandbox::new();
    // What would be installed, without installing anything.
    let shown = sb.run(&["-s", "work", "service", "install", "--print"]);
    let home = sb.root.join("home");
    if cfg!(target_os = "macos") {
        assert!(shown.contains("Library/LaunchAgents/io.github.robert-mcdermott.astrum.work.plist"), "{shown}");
        assert!(shown.contains("<string>__server</string>") && shown.contains("<string>--service</string>") && shown.contains("<key>KeepAlive</key>"), "{shown}");
    } else {
        assert!(shown.contains("systemd/user/astrum-work.service"), "{shown}");
        assert!(shown.contains("--session work __server --service") && shown.contains("Restart=always"), "{shown}");
    }
    assert!(shown.contains(&*home.to_string_lossy()), "it is written under the home directory: {shown}");
    assert!(shown.contains("ASTRUM_CONFIG_DIR") && shown.contains("/bin/bash"), "the server is told where its files are and which shell to run: {shown}");
    assert!(sb.run(&["-s", "work", "service", "status"]).contains("No service is installed for session `work`"));
    assert!(sb.run(&["-s", "work", "service", "uninstall"]).contains("No service is installed"));

    // A server started as a service does not fight a session that is
    // already running under the same name: it waits, and takes over when
    // that one stops, with the tabs.
    let mut c = sb.attach("main", 90, 24);
    c.wait_for("ready$");
    c.send(b"echo kept-$((8*8))\r");
    c.wait_for("kept-64");
    let mut service = Command::new(BIN).args(["-s", "main", "__server", "--service"]).envs(sb.env()).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(600));
    assert!(service.try_wait().unwrap().is_none(), "it waits rather than giving up");
    assert!(sb.run(&["kill", "-s", "main"]).contains("Stopped"));
    c.wait_exit();
    c.wait_until("the service's server to be up", |_| sb.run(&["ls"]).contains("0 tabs"));
    assert!(service.try_wait().unwrap().is_none());
    let c = sb.attach("main", 90, 24);
    c.wait_for("Restored 1 tab");
    c.wait_for("kept-64");
    drop(c);
    let _ = service.kill();
    let _ = service.wait();
}

#[test]
fn a_shell_that_does_not_report_its_directory_is_asked_through_its_process() {
    // A plain sh has no integration: nothing tells Astrum where it is.
    let sb = Sandbox::new();
    std::fs::write(sb.root.join("home/.profile"), "PS1='plain$ '\n").unwrap();
    let deep = sb.root.join("deep/down");
    std::fs::create_dir_all(&deep).unwrap();
    let c = sb.attach_env("main", 100, 24, &[("SHELL", "/bin/sh")]);
    c.wait_for("plain$");
    c.send(format!("cd {}\r", deep.display()).as_bytes());
    c.wait_until("the status bar to follow", |c| c.lines()[23].contains("deep/down"));
    // A new tab opens where the shell is, as it would with the integration.
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"c");
    c.wait_until("a second tab", |c| c.lines()[0].contains(" 2 "));
    c.wait_for("plain$");
    c.send(b"echo in-$(basename $PWD)\r");
    c.wait_for("in-down");

    // A shell started inside an integrated one is followed too, and the
    // outer shell's own report takes over again when it ends.
    let sb = Sandbox::new();
    let other = sb.root.join("other-place");
    std::fs::create_dir_all(&other).unwrap();
    let c = sb.attach("main", 100, 24);
    c.wait_for("ready$");
    c.send(b"PS1='inner> ' sh\r");
    c.wait_for("inner>");
    c.send(format!("cd {}\r", other.display()).as_bytes());
    c.wait_until("the status bar to follow the inner shell", |c| c.lines()[23].contains("other-place"));
    c.send(b"exit\r");
    c.wait_for("ready$");
    c.wait_until("the outer shell's directory", |c| !c.lines()[23].contains("other-place"));
}

/// A repository in the sandbox's home, with one commit, and a change to it
/// not yet staged. (None where git is not installed.)
fn a_repository(sb: &Sandbox) -> Option<PathBuf> {
    if !Command::new("git").arg("--version").output().is_ok_and(|o| o.status.success()) {
        return None;
    }
    let repo = sb.root.join("home/proj");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| Command::new("git").arg("-C").arg(&repo).args(args).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
    git(&["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("a.txt"), "one\n").unwrap();
    git(&["add", "a.txt"]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "one"]);
    std::fs::write(repo.join("a.txt"), "one\nsecond-line\n").unwrap();
    Some(repo)
}

#[test]
fn the_git_chip_shows_the_changes_in_a_pane() {
    let sb = Sandbox::new();
    let Some(_) = a_repository(&sb) else { return };
    let c = sb.attach_env("main", 120, 24, &[("GIT_PAGER", "cat")]);
    c.wait_for("ready$");
    c.send(b"cd proj\r");
    c.wait_until("the branch and the change", |c| c.lines()[23].contains("git:main *1"));
    let (col, row) = c.position_of("git:main").unwrap();
    c.click(col + 2, row);
    c.wait_for("Show the changes");
    assert!(c.text().contains("Ask the agent to review my changes") && c.text().contains("Draft a commit message"), "{}", c.text());
    let (col, row) = c.position_of("Show the changes").unwrap();
    c.click(col + 2, row);
    c.wait_for("+second-line");
    c.wait_for("the end of the changes");
    assert!(c.lines()[5].contains('│'), "beside the shell: {}", c.text());
    c.send(b"\r");
    c.wait_until("the pane closed", |c| !c.text().contains("the end of the changes"));
}

#[test]
fn the_git_chip_asks_the_agent_for_a_review_and_a_commit_that_is_always_asked_about() {
    let (sb, bodies) = agent_sandbox("auto");
    let Some(_) = a_repository(&sb) else { return };
    let c = sb.attach("main", 140, 30);
    c.wait_for("ready$");
    c.send(b"cd proj\r");
    c.wait_until("the branch", |c| c.lines()[29].contains("git:main"));
    // A commit message, on autopilot: the commit it proposes waits for a yes.
    c.send(CTRL_B);
    c.send(b"g");
    c.wait_for("Draft a commit message");
    let (col, row) = c.position_of("Draft a commit message").unwrap();
    c.click(col + 2, row);
    c.wait_until("the request to reach the model", |_| bodies.lock().unwrap().iter().any(|b| b.contains("Draft a commit message")));
    c.wait_for("Run this command?");
    assert!(c.text().contains("git commit"), "{}", c.text());
    let (col, row) = c.position_of("No, do something else").unwrap();
    c.click(col + 2, row);
    c.wait_for("What should the agent do instead?");
    c.send(b"leave it uncommitted\r");
    c.wait_until("the question gone", |c| !c.text().contains("Run this command?"));
    c.wait_until("the turn over", |_| bodies.lock().unwrap().len() >= 2);
    std::thread::sleep(Duration::from_millis(500));
    // A review is asked for in so many words.
    let (col, row) = c.position_of("git:main").unwrap();
    c.click(col + 2, row);
    c.wait_for("Ask the agent to review my changes");
    let (col, row) = c.position_of("Ask the agent to review my changes").unwrap();
    c.click(col + 2, row);
    c.wait_until("the review asked for", |_| bodies.lock().unwrap().iter().any(|b| b.contains("Review the changes in this git repository")));
}

#[test]
fn the_status_bar_shows_the_git_branch_beside_the_folder_and_what_has_changed() {
    // (Only where git is installed, to make a repository with.)
    if !Command::new("git").arg("--version").output().is_ok_and(|o| o.status.success()) {
        return;
    }
    let sb = Sandbox::new();
    // (Deep enough that the folder is long wherever the tests run: how much
    // of the bar it takes decides what else fits.)
    let repo = sb.root.join("home/projects/somewhere-further-in/proj");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| Command::new("git").arg("-C").arg(&repo).args(args).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
    git(&["init", "-q", "-b", "feature/bar"]);
    std::fs::write(repo.join("a.txt"), "one\n").unwrap();
    git(&["add", "a.txt"]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "one"]);

    let c = sb.attach("main", 120, 24);
    c.wait_for("ready$");
    c.send(b"cd projects/somewhere-further-in/proj\r");
    c.wait_until("the branch beside the folder", |c| c.lines()[23].contains("/proj  git:feature/bar "));
    // Nothing has changed, so nothing more is said.
    assert!(!c.lines()[23].contains("git:feature/bar *") && !c.lines()[23].contains("git:feature/bar ?"), "{:?}", c.lines()[23]);

    // What a command changes is counted when its prompt comes back.
    c.send(b"echo two > a.txt; echo new > b.txt\r");
    c.wait_until("a changed file and a new one", |c| c.lines()[23].contains("git:feature/bar *1 ?1"));
    c.send(b"git add b.txt\r");
    c.wait_until("one staged, one changed", |c| c.lines()[23].contains("git:feature/bar +1 *1"));

    // A narrower terminal gives up the counts before the branch. (At this
    // width the bar has 36 columns for the folder and what follows it:
    // the branch takes 17 and the folder keeps 12; the counts would need
    // 6 more and the folder 20.)
    c.resize(106, 24);
    c.wait_until("the branch alone", |c| c.lines()[23].contains("git:feature/bar") && !c.lines()[23].contains("+1"));
    c.resize(120, 24);
    c.wait_until("the counts again", |c| c.lines()[23].contains("git:feature/bar +1 *1"));

    // Out of the repository, nothing of git.
    c.send(b"cd ..\r");
    c.wait_until("no branch outside the repository", |c| c.lines()[23].contains("/somewhere-further-in ") && !c.lines()[23].contains("git:"));
    c.send(b"cd proj\r");
    c.wait_until("the branch again", |c| c.lines()[23].contains("git:feature/bar"));

    // Turned off, it is not shown.
    sb.write_config("git_status = false\n");
    c.wait_until("the branch hidden", |c| c.lines()[23].contains("/proj ") && !c.lines()[23].contains("git:"));
}

#[test]
fn a_tab_is_named_after_its_program_or_its_folder_as_set() {
    let sb = Sandbox::new();
    std::fs::create_dir_all(sb.root.join("home").join("proj")).unwrap();
    let c = sb.attach("main", 100, 24);
    c.wait_for("ready$");
    c.send(b"cd proj\r");
    c.wait_until("the folder as the title", |c| c.lines()[0].contains("proj"));
    c.send(b"sleep 300\r");
    c.wait_until("the program as the title", |c| c.lines()[0].contains("sleep") && !c.lines()[0].contains("proj"));

    // Set to the folder, the tab keeps its folder's name while the program runs.
    sb.write_config("tab_title = \"folder\"\n");
    c.wait_until("the folder as the title again", |c| c.lines()[0].contains("proj") && !c.lines()[0].contains("sleep"));
}

/// The same from the settings screen, with the mouse: what is chosen there
/// is remembered, and takes the place of what the config file says.
#[test]
fn what_tabs_are_named_after_is_chosen_in_the_settings_with_the_mouse() {
    let sb = Sandbox::new();
    let state = || std::fs::read_to_string(sb.root.join("cfg/state.toml")).unwrap_or_default();
    std::fs::create_dir_all(sb.root.join("home").join("proj")).unwrap();
    let c = sb.attach("main", 110, 30);
    c.wait_for("ready$");
    c.send(b"cd proj\r");
    c.wait_until("the folder as the title", |c| c.lines()[0].contains("proj"));
    c.send(b"sleep 300\r");
    c.wait_until("the program as the title", |c| c.lines()[0].contains("sleep") && !c.lines()[0].contains("proj"));

    let (col, row) = c.position_of("≡ menu").unwrap();
    c.click(col + 2, row);
    c.wait_for("Settings");
    let (col, row) = c.position_of("Settings").unwrap();
    c.click(col + 1, row);
    c.wait_for("Tabs are named after");
    assert!(c.text().contains("the program running in them"), "as before, until chosen otherwise: {}", c.text());
    // A click names the tab after its folder, there and then, and it is written down.
    let (col, row) = c.position_of("Tabs are named after").unwrap();
    c.click(col + 2, row);
    c.wait_for("their folder");
    c.wait_until("the tab named after its folder", |c| c.lines()[0].contains("proj") && !c.lines()[0].contains("sleep"));
    c.wait_until("the choice to be saved", |_| state().contains("tab_title = \"folder\""));
    // Another gives the program back, and one more the folder.
    c.click(col + 2, row);
    c.wait_until("the tab named after its program", |c| c.lines()[0].contains("sleep") && !c.lines()[0].contains("proj"));
    c.wait_until("that choice saved too", |_| state().contains("tab_title = \"program\""));
    c.click(col + 2, row);
    c.wait_until("the tab named after its folder again", |c| c.lines()[0].contains("proj") && !c.lines()[0].contains("sleep"));
    c.wait_until("and saved", |_| state().contains("tab_title = \"folder\""));
    c.send(b"\x1b");
    c.wait_until("the settings to close", |c| !c.text().contains("Tabs are named after"));

    // What the config file says does not undo what was chosen here.
    sb.write_config("tab_title = \"program\"\n");
    c.wait_for("Settings reloaded");
    assert!(c.lines()[0].contains("proj") && !c.lines()[0].contains("sleep"), "{:?}", c.lines()[0]);
}

#[test]
fn programs_are_told_the_real_colors_of_the_terminal() {
    // A program asks its terminal for the background color to tell a dark
    // screen from a light one. The answer is the outer terminal's own.
    let ask = "printf '\\033]11;?\\007'; IFS= read -rs -d $'\\a' -t 2 r; echo \"bg=${r#*;}=\"; printf '\\033]10;?\\007'; IFS= read -rs -d $'\\a' -t 2 r; echo \"fg=${r#*;}=\"\r";
    let sb = Sandbox::new();
    let c = sb.attach("main", 100, 24);
    c.wait_for("ready$");
    c.send(ask.as_bytes());
    c.wait_for("bg=rgb:fafa/f0f0/e6e6=");
    c.wait_for("fg=rgb:1010/2020/3030=");

    // When the theme recolors what programs draw, they are told the theme's colors.
    let sb = Sandbox::new();
    sb.write_config("theme = \"dracula\"\ntheme_terminal = true\n");
    let c = sb.attach("main", 100, 24);
    c.wait_for("ready$");
    c.send(ask.as_bytes());
    c.wait_for("fg=rgb:");
    let text = c.text();
    assert!(text.contains("bg=rgb:") && !text.contains("fafa/f0f0/e6e6"), "{text}");
}

#[test]
fn a_program_that_asks_for_it_gets_keys_spelled_out() {
    let sb = Sandbox::new();
    let c = sb.attach("main", 100, 24);
    c.wait_for("ready$");
    // The outer terminal here reports Ctrl+I and Shift+Enter unambiguously,
    // as modern ones do. A program that has not asked for more gets what it
    // always got: a tab and a carriage return.
    c.send(b"head -n 1 | cat -v\r");
    std::thread::sleep(Duration::from_millis(300));
    c.send(b"plain\x1b[105;5u\x1b[13;2u");
    c.wait_until("the line to come back from cat", |c| c.text().matches("plain").count() == 2);
    c.wait_until("the prompt", |c| c.text().matches("ready$").count() == 2);
    assert!(!c.text().contains("^[["), "{}", c.text());

    // A program asks for enhanced reports, checks that it got them, and is
    // then sent the keys as they really were.
    c.send(b"clear; printf '\\033[>1u\\033[?u'; head -n 2 | cat -v; printf '\\033[<u'; echo popped\r");
    c.wait_for("^[[?1u");
    c.send(b"\x1b[105;5u\x1b[13;2uq\r");
    c.wait_for("^[[105;5u^[[13;2uq");
    // Ctrl+C is a key like any other to such a program, not an interrupt.
    c.send(b"\x03\r");
    c.wait_for("^[[99;5u");
    c.wait_for("popped");
    // Once the program has let go, the keys mean what they used to.
    c.send(b"sleep 30\r");
    std::thread::sleep(Duration::from_millis(300));
    c.send(b"\x03");
    c.send(b"echo status-$?\r");
    c.wait_for("status-130");
}

#[test]
fn links_can_be_seen_followed_and_copied() {
    let sb = Sandbox::new();
    // Stand in for the system's way of opening links: note what was asked for.
    let (opener, opened) = (sb.root.join("opener.sh"), sb.root.join("opened.txt"));
    std::fs::write(&opener, format!("#!/bin/sh\necho \"$1\" >> '{}'\n", opened.display())).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&opener, std::fs::Permissions::from_mode(0o755)).unwrap();
    let asked = || std::fs::read_to_string(&opened).unwrap_or_default();
    let c = sb.attach_env("main", 110, 24, &[("ASTRUM_OPEN_TOOL", &opener.to_string_lossy())]);
    c.wait_for("ready$");

    // An address in plain text. Pointing at it says where it goes, without
    // the full stop that ends the sentence; Ctrl+click opens it.
    c.send(b"clear; echo see https://example.com/docs?q=1. and more\r");
    // (The line as printed, not as typed: the address is found by where it is.)
    c.wait_until("the line printed", |c| c.lines().iter().any(|l| l.starts_with("see https://")));
    let (col, row) = c.position_of("https://example.com").unwrap();
    c.hover(col + 4, row);
    c.wait_until("the status bar to show the link", |c| c.lines()[23].contains("https://example.com/docs?q=1 ") && c.lines()[23].contains("to open"));
    c.ctrl_click(col + 4, row);
    c.wait_until("the link to be opened", |_| asked() == "https://example.com/docs?q=1\n");
    // Away from it, the status bar is itself again, and Ctrl+click is just a click.
    c.hover(col - 3, row);
    c.wait_until("the status bar to return", |c| !c.lines()[23].contains("to open") && c.lines()[23].contains("SHELL"));
    c.ctrl_click(col - 3, row);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(asked().lines().count(), 1);

    // A link a program marked: the text says one thing, the target is
    // another, and the status bar shows the target.
    c.send(b"clear; printf '\\033]8;;https://hidden.example/page\\033\\\\click here\\033]8;;\\033\\\\ plain\\n'\r");
    c.wait_for("click here plain");
    let (col, row) = c.position_of("click here").unwrap();
    c.hover(col + 2, row);
    c.wait_until("the target in the status bar", |c| c.lines()[23].contains("https://hidden.example/page"));
    // The right-click menu opens it, or copies it.
    c.right_click(col + 2, row);
    c.wait_for("Open link");
    let (mc, mr) = c.position_of("Open link").unwrap();
    c.click(mc + 1, mr);
    c.wait_until("the marked link to be opened", |_| asked().ends_with("https://hidden.example/page\n"));
    // (The first menu gone before the next is asked for: what is waited
    // for below must be the new one.)
    c.wait_until("the menu closed", |c| !c.text().contains("Open link"));
    c.right_click(col + 2, row);
    c.wait_for("Copy link");
    let (mc, mr) = c.position_of("Copy link").unwrap();
    c.click(mc + 1, mr);
    c.wait_for("Copied the link");
    assert!(on_clipboard(&c, "https://hidden.example/page"));
    // Elsewhere the menu has no link entries.
    c.right_click(col + 14, row);
    c.wait_for("Split right");
    assert!(!c.text().contains("Open link"));
    c.send(b"\x1b");
    c.wait_until("the menu to close", |c| !c.text().contains("Split right"));

    // A link that is not to a page, mail or a file is not opened.
    c.send(b"clear; printf '\\033]8;;javascript:alert(1)\\033\\\\odd link\\033]8;;\\033\\\\\\n'\r");
    c.wait_until("the odd link", |c| c.lines()[1].starts_with("odd link"));
    // (The pointer has not moved, and what was under it has gone.)
    c.wait_until("the status bar to drop the old link", |c| !c.lines()[23].contains("hidden.example"));
    c.ctrl_click(2, 1);
    c.wait_for("not one Astrum opens");
    assert_eq!(asked().lines().count(), 2);
}

#[test]
fn what_one_terminal_does_cannot_misdirect_another() {
    let sb = Sandbox::new();
    let a = sb.attach("main", 90, 24);
    a.wait_for("ready$");
    for name in ["alpha", "beta", "gamma"] {
        a.send(format!("echo this-is-{name}\r").as_bytes());
        a.wait_for(&format!("this-is-{name}"));
        a.send(CTRL_B);
        a.wait_for("PREFIX");
        a.send(b",");
        a.send(format!("{name}\r").as_bytes());
        a.wait_until("the tab's name", |c| c.lines()[0].contains(name));
        if name != "gamma" {
            a.send(CTRL_B);
            a.wait_for("PREFIX");
            a.send(b"c");
            a.wait_until("a new tab's prompt", |c| !c.text().contains(&format!("this-is-{name}")) && c.text().contains("ready$"));
        }
    }
    // A second terminal of the same size. The first opens the menu of the
    // third tab; meanwhile the second closes the first tab, so every tab
    // has moved one place by the time "Close tab" is picked.
    let b = sb.attach("main", 90, 24);
    b.wait_until("three tabs on the second terminal", |c| c.lines()[0].contains("gamma"));
    let gamma = a.find_on_row(0, "gamma").unwrap();
    a.right_click(gamma + 1, 0);
    a.wait_for("Close tab");
    let alpha_close = b.find_on_row(0, "alpha").unwrap() + "alpha ".len();
    b.click(alpha_close, 0);
    b.wait_until("alpha closed", |c| !c.lines()[0].contains("alpha"));
    a.wait_until("alpha gone on the first terminal too, menu still open", |c| !c.lines()[0].contains("alpha") && c.text().contains("Close tab"));
    let (col, row) = a.position_of("Close tab").unwrap();
    a.click(col + 1, row);
    a.wait_until("the tab the menu was opened on to close", |c| !c.lines()[0].contains("gamma"));
    assert!(a.lines()[0].contains("beta"), "the tab that slid into its place is untouched: {:?}", a.lines()[0]);

    // Both terminals on the same tab, at the same size: nothing marks it as
    // the other's, and a click in the second lands where it was aimed.
    a.send(b"clear\r");
    a.send(CTRL_B);
    a.wait_for("PREFIX");
    a.send(b"|");
    a.wait_until("a prompt in the new pane", |c| c.column_of("ready$").is_some_and(|col| col > 44));
    a.send(b"echo right-side\r");
    a.wait_for("right-side");
    b.wait_for("right-side");
    assert!(!b.text().contains("in use in another window"), "{}", b.text());
    b.click(10, 10);
    b.send(b"echo typed-on-the-left\r");
    b.wait_for("typed-on-the-left");
    assert!(b.column_of("typed-on-the-left").unwrap() < 44, "the click moved the keyboard to the left pane: {}", b.text());
}

#[test]
fn shells_that_end_by_themselves_at_shutdown_do_not_erase_the_session() {
    // When the machine goes down, some shells end by themselves on being
    // told to, a moment before the server is told to stop as well. That
    // must not count as the session being closed.
    let sb = Sandbox::new();
    let mut c = sb.attach_env("main", 90, 24, &[("ASTRUM_SAVE_AFTER_MS", "300")]);
    c.wait_for("ready$");
    c.send(b"echo keep-me-$((9*9)); echo server-$PPID\r");
    c.wait_for("keep-me-81");
    let server = number_after(&c, "server-");
    let dir = saved_session(&sb, "main");
    c.wait_until("the session to be written out", |_| {
        std::fs::read_dir(&dir).is_ok_and(|d| d.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "txt")).any(|e| std::fs::read_to_string(e.path()).is_ok_and(|t| t.contains("keep-me-81"))))
    });
    c.send(format!("nohup sh -c 'sleep 0.15; kill -TERM {server}' >/dev/null 2>&1 & exit\r").as_bytes());
    c.wait_exit();
    c.wait_until("the session to be kept", |_| dir.join("session.json").exists());
    std::thread::sleep(Duration::from_millis(700));
    assert!(dir.join("session.json").exists());
    let c = sb.attach("main", 90, 24);
    c.wait_for("Restored 1 tab");
    c.wait_for("keep-me-81");
}

#[test]
fn the_service_is_not_removed_from_inside_the_session_it_runs() {
    // Stopping the service stops the session, and a command run in that
    // session would be cut off before it had finished the job.
    let sb = Sandbox::new();
    let shown = sb.run(&["-s", "work", "service", "install", "--print"]);
    let (path, text) = shown.split_once('\n').unwrap();
    let path = PathBuf::from(path.trim_start_matches("# "));
    assert!(path.starts_with(&sb.root), "{path:?}");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    for action in ["uninstall", "install"] {
        // (The definition differs from what would be written now, so an install would replace it.)
        std::fs::write(&path, format!("{text}\n")).unwrap();
        let out = sb.run_with(&["-s", "work", "service", action], &[("ASTRUM", "1"), ("ASTRUM_SESSION", "work")]);
        assert!(out.contains("which this command is running in"), "{action}: {out}");
        assert!(path.exists(), "{action} left the definition alone");
    }
}

#[test]
fn search_and_paging_hold_up_when_the_pane_changes() {
    let sb = Sandbox::new();
    let c = sb.attach("main", 120, 24);
    c.wait_for("ready$");
    // Something to find far to the right, then a search that lands on it.
    c.send(b"m=marker; printf '%110s\\n' far-right-$m\r");
    c.wait_until("the marker at the right", |c| c.column_of("far-right-marker").is_some_and(|col| col > 80));
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"/");
    c.wait_for("find:");
    c.send(b"far-right-marker");
    c.wait_for("1 of 1");
    // The window gets much narrower: the column the search stands on is
    // gone. Carrying on typing in the search must not bring the session down.
    c.resize(60, 24);
    c.wait_until("the narrower window", |c| c.lines()[23].trim_end().ends_with("menu") && c.lines()[23].chars().count() <= 60);
    c.send(b"\x7f");
    c.send(b"r");
    c.wait_until("the search still at work", |c| c.lines()[1].contains("find:") && c.lines()[1].contains("of 1"));
    c.send(b"\x1b");
    c.wait_until("the search to close", |c| !c.text().contains("find:"));
    c.send(b"echo alive-$((2+2))\r");
    c.wait_for("alive-4");

    // Paging in copy mode moves one page at a time, and comes back to
    // where it was. (22 rows of pane: lines 80 to 100 and the prompt.)
    c.send(b"clear; seq 1 100\r");
    c.wait_until("the numbers", |c| c.lines()[21].trim() == "100" && c.lines()[22].contains("ready$"));
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"[");
    c.wait_for("COPY");
    assert_eq!(c.lines()[2].trim(), "81");
    c.send(b"\x1b[5~");
    c.wait_until("one page back", |c| c.lines()[2].trim() == "60");
    c.send(b"\x1b[5~");
    c.wait_until("two pages back", |c| c.lines()[2].trim() == "39");
    c.send(b"\x1b[6~");
    c.wait_until("forward a page", |c| c.lines()[2].trim() == "60");
    c.send(b"\x1b[6~");
    c.wait_until("back where it started", |c| c.lines()[2].trim() == "81");
    c.send(b"q");
    c.wait_until("copy mode to end", |c| !c.text().contains("COPY"));
}

#[test]
fn keys_can_be_given_to_other_things_in_the_config() {
    let sb = Sandbox::new();
    sb.write_config(
        "[keys]\nnew_tab = [\"ctrl+t\", \"y\"]\nsplit_right = \"v\"\nnext_tab = \"alt+right\"\nprev_tab = \"alt+left\"\ndetach_all = \"none\"\nzoom = \"not a key\"\n",
    );
    // The listing says what the keys are now, and what could not be read.
    let listing = sb.run(&["keys"]);
    assert!(listing.lines().any(|l| l.starts_with("new_tab") && l.contains("ctrl+t, y")), "{listing}");
    assert!(listing.lines().any(|l| l.starts_with("detach_all") && l.contains("none")), "{listing}");
    assert!(listing.lines().any(|l| l.starts_with("close") && l.contains("x, w")), "an action left alone keeps its keys: {listing}");
    assert!(listing.contains("`not a key` is not a key"), "{listing}");

    let c = sb.attach("main", 200, 24);
    c.wait_for("ready$");
    // The session says so too, once, when it starts.
    c.wait_for("Config problem");
    c.send(b"echo first-tab\r");
    c.wait_for("first-tab");

    // A key with Ctrl works by itself, without the prefix.
    c.send(b"\x14");
    c.wait_until("a second tab from Ctrl+T", |c| c.lines()[0].contains(" 2 "));
    // Its other key is pressed after the prefix; the key it used to have does nothing.
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    assert!(c.lines()[23].contains("y new tab") && c.lines()[23].contains("v split right"), "the hint line shows the keys as they are: {:?}", c.lines()[23]);
    c.send(b"y");
    c.wait_until("a third tab from the prefix and y", |c| c.lines()[0].contains(" 3 "));
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"c");
    c.wait_until("the prefix to be let go", |c| !c.text().contains("PREFIX"));
    assert!(!c.lines()[0].contains(" 4 "), "c no longer opens a tab: {:?}", c.lines()[0]);

    // Alt with the arrows moves between tabs, as asked.
    c.send(b"\x1b[1;3D");
    c.send(b"\x1b[1;3D");
    c.wait_for("first-tab");
    c.send(b"\x1b[1;3C");
    c.wait_until("the next tab", |c| !c.text().contains("first-tab"));
    c.send(b"\x1b[1;3D");
    c.wait_for("first-tab");

    // The new split key, and the menu showing the keys as they are.
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"v");
    c.wait_until("a divider down the middle", |c| c.lines()[10].contains('│'));
    let (col, row) = c.position_of("≡ menu").unwrap();
    c.click(col + 2, row);
    c.wait_for("Split down");
    let menu = c.text();
    assert!(menu.lines().any(|l| l.contains("New tab") && l.contains("^T")), "{menu}");
    assert!(menu.lines().any(|l| l.contains("Split right") && l.contains("^B v")), "{menu}");
    c.send(b"\x1b");
}

#[test]
fn a_change_to_the_config_file_takes_effect_in_the_running_session() {
    let sb = Sandbox::new();
    let c = sb.attach_env("main", 100, 24, &[("COLORTERM", "truecolor")]);
    c.wait_for("ready$");
    assert!(c.lines()[23].contains("^B ? help"));
    assert!(!c.raw().contains("48;2;"), "no theme yet");

    // A theme, a key and another prefix, written while the session runs.
    sb.write_config("theme = \"mcdermott\"\nprefix = \"ctrl+a\"\n\n[keys]\nnew_tab = \"y\"\n");
    c.wait_for("Settings reloaded");
    c.wait_until("the theme", |c| c.raw().contains("48;2;4;1;2"));
    c.wait_until("the new prefix in the status bar", |c| c.lines()[23].contains("^A ? help"));
    c.send(b"\x01");
    c.wait_for("PREFIX");
    c.send(b"y");
    c.wait_until("a second tab from the new key", |c| c.lines()[0].contains(" 2 "));
    // The old prefix is an ordinary key again: it goes to the shell.
    c.wait_for("ready$");
    c.send(CTRL_B);
    std::thread::sleep(Duration::from_millis(300));
    assert!(!c.text().contains("PREFIX"));

    // A file that cannot be read changes nothing, and says why.
    sb.write_config("theme = \"mcdermott\"\nprefix = [unfinished\n");
    c.wait_for("nothing was changed");
    c.send(b"\x01");
    c.wait_for("PREFIX");
    c.send(b"y");
    c.wait_until("a third tab: the keys are as they were", |c| c.lines()[0].contains(" 3 "));

    // Something odd that does not stop the file from being read is reported, and the rest applies.
    sb.write_config("theme = \"nord\"\n\n[keys]\nzoom = \"not a key\"\n");
    c.wait_for("Config problem: [keys] zoom");
    c.wait_until("the prefix back to its default", |c| c.lines()[23].contains("^B ? help"));
}

#[test]
fn the_settings_screen_changes_things_at_once_and_remembers_them() {
    let sb = Sandbox::new();
    let state = || std::fs::read_to_string(sb.root.join("cfg/state.toml")).unwrap_or_default();
    let mut c = sb.attach("main", 110, 30);
    c.wait_for("ready$");

    // From the menu, with the mouse.
    let (col, row) = c.position_of("≡ menu").unwrap();
    c.click(col + 2, row);
    c.wait_for("Settings");
    let (col, row) = c.position_of("Settings").unwrap();
    c.click(col + 1, row);
    c.wait_for("Agent panel sits");
    assert!(c.text().contains("beside the shell when there is room"));
    // Clicking a row changes its value, there and then, and it is written down.
    let (col, row) = c.position_of("Agent panel sits").unwrap();
    c.click(col + 2, row);
    c.wait_for("below the shell");
    c.wait_until("the choice to be saved", |_| state().contains("agent_panel = \"bottom\""));
    let (col, row) = c.position_of("Hide keys and passwords").unwrap();
    c.click(col + 2, row);
    c.wait_until("redaction off", |_| state().contains("redact_secrets = false"));
    // The keyboard works too: down to a row, Enter to change it, Left to go back.
    let (col, row) = c.position_of("A stopped session comes back with").unwrap();
    c.click(col + 2, row);
    c.wait_for("its tabs only");
    c.send(b"\x1b[D");
    c.wait_for("its tabs and what was on screen");
    c.send(b"\x1b[D");
    c.wait_until("nothing kept", |_| state().contains("restore = \"off\""));
    c.send(b"\r");
    c.wait_until("everything kept again", |_| state().contains("restore = \"all\""));
    // A row that opens something opens it.
    let (col, row) = c.position_of("Theme").unwrap();
    c.click(col + 2, row);
    c.wait_for("Previewing as you move");
    c.send(b"\x1b");
    c.wait_until("the list to close", |c| !c.text().contains("Previewing as you move"));

    // The choices outlast the session, and a change to the config file does not undo them.
    assert!(sb.run(&["kill", "-s", "main", "--forget"]).contains("Stopped"));
    c.wait_exit();
    let c = sb.attach("main", 110, 30);
    c.wait_for("ready$");
    sb.write_config("agent_panel = \"side\"\n");
    c.wait_for("Settings reloaded");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"/settings\r");
    c.wait_for("Agent panel sits");
    assert!(c.text().contains("below the shell"), "what was chosen here still stands: {}", c.text());
    assert!(c.lines().iter().any(|l| l.contains("Hide keys and passwords") && l.contains("off")));
    // Until they are forgotten: then the config file decides again.
    let (col, row) = c.position_of("Forget the choices made here").unwrap();
    c.click(col + 2, row);
    c.wait_until("the config file's value", |c| c.lines().iter().any(|l| l.contains("Agent panel sits") && l.contains("beside the shell") && !l.contains("room")));
    assert!(c.lines().iter().any(|l| l.contains("Hide keys and passwords") && l.contains("on")));
    assert!(!state().contains("agent_panel") && state().contains("welcomed = true"), "{}", state());
    // The close button closes.
    let top = c.lines().iter().position(|l| l.contains("╭ Settings")).unwrap();
    let close = c.find_on_row(top, "✕").unwrap();
    c.click(close, top);
    c.wait_until("the settings to close", |c| !c.text().contains("Agent panel sits"));
}

#[test]
fn someone_new_is_shown_around_once() {
    let sb = Sandbox::new();
    // Nothing of Astrum's here yet: a first run.
    std::fs::remove_file(sb.root.join("cfg/state.toml")).unwrap();
    let mut c = sb.attach("main", 100, 26);
    c.wait_for("Welcome to Astrum");
    c.wait_for("ready$");
    // Keys do not fall through to the shell while it is up.
    c.send(b"zz");
    std::thread::sleep(Duration::from_millis(200));
    assert!(!c.text().contains("ready$ zz"));
    // Through the cards with the mouse, and back with the keyboard.
    let (col, row) = c.position_of(" Next ").unwrap();
    c.click(col + 2, row);
    c.wait_for("Tabs and panes");
    c.click(col + 2, row);
    c.wait_for("The agent");
    assert!(c.text().contains("Choose a model"), "no model yet, so the card offers to choose one");
    c.send(b"\x1b[D");
    c.wait_for("Tabs and panes");
    c.send(b"\r");
    c.send(b"\r");
    c.wait_for("Coming back");
    let (col, row) = c.position_of(" Done ").unwrap();
    c.click(col + 2, row);
    c.wait_until("the walkthrough to close", |c| !c.text().contains("Coming back"));
    assert!(std::fs::read_to_string(sb.root.join("cfg/state.toml")).unwrap().contains("welcomed = true"));
    c.send(b"echo typing-works-$((1+1))\r");
    c.wait_for("typing-works-2");

    // Not again the next time; but the settings can bring it back.
    assert!(sb.run(&["kill", "-s", "main", "--forget"]).contains("Stopped"));
    c.wait_exit();
    let c = sb.attach("main", 100, 26);
    c.wait_for("ready$");
    std::thread::sleep(Duration::from_millis(300));
    assert!(!c.text().contains("Welcome to Astrum"));
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b".");
    c.wait_for("Keep conversations");
    // (The window is too short for every setting: the rest are a click on.)
    while !c.text().contains("Show the walkthrough") {
        let (col, row) = c.position_of("▼ more").expect("more settings below");
        c.click(col + 1, row);
        c.wait_until("further down the settings", |c| c.text().contains("▲ more"));
    }
    let (col, row) = c.position_of("Show the walkthrough").unwrap();
    c.click(col + 2, row);
    c.wait_for("Welcome to Astrum");
    c.send(b"\x1b");
    c.wait_until("skipped", |c| !c.text().contains("Welcome to Astrum"));

    // Someone who has a config file already is not new.
    let sb = Sandbox::new();
    std::fs::remove_file(sb.root.join("cfg/state.toml")).unwrap();
    sb.write_config("scrollback = 5000\n");
    let c = sb.attach("main", 100, 26);
    c.wait_for("ready$");
    std::thread::sleep(Duration::from_millis(300));
    assert!(!c.text().contains("Welcome to Astrum"));
}

/// Whether the session is drawn at the width this terminal has: its name
/// sits at the right-hand end of the top bar, which a session drawn wider
/// would have off the edge.
fn drawn_at_width(c: &Client, cols: usize) -> bool {
    let top = c.lines()[0].trim_end().to_string();
    let end = top.chars().count();
    top.ends_with("main ▾") && end <= cols && end + 3 > cols
}

#[test]
fn a_resize_that_arrives_together_with_input_is_not_missed() {
    let sb = Sandbox::new();
    let c = sb.attach("main", 120, 30);
    c.wait_for("ready$");
    assert!(drawn_at_width(&c, 120), "{}", c.text());
    // A terminal can change size and send something in the same instant:
    // a window that is split loses the focus as it shrinks, and says so.
    // Over and over, so that the two are sure to be found waiting together.
    for round in 0..150 {
        let cols = if round % 2 == 0 { 90 } else { 120 };
        c.resize(cols, 24);
        c.send(b"\x1b[O");
        let deadline = Instant::now() + Duration::from_secs(3);
        while !drawn_at_width(&c, cols as usize) {
            assert!(Instant::now() < deadline, "round {round}: the session never took the new width {cols}\n{}", c.text());
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    c.resize(90, 24);
    c.wait_until("the session drawn at the last size", |c| drawn_at_width(c, 90));
    c.send(b"echo now-$(tput cols)x$(tput lines)\r");
    c.wait_for("now-90x22");
}

#[test]
fn the_agent_panel_sits_beside_the_shell_on_a_wide_terminal() {
    let sb = Sandbox::new();
    let c = sb.attach("main", 160, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("Astrum agent");
    // To the right of the shell, which keeps its full height.
    assert!(c.column_of("Astrum agent").unwrap() > 95, "{}", c.text());
    c.send(CTRL_SPACE);
    c.send(b"echo size-$(tput cols)x$(tput lines)\r");
    c.wait_for("size-95x28");
    // The line between them is the handle for resizing.
    assert_eq!(c.lines()[10].chars().nth(95), Some('│'));
    c.drag((95, 10), (110, 10));
    c.wait_until("the edge where it was dropped", |c| c.lines()[10].chars().nth(110) == Some('│'));
    c.send(b"echo wider-$(tput cols)\r");
    c.wait_for("wider-110");

    // In a narrower window the panel goes below the shell, as before.
    c.resize(100, 30);
    c.wait_until("the session drawn at the new width", |c| drawn_at_width(c, 100));
    c.send(b"clear; echo narrow-$(tput cols)x$(tput lines)\r");
    c.wait_for("narrow-100x15");

    // And it can be kept below whatever the width.
    let sb = Sandbox::new();
    sb.write_config("agent_panel = \"bottom\"\n");
    let c = sb.attach("main", 160, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("Astrum agent");
    c.send(CTRL_SPACE);
    c.send(b"echo below-$(tput cols)x$(tput lines)\r");
    c.wait_for("below-160x15");
}

#[test]
fn the_agent_keeps_its_pane_while_you_work_in_another() {
    let (sb, bodies) = agent_sandbox("safe");
    let c = sb.attach("main", 101, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    // The agent starts on something in the only pane there is...
    c.send(b"go SLOWLY\r");
    c.wait_until("the request", |_| bodies.lock().unwrap().len() == 1);
    // ...and while it thinks, the user opens a second pane and works there.
    c.send(CTRL_B);
    c.send(b"|");
    c.wait_until("a prompt in the new pane", |c| c.column_of("ready$").is_some_and(|col| col > 50));
    c.send(b"echo mine-$((3+3))\r");
    c.wait_for("mine-6");
    // The agent's command runs in the pane it started in, not the one with the keyboard.
    c.wait_for("agent-ran-42");
    c.wait_for("Verdict: the shell printed forty-two.");
    assert!(c.first_column_of("agent-ran-42").unwrap() < 50 && c.column_of("agent-ran-42").unwrap() < 50, "{}", c.text());
    assert!(c.column_of("mine-6").unwrap() > 50, "{}", c.text());
    // Once it is done, it follows the keyboard: the next question is about the right-hand pane.
    // (Done, not only answered: the answer is on screen a moment before
    // the turn is over, and a line sent in that moment is added to it.)
    c.wait_for("Ask anything");
    c.send(CTRL_SPACE);
    c.send(b"and now?\r");
    c.wait_until("the next request", |_| bodies.lock().unwrap().len() == 3);
    assert!(bodies.lock().unwrap()[2].contains("$ echo mine-$((3+3))"), "{}", bodies.lock().unwrap()[2]);
}

/// One `application/vnd.amazon.eventstream` message (checksums zeroed).
fn event_frame(kind: &str, payload: &[u8]) -> Vec<u8> {
    let mut headers = Vec::new();
    for (k, v) in [(":message-type", "event"), (":event-type", kind), (":content-type", "application/json")] {
        headers.push(k.len() as u8);
        headers.extend_from_slice(k.as_bytes());
        headers.push(7);
        headers.extend_from_slice(&(v.len() as u16).to_be_bytes());
        headers.extend_from_slice(v.as_bytes());
    }
    let total = 12 + headers.len() + payload.len() + 4;
    let mut out = Vec::new();
    out.extend_from_slice(&(total as u32).to_be_bytes());
    out.extend_from_slice(&(headers.len() as u32).to_be_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&headers);
    out.extend_from_slice(payload);
    out.extend_from_slice(&[0; 4]);
    out
}

/// A stand-in for a model endpoint (OpenAI-compatible, or Amazon Bedrock's
/// Converse stream when the request path asks for it). The first completion asks
/// to run a command; later ones answer according to whether the command's
/// output came back in the conversation. A request to summarize a
/// conversation gets a summary that mentions that output.
fn mock_model() -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = bodies.clone();
    std::thread::spawn(move || {
        let mut overflowed = false;
        // What has been made to fail once already, by the word that asks for it.
        let mut failed: Vec<&str> = Vec::new();
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut data = Vec::new();
            let mut buf = [0u8; 8192];
            let (mut header_end, mut length) = (None, 0usize);
            loop {
                let Ok(n) = stream.read(&mut buf) else { break };
                if n == 0 {
                    break;
                }
                data.extend_from_slice(&buf[..n]);
                if header_end.is_none() {
                    if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                        header_end = Some(pos + 4);
                        let head = String::from_utf8_lossy(&data[..pos]).to_lowercase();
                        length = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:").and_then(|v| v.trim().parse().ok()))
                            .unwrap_or(0);
                    }
                }
                if header_end.is_some_and(|h| data.len() >= h + length) {
                    break;
                }
            }
            let Some(h) = header_end else { continue };
            let head = String::from_utf8_lossy(&data[..h]).into_owned();
            let body = String::from_utf8_lossy(&data[h..]).into_owned();
            if head.contains("/converse-stream") {
                // Amazon Bedrock flavor: binary event-stream frames.
                let mut all = seen.lock().unwrap();
                let first = all.is_empty();
                all.push(format!("{}\n{body}", head.lines().next().unwrap_or("")));
                let events: Vec<(&str, String)> = if first {
                    vec![
                        ("messageStart", r#"{"role":"assistant"}"#.into()),
                        ("contentBlockStart", r#"{"contentBlockIndex":0,"start":{"toolUse":{"toolUseId":"tu_1","name":"run_command"}}}"#.into()),
                        ("contentBlockDelta", r#"{"contentBlockIndex":0,"delta":{"toolUse":{"input":"{\"command\":\"printf "}}}"#.into()),
                        ("contentBlockDelta", r#"{"contentBlockIndex":0,"delta":{"toolUse":{"input":"agent-ran-%d 42\"}"}}}"#.into()),
                        ("contentBlockStop", r#"{"contentBlockIndex":0}"#.into()),
                        ("messageStop", r#"{"stopReason":"tool_use"}"#.into()),
                        ("metadata", r#"{"usage":{"inputTokens":10,"outputTokens":5,"totalTokens":15}}"#.into()),
                    ]
                } else {
                    let verdict = if body.contains("agent-ran-42") { "Verdict: Bedrock saw forty-two." } else { "Verdict: nothing came back." };
                    vec![
                        ("contentBlockDelta", format!(r#"{{"contentBlockIndex":0,"delta":{{"text":"{verdict}"}}}}"#)),
                        ("contentBlockStop", r#"{"contentBlockIndex":0}"#.into()),
                        ("messageStop", r#"{"stopReason":"end_turn"}"#.into()),
                    ]
                };
                let mut wire = Vec::new();
                for (kind, payload) in events {
                    wire.extend(event_frame(kind, payload.as_bytes()));
                }
                let _ = stream.write_all(
                    format!("HTTP/1.1 200 OK\r\nContent-Type: application/vnd.amazon.eventstream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", wire.len())
                        .as_bytes(),
                );
                let _ = stream.write_all(&wire);
                continue;
            }
            if head.starts_with("POST") && head.lines().next().is_some_and(|l| l.contains("/responses")) {
                // OpenAI's Responses flavor: typed events, the model's thinking
                // handed over as an item to be passed back.
                seen.lock().unwrap().push(format!("{}\n{body}", head.lines().next().unwrap_or("")));
                let first = !body.contains("function_call_output");
                // An account that may not see a summary of the thinking.
                if body.contains("NO-SUMMARY") && body.contains(r#""summary":"auto""#) {
                    let payload = r#"{"error":{"message":"Your organization must be verified to generate reasoning summaries."}}"#;
                    let _ = stream.write_all(
                        format!("HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len())
                            .as_bytes(),
                    );
                    continue;
                }
                let events: Vec<String> = if first {
                    vec![
                        r#"{"type":"response.created","response":{"status":"in_progress"}}"#.into(),
                        r#"{"type":"response.reasoning_summary_text.delta","delta":"Working it out."}"#.into(),
                        r#"{"type":"response.output_item.done","output_index":0,"item":{"id":"rs_1","type":"reasoning","summary":[{"type":"summary_text","text":"Working it out."}],"encrypted_content":"sealed-thinking-1"}}"#.into(),
                        r#"{"type":"response.function_call_arguments.delta","output_index":1,"delta":"{\"command\":"}"#.into(),
                        r#"{"type":"response.output_item.done","output_index":1,"item":{"id":"fc_1","type":"function_call","status":"completed","call_id":"call_r1","name":"run_command","arguments":"{\"command\":\"printf agent-ran-%d 42\"}"}}"#.into(),
                        r#"{"type":"response.completed","response":{"status":"completed","usage":{"input_tokens":10,"output_tokens":5,"input_tokens_details":{"cached_tokens":4}}}}"#.into(),
                    ]
                } else {
                    let verdict = if body.contains("agent-ran-42") { "Verdict: Responses saw forty-two." } else { "Verdict: nothing came back." };
                    vec![
                        format!(r#"{{"type":"response.output_text.delta","delta":"{verdict}"}}"#),
                        format!(r#"{{"type":"response.output_item.done","output_index":0,"item":{{"id":"msg_1","type":"message","role":"assistant","status":"completed","content":[{{"type":"output_text","text":"{verdict}","annotations":[]}}]}}}}"#),
                        r#"{"type":"response.completed","response":{"status":"completed","usage":{"input_tokens":20,"output_tokens":5}}}"#.into(),
                    ]
                };
                let payload: String = events.iter().map(|e| format!("data: {e}\n\n")).collect();
                let _ = stream.write_all(
                    format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len()).as_bytes(),
                );
                continue;
            }
            let (ctype, payload) = if head.starts_with("GET /api/tags") {
                // What a local model runner says about its models: one it
                // forwards to a hosted service, one it runs itself.
                (
                    "application/json",
                    r#"{"models":[{"name":"mock-hosted","remote_host":"https://models.example","details":{"context_length":12}},{"name":"mock-local","details":{"context_length":12}}]}"#
                        .to_string(),
                )
            } else if head.starts_with("GET") {
                ("application/json", r#"{"data":[{"id":"mock-model"}]}"#.to_string())
            } else {
                let mut all = seen.lock().unwrap();
                let first = all.is_empty();
                all.push(body.clone());
                drop(all);
                // A prompt carrying this word is refused once, the way a
                // provider refuses a conversation that has grown too long.
                if body.contains("OVERFLOW-ONCE") && !overflowed {
                    overflowed = true;
                    let payload = r#"{"error":{"message":"This model's maximum context length is 12 tokens. Please reduce the length of the messages."}}"#;
                    let _ = stream.write_all(
                        format!("HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len())
                            .as_bytes(),
                    );
                    continue;
                }
                // A provider that is busy: once, asking to be left alone for a
                // second; or every time, asking for half a minute.
                let busy_once = body.contains("BUSY-ONCE") && !failed.contains(&"busy");
                if busy_once || body.contains("BUSY-LONG") {
                    failed.push("busy");
                    let payload = r#"{"error":{"message":"Too many requests just now."}}"#;
                    let wait = if busy_once { 1 } else { 30 };
                    let _ = stream.write_all(
                        format!("HTTP/1.1 429 Too Many Requests\r\nContent-Type: application/json\r\nRetry-After: {wait}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len())
                            .as_bytes(),
                    );
                    continue;
                }
                // A connection that closes before any of the reply, or part
                // of the way through it: once each.
                let cuts = [("CUT-EARLY-ONCE", ""), ("CUT-MID-ONCE", "data: {\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"Half a reply that is los\"},\"finish_reason\":null}]}\n\n")];
                if let Some((word, sent)) = cuts.into_iter().find(|(word, _)| body.contains(word) && !failed.contains(word)) {
                    failed.push(word);
                    let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{sent}").as_bytes());
                    let _ = stream.flush();
                    // Long enough for the part sent to be shown.
                    std::thread::sleep(Duration::from_millis(600));
                    continue;
                }
                // This model takes no "high": asked for it, it refuses the
                // request, the way a server that does not know a level does.
                if body.contains(r#""reasoning_effort":"high""#) {
                    let payload = r#"{"error":{"message":"reasoning_effort high is not supported by this model"}}"#;
                    let _ = stream.write_all(
                        format!("HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len())
                            .as_bytes(),
                    );
                    continue;
                }
                // A conversation carrying this word is answered slowly, which
                // leaves time to type while the agent is "thinking".
                if body.contains("SLOWLY") {
                    std::thread::sleep(Duration::from_millis(1200));
                }
                // "TOOLCALL name {arguments}" in the latest prompt makes the
                // model ask for exactly that tool; once its result is back,
                // the model says so.
                let scripted = scripted_tool_call(&body);
                let summarizing = body.contains("handover summary");
                // Asked to follow a command the user started: wait for it with
                // command_status, then report what came back.
                let watching = body.contains("it is still running") && !body.contains("slept-2-done");
                // A request carrying this key is told so: how a test knows
                // which key a provider was called with.
                let keyed = head.to_lowercase().contains("authorization: bearer test-key-in-the-store");
                let chunk = if body.contains("TABLE-PLEASE") {
                    r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":"Two to weigh:\n\n| Country | Why consider it | Main trade-off |\n|---|---|---:|\n| **Malaysia** | Affordable food, housing and private healthcare; English widely spoken in cities | Hot, humid climate |\n| Mexico | Good value | Safety varies |\n\nVerdict: tabled."},"finish_reason":null}]}"#.to_string()
                } else if body.contains("CODE-PLEASE") {
                    r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":"Verdict: coded.\n\nA long line: one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty twenty-one twenty-two.\n\n```sh\ncargo build --release --locked --target x86_64-unknown-linux-musl --features alpha,beta,gamma,delta,epsilon,zeta\n```\nShort last line."},"finish_reason":null}]}"#.to_string()
                } else if keyed {
                    r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":"Verdict: the key arrived."},"finish_reason":null}]}"#.to_string()
                } else if let Some(scripted) = &scripted {
                    scripted.clone()
                } else if first && body.contains("Draft a commit message") {
                    r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":"","tool_calls":[{"index":0,"id":"call_c","type":"function","function":{"name":"run_command","arguments":"{\"command\":\"git commit -m 'Add a second line'\"}"}}]},"finish_reason":null}]}"#
                        .to_string()
                } else if body.contains("TOOLCALL ") && !summarizing {
                    r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":"Verdict: the tool answered."},"finish_reason":null}]}"#.to_string()
                } else if body.contains("slept-2-done") {
                    r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":"Verdict: your command finished."},"finish_reason":null}]}"#.to_string()
                } else if watching {
                    r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":"","tool_calls":[{"index":0,"id":"call_w","type":"function","function":{"name":"command_status","arguments":"{\"wait_secs\":20}"}}]},"finish_reason":null}]}"#
                        .to_string()
                } else if summarizing {
                    r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":"Handover: the shell printed agent-ran-42, exit code: 0."},"finish_reason":null}]}"#.to_string()
                } else if first {
                    r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":"","tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"run_command","arguments":"{\"command\":\"printf agent-ran-%d 42\",\"explanation\":\"Checking arithmetic.\"}"}}]},"finish_reason":null}]}"#
                        .to_string()
                } else if body.contains("agent-ran-42") && body.contains("exit code: 0") {
                    r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":"Verdict: the shell printed **forty-two**."},"finish_reason":null}]}"#.to_string()
                } else {
                    r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":"Verdict: no command output reached me."},"finish_reason":null}]}"#.to_string()
                };
                let finish = if !keyed && (scripted.is_some() || (!body.contains("TOOLCALL ") && (watching || (first && !summarizing)))) { "tool_calls" } else { "stop" };
                (
                    "text/event-stream",
                    format!(
                        "data: {chunk}\n\ndata: {{\"choices\":[{{\"index\":0,\"delta\":{{}},\"finish_reason\":\"{finish}\"}}]}}\n\ndata: {{\"choices\":[],\"usage\":{{\"prompt_tokens\":10,\"completion_tokens\":5,\"prompt_tokens_details\":{{\"cached_tokens\":4}}}}}}\n\ndata: [DONE]\n\n"
                    ),
                )
            };
            let _ = stream.write_all(
                format!("HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len())
                    .as_bytes(),
            );
        }
    });
    (port, bodies)
}

/// The tool call a prompt of the form `TOOLCALL name {json arguments}` asks
/// the stand-in model to make, as a streamed chunk, when that prompt is the
/// last thing in the conversation.
fn scripted_tool_call(body: &str) -> Option<String> {
    let request: serde_json::Value = serde_json::from_str(body).ok()?;
    let last = request["messages"].as_array()?.last()?;
    if last["role"] != "user" {
        return None;
    }
    let text = last["content"].as_str()?;
    let rest = &text[text.rfind("TOOLCALL ")? + "TOOLCALL ".len()..];
    let (name, arguments) = rest.split_once(' ')?;
    let arguments: serde_json::Value = serde_json::from_str(arguments.trim()).ok()?;
    Some(
        serde_json::json!({"choices": [{"index": 0, "delta": {"role": "assistant", "content": "", "tool_calls": [
            {"index": 0, "id": "call_s", "type": "function", "function": {"name": name, "arguments": arguments.to_string()}}
        ]}, "finish_reason": null}]})
        .to_string(),
    )
}

fn agent_sandbox(autonomy: &str) -> (Sandbox, Arc<Mutex<Vec<String>>>) {
    let (port, bodies) = mock_model();
    let sb = Sandbox::new();
    sb.write_config(&format!(
        "[agent]\nprovider = \"mock\"\nmodel = \"mock-model\"\nautonomy = \"{autonomy}\"\n\n[providers.mock]\nkind = \"openai\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\n"
    ));
    (sb, bodies)
}

#[test]
fn agent_asks_then_runs_the_command_in_the_live_shell() {
    let (sb, bodies) = agent_sandbox("ask");
    let c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"what is six times seven?\r");

    // "Ask first": nothing runs until the user approves.
    c.wait_for("Run this command?");
    assert!(c.text().contains("printf agent-ran-%d 42"));
    assert!(!c.text().contains("agent-ran-42"), "the command must not run before approval");
    c.send(b"y");

    // The command runs in the shell pane, and its output goes back to the model.
    c.wait_for("agent-ran-42");
    c.wait_for("Verdict: the shell printed forty-two.");
    let sent = bodies.lock().unwrap();
    assert_eq!(sent.len(), 2, "one request per model step");
    assert!(sent[0].contains("what is six times seven?") && sent[0].contains("<context>"));
    assert!(sent[1].contains("\"role\":\"tool\"") && sent[1].contains("call_1"));
}

#[test]
fn how_hard_the_model_thinks_is_chosen_with_the_mouse_kept_and_sent() {
    let (sb, bodies) = agent_sandbox("ask");
    let state = || std::fs::read_to_string(sb.root.join("cfg/state.toml")).unwrap_or_default();
    let c = sb.attach("main", 120, 30);
    c.wait_for("ready$");

    // The chip beside the model: a click lists the levels this model takes.
    c.wait_for("◔ effort");
    let (col, row) = c.position_of("◔ effort").unwrap();
    c.click(col + 2, row);
    c.wait_for("How hard mock-model thinks");
    assert!(c.text().contains("the model's own level"));
    assert!(!c.text().contains("xhigh"), "a level this kind of provider is not asked for must not be offered:\n{}", c.text());
    let (col, row) = c.position_of("quickest, for simple work").unwrap();
    c.click(col, row);
    c.wait_for("◔ low");
    c.wait_until("the level to be kept by model", |_| state().contains("\"mock/mock-model\" = \"low\""));

    // It goes with every request from then on.
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"what is six times seven?\r");
    c.wait_for("Run this command?");
    assert!(bodies.lock().unwrap().last().unwrap().contains(r#""reasoning_effort":"low""#));
    c.send(b"y");
    c.wait_for("Verdict: the shell printed forty-two.");
    assert!(bodies.lock().unwrap().iter().all(|b| b.contains(r#""reasoning_effort":"low""#)));

    // A level the server refuses: asked again without one, and said so.
    c.send(b"/effort high\r");
    c.wait_for("◔ high");
    c.send(b"and again?\r");
    c.wait_for("did not take the effort level");
    {
        let sent = bodies.lock().unwrap();
        assert!(sent[sent.len() - 2].contains(r#""reasoning_effort":"high""#));
        assert!(!sent[sent.len() - 1].contains("reasoning_effort"), "the second asking must carry no level");
    }

    // The model is back at its own level, and stays there: it is not asked
    // for what it refused at every turn after.
    c.wait_for("◔ effort");
    c.wait_until("the refused level to be let go", |_| state().contains("\"mock/mock-model\" = \"default\""));

    // A level this model is not offered is not kept.
    c.send(b"/effort xhigh\r");
    c.wait_for("takes: default, low, medium, high");
    assert!(state().contains("\"mock/mock-model\" = \"default\""));
    c.send(b"/effort medium\r");
    c.wait_for("◔ medium");
    c.send(b"/effort default\r");
    c.wait_for("◔ effort");
    c.wait_until("default to be kept", |_| state().contains("\"mock/mock-model\" = \"default\""));

    // What the config file says for a model holds until a level is chosen here.
    // (Seen by a session started after it was written.)
    std::fs::write(sb.root.join("cfg/state.toml"), "welcomed = true\n").unwrap();
    let config = std::fs::read_to_string(sb.root.join("cfg/config.toml")).unwrap();
    sb.write_config(&format!("{config}\n[models.mock-model]\neffort = \"medium\"\n"));
    let c = sb.attach("second", 120, 30);
    c.wait_for("◔ medium");
}

#[test]
fn declining_tells_the_model_instead_of_running() {
    let (sb, bodies) = agent_sandbox("ask");
    let c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"do the thing\r");
    c.wait_for("Run this command?");
    c.send(b"n");
    c.wait_for("What should the agent do instead?");
    c.send(b"never mind\r");

    c.wait_for("Verdict: no command output reached me.");
    assert!(!c.text().contains("agent-ran-42"), "a declined command must not run");
    let sent = bodies.lock().unwrap();
    assert!(sent[1].contains("declined") && sent[1].contains("never mind"), "{}", sent[1]);
}

#[test]
fn read_only_mode_does_not_ask_for_a_harmless_command() {
    let (sb, _bodies) = agent_sandbox("safe");
    let c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"go\r");
    // `printf` is read-only, so it runs without a prompt.
    c.wait_for("Verdict: the shell printed forty-two.");
    assert!(!c.text().contains("Run this command?"));
}

/// The conversation files a sandbox's server has written.
fn saved_conversations(sb: &Sandbox) -> Vec<PathBuf> {
    let dir = sb.root.join("home/.local/share/astrum/conversations");
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "jsonl")).collect()
}

#[test]
fn conversations_survive_a_server_restart() {
    let (sb, bodies) = agent_sandbox("safe");
    let mut c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"what is six times seven?\r");
    c.wait_for("Verdict: the shell printed forty-two.");

    // Stop the server. Its conversation is on disk, readable only by the user.
    assert!(sb.run(&["kill", "-s", "main", "--forget"]).contains("Stopped"));
    c.wait_exit();
    let files = saved_conversations(&sb);
    assert_eq!(files.len(), 1, "{files:?}");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&files[0]).unwrap().permissions().mode() & 0o777, 0o600);

    // A new server starts with an empty panel; /resume brings the conversation back.
    let c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    assert!(!c.text().contains("Verdict"));
    c.send(b"/resume\r");
    c.wait_for("Resumed this conversation");
    let shown = c.text();
    assert!(shown.contains("what is six times seven?") && shown.contains("Verdict: the shell printed forty-two."), "{shown}");

    // The model gets the earlier messages too, tool call and result included.
    c.send(b"and again?\r");
    c.wait_until("a third request", |_| bodies.lock().unwrap().len() == 3);
    let sent = bodies.lock().unwrap();
    assert!(sent[2].contains("what is six times seven?") && sent[2].contains("call_1") && sent[2].contains("agent-ran-42"), "{}", sent[2]);
    assert!(sent[2].contains("and again?"));
    drop(sent);
    // Still one file: the resumed conversation carries on in place.
    c.wait_until("the reply", |c| c.text().matches("Verdict:").count() == 2);
    assert_eq!(saved_conversations(&sb).len(), 1);
}

#[test]
fn the_conversation_list_reopens_an_interrupted_turn_and_deletes() {
    let (sb, bodies) = agent_sandbox("ask");
    let mut c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"first question\r");
    c.wait_for("Run this command?");
    // The server goes away while the question is still open.
    assert!(sb.run(&["kill", "-s", "main", "--forget"]).contains("Stopped"));
    c.wait_exit();

    let c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"/conversations\r");
    c.wait_for("Enter to open");
    assert!(c.text().contains("first question"), "{}", c.text());
    c.send(b"\r");
    c.wait_for("Resumed this conversation");
    assert!(c.text().contains("not run: the session ended first"), "{}", c.text());
    assert!(!c.text().contains("Run this command?"), "an old question must not come back to life");

    // The unanswered tool call is closed off, so the conversation can go on.
    c.send(b"carry on\r");
    c.wait_for("Verdict: no command output reached me.");
    {
        let sent = bodies.lock().unwrap();
        assert_eq!(sent.len(), 2);
        assert!(sent[1].contains("Interrupted: the session ended") && sent[1].contains("carry on"), "{}", sent[1]);
    }

    // A conversation that is open cannot be deleted; after /clear it can, with two presses.
    const DEL: &[u8] = b"\x1b[3~";
    c.send(b"/conversations\r");
    c.wait_for("open in tab 1");
    c.send(DEL);
    c.wait_for("open in a tab");
    c.send(b"\x1b");
    c.wait_until("the list to close", |c| !c.text().contains("open in a tab"));
    c.send(b"/clear\r");
    c.wait_until("an empty panel", |c| !c.text().contains("Verdict"));
    c.send(b"/conversations\r");
    c.wait_for("Enter to open");
    c.send(DEL);
    c.wait_for("Press Del again");
    assert_eq!(saved_conversations(&sb).len(), 1);
    c.send(DEL);
    c.wait_for("Deleted.");
    assert!(saved_conversations(&sb).is_empty());
    c.send(b"\x1b");
    c.wait_until("the list to close", |c| !c.text().contains("Deleted."));
    c.send(b"/resume\r");
    c.wait_for("No saved conversations yet.");
}

#[test]
fn rules_files_reach_the_model() {
    let (sb, bodies) = agent_sandbox("safe");
    let home = sb.root.join("home");
    std::fs::create_dir_all(home.join("proj/.git")).unwrap();
    std::fs::create_dir_all(home.join("proj/sub")).unwrap();
    std::fs::write(sb.root.join("cfg/AGENTS.md"), "Rule for me: user-rule-alpha.\n").unwrap();
    std::fs::write(home.join("proj/AGENTS.md"), "Rule for the project: project-rule-beta.\n").unwrap();
    std::fs::write(home.join("proj/sub/AGENTS.md"), "Rule for this folder: folder-rule-gamma.\n").unwrap();
    // Above the repository root, so it does not apply inside it.
    std::fs::write(home.join("AGENTS.md"), "outside-rule-delta\n").unwrap();

    let c = sb.attach("main", 110, 30);
    c.wait_for("ready$");
    c.send(b"cd proj/sub\r");
    c.wait_until("the shell to report its new directory", |c| c.lines()[29].contains("proj/sub"));
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"go\r");
    c.wait_for("Following the rules in");
    c.wait_for("Verdict: the shell printed forty-two.");

    let sent = bodies.lock().unwrap();
    let first: serde_json::Value = serde_json::from_str(&sent[0]).unwrap();
    let system = first["messages"][0]["content"].as_str().unwrap();
    let at = |needle: &str| system.find(needle).unwrap_or_else(|| panic!("`{needle}` missing from the system prompt:\n{system}"));
    // Yours first, then the project's from its root down to where you are.
    assert!(at("user-rule-alpha") < at("project-rule-beta") && at("project-rule-beta") < at("folder-rule-gamma"));
    assert!(!system.contains("outside-rule-delta"));
    // Every step of the turn carries them, not just the first.
    assert!(sent[1].contains("folder-rule-gamma"));
}

#[test]
fn tokens_are_counted_per_conversation() {
    // Every request to the stand-in reports 10 prompt tokens (4 of them from cache) and 5 back.
    let (sb, _bodies) = agent_sandbox_with("safe", "[models.mock-model]\ncontext_window = 2000\n");
    let mut c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"go\r");
    c.wait_for("Verdict: the shell printed forty-two.");
    // Two requests so far.
    c.wait_for("10 of 2k context · 20 in · 8 cached · 10 out · 30 total");
    c.send(b"/usage\r");
    c.wait_for("Context: 10 of 2k tokens");
    c.wait_for("Input: 20 tokens over 2 requests");
    c.wait_for("Cached: 8 of that input read from the provider's cache");
    c.wait_for("Output: 10 tokens");
    c.wait_for("Total: 30 tokens");

    // The totals belong to the conversation: they come back with it, and a new one starts from zero.
    assert!(sb.run(&["kill", "-s", "main", "--forget"]).contains("Stopped"));
    c.wait_exit();
    let c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"/resume\r");
    c.wait_for("20 in · 8 cached · 10 out · 30 total");
    c.send(b"/clear\r");
    c.wait_until("the totals to clear", |c| !c.text().contains("30 total"));
    c.send(b"/usage\r");
    c.wait_for("Nothing has been sent to a model");
}

#[test]
fn resume_prefers_the_conversation_from_this_directory() {
    let (sb, _bodies) = agent_sandbox("safe");
    std::fs::create_dir_all(sb.root.join("home/proj")).unwrap();
    std::fs::create_dir_all(sb.root.join("home/empty")).unwrap();
    let c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");

    // One conversation in the home directory, then a later one in a project.
    c.send(b"alpha question\r");
    c.wait_for("Verdict: the shell printed forty-two.");
    c.send(b"/clear\r");
    c.wait_until("an empty panel", |c| !c.text().contains("alpha question"));
    std::thread::sleep(Duration::from_millis(1100));
    c.send(b"!cd proj\r");
    c.wait_until("the shell to be in the project", |c| c.lines()[29].contains("/proj"));
    c.send(b"beta question\r");
    c.wait_for("Verdict: no command output reached me.");
    c.send(b"/clear\r");
    c.wait_until("an empty panel", |c| !c.text().contains("beta question"));

    // Back home, /resume picks the one from here, though the other is newer.
    c.send(b"!cd ~\r");
    c.wait_until("the shell to be back home", |c| !c.lines()[29].contains("/proj"));
    c.send(b"/resume\r");
    c.wait_for("Resumed this conversation");
    assert!(c.text().contains("alpha question") && !c.text().contains("beta question"), "{}", c.text());
    c.send(b"/clear\r");
    c.wait_until("an empty panel", |c| !c.text().contains("alpha question"));

    // Somewhere with no conversation of its own, it falls back to the newest and says so.
    c.send(b"!cd empty\r");
    c.wait_until("the shell to be in the empty directory", |c| c.lines()[29].contains("/empty"));
    c.send(b"/resume\r");
    c.wait_for("the most recent one from elsewhere");
    assert!(c.text().contains("beta question") && !c.text().contains("alpha question"), "{}", c.text());
}

fn agent_sandbox_with(autonomy: &str, extra: &str) -> (Sandbox, Arc<Mutex<Vec<String>>>) {
    let (port, bodies) = mock_model();
    let sb = Sandbox::new();
    sb.write_config(&format!(
        "[agent]\nprovider = \"mock\"\nmodel = \"mock-model\"\nautonomy = \"{autonomy}\"\n\n[providers.mock]\nkind = \"openai\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\n\n{extra}"
    ));
    (sb, bodies)
}

fn messages_of(body: &str) -> Vec<serde_json::Value> {
    let v: serde_json::Value = serde_json::from_str(body).unwrap();
    v["messages"].as_array().unwrap().clone()
}

#[test]
fn compact_replaces_the_conversation_with_a_summary() {
    let (sb, bodies) = agent_sandbox("safe");
    let c = sb.attach("main", 100, 36);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"/compact\r");
    c.wait_for("not enough conversation to compact");
    c.send(b"/summary\r");
    c.wait_for("has not been compacted");
    c.send(b"go\r");
    c.wait_for("Verdict: the shell printed forty-two.");
    // The answer is on screen a moment before the turn is over, and until
    // it is, `/compact` only says the agent is still working.
    c.wait_for("Ask anything");

    c.send(b"/compact keep the numbers\r");
    c.wait_for("Compacted.");
    // The summary is shown, so the user can see what the agent kept.
    c.wait_for("Handover: the shell printed agent-ran-42");
    {
        let sent = bodies.lock().unwrap();
        assert_eq!(sent.len(), 3);
        // The request to summarize is the conversation as text, with no tools on offer.
        let ask = messages_of(&sent[2]);
        assert_eq!(ask.len(), 2);
        let text = ask[1]["content"].as_str().unwrap();
        assert!(text.contains("## Tool result") && text.contains("agent-ran-42") && text.contains("keep the numbers"), "{text}");
        assert!(!sent[2].contains("\"tools\""));
    }

    // From here on the model sees the summary, not the messages it replaced.
    c.send(b"what now?\r");
    c.wait_until("the reply to the next prompt", |c| c.text().matches("Verdict: the shell printed forty-two.").count() == 2 || bodies.lock().unwrap().len() == 4);
    c.wait_until("a fourth request", |_| bodies.lock().unwrap().len() == 4);
    let sent = bodies.lock().unwrap();
    let after = messages_of(&sent[3]);
    assert_eq!(after.len(), 3, "system prompt, summary, new prompt: {}", sent[3]);
    assert!(after[1]["content"].as_str().unwrap().contains("<summary>\nHandover: the shell printed"));
    assert!(after[2]["content"].as_str().unwrap().contains("what now?"));
    assert!(!sent[3].contains("call_1"));
}

#[test]
fn a_nearly_full_context_is_compacted_mid_turn() {
    // Every request reports 10 prompt tokens; with a 12-token window that is "nearly full".
    let (sb, bodies) = agent_sandbox_with("safe", "[models.mock-model]\ncontext_window = 12\n");
    let c = sb.attach("main", 100, 36);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"go\r");
    // The turn runs its command, compacts before going back to the model, and still finishes.
    c.wait_for("Compacted automatically.");
    c.wait_for("Verdict: the shell printed forty-two.");
    // Unasked, it takes one line; the summary itself is a command away.
    assert!(!c.text().contains("Handover: the shell printed"), "{}", c.text());
    let sent = bodies.lock().unwrap();
    assert_eq!(sent.len(), 3, "tool call, summary, continuation");
    assert!(sent[1].contains("handover summary"));
    let cont = messages_of(&sent[2]);
    assert_eq!(cont.len(), 2);
    let text = cont[1]["content"].as_str().unwrap();
    assert!(text.contains("Handover: the shell printed") && text.contains("Carry on from where the summary leaves off"), "{text}");
    assert!(!sent[2].contains("call_1"));
    drop(sent);
    // Still over the limit afterwards (the stand-in always reports 10 tokens):
    // it says so once instead of compacting again at every step.
    c.wait_for("still close to the model's limit after compacting");
    assert_eq!(c.text().matches("Verdict: the shell printed forty-two.").count(), 1, "the reply is shown once: {}", c.text());
    c.send(b"/summary\r");
    c.wait_for("The summary this conversation continues from");
    c.wait_for("Handover: the shell printed agent-ran-42");
}

#[test]
fn a_refused_oversized_request_is_compacted_and_retried() {
    let (sb, bodies) = agent_sandbox("safe");
    let c = sb.attach("main", 100, 36);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"go\r");
    c.wait_for("Verdict: the shell printed forty-two.");
    c.send(b"now the OVERFLOW-ONCE case\r");
    c.wait_for("Compacted automatically.");
    c.wait_until("the retried request to be answered", |c| c.text().matches("Verdict: the shell printed forty-two.").count() >= 1 && bodies.lock().unwrap().len() == 5);
    assert!(!c.text().contains("maximum context length"), "the provider's refusal is handled, not shown: {}", c.text());
    let sent = bodies.lock().unwrap();
    // Refused, summarized, sent again: the summary and the prompt that did not fit.
    assert!(sent[3].contains("handover summary") && !sent[3].contains("OVERFLOW-ONCE"));
    let retry = messages_of(&sent[4]);
    assert_eq!(retry.len(), 3);
    assert!(retry[1]["content"].as_str().unwrap().contains("Handover:") && retry[2]["content"].as_str().unwrap().contains("OVERFLOW-ONCE"));
}

#[test]
fn compaction_can_be_left_to_the_user() {
    let (port, bodies) = mock_model();
    let sb = Sandbox::new();
    sb.write_config(&format!(
        "[agent]\nprovider = \"mock\"\nmodel = \"mock-model\"\nautonomy = \"safe\"\nauto_compact = false\n\n[providers.mock]\nkind = \"openai\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\n\n[models.mock-model]\ncontext_window = 12\n"
    ));
    let c = sb.attach("main", 100, 36);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"go\r");
    c.wait_for("Verdict: the shell printed forty-two.");
    c.send(b"now the OVERFLOW-ONCE case\r");
    // Nothing is compacted, though the window is tiny and the provider refuses:
    // the refusal is shown, with what to do about it.
    c.wait_for("maximum context length");
    c.wait_for("/compact");
    assert!(!c.text().contains("Compacted."));
    assert_eq!(bodies.lock().unwrap().len(), 3, "no summary was asked for");
}

fn sandbox_for_model(model: &str) -> (Sandbox, Arc<Mutex<Vec<String>>>) {
    let (port, bodies) = mock_model();
    let sb = Sandbox::new();
    sb.write_config(&format!(
        "[agent]\nprovider = \"mock\"\nmodel = \"{model}\"\nautonomy = \"safe\"\n\n[providers.mock]\nkind = \"openai\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\n"
    ));
    (sb, bodies)
}

#[test]
fn a_models_context_size_is_learned_from_the_provider() {
    // The provider says this model takes 12 tokens, and nothing in the config
    // says otherwise: the panel shows it, and the turn compacts to stay inside it.
    let (sb, bodies) = sandbox_for_model("mock-hosted");
    let c = sb.attach("main", 100, 36);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"go\r");
    c.wait_for("Compacted automatically.");
    c.wait_for("Verdict: the shell printed forty-two.");
    c.wait_for("10 of 12 context");
    assert_eq!(bodies.lock().unwrap().len(), 3, "tool call, summary, continuation");

    // A model the runner serves itself may get less context than its own
    // maximum, so that figure is not believed and the default stands.
    let (sb, bodies) = sandbox_for_model("mock-local");
    let c = sb.attach("main", 100, 36);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"go\r");
    c.wait_for("Verdict: the shell printed forty-two.");
    c.wait_for("10 of 128k context");
    assert!(!c.text().contains("Compacted"));
    assert_eq!(bodies.lock().unwrap().len(), 2);
}

/// Put a conversation file in a sandbox as an earlier server would have left it.
fn plant_conversation(sb: &Sandbox, id: &str, title: &str, updated: u64) -> PathBuf {
    let dir = sb.root.join("home/.local/share/astrum/conversations");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{id}.jsonl"));
    let header = format!(r#"{{"version":1,"id":"{id}","title":"{title}","created":{updated},"updated":{updated}}}"#);
    let body = r#"{"history":[{"user":"hello"},{"assistant":{"text":"hi","calls":[]}}],"items":[{"user":"hello"},{"assistant":"hi"}]}"#;
    std::fs::write(&path, format!("{header}\n{body}\n")).unwrap();
    path
}

#[test]
fn conversations_unused_for_ninety_days_are_cleared_out() {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let day = 86_400;

    let (sb, _bodies) = agent_sandbox("safe");
    let stale = plant_conversation(&sb, "20260101-000000-aaaaa", "long forgotten", now - 91 * day);
    let kept = plant_conversation(&sb, "20261001-000000-bbbbb", "last month", now - 30 * day);
    let c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.wait_until("the stale conversation to be deleted", |_| !stale.exists());
    assert!(kept.exists());
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"/conversations\r");
    c.wait_for("last month");
    assert!(!c.text().contains("long forgotten"));
    // The planted file is a conversation like any other: it opens.
    c.send(b"\r");
    c.wait_for("Resumed this conversation");

    // With the limit turned off, nothing is deleted however old it is.
    let (port, _bodies) = mock_model();
    let sb = Sandbox::new();
    sb.write_config(&format!(
        "[agent]\nprovider = \"mock\"\nmodel = \"mock-model\"\nkeep_conversations_days = 0\n\n[providers.mock]\nkind = \"openai\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\n"
    ));
    let ancient = plant_conversation(&sb, "20200101-000000-ccccc", "from years ago", now - 2000 * day);
    let c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"/conversations\r");
    c.wait_for("from years ago");
    assert!(ancient.exists());
}

#[test]
fn typing_while_the_agent_works_steers_the_turn() {
    let (sb, bodies) = agent_sandbox("safe");
    let c = sb.attach("main", 100, 36);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    let requests = || bodies.lock().unwrap().len();

    // While the model is thinking about the first request, add to it.
    c.send(b"go SLOWLY\r");
    c.wait_until("the first request", |_| requests() == 1);
    c.send(b"also greet me\r");
    c.wait_for("sent at the next step");
    // The model asks for a command; once it has run, the addition goes in with its result.
    c.wait_until("the second request", |_| requests() == 2);
    {
        let sent = bodies.lock().unwrap();
        let (result, added) = (sent[1].find("\"role\":\"tool\"").unwrap(), sent[1].find("also greet me").unwrap());
        assert!(result < added, "the addition follows the command's result: {}", sent[1]);
        assert!(sent[1].contains("The user added this while you were working"));
    }
    c.wait_until("the waiting message to move into the conversation", |c| !c.text().contains("sent at the next step"));

    // Something typed while the model writes its final reply continues the turn instead of waiting for a new one.
    c.send(b"one more thing\r");
    c.wait_until("the third request", |_| requests() == 3);
    assert!(bodies.lock().unwrap()[2].contains("one more thing"));

    // Stopping the agent hands a message that was still waiting back to the prompt.
    c.send(b"never mind this\r");
    c.wait_for("sent at the next step");
    c.send(b"\x1b");
    c.wait_for("Stopped.");
    c.wait_until("the message to return to the prompt", |c| c.text().contains("never mind this") && !c.text().contains("sent at the next step"));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(requests(), 3, "a stopped turn sends nothing more");
}

#[test]
fn what_is_attached_to_a_message_typed_while_the_agent_works_goes_with_it_unseen() {
    let (sb, bodies) = agent_sandbox("auto");
    let c = sb.attach("main", 120, 36);
    c.wait_for("ready$");
    c.send(b"printf 'out-%d\\n' $((3+4))\r");
    c.wait_for("out-7");
    c.wait_until("the prompt again", |c| c.text().matches("ready$").count() >= 2);
    let requests = || bodies.lock().unwrap().len();
    let attach = |c: &Client| {
        let (col, row) = c.position_of("out-7").unwrap();
        c.right_click(col + 2, row);
        c.wait_for("Ask the agent about this command");
        let (x, y) = c.position_of("Ask the agent about this command").unwrap();
        c.click(x + 2, y);
        c.wait_for("and what it printed (1 line)");
    };
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");

    // The agent is kept busy by a command of its own; meanwhile something is attached and asked about.
    c.send(b"TOOLCALL run_command {\"command\":\"sleep 2; echo slept-%d 1\"}\r");
    c.wait_until("the agent's command to be running", |c| requests() == 1 && c.text().contains("sleep 2"));
    attach(&c);
    c.send(b"what about this\r");
    c.wait_for("sent at the next step");
    // It waits as it will be shown: the question, and never the text sent with it.
    assert!(c.text().contains("what about this") && !c.text().contains("<attached"), "{}", c.text());
    c.wait_until("it to go with the command's result", |_| requests() == 2);
    {
        let sent = bodies.lock().unwrap();
        assert!(sent[1].contains("The user added this while you were working") && sent[1].contains("what about this"), "{}", sent[1]);
        assert!(sent[1].contains("<attached from=") && sent[1].contains("out-7"), "what was attached goes with it: {}", sent[1]);
    }
    c.wait_until("the turn over", |c| !c.text().contains("sent at the next step") && c.text().contains("Ask anything"));
    assert!(c.text().contains("❏ `printf") && !c.text().contains("<attached"), "in the conversation it is named, not shown: {}", c.text());

    // Taken back to change it, and then handed back when the agent is stopped: each time in its two parts.
    c.send(b"TOOLCALL run_command {\"command\":\"sleep 5; echo slept-%d 2\"}\r");
    c.wait_until("the agent's second command to be running", |c| requests() == 3 && c.text().contains("sleep 5"));
    attach(&c);
    c.send(b"second thought\r");
    c.wait_for("sent at the next step");
    c.send(b"\x7f");
    c.wait_until("it back at the prompt", |c| !c.text().contains("sent at the next step") && c.text().contains("second thought") && c.text().contains("and what it printed (1 line)"));
    assert!(!c.text().contains("<attached"), "{}", c.text());
    c.send(b"\r");
    c.wait_for("sent at the next step");
    c.send(b"\x1b");
    c.wait_for("Stopped.");
    c.wait_until("it handed back", |c| !c.text().contains("sent at the next step") && c.text().contains("second thought") && c.text().contains("and what it printed (1 line)"));
    assert!(!c.text().contains("<attached"), "{}", c.text());
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(requests(), 3, "a stopped turn sends nothing more");
}

#[test]
fn a_hash_line_at_the_shell_prompt_asks_the_agent() {
    let (sb, bodies) = agent_sandbox("safe");
    let c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.send(b"echo plain-$((1+1))\r");
    c.wait_for("plain-2");
    c.wait_until("the next prompt", |c| c.text().matches("ready$").count() == 2);

    // Typed in the shell, with the keyboard staying there: the agent panel opens and answers.
    c.send(b"# what is six times seven?\r");
    c.wait_for("Verdict: the shell printed forty-two.");
    assert!(c.lines()[29].contains("SHELL"), "{:?}", c.lines()[29]);
    {
        let sent = bodies.lock().unwrap();
        assert_eq!(sent.len(), 2);
        assert!(sent[0].contains("what is six times seven?") && !sent[0].contains("# what is six"), "{}", sent[0]);
    }

    // The shell is none the worse for it, and other lines are still its own:
    // a command, a comment that is not a question, and plain language while
    // that detection is off.
    c.wait_until("a prompt after the agent's command", |c| c.lines().iter().rev().find(|l| l.contains("ready$")).is_some_and(|l| l.trim_end().ends_with("ready$")));
    c.send(b"echo after-$((2+3))\r");
    c.wait_for("after-5");
    c.send(b"#!not-a-question\r");
    c.send(b"how do I list files here\r");
    c.wait_until("the shell saying it knows no such command", not_a_command);
    assert_eq!(bodies.lock().unwrap().len(), 2);
}

/// Whether the shell has said it knows no such command. Its words depend on
/// the system: bash's own are `how: command not found`, and Ubuntu's helper
/// says `Command 'how' not found`.
fn not_a_command(c: &Client) -> bool {
    c.text().to_lowercase().contains("not found")
}

#[test]
fn plain_language_at_the_prompt_can_go_to_the_agent() {
    let (port, bodies) = mock_model();
    let sb = Sandbox::new();
    sb.write_config(&format!(
        "[agent]\nprovider = \"mock\"\nmodel = \"mock-model\"\nautonomy = \"safe\"\nnatural_language = true\n\n[providers.mock]\nkind = \"openai\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\n"
    ));
    let c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.send(b"how do I list files here\r");
    c.wait_for("Verdict: the shell printed forty-two.");
    assert!(!not_a_command(&c), "{}", c.text());
    assert!(bodies.lock().unwrap()[0].contains("how do I list files here"));
    // Commands are still commands, and a leading space forces a line to the shell.
    c.wait_until("a prompt after the agent's command", |c| c.lines().iter().rev().find(|l| l.contains("ready$")).is_some_and(|l| l.trim_end().ends_with("ready$")));
    c.send(b"echo still-a-shell-$((3+4))\r");
    c.wait_for("still-a-shell-7");
    c.wait_until("the next prompt", |c| c.lines().iter().rev().find(|l| l.contains("ready$")).is_some_and(|l| l.trim_end().ends_with("ready$")));
    c.send(b" how do I list files here\r");
    c.wait_until("the shell saying it knows no such command", not_a_command);
    assert_eq!(bodies.lock().unwrap().len(), 2);
}

#[test]
fn a_failed_command_offers_explain_and_fix() {
    let (sb, bodies) = agent_sandbox("safe");
    let c = sb.attach("main", 110, 30);
    c.wait_for("ready$");
    assert!(!c.lines()[29].contains("explain"));
    c.send(b"ls /no-such-place-zzz\r");
    c.wait_until("the offer in the status bar", |c| c.lines()[29].contains("✗ exit") && c.lines()[29].contains("explain") && c.lines()[29].contains("fix"));

    // Clicking "explain" puts the command, its exit code and its output to the agent.
    let at = c.find_on_row(29, "explain").unwrap();
    c.click(at + 1, 29);
    c.wait_for("Explain `ls /no-such-place-zzz`");
    c.wait_for("Verdict: the shell printed forty-two.");
    {
        let sent = bodies.lock().unwrap();
        assert!(sent[0].contains("Explain why this command failed"), "{}", sent[0]);
        assert!(sent[0].contains("$ ls /no-such-place-zzz") && sent[0].contains("No such file or directory") && sent[0].contains("[exit "), "{}", sent[0]);
    }
    // The agent has seen that failure now; the offer goes away.
    c.wait_until("the offer to clear", |c| !c.lines()[29].contains("explain"));
    assert!(c.lines()[29].contains("SHELL"));

    // Enter on an empty line runs nothing, so it brings nothing back.
    c.send(b"\r\r");
    std::thread::sleep(Duration::from_millis(600));
    assert!(!c.lines()[29].contains("explain"), "an empty line is not a command: {:?}", c.lines()[29]);

    // The next failure brings it back; the keyboard route asks for a fix.
    c.send(b"cat /no-such-file-yyy\r");
    c.wait_until("the offer again", |c| c.lines()[29].contains("fix"));
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"f");
    c.wait_for("Fix `cat /no-such-file-yyy`");
    c.wait_until("the request to fix", |_| bodies.lock().unwrap().len() >= 3);
    let sent = bodies.lock().unwrap();
    assert!(sent[2].contains("Work out why, fix the cause") && sent[2].contains("$ cat /no-such-file-yyy"), "{}", sent[2]);
}

/// bash 5.1 and later take the prompt command as an array as well as a
/// string, and some systems' own profiles make it one. What such a profile
/// runs at each prompt is not a command typed there. (An older bash runs
/// the array's first place alone, and is no different for it.)
#[test]
fn what_a_profile_adds_to_an_array_of_prompt_commands_is_not_a_command_typed() {
    let sb = Sandbox::new();
    // As such a profile leaves it: the first place empty, for whoever
    // assigns a string, and its own in the one after.
    let profile = "PS1='ready$ '\n_others() { builtin printf '\\e]1;others\\a'; }\nPROMPT_COMMAND+=('')\nPROMPT_COMMAND+=(_others)\n";
    std::fs::write(sb.root.join("home/.bash_profile"), profile).unwrap();
    let c = sb.attach("main", 110, 30);
    c.wait_for("ready$");
    // Nothing runs at a prompt: there is nothing to watch.
    std::thread::sleep(Duration::from_millis(600));
    assert!(c.lines()[29].contains("SHELL") && !c.lines()[29].contains("watch"), "{:?}", c.lines()[29]);

    // A command typed is known to run, and to have ended.
    c.send(b"echo started-$((1+1)); sleep 30\r");
    c.wait_for("started-2");
    c.wait_until("the offer to watch", |c| c.lines()[29].contains("watch"));
    c.send(b"\x03");
    c.wait_until("the offer gone with the command", |c| !c.lines()[29].contains("watch"));

    // How it ended is known too, and Enter on an empty line is still nothing.
    c.send(b"ls /no-such-place-zzz\r");
    c.wait_until("the failure in the status bar", |c| c.lines()[29].contains("✗ exit"));
    c.send(b"\r\r");
    std::thread::sleep(Duration::from_millis(600));
    assert!(!c.lines()[29].contains("watch"), "{:?}", c.lines()[29]);
}

#[test]
fn the_agent_can_watch_a_command_the_user_started() {
    let (sb, bodies) = agent_sandbox("safe");
    let c = sb.attach("main", 110, 30);
    c.wait_for("ready$");
    c.send(b"sleep 2; echo slept-$((1+1))-done\r");
    c.wait_until("the offer to watch", |c| c.lines()[29].contains("watch"));
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"o");
    c.wait_for("Watch `sleep 2;");
    // The agent waits on the command instead of running anything, and reports when it ends.
    c.wait_for("Verdict: your command finished.");
    assert!(c.text().contains("slept-2-done"), "the user's command ran to the end: {}", c.text());
    let sent = bodies.lock().unwrap();
    assert_eq!(sent.len(), 2);
    assert!(sent[0].contains("I started this command myself") && sent[0].contains("$ sleep 2; echo slept-"), "{}", sent[0]);
    // What command_status handed back: the finished command's result.
    assert!(sent[1].contains("call_w") && sent[1].contains("exit code: 0") && sent[1].contains("slept-2-done"), "{}", sent[1]);
}

/// The text the last tool call handed back, as the model was sent it.
fn tool_result_in(body: &str) -> String {
    messages_of(body).iter().rev().find(|m| m["role"] == "tool").and_then(|m| m["content"].as_str()).unwrap_or_default().to_string()
}

#[test]
fn the_agent_finds_files_and_searches_text_without_asking() {
    // "Ask first" asks about commands and changes; looking is always allowed.
    let (sb, bodies) = agent_sandbox("ask");
    let home = sb.root.join("home");
    std::fs::create_dir_all(home.join("proj/src")).unwrap();
    std::fs::create_dir_all(home.join("proj/node_modules/dep")).unwrap();
    std::fs::write(home.join("proj/src/app.py"), "import os\n# FIXME handle errors\nprint('hi')\n").unwrap();
    std::fs::write(home.join("proj/README.md"), "Demo\nFIXME write this\n").unwrap();
    std::fs::write(home.join("proj/node_modules/dep/x.py"), "# FIXME upstream\n").unwrap();

    let c = sb.attach("main", 110, 30);
    c.wait_for("ready$");
    c.send(b"cd proj\r");
    c.wait_until("the shell to report its new directory", |c| c.lines()[29].contains("proj"));
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");

    c.send(b"TOOLCALL find_files {\"pattern\":\"*.py\"}\r");
    c.wait_for("Verdict: the tool answered.");
    assert!(c.text().contains("Found files *.py") && !c.text().contains("Run this command?"), "{}", c.text());
    let found = tool_result_in(&bodies.lock().unwrap()[1]);
    assert!(found.starts_with("1 file under") && found.contains("src/app.py") && !found.contains("node_modules"), "{found}");

    c.send(b"TOOLCALL search_files {\"pattern\":\"FIXME\\\\s+\\\\w+\",\"glob\":\"*.{py,md}\"}\r");
    c.wait_until("the second answer", |c| c.text().matches("Verdict: the tool answered.").count() == 2);
    let hits = tool_result_in(&bodies.lock().unwrap()[3]);
    assert!(hits.starts_with("2 matching lines in 2 files"), "{hits}");
    assert!(hits.contains("README.md:2: FIXME write this") && hits.contains("src/app.py:2: # FIXME handle errors"), "{hits}");
}

/// Type a prompt that makes the stand-in model call `tool` with `args`.
fn ask_for_tool(c: &Client, tool: &str, args: serde_json::Value) {
    c.send(format!("TOOLCALL {tool} {args}\r").as_bytes());
}

#[test]
fn a_file_change_is_shown_as_a_diff_and_can_be_approved_in_parts() {
    let (sb, bodies) = agent_sandbox("ask");
    let notes = sb.root.join("home/notes.txt");
    let original: String = (1..=30).map(|i| format!("line {i}\n")).collect();
    std::fs::write(&notes, &original).unwrap();
    let wanted = original.replace("line 3\n", "line three\n").replace("line 27\n", "line twenty-seven\n");
    let on_disk = || std::fs::read_to_string(&notes).unwrap();
    // Each tool call is two requests: the call, then its result going back.
    let answers = |_: &Client| bodies.lock().unwrap().len() / 2;
    // What the approval card shows (its lines carry a bar down the left edge).
    let card_of = |c: &Client| c.lines().into_iter().filter(|l| l.starts_with('▌')).collect::<Vec<_>>().join("\n");

    let c = sb.attach("main", 110, 44);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");

    // A rewrite that changes two places far apart: shown as two hunks, nothing written yet.
    ask_for_tool(&c, "write_file", serde_json::json!({"path": "notes.txt", "content": wanted}));
    c.wait_for("Review each change");
    let card = card_of(&c);
    assert!(card.contains("Rewrite ") && card.contains("@@ -1,6 +1,6 @@"), "{card}");
    assert!(card.contains("- line 3") && card.contains("+ line three"), "{card}");
    // The change is longer than the card; it scrolls.
    assert!(card.contains("more lines") && !card.contains("+ line twenty-seven"), "{card}");
    c.send(b"\x1b[6~");
    c.wait_until("the second hunk to scroll into view", |c| card_of(c).contains("+ line twenty-seven"));
    assert_eq!(on_disk(), original);

    // One at a time: take the first, leave the second.
    c.send(b"r");
    c.wait_for("Change 1 of 2");
    assert!(card_of(&c).contains("+ line three") && !card_of(&c).contains("twenty-seven"), "{}", c.text());
    c.send(b"y");
    c.wait_for("Change 2 of 2");
    assert!(card_of(&c).contains("+ line twenty-seven") && !card_of(&c).contains("line three"), "{}", c.text());
    assert_eq!(on_disk(), original, "nothing is written until every change has an answer");
    c.send(b"s");
    c.wait_until("the first answer", |c| answers(c) == 1);
    assert_eq!(on_disk(), original.replace("line 3\n", "line three\n"));
    let told = tool_result_in(&bodies.lock().unwrap()[1]);
    assert!(told.contains("Applied 1 of 2 changes") && told.contains("NOT made") && told.contains("+ line twenty-seven"), "{told}");

    // An edit approved whole.
    ask_for_tool(&c, "edit_file", serde_json::json!({"path": "notes.txt", "old_text": "line 10\n", "new_text": "line ten\n"}));
    c.wait_for("Edit ");
    c.wait_for("+ line ten");
    assert!(!c.text().contains("Review each change"), "one hunk needs no one-at-a-time review");
    c.send(b"y");
    c.wait_until("the second answer", |c| answers(c) == 2);
    assert!(on_disk().contains("line 9\nline ten\nline 11\n"));
    assert!(tool_result_in(&bodies.lock().unwrap()[3]).starts_with("Edited "));

    // A new file, declined with a word about what to do instead.
    ask_for_tool(&c, "write_file", serde_json::json!({"path": "fresh.txt", "content": "hello\nworld\n"}));
    c.wait_for("Create ");
    c.wait_for("+ world");
    c.send(b"n");
    c.wait_for("What should the agent do instead?");
    c.send(b"not now\r");
    c.wait_until("the third answer", |c| answers(c) == 3);
    assert!(!sb.root.join("home/fresh.txt").exists());
    assert!(tool_result_in(&bodies.lock().unwrap()[5]).contains("declined this and said: not now"));

    // A change that would change nothing says so without asking.
    ask_for_tool(&c, "write_file", serde_json::json!({"path": "notes.txt", "content": on_disk()}));
    c.wait_until("the fourth answer", |c| answers(c) == 4);
    assert!(tool_result_in(&bodies.lock().unwrap()[7]).contains("already has exactly this content"));
}

#[test]
fn autopilot_changes_files_without_a_review() {
    let (sb, bodies) = agent_sandbox("auto");
    let c = sb.attach("main", 110, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    ask_for_tool(&c, "write_file", serde_json::json!({"path": "made/by-agent.txt", "content": "one\ntwo\n"}));
    c.wait_for("Verdict: the tool answered.");
    assert_eq!(std::fs::read_to_string(sb.root.join("home/made/by-agent.txt")).unwrap(), "one\ntwo\n");
    assert!(tool_result_in(&bodies.lock().unwrap()[1]).starts_with("Created "));
    assert!(!c.text().contains("Create "));
}

/// A sandbox whose `[agent]` table carries extra settings.
fn sandbox_with_agent_settings(settings: &str) -> (Sandbox, Arc<Mutex<Vec<String>>>) {
    let (port, bodies) = mock_model();
    let sb = Sandbox::new();
    sb.write_config(&format!(
        "[agent]\nprovider = \"mock\"\nmodel = \"mock-model\"\n{settings}\n\n[providers.mock]\nkind = \"openai\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\n"
    ));
    (sb, bodies)
}

#[test]
fn the_users_allow_and_deny_lists_decide_before_asking() {
    // "Ask first", but printf is on the allow list: it runs without a question.
    let (sb, _bodies) = sandbox_with_agent_settings("autonomy = \"ask\"\nallow = [\"printf\"]");
    let c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"go\r");
    c.wait_for("Verdict: the shell printed forty-two.");
    assert!(!c.text().contains("Run this command?"));

    // On the deny list it does not run even on autopilot, and the model is told why.
    let (sb, bodies) = sandbox_with_agent_settings("autonomy = \"auto\"\ndeny = [\"printf\"]");
    let c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"go\r");
    c.wait_for("Verdict: no command output reached me.");
    assert!(c.text().contains("not allowed: your deny list has `printf`"), "{}", c.text());
    assert!(!c.text().contains("agent-ran-42"), "a denied command must not run");
    let sent = bodies.lock().unwrap();
    // The model knows the rule from the start, and is told when it runs into it.
    assert!(sent[0].contains("Commands the user has ruled out") && sent[0].contains("`printf`"), "{}", sent[0]);
    assert!(tool_result_in(&sent[1]).contains("matches `printf` on their deny list"), "{}", sent[1]);
}

#[test]
fn secrets_are_hidden_from_the_model_but_not_from_the_user() {
    // Made-up values in the shape of real ones.
    let token = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
    let (sb, bodies) = agent_sandbox("safe");
    std::fs::write(sb.root.join("home/service.env"), format!("NAME=demo\nGITHUB_TOKEN={token}\nDB_PASSWORD=correct-horse-battery\n")).unwrap();
    let c = sb.attach("main", 110, 30);
    c.wait_for("ready$");
    // Something the user ran themselves, which the agent is shown as context.
    c.send(format!("echo leaked {token}\r").as_bytes());
    c.wait_until("the command to finish", |c| c.text().matches("leaked ghp_").count() == 2);
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");

    // A file read by the agent.
    ask_for_tool(&c, "read_file", serde_json::json!({"path": "service.env"}));
    c.wait_for("Verdict: the tool answered.");
    c.wait_for("2 secrets hidden from the model");
    // A command run by the agent: the terminal shows the real output, the model does not get it.
    ask_for_tool(&c, "run_command", serde_json::json!({"command": "cat service.env"}));
    c.wait_until("the second answer", |_| bodies.lock().unwrap().len() == 4);
    c.wait_until("the real value in the terminal", |c| c.text().contains("DB_PASSWORD=correct-horse-battery"));

    let sent = bodies.lock().unwrap();
    for (i, body) in sent.iter().enumerate() {
        assert!(!body.contains("ghp_abcdef") && !body.contains("correct-horse"), "request {i} carries a secret: {body}");
    }
    assert!(sent[0].contains("echo leaked [redacted: GitHub token]"), "{}", sent[0]);
    let file = tool_result_in(&sent[1]);
    assert!(file.contains("NAME=demo") && file.contains("GITHUB_TOKEN=[redacted: GitHub token]") && file.contains("DB_PASSWORD=[redacted: secret]"), "{file}");
    assert!(tool_result_in(&sent[3]).contains("DB_PASSWORD=[redacted: secret]"));
}

/// Right-click on what a command printed (found by `printed`) → Ask the
/// agent about this command.
fn ask_about(c: &Client, printed: &str) {
    let (col, row) = c.position_of(printed).unwrap();
    c.right_click(col + 1, row);
    c.wait_for("Ask the agent about this command");
    let (x, y) = c.position_of("Ask the agent about this command").unwrap();
    c.click(x + 2, y);
    c.wait_for("and what it printed");
}

#[test]
fn a_secret_in_a_command_is_not_in_what_the_command_is_called_to_the_agent() {
    // Made up, in the shape of a real one. At the start of the command, and
    // where the label is cut off, in the middle of it.
    let token = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
    let (sb, bodies) = agent_sandbox("ask");
    let c = sb.attach("main", 130, 34);
    c.wait_for("ready$");
    for (n, line) in [format!("T={token}; echo first-$((3+4))"), format!("echo a-long-way-to-the-secret {token} >/dev/null; echo second-$((3+5))")].iter().enumerate() {
        c.send(format!("{line}\r").as_bytes());
        let printed = ["first-7", "second-8"][n];
        c.wait_for(printed);
        c.wait_until("the prompt again", |c| c.text().matches("ready$").count() >= n + 2);
        ask_about(&c, printed);
        let label = c.lines().iter().find(|l| l.contains("and what it")).cloned().unwrap();
        let label = &label[label.find('`').unwrap()..];
        assert!(!label.contains("ghp_") && label.contains("[redacted"), "{label}");
        c.send(format!("question {n}\r").as_bytes());
        c.wait_until("it sent", |_| bodies.lock().unwrap().len() == n + 1);
        c.wait_until("the answer", |c| c.text().contains("❏"));
        c.send(CTRL_SPACE);
        c.wait_for("SHELL");
    }
    // Nor is it in how a command it is asked to explain is named.
    c.send(format!("ls /no-such-place-zzz --token={token}\r").as_bytes());
    c.wait_until("it to have failed", |c| c.text().matches("ready$").count() >= 4);
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"/explain\r");
    c.wait_until("the third question", |_| bodies.lock().unwrap().len() == 3);
    c.wait_for("Explain `ls /no-such-place-zzz");
    for (i, body) in bodies.lock().unwrap().iter().enumerate() {
        assert!(!body.contains("ghp_abc"), "request {i} carries the secret: {body}");
    }
    // And none of it is in the conversation that is kept.
    sb.run(&["kill", "-s", "main"]);
    let kept = saved_conversations(&sb);
    assert_eq!(kept.len(), 1, "{kept:?}");
    let kept = std::fs::read_to_string(&kept[0]).unwrap();
    assert!(kept.contains("question 0") && kept.contains("Explain `ls /no-such-place-zzz") && !kept.contains("ghp_abc"), "{kept}");
}

#[test]
fn the_agent_does_not_write_a_note_over_the_secret_it_stands_for() {
    // Made-up values in the shape of real ones.
    let real = "NAME=demo\nGITHUB_TOKEN=ghp_abcdefghijklmnopqrstuvwxyz0123456789\nDB_PASSWORD=correct-horse-battery\n";
    let seen = "NAME=changed\nGITHUB_TOKEN=[redacted: GitHub token]\nDB_PASSWORD=[redacted: secret]\n";
    // On autopilot nothing is shown first; otherwise there is nothing to approve.
    for autonomy in ["auto", "ask"] {
        let (sb, bodies) = agent_sandbox(autonomy);
        let env = sb.root.join("home/service.env");
        std::fs::write(&env, real).unwrap();
        let c = sb.attach("main", 120, 30);
        c.wait_for("ready$");
        c.send(CTRL_SPACE);
        c.wait_for("AGENT");
        let answer = |n: usize| {
            c.wait_until("the result sent back", |_| bodies.lock().unwrap().len() == 2 * n);
            tool_result_in(&bodies.lock().unwrap()[2 * n - 1])
        };
        // The file written back whole, as the agent saw it.
        ask_for_tool(&c, "write_file", serde_json::json!({"path": "service.env", "content": seen}));
        let said = answer(1);
        assert!(said.contains("Nothing was changed") && said.contains("[redacted: GitHub token]") && !said.contains("correct-horse") && !said.contains("ghp_"), "{autonomy}: {said}");
        assert_eq!(std::fs::read_to_string(&env).unwrap(), real, "{autonomy}");
        // A line of it, by the note it saw there: told what is wrong with that.
        ask_for_tool(&c, "edit_file", serde_json::json!({"path": "service.env", "old_text": "DB_PASSWORD=[redacted: secret]", "new_text": "DB_PASSWORD=[redacted: secret] # old"}));
        let said = answer(2);
        assert!(said.contains("hidden from you"), "{autonomy}: {said}");
        assert_eq!(std::fs::read_to_string(&env).unwrap(), real, "{autonomy}");
        // Another line of it is the agent's to change, as ever.
        ask_for_tool(&c, "edit_file", serde_json::json!({"path": "service.env", "old_text": "NAME=demo", "new_text": "NAME=changed"}));
        if autonomy == "ask" {
            c.wait_for("NAME=changed");
            c.send(b"y");
        }
        assert!(answer(3).contains("Edited"), "{autonomy}");
        assert_eq!(std::fs::read_to_string(&env).unwrap(), real.replace("demo", "changed"), "{autonomy}");
        if autonomy == "auto" {
            // A file with no secret in it can say what it likes of such notes,
            // and a new one is made, with a word on what is in it.
            std::fs::write(sb.root.join("home/notes.md"), "# Notes\n").unwrap();
            ask_for_tool(&c, "write_file", serde_json::json!({"path": "notes.md", "content": "# Notes\nIt says `[redacted: secret]` there.\n"}));
            assert!(answer(4).contains("Replaced"));
            ask_for_tool(&c, "write_file", serde_json::json!({"path": "copy.env", "content": seen}));
            let said = answer(5);
            assert!(said.contains("Created") && said.contains("hidden from you"), "{said}");
            // One that is not all text is shown to it too, but cannot be
            // looked through for what the note stands for: left alone.
            let odd = [real.as_bytes(), b"CITY=Z\xfcrich\n"].concat();
            std::fs::write(&env, &odd).unwrap();
            ask_for_tool(&c, "write_file", serde_json::json!({"path": "service.env", "content": seen}));
            assert!(answer(6).contains("Nothing was changed"));
            assert_eq!(std::fs::read(&env).unwrap(), odd);
        }
    }
}

#[test]
fn redaction_can_be_turned_off() {
    let (sb, bodies) = sandbox_with_agent_settings("autonomy = \"safe\"\nredact_secrets = false");
    std::fs::write(sb.root.join("home/service.env"), "DB_PASSWORD=correct-horse-battery\n").unwrap();
    let c = sb.attach("main", 110, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    ask_for_tool(&c, "read_file", serde_json::json!({"path": "service.env"}));
    c.wait_for("Verdict: the tool answered.");
    assert!(tool_result_in(&bodies.lock().unwrap()[1]).contains("DB_PASSWORD=correct-horse-battery"));
}

#[test]
fn a_command_that_outlives_its_wait_is_reported_with_signs_of_life() {
    let (sb, bodies) = agent_sandbox("safe");
    let c = sb.attach("main", 110, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    // Told to wait three seconds for a command that takes far longer. (Three,
    // so that "quiet for two seconds or more" holds with room to spare.)
    ask_for_tool(&c, "run_command", serde_json::json!({"command": "sleep 30", "timeout_secs": 3}));
    c.wait_until("the report on the running command", |_| bodies.lock().unwrap().len() == 2);
    let report = tool_result_in(&bodies.lock().unwrap()[1]);
    assert!(report.contains("status: still running after 3s"), "{report}");
    // Which program it is, and that it is neither printing nor computing.
    assert!(report.contains("process: `sleep` (pid "), "{report}");
    assert!(report.contains("activity: no new output for") && report.contains("of processor time used so far"), "{report}");
}

#[test]
fn a_pager_the_agent_walks_into_is_closed_for_it() {
    let (sb, bodies) = agent_sandbox("auto");
    let c = sb.attach("main", 110, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    // 300 lines through a pager: it shows a screenful and waits for a key that nobody will press.
    ask_for_tool(&c, "run_command", serde_json::json!({"command": "seq 1 300 | LESS= less"}));
    c.wait_until("the command's result", |_| bodies.lock().unwrap().len() == 2);
    let result = tool_result_in(&bodies.lock().unwrap()[1]);
    assert!(result.contains("opened a pager") && result.contains("exit code: 0"), "{result}");
    // The first screen came back as plain text, and the advice on how to get the rest.
    assert!(result.contains("\n1\n2\n3\n") && result.contains("--no-pager"), "{result}");
    assert!(!result.contains("\n300"), "{result}");
    c.wait_for("it opened a pager, closed after the first screen");
    // The shell is back at its prompt, not stuck in the pager.
    c.send(CTRL_SPACE);
    c.send(b"echo back-$((5+5))\r");
    c.wait_for("back-10");
}

#[test]
fn a_key_variable_set_after_the_session_started_is_taken_from_the_terminal_that_attaches() {
    let sb = Sandbox::new();
    sb.write_config("[providers.work]\nkind = \"openai\"\nbase_url = \"https://llm.invalid/v1\"\napi_key_env = \"WORK_LLM_KEY\"\n");
    // Started from a shell that does not have the variable.
    let mut c = sb.attach("main", 110, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"/key\r");
    c.wait_for("work · no key ($WORK_LLM_KEY is unset)");
    c.send(CTRL_B);
    c.send(b"d");
    c.wait_exit();

    // Attached again from one that has it: the session has the key from now on, and says so.
    let mut c = sb.attach_env("main", 110, 30, &[("WORK_LLM_KEY", "k-from-the-shell")]);
    c.wait_for("`work` now uses $WORK_LLM_KEY from this terminal");
    c.send(b"/key\r");
    c.wait_for("work · key from $WORK_LLM_KEY");
    assert!(!c.raw().contains("k-from-the-shell"), "the key was shown");
    c.wait_until("what was said to have gone", |c| !c.text().contains("now uses"));
    c.send(CTRL_B);
    c.send(b"d");
    c.wait_exit();

    // A key the session has is not replaced by what another terminal holds.
    let c = sb.attach_env("main", 110, 30, &[("WORK_LLM_KEY", "another-key")]);
    c.wait_for("work · key from $WORK_LLM_KEY");
    std::thread::sleep(Duration::from_millis(400));
    assert!(!c.text().contains("now uses"), "{}", c.text());
}

#[test]
fn a_key_typed_into_astrum_is_stored_and_used() {
    let key = "test-key-in-the-store";
    let (sb, _bodies) = agent_sandbox("safe");
    let stored = || std::fs::read_to_string(sb.root.join("keychain.json")).unwrap_or_default();
    let mut c = sb.attach("main", 110, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"/key\r");
    c.wait_for("mock · no key (local, none needed)");

    // Typing a key: it is drawn as dots and never appears on screen.
    c.send(b"/key mock\r");
    c.wait_for("Paste or type the API key");
    c.send(key.as_bytes());
    c.wait_for("•••••••••••••••••••••");
    assert!(!c.text().contains(key));
    c.send(b"\r");
    c.wait_for("The key for mock is stored");
    assert!(stored().contains(key) && !c.text().contains(key));
    c.send(b"/key\r");
    c.wait_for("mock · key from the password store");

    // The provider is called with it, now and after the session is restarted.
    c.send(b"go\r");
    c.wait_for("Verdict: the key arrived.");
    assert!(sb.run(&["kill", "-s", "main", "--forget"]).contains("Stopped"));
    c.wait_exit();
    for file in saved_conversations(&sb) {
        assert!(!std::fs::read_to_string(file).unwrap().contains(key), "a key must not end up in a saved conversation");
    }
    let c = sb.attach("main", 110, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"go\r");
    c.wait_for("Verdict: the key arrived.");

    // Removing it.
    c.send(b"/key mock remove\r");
    c.wait_for("The stored key for mock is removed");
    assert!(!stored().contains(key));

    // A key half typed when key entry is cut short is dropped, never shown as text.
    let half = "half-typed-secret";
    c.send(b"/key mock\r");
    c.wait_for("Paste or type the API key");
    c.send(half.as_bytes());
    c.wait_for("•••••••••••••••••");
    c.send(b"\x03");
    c.wait_until("key entry to be abandoned", |c| !c.text().contains("•••"));
    assert!(!c.text().contains(half), "{}", c.text());
    // A turn that ends while a key is being typed leaves it hidden and still storable.
    c.send(b"/clear\r");
    c.send(b"tell me SLOWLY\r");
    c.send(b"/key mock\r");
    c.wait_for("Paste or type the API key");
    c.send(half.as_bytes());
    c.wait_for("Verdict");
    std::thread::sleep(Duration::from_millis(300));
    assert!(c.text().contains("•••••••••••••••••") && !c.text().contains(half), "{}", c.text());
    c.send(b"\r");
    c.wait_for("The key for mock is stored");
    assert!(stored().contains(half));

    // Whatever follows /key is never repeated back: it might be a key.
    c.send(b"/key sk-not-a-provider-name-123\r");
    c.wait_for("takes the name of a provider");
    assert!(!c.text().contains("sk-not-a-provider"), "{}", c.text());
    c.send(b"/key mock given-on-the-line-456\r");
    c.wait_until("the key given on the line to be stored", |_| stored().contains("given-on-the-line-456"));
    std::thread::sleep(Duration::from_millis(300));
    assert!(!c.text().contains("given-on-the-line"), "{}", c.text());
    for file in saved_conversations(&sb) {
        let text = std::fs::read_to_string(file).unwrap();
        assert!(!text.contains(half) && !text.contains("given-on-the-line") && !text.contains("sk-not-a-provider"), "a key reached a saved conversation");
    }
}

#[test]
fn reload_picks_up_new_providers_and_keys_without_a_restart() {
    let (port, _bodies) = mock_model();
    let sb = Sandbox::new();
    let config = |extra: &str| {
        format!(
            "[agent]\nprovider = \"mock\"\nmodel = \"mock-model\"\nautonomy = \"safe\"\n\n[providers.mock]\nkind = \"openai\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\napi_key_env = \"MOCK_PROVIDER_KEY\"\n{extra}"
        )
    };
    sb.write_config(&config(""));
    let c = sb.attach("main", 110, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    // The session started without the key variable set.
    c.send(b"go\r");
    c.wait_for("Verdict: the shell printed forty-two.");

    // The config file gains a provider, and a shell now has the variable:
    // `astrum reload` from that shell brings both into the running session.
    sb.write_config(&config("\n[providers.second]\nkind = \"openai\"\nbase_url = \"http://127.0.0.1:1/v1\"\n"));
    let report = sb.run_with(&["reload", "-s", "main"], &[("MOCK_PROVIDER_KEY", "test-key-in-the-store")]);
    assert!(report.contains("`second`") && report.contains("`mock` · key from $MOCK_PROVIDER_KEY"), "{report}");
    c.send(b"/clear\r");
    c.wait_until("an empty panel", |c| !c.text().contains("Verdict"));
    c.send(b"go\r");
    c.wait_for("Verdict: the key arrived.");
    c.send(b"/providers\r");
    c.wait_for("second · OpenAI-compatible");

    // From inside the panel, the config file and the password store are read again.
    sb.write_config(&config(""));
    c.send(b"/reload\r");
    c.wait_for("Reloaded 6 providers");
    assert!(c.text().contains("Environment variables are as they were"), "{}", c.text());

    // A config file that cannot be read changes nothing.
    sb.write_config("this is [not toml");
    let report = sb.run(&["reload", "-s", "main"]);
    assert!(report.contains("Nothing was changed"), "{report}");
    assert!(sb.run(&["reload", "-s", "nosuch"]).contains("is not running"));
}

#[test]
fn typing_is_not_taken_as_the_answer_to_a_question_that_just_appeared() {
    let (sb, bodies) = agent_sandbox("ask");
    let c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    // The model takes over a second to ask to run a command. Meanwhile the
    // user is typing, and "y" is the key that would approve it. They type
    // until the question is on screen and a few keys past it, however long
    // this machine takes to get there: nothing here counts on its speed.
    c.send(b"go SLOWLY\r");
    c.wait_until("the request", |_| bodies.lock().unwrap().len() == 1);
    let mut past_the_question = 0;
    for _ in 0..400 {
        c.send(b"y");
        std::thread::sleep(Duration::from_millis(50));
        if c.text().contains("Run this command?") {
            past_the_question += 1;
            if past_the_question == 50 {
                break;
            }
        }
    }
    // They typed on for two and a half seconds with the question up, and
    // none of it answered: only a key after a pause does.
    assert_eq!(past_the_question, 50, "the question never appeared: {}", c.text());
    std::thread::sleep(Duration::from_millis(300));
    assert!(!c.text().contains("agent-ran-42"), "typing must not approve the command: {}", c.text());
    assert!(c.text().contains("Run this command?"));
    // A deliberate answer, once the typing has stopped for a moment, counts.
    std::thread::sleep(Duration::from_millis(1300));
    c.send(b"y");
    c.wait_for("agent-ran-42");
    c.wait_for("Verdict: the shell printed forty-two.");

    // Stopping is never held back: Ctrl+C in the middle of the same typing
    // ends the turn at once, and the command is not run.
    c.send(b"\x03");
    c.wait_until("the first question gone", |c| !c.text().contains("Run this command?"));
    c.send(b"SLOWLY TOOLCALL run_command {\"command\":\"printf never-%d 7\"}\r");
    c.wait_until("the next request", |_| bodies.lock().unwrap().len() == 3);
    c.wait_until("the second question", |c| {
        c.send(b"y");
        std::thread::sleep(Duration::from_millis(50));
        c.text().contains("Run this command?")
    });
    c.send(b"yy\x03");
    c.wait_for("Stopped.");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(bodies.lock().unwrap().len(), 3, "nothing more went to the model");
    assert!(!c.text().contains("never-7") && !c.text().contains("Run this command?"), "{}", c.text());
}

#[test]
fn typing_into_the_terminal_is_no_way_around_the_checks() {
    let (sb, bodies) = sandbox_with_agent_settings("autonomy = \"auto\"\ndeny = [\"git push\"]");
    let c = sb.attach("main", 110, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    let result = |n: usize| tool_result_in(&bodies.lock().unwrap()[n]);

    // At the shell's prompt there is nothing to type into: a command goes through run_command.
    ask_for_tool(&c, "send_input", serde_json::json!({"text": "echo typed-by-$((40+2))", "key": "enter"}));
    c.wait_until("the first answer", |_| bodies.lock().unwrap().len() == 2);
    assert!(result(1).contains("Nothing is running in the terminal"), "{}", result(1));
    assert!(!c.text().contains("typed-by-42"));

    // With a program running that takes input, the deny list still applies to what is typed...
    c.send(CTRL_SPACE);
    c.send(b"cat\r");
    c.wait_until("cat to be running", |c| c.lines()[0].contains("cat"));
    c.send(CTRL_SPACE);
    ask_for_tool(&c, "send_input", serde_json::json!({"text": "git push origin main", "key": "enter"}));
    c.wait_until("the second answer", |_| bodies.lock().unwrap().len() == 4);
    assert!(result(3).contains("on their deny list") && result(3).contains("Nothing was typed"), "{}", result(3));
    // ...and something destructive asks, autopilot or not.
    ask_for_tool(&c, "send_input", serde_json::json!({"text": "sudo reboot", "key": "enter"}));
    c.wait_for("Careful: this runs with elevated privileges.");
    c.send(b"\x1b");
    c.wait_until("the third answer", |_| bodies.lock().unwrap().len() == 6);
    assert!(result(5).contains("declined"), "{}", result(5));
    // Harmless input is typed without asking, as autopilot allows.
    ask_for_tool(&c, "send_input", serde_json::json!({"text": "plain-line", "key": "enter"}));
    c.wait_until("the fourth answer", |_| bodies.lock().unwrap().len() == 8);
    assert!(result(7).contains("Typed.") && c.text().contains("plain-line"), "{}", result(7));
}

#[test]
fn a_question_is_not_answered_by_keys_meant_for_the_shell() {
    let (sb, _bodies) = agent_sandbox("ask");
    let c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    // Asked from the shell prompt; the user carries on typing there. "a" is
    // the key that would approve everything for the rest of the session.
    c.send(b"# go SLOWLY\r");
    std::thread::sleep(Duration::from_millis(900));
    for _ in 0..14 {
        c.send(b"a");
        std::thread::sleep(Duration::from_millis(50));
    }
    c.wait_for("Run this command?");
    std::thread::sleep(Duration::from_millis(300));
    assert!(c.text().contains("Run this command?") && !c.text().contains("agent-ran-42"), "{}", c.text());
    std::thread::sleep(Duration::from_millis(1300));
    c.send(b"y");
    c.wait_for("agent-ran-42");
}

#[test]
fn a_question_fixed_mid_line_arrives_whole() {
    let (sb, bodies) = agent_sandbox("safe");
    let c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    // A typo, the cursor moved back to mend it, and Enter pressed from the middle of the line.
    c.send(b"# what is six tmes seven");
    for _ in 0..9 {
        c.send(b"\x1b[D");
    }
    c.send(b"i");
    std::thread::sleep(Duration::from_millis(200));
    c.send(b"\r");
    c.wait_for("Verdict: the shell printed forty-two.");
    assert!(bodies.lock().unwrap()[0].contains("what is six times seven"), "{}", bodies.lock().unwrap()[0]);
}

#[test]
fn the_users_own_pager_is_left_alone() {
    let (sb, bodies) = agent_sandbox("safe");
    let c = sb.attach("main", 110, 30);
    c.wait_for("ready$");
    // The user is reading something in a pager and has the agent wait for it.
    c.send(b"seq 1 300 | LESS= less; echo slept-$((1+1))-done\r");
    c.wait_until("the offer to watch", |c| c.lines()[29].contains("watch"));
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"o");
    c.wait_for("Watch `seq 1 300");
    // Well past the point where a pager of the agent's own would have been closed.
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(bodies.lock().unwrap().len(), 1, "the agent is still waiting on the command");
    assert!(!c.text().contains("slept-2-done"), "the pager must still be open: {}", c.text());
    // The user closes it themselves; then the agent hears that it ended.
    c.send(b"q");
    c.wait_for("Verdict: your command finished.");
}

#[test]
fn an_empty_new_file_is_still_asked_about_and_created() {
    let (sb, bodies) = agent_sandbox("ask");
    let c = sb.attach("main", 110, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    ask_for_tool(&c, "write_file", serde_json::json!({"path": "pkg/__init__.py", "content": ""}));
    c.wait_for("Create ");
    c.wait_for("(a new, empty file)");
    assert!(!sb.root.join("home/pkg/__init__.py").exists());
    c.send(b"y");
    c.wait_until("the answer", |_| bodies.lock().unwrap().len() == 2);
    assert_eq!(std::fs::read_to_string(sb.root.join("home/pkg/__init__.py")).unwrap(), "");
    assert!(tool_result_in(&bodies.lock().unwrap()[1]).starts_with("Created "));
}

#[test]
fn bedrock_converse_stream_drives_the_same_flow() {
    let (port, bodies) = mock_model();
    let sb = Sandbox::new();
    sb.write_config(&format!(
        "[agent]\nprovider = \"aws\"\nmodel = \"vendor.mock-model-v1:0\"\nautonomy = \"safe\"\n\n[providers.aws]\nkind = \"bedrock\"\nbase_url = \"http://127.0.0.1:{port}\"\napi_key = \"test-key\"\nregion = \"us-test-1\"\n"
    ));
    let c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"go\r");
    c.wait_for("Verdict: Bedrock saw forty-two.");

    let sent = bodies.lock().unwrap();
    assert_eq!(sent.len(), 2);
    // The model id is percent-encoded in the path, and an API key goes out as a bearer token.
    assert!(sent[0].starts_with("POST /model/vendor.mock-model-v1%3A0/converse-stream"), "{}", sent[0]);
    assert!(sent[0].contains("\"toolSpec\"") && sent[0].contains("\"inputSchema\":{\"json\""), "{}", sent[0]);
    assert!(sent[1].contains("\"toolResult\"") && sent[1].contains("\"toolUseId\":\"tu_1\"") && sent[1].contains("\"status\":\"success\""), "{}", sent[1]);
}

#[test]
fn a_table_in_a_reply_is_drawn_as_a_table() {
    let (sb, _bodies) = agent_sandbox("safe");
    let c = sb.attach("main", 90, 34);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"TOOLCALL nothing TABLE-PLEASE\r");
    c.wait_for("Verdict: tabled.");
    let screen = c.text();
    // Ruled, the header on its own, and a cell too long for its column
    // wrapped inside it; nothing of the table as it was written is left.
    assert!(screen.contains("│ Country  │ Why consider it") && screen.contains("┼"), "{screen}");
    assert!(screen.contains("│ Malaysia │ Affordable food, housing and private healthcare;"), "{screen}");
    assert!(screen.contains("│ Mexico   │ Good value"), "{screen}");
    assert!(!screen.contains("|---|") && !screen.contains("| Mexico |"), "{screen}");

    // In a panel too narrow for three columns, each row is a list.
    drop(c);
    let c = sb.attach("main", 36, 34);
    c.wait_for("Country: Malaysia");
    let screen = c.text();
    assert!(screen.contains("Main trade-off: Safety varies") && !screen.contains("┼"), "{screen}");
}

#[test]
fn text_in_the_agents_panel_is_selected_and_copied_with_the_mouse() {
    let (sb, _bodies) = agent_sandbox("safe");
    let c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"TOOLCALL nothing CODE-PLEASE\r");
    c.wait_for("Short last line.");
    let long = "A long line: one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty twenty-one twenty-two.";
    let code = "cargo build --release --locked --target x86_64-unknown-linux-musl --features alpha,beta,gamma,delta,epsilon,zeta";

    // A drag over a line the panel folded: what is copied is the line, whole.
    let (col, row) = c.position_of("A long line").unwrap();
    let folded = c.lines()[row + 1].trim_end().chars().count();
    assert!(c.lines()[row + 1].contains("twenty-two."), "the line is folded onto the next row: {}", c.text());
    c.drag((col, row), (folded - 1, row + 1));
    c.wait_until("the folded line on the clipboard, as one line", |c| on_clipboard(c, long));
    c.wait_for("Copied");

    // A double-click takes a word.
    let (col, row) = c.position_of("Short last line.").unwrap();
    c.click(col + 1, row);
    c.click(col + 1, row);
    c.wait_until("the word on the clipboard", |c| on_clipboard(c, "Short"));

    // The menu of a block of code: the code as it was written, not as it
    // is drawn (indented, and folded to fit).
    let (col, row) = c.position_of("cargo build").unwrap();
    c.right_click(col + 3, row);
    c.wait_for("Copy this code");
    assert!(c.text().contains("Copy this reply") && c.text().contains("Type it at the prompt"), "{}", c.text());
    let (mc, mr) = c.position_of("Copy this code").unwrap();
    c.click(mc + 2, mr);
    c.wait_until("the code on the clipboard", |c| on_clipboard(c, code));

    // Typed at the prompt, it is not run: the keyboard goes to the shell.
    c.right_click(col + 3, row);
    c.wait_for("Type it at the prompt");
    let (mc, mr) = c.position_of("Type it at the prompt").unwrap();
    c.click(mc + 2, mr);
    c.wait_for("ready$ cargo build --release");
    c.wait_for("SHELL");
    assert!(!c.text().contains("command not found") && !c.text().contains("error:"), "it was not run: {}", c.text());
    c.send(b"\x03");

    // A click in the panel still brings the keyboard to it, and selects nothing.
    let before = clipboard(&c).len();
    let (col, row) = c.position_of("Verdict: coded.").unwrap();
    c.click(col + 2, row);
    c.wait_for("AGENT");
    assert_eq!(clipboard(&c).len(), before, "a click copies nothing");
}

#[test]
fn a_call_that_fails_in_passing_is_made_again() {
    let (sb, bodies) = agent_sandbox("safe");
    let c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");

    // The provider is busy and asks for a second: the panel says what it
    // waits for, and the same request goes again.
    c.send(b"TOOLCALL nothing BUSY-ONCE\r");
    c.wait_for("Rate limited: trying again in 1 s");
    c.wait_for("Verdict: the tool answered.");
    {
        let sent = bodies.lock().unwrap();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0], sent[1]);
    }
    assert!(!c.text().contains("Too many requests"), "{}", c.text());

    // The connection closes before any of the reply came.
    c.send(b"/clear\r");
    c.wait_until("an empty panel", |c| !c.text().contains("Verdict"));
    c.send(b"TOOLCALL nothing CUT-EARLY-ONCE\r");
    c.wait_for("Connection lost: trying again in");
    c.wait_for("Verdict: the tool answered.");
    assert_eq!(bodies.lock().unwrap().len(), 4);

    // And part of the way through it: what was shown is taken back, and
    // the reply that then comes whole stands alone.
    c.send(b"/clear\r");
    c.wait_until("an empty panel", |c| !c.text().contains("Verdict"));
    c.send(b"TOOLCALL nothing CUT-MID-ONCE\r");
    c.wait_for("Half a reply that is los");
    c.wait_for("Connection lost: trying again in");
    c.wait_until("the half taken back", |c| !c.text().contains("Half a reply"));
    c.wait_for("Verdict: the tool answered.");
    assert!(!c.text().contains("Half a reply"), "{}", c.text());
    assert_eq!(bodies.lock().unwrap().len(), 6);
}

#[test]
fn stopping_the_turn_stops_the_wait_for_a_busy_provider() {
    let (sb, bodies) = agent_sandbox("safe");
    let c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"go BUSY-LONG\r");
    c.wait_for("Rate limited: trying again in");
    c.send(b"\x1b");
    c.wait_for("Stopped.");
    // Asked once, and not again after the stop.
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(bodies.lock().unwrap().len(), 1);
    assert!(!c.text().contains("trying again"), "{}", c.text());
}

#[test]
fn openais_responses_api_drives_the_same_flow() {
    let (port, bodies) = mock_model();
    let sb = Sandbox::new();
    sb.write_config(&format!(
        "[agent]\nprovider = \"oai\"\nmodel = \"mock-thinker\"\nautonomy = \"safe\"\n\n[providers.oai]\nkind = \"openai\"\napi = \"responses\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\napi_key = \"test-key\"\n\n[models.\"oai/mock-thinker\"]\neffort = \"medium\"\n"
    ));
    let c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"go NO-SUMMARY\r");
    c.wait_for("Verdict: Responses saw forty-two.");

    let sent = bodies.lock().unwrap();
    // Asked for a summary of the thinking and refused for it, the same
    // request goes again without one; then the tool's result goes back.
    assert_eq!(sent.len(), 3, "{sent:?}");
    assert!(sent[0].starts_with("POST /v1/responses"), "{}", sent[0]);
    assert!(sent[0].contains(r#""reasoning":{"effort":"medium","summary":"auto"}"#), "{}", sent[0]);
    assert!(sent[1].contains(r#""reasoning":{"effort":"medium"}"#) && sent[1].contains(r#""store":false"#), "{}", sent[1]);
    // Tools are named at the top level, with the schema left as it is.
    assert!(sent[1].contains(r#""name":"run_command""#) && sent[1].contains(r#""strict":false"#) && !sent[1].contains(r#""function":{"#), "{}", sent[1]);
    // The thinking is passed back as it came, the call without the id OpenAI
    // gave it (nothing is stored there), and the result under the call's id.
    assert!(sent[2].contains(r#""encrypted_content":"sealed-thinking-1""#) && sent[2].contains(r#""id":"rs_1""#), "{}", sent[2]);
    assert!(sent[2].contains(r#""call_id":"call_r1""#) && !sent[2].contains("fc_1"), "{}", sent[2]);
    assert!(sent[2].contains(r#""type":"function_call_output""#) && sent[2].contains("agent-ran-42"), "{}", sent[2]);
}

#[test]
fn out_of_the_box_the_terminals_own_colors_are_kept() {
    // With nothing chosen, Astrum paints no background and no colors of
    // its own: the bars, the shell, and what programs print all stay in
    // the terminal's.
    let sb = Sandbox::new();
    let c = sb.attach_env("main", 90, 20, &[("COLORTERM", "truecolor")]);
    c.wait_for("ready$");
    c.wait_for("SHELL");
    c.send(b"printf '\\033[32mplain-green\\033[0m\\n'\r");
    c.wait_for("plain-green");
    let raw = c.raw();
    assert!(!raw.contains("48;2;") && !raw.contains("38;2;"), "no colors of Astrum's own");
    assert!(!raw.contains("48;5;"), "no background painted over the terminal's");

    // A chosen theme colors Astrum's bars and, with them, what programs draw.
    let sb = Sandbox::new();
    sb.write_config("theme = \"mcdermott\"\n");
    let c = sb.attach_env("main", 90, 20, &[("COLORTERM", "truecolor")]);
    c.wait_for("ready$");
    c.send(b"printf '\\033[32mthemed-green\\033[0m\\n'\r");
    c.wait_for("themed-green");
    let raw = c.raw();
    // The background, and green as this theme has it (#ff0068).
    assert!(raw.contains("48;2;4;1;2"), "the theme's background behind the shell");
    assert!(raw.contains("38;2;255;0;104"), "the theme's own green for a program's green text");

    // And it can be kept to Astrum's bars alone.
    let sb = Sandbox::new();
    sb.write_config("theme = \"mcdermott\"\ntheme_terminal = false\n");
    let c = sb.attach_env("main", 90, 20, &[("COLORTERM", "truecolor")]);
    c.wait_for("ready$");
    c.send(b"printf '\\033[32mhost-green\\033[0m\\n'\r");
    c.wait_for("host-green");
    let raw = c.raw();
    assert!(raw.contains("48;2;10;2;5"), "the status bar in the theme's color");
    assert!(!raw.contains("48;2;4;1;2"), "the shell's background left alone");
}

#[test]
fn themes_of_the_users_own_and_one_for_a_light_terminal() {
    let sb = Sandbox::new();
    sb.write_config(
        "theme = \"mine\"\ntheme_light = \"paper\"\n\n[themes.mine]\nlabel = \"Mine\"\nbased_on = \"matrix\"\nbg = \"#010203\"\n\n[themes.paper]\nlabel = \"Paper\"\nbased_on = \"catppuccin-latte\"\nbg = \"#fffef0\"\n\n[themes.odd]\naccent = \"pinkish\"\n",
    );
    let listing = sb.run(&["themes"]);
    assert!(listing.lines().any(|l| l.starts_with("mine") && l.contains("Mine") && l.contains("(yours)")), "{listing}");
    assert!(listing.lines().any(|l| l.starts_with("matrix")) && listing.contains("pinkish"), "{listing}");

    // A terminal with a dark background gets the one theme, a light one the other.
    let dark = sb.attach_env("dark", 90, 20, &[("COLORTERM", "truecolor"), ("TEST_TERMINAL_BG", "1010/1010/1818")]);
    dark.wait_for("ready$");
    dark.wait_for("SHELL");
    assert!(dark.raw().contains("48;2;1;2;3"), "the dark terminal is drawn in the user's dark theme");
    assert!(!dark.raw().contains("48;2;255;254;240"));
    let light = sb.attach_env("light", 90, 20, &[("COLORTERM", "truecolor")]);
    light.wait_for("ready$");
    light.wait_until("the light theme's background", |c| c.raw().contains("48;2;255;254;240"));

    // The theme list offers them by their labels; choosing one there, in the
    // light terminal, changes the light theme and leaves the dark one alone.
    light.send(CTRL_SPACE);
    light.wait_for("AGENT");
    light.send(b"/theme\r");
    light.wait_for("Previewing as you move");
    let list = light.text();
    assert!(list.contains("Mine") && list.contains("Paper"), "{list}");
    light.send(b"\x1b");
    light.wait_until("the list to close", |c| !c.text().contains("Previewing as you move"));
    light.send(b"/theme nord\r");
    light.wait_until("the state to be saved", |_| {
        std::fs::read_to_string(sb.root.join("cfg/state.toml")).is_ok_and(|t| t.contains("theme_light = \"nord\""))
    });
    let state = std::fs::read_to_string(sb.root.join("cfg/state.toml")).unwrap();
    assert!(!state.contains("theme = "), "only what was chosen is remembered: {state}");
}

#[test]
fn colors_fall_back_to_the_256_palette_without_truecolor() {
    let sb = Sandbox::new();
    sb.write_config("theme = \"astrum\"\n");
    // A terminal that does not announce 24-bit color (the built-in macOS
    // terminal on older systems) must never be sent 24-bit sequences.
    let plain = sb.attach("plain", 80, 20);
    plain.wait_for("ready$");
    plain.wait_for("SHELL");
    let raw = plain.raw();
    assert!(!raw.contains("38;2;") && !raw.contains("48;2;"), "24-bit color sent to a 256-color terminal");
    assert!(raw.contains("48;5;"), "the theme should still be drawn, from the 256-color palette");

    // One that does announce it gets the theme's exact colors.
    let rich = sb.attach_env("rich", 80, 20, &[("COLORTERM", "truecolor")]);
    rich.wait_for("SHELL");
    assert!(rich.raw().contains("48;2;"));
}

#[test]
fn each_terminal_has_its_own_view_of_the_session() {
    let sb = Sandbox::new();
    let mut small = sb.attach("shared", 70, 16);
    small.wait_for("ready$");
    small.wait_until("the status bar on the small terminal's last row", |c| c.lines()[15].contains("SHELL"));

    // A second, larger terminal opens the same session. Each is drawn edge
    // to edge at its own size. They are looking at the same tab, which is
    // sized for the one in use.
    let mut large = sb.attach("shared", 100, 30);
    large.wait_until("the status bar on the large terminal's last row", |c| c.lines()[29].contains("SHELL"));
    large.send(b"echo cols=$(tput cols)\r");
    large.wait_for("cols=100");
    // The small one keeps its own tab bar and status bar, and shows the tab
    // as it is laid out for the other, saying so.
    small.wait_until("the small terminal's own frame around the other's tab", |c| {
        c.lines()[15].contains("SHELL") && c.lines()[15].contains("menu") && c.text().contains("in use in another window") && c.text().contains("cols=100")
    });
    // Using the small terminal brings the tab to its size.
    small.send(b" ");
    small.wait_until("the note to go", |c| !c.text().contains("in use in another window"));
    small.send(b"echo cols=$(tput cols)\r");
    small.wait_for("cols=70");
    large.wait_until("the large terminal to show the tab at the smaller size, in its own frame", |c| {
        c.lines()[29].contains("SHELL") && c.text().contains("in use in another window") && c.text().contains("cols=70")
    });

    // Each terminal has its own tab in front. A tab opened in one is listed
    // in the other, which stays where it was.
    large.send(CTRL_B);
    large.wait_for("PREFIX");
    std::thread::sleep(Duration::from_millis(200));
    assert!(!small.text().contains("PREFIX"), "one terminal's prefix key is not the other's");
    large.send(b"c");
    large.wait_until("the new tab in front on the large terminal", |c| c.lines()[0].contains(" 2 ") && !c.text().contains("cols=70"));
    large.wait_for("ready$");
    large.send(b"echo only-here-$((3+3))\r");
    large.wait_for("only-here-6");
    small.wait_until("the new tab listed on the small terminal", |c| c.lines()[0].contains(" 2 "));
    assert!(small.text().contains("cols=70") && !small.text().contains("only-here"), "{}", small.text());
    // The first tab is the small terminal's alone now: its own size, no note.
    assert!(!small.text().contains("in use in another window"));
    // A menu opened in one is not shown in the other.
    let (col, row) = small.position_of("≡ menu").unwrap();
    small.click(col + 2, row);
    small.wait_for("Split right");
    std::thread::sleep(Duration::from_millis(200));
    assert!(!large.text().contains("Split right"));
    small.send(b"\x1b");
    small.wait_until("the menu to close", |c| !c.text().contains("Split right"));

    // The small terminal goes to the second tab as well: there it sees the
    // large one's layout until it uses the tab itself.
    let tab2 = small.find_on_row(0, " 2 ").unwrap() + 1;
    small.click(tab2, 0);
    small.wait_until("the second tab on the small terminal", |c| c.text().contains("only-here-6") && c.text().contains("in use in another window"));
    large.wait_until("the large terminal undisturbed", |c| c.text().contains("only-here-6") && !c.text().contains("in use in another window"));
    // A click inside it brings it over, and does nothing else.
    small.click(20, 8);
    small.wait_until("the tab at the small terminal's size", |c| !c.text().contains("in use in another window"));
    large.wait_until("the note on the large terminal", |c| c.text().contains("in use in another window"));
    large.send(b" ");
    large.wait_until("the tab back with the large terminal", |c| !c.text().contains("in use in another window"));

    // When that tab's shell ends, both fall back to the first tab.
    large.send(b"exit\r");
    large.wait_until("the large terminal back on the first tab", |c| !c.lines()[0].contains(" 2 ") && c.text().contains("cols=70"));
    small.wait_until("the small terminal back on the first tab", |c| !c.lines()[0].contains(" 2 ") && c.text().contains("cols=70"));

    // One terminal detaching leaves the other as it is.
    large.send(CTRL_B);
    large.send(b"d");
    large.wait_exit();
    small.send(b"echo still-$((4+4))\r");
    small.wait_for("still-8");
    small.wait_until("the tab at the small terminal's size", |c| !c.text().contains("in use in another window"));
    small.send(CTRL_B);
    small.send(b"d");
    small.wait_exit();

    // Coming back, a terminal lands on the tab that was in front.
    let c = sb.attach("shared", 70, 16);
    c.wait_for("still-8");
}

#[test]
fn the_agent_key_can_be_changed_in_the_config() {
    let sb = Sandbox::new();
    sb.write_config("agent_key = \"ctrl+backslash\"\n");
    let c = sb.attach("main", 80, 20);
    c.wait_for("ready$");
    assert!(c.lines()[19].contains("^\\ agent"), "the status bar names the configured key: {:?}", c.lines()[19]);
    // Ctrl+Space no longer switches; Ctrl+\ (the byte 0x1c) does.
    c.send(CTRL_SPACE);
    std::thread::sleep(Duration::from_millis(300));
    assert!(c.lines()[19].contains("SHELL"));
    c.send(b"\x1c");
    c.wait_for("AGENT");
}

// ---- pictures -----------------------------------------------------------------

/// A PNG file, 40 pixels square, in base64.
const PNG_40: &str = "iVBORw0KGgoAAAANSUhEUgAAACgAAAAoCAIAAAADnC86AAAALklEQVR42u3NMQ0AAAgDsMnFvwFmgoSnSf9mMy8iFovFYrFYLBaLxWKxWCwW3ykQ9cQ5FuAbUgAAAABJRU5ErkJggg==";

/// Where on the terminal's screen each thing matching `marker` was drawn:
/// the row and column (from zero) the cursor was last sent to before it.
fn drawn_at(raw: &str, marker: &str) -> Vec<(usize, usize)> {
    raw.match_indices(marker)
        .filter_map(|(at, _)| {
            raw[..at].rmatch_indices("\x1b[").find_map(|(start, _)| {
                let rest = &raw[start + 2..at];
                let end = rest.find(|c: char| !(c.is_ascii_digit() || c == ';'))?;
                let (row, col) = rest[..end].split_once(';').filter(|_| rest[end..].starts_with('H'))?;
                Some((row.parse::<usize>().ok()? - 1, col.parse::<usize>().ok()? - 1))
            })
        })
        .collect()
}

/// A sandbox with the test picture in the shells' home directory.
fn sandbox_with_a_picture() -> Sandbox {
    let sb = Sandbox::new();
    std::fs::write(sb.root.join("home/pic.b64"), PNG_40).unwrap();
    sb
}

/// The command that prints the test picture the way `imgcat` does.
const SHOW_FILE: &str = r#"printf '\033]1337;File=inline=1%s:%s\a\n' "$ARGS" "$(cat pic.b64)""#;

#[test]
fn a_picture_a_program_prints_is_shown_and_moves_with_the_text() {
    let sb = sandbox_with_a_picture();
    // A terminal known to take pictures the way iTerm2 does.
    let c = sb.attach_env("main", 100, 30, &[("TERM_PROGRAM", "iTerm.app")]);
    c.wait_for("ready$");
    c.send(format!("clear; echo top-1; echo top-2; echo top-3; {SHOW_FILE}; echo below-$((1+1))\r").as_bytes());
    c.wait_for("below-2");
    // 40 pixels square in cells of 10 by 20: four cells by two. Sent on to
    // the terminal as the file it is, to be drawn in exactly those cells.
    let file = format!("\x1b]1337;File=inline=1;width=4;height=2;preserveAspectRatio=1:{PNG_40}\x07");
    c.wait_until("the picture drawn", |c| c.raw().contains(&file));
    // Under the three lines (the tab bar is row 0), with the cells it
    // covers left empty and what was printed next below it.
    assert_eq!(drawn_at(&c.raw(), &file), [(4, 0)]);
    let lines = c.lines();
    assert!(lines[3].starts_with("top-3") && lines[4].trim().is_empty() && lines[5].trim().is_empty() && lines[6].starts_with("below-2"), "{}", c.text());

    // More output scrolls it up three rows: it is drawn again where it now is.
    c.send(b"for i in $(seq 23); do echo line-$i; done\r");
    c.wait_for("line-23");
    c.wait_until("the picture where it scrolled to", |c| drawn_at(&c.raw(), &file).last() == Some(&(1, 0)));
    assert!(c.lines()[1].trim().is_empty() && c.lines()[2].trim().is_empty() && c.lines()[3].starts_with("below-2"), "{}", c.text());

    // Scrolled partly off the top, it is not drawn: a terminal cannot be
    // asked for part of a picture. Its place is taken by text, and nothing
    // of it is left behind.
    let count = drawn_at(&c.raw(), &file).len();
    c.send(b"echo more-$((2+2))\r");
    c.wait_for("more-4");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(drawn_at(&c.raw(), &file).len(), count);
    assert!(c.lines()[1].starts_with("below-2") && !c.text().contains('░') && !c.text().contains('\u{10FFFD}'), "{}", c.text());

    // Looking back through the pane brings it into view again, and it is drawn.
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"[");
    c.wait_for("COPY");
    c.send(b"\x1b[5~");
    c.wait_until("the picture drawn in the history", |c| drawn_at(&c.raw(), &file).len() == count + 1);
    c.send(b"\x1b");
    c.wait_until("the latest output again", |c| c.text().contains("more-4"));

    // The same file sent in several sequences, as some programs do.
    c.send(b"clear; printf '\\033]1337;MultipartFile=inline=1\\a'; printf '\\033]1337;FilePart=%s\\a' \"$(cut -c1-80 pic.b64)\" \"$(cut -c81- pic.b64)\"; printf '\\033]1337;FileEnd\\a\\n'; echo below-$((1+1))\r");
    c.wait_until("the file drawn from its pieces", |c| drawn_at(&c.raw(), &file).len() == count + 2 && drawn_at(&c.raw(), &file).last() == Some(&(1, 0)));

    // What is saved of the pane has no trace of the marks the picture
    // leaves in the grid.
    assert!(sb.run(&["kill", "-s", "main"]).contains("Stopped"));
    let saved = saved_session(&sb, "main");
    let texts: Vec<String> = std::fs::read_dir(&saved).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "txt")).map(|e| std::fs::read_to_string(e.path()).unwrap()).collect();
    assert!(!texts.is_empty() && texts.iter().all(|t| t.contains("below-2") && !t.contains('\u{10FFFD}')), "{texts:?}");
}

#[test]
fn where_a_picture_cannot_be_shown_a_line_says_what_it_is() {
    let sb = sandbox_with_a_picture();
    // This terminal has no way to show pictures at all.
    let c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.send(format!("clear; ARGS=';width=44'; {SHOW_FILE}; echo below-$((1+1))\r").as_bytes());
    c.wait_for("below-2");
    // It still takes the room it would have: 44 cells wide, and as many
    // rows as keep it square (440 pixels, in rows of 20).
    c.wait_for("PNG 40×40 · this terminal cannot show it");
    let lines = c.lines();
    assert!(lines[1].starts_with("░ PNG 40×40 · this terminal cannot show it ░") && lines[22].starts_with(&"░".repeat(44)) && lines[23].starts_with("below-2"), "{}", c.text());
    assert_eq!(lines[10].trim_end().chars().count(), 44);
    assert!(!c.raw().contains("\x1b]1337;File"));

    // On a terminal that could, with pictures turned off in the config.
    let sb = sandbox_with_a_picture();
    sb.write_config("images = false\n");
    let c = sb.attach_env("main", 100, 30, &[("ASTRUM_IMAGES", "iterm,kitty,sixel")]);
    c.wait_for("ready$");
    c.send(format!("clear; ARGS=';width=44'; {SHOW_FILE}; echo below-$((1+1))\r").as_bytes());
    c.wait_for("PNG 40×40 · images are off");
    std::thread::sleep(Duration::from_millis(300));
    assert!(!c.raw().contains("\x1b]1337;File"));
    // A program that asks is not told pictures can be shown.
    c.send(b"clear; stty -echo; printf '\\033_Gi=5,s=1,v=1,a=q,t=d,f=24;AAAA\\033\\\\'; IFS= read -r -d '\\' -t 1 said; stty echo; echo \"said=[$said]\"\r");
    c.wait_for("said=[]");
}

#[test]
fn a_picture_gives_way_to_a_menu_and_each_terminal_gets_what_it_can_show() {
    let sb = sandbox_with_a_picture();
    let a = sb.attach_env("main", 100, 30, &[("ASTRUM_IMAGES", "iterm")]);
    a.wait_for("ready$");
    a.send(format!("clear; ARGS=';width=44'; {SHOW_FILE}; echo below-$((1+1))\r").as_bytes());
    a.wait_for("below-2");
    let file = format!("\x1b]1337;File=inline=1;width=44;height=22;preserveAspectRatio=1:{PNG_40}\x07");
    a.wait_until("the picture drawn", |c| drawn_at(&c.raw(), &file) == [(1, 0)]);

    // Something drawn over part of it: the picture is taken away for as
    // long as that is there, and comes back after.
    a.send(CTRL_B);
    a.wait_for("PREFIX");
    a.send(b"?");
    a.wait_until("the help over the picture", |c| c.text().contains('░'));
    assert_eq!(drawn_at(&a.raw(), &file).len(), 1);
    a.send(b"\x1b");
    a.wait_until("the picture drawn again", |c| drawn_at(&c.raw(), &file) == [(1, 0), (1, 0)]);
    assert!(!a.text().contains('░'), "{}", a.text());

    // A second terminal on the same tab, of the same size, that cannot
    // show pictures: it is told what is there, and the first keeps its picture.
    let b = sb.attach("main", 100, 30);
    b.wait_for("PNG 40×40 · this terminal cannot show it");
    assert!(!b.raw().contains("\x1b]1337;File"));
    std::thread::sleep(Duration::from_millis(400));
    assert!(!a.text().contains('░'), "{}", a.text());
}

#[test]
fn pictures_sent_the_way_kitty_does_are_answered_placed_and_removed() {
    let sb = sandbox_with_a_picture();
    // This terminal says, when asked, that it understands kitty's graphics.
    let c = sb.attach_env("main", 100, 30, &[("TEST_TERMINAL_SHOWS", "kitty")]);
    c.wait_for("ready$");
    // A program asking the same question of Astrum is told yes.
    c.send(b"stty -echo; printf '\\033_Gi=5,s=1,v=1,a=q,t=d,f=24;AAAA\\033\\\\'; IFS= read -r -d '\\' -t 3 said; stty echo; echo \"said=$(printf %s \"$said\" | tr -d '\\033')\"\r");
    c.wait_for("said=_Gi=5;OK");
    // And no about reading a file it names: only what is sent is taken.
    c.send(b"stty -echo; printf '\\033_Gi=6,a=q,t=f,f=100;L2V0Yy9wYXNzd2Q=\\033\\\\'; IFS= read -r -d '\\' -t 3 said; stty echo; echo \"said=$(printf %s \"$said\" | tr -d '\\033')\"\r");
    c.wait_for("said=_Gi=6;ENOTSUP");

    // A PNG, sent and placed in one go.
    c.send(b"clear; echo top-1; printf '\\033_Ga=T,f=100;%s\\033\\\\\\n' \"$(cat pic.b64)\"; echo below-$((1+1))\r");
    c.wait_for("below-2");
    c.wait_until("the picture handed to the terminal", |c| c.raw().contains(",f=100,q=2,m=0;"));
    let raw = c.raw();
    let id: String = raw.split("\x1b_Ga=t,i=").nth(1).unwrap().chars().take_while(char::is_ascii_digit).collect();
    assert!(raw.contains(&format!("\x1b_Ga=t,i={id},f=100,q=2,m=0;{PNG_40}\x1b\\")));
    let placed = |n: u32| format!("\x1b_Ga=p,i={id},p={n},c=4,r=2,C=1,q=2\x1b\\");
    c.wait_until("the picture placed", |c| drawn_at(&c.raw(), &placed(1)) == [(2, 0)]);
    assert!(c.lines()[2].trim().is_empty() && c.lines()[4].starts_with("below-2"), "{}", c.text());

    // When it moves, the terminal is told to move it: the picture itself
    // is not sent a second time.
    c.send(b"for i in $(seq 23); do echo line-$i; done\r");
    c.wait_for("line-23");
    c.wait_until("the picture where it scrolled to", |c| drawn_at(&c.raw(), &placed(2)) == [(1, 0)]);
    let raw = c.raw();
    assert!(raw.contains(&format!("\x1b_Ga=d,d=i,i={id},p=1,q=2\x1b\\")));
    assert_eq!(raw.matches("\x1b_Ga=t,").count(), 1);

    // The program takes its pictures away again.
    c.send(b"printf '\\033_Ga=d,d=A\\033\\\\'; echo gone-$((3+3))\r");
    c.wait_for("gone-6");
    c.wait_until("the picture taken off the terminal", |c| c.raw().contains(&format!("\x1b_Ga=d,d=i,i={id},p=2,q=2\x1b\\")));

    // Raw pixels, arriving in two pieces: two by two of them, one cell.
    c.send(b"clear; printf '\\033_Ga=T,f=24,s=2,v=2,m=1;/wBo/wBo\\033\\\\\\033_Gm=0;/wBo/wBo\\033\\\\\\n'; echo after-$((4+4))\r");
    c.wait_for("after-8");
    c.wait_until("the pixels handed on", |c| c.raw().contains(",f=24,s=2,v=2,q=2,m=0;/wBo/wBo/wBo/wBo\x1b\\"));
    c.wait_until("and placed", |c| c.raw().contains(",c=1,r=1,C=1,q=2\x1b\\"));
}

#[test]
fn raw_pixels_reach_a_terminal_that_only_takes_files_as_a_png() {
    let sb = Sandbox::new();
    let c = sb.attach_env("main", 100, 30, &[("ASTRUM_IMAGES", "iterm")]);
    c.wait_for("ready$");
    c.send(b"clear; printf '\\033_Ga=T,f=24,s=2,v=2;/wBo/wBo/wBo/wBo\\033\\\\\\n'; echo after-$((4+4))\r");
    c.wait_for("after-8");
    let head = "\x1b]1337;File=inline=1;width=1;height=1;preserveAspectRatio=1:";
    c.wait_until("a file sent", |c| c.raw().contains(head));
    let raw = c.raw();
    let b64: String = raw.split(head).nth(1).unwrap().chars().take_while(|c| *c != '\x07').collect();
    use base64::Engine;
    let png = base64::engine::general_purpose::STANDARD.decode(b64).unwrap();
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    // Two pixels by two, and the pixels as they were sent.
    assert_eq!(&png[16..24], &[0, 0, 0, 2, 0, 0, 0, 2]);
    assert!(png.windows(7).any(|w| w == [0, 255, 0, 104, 255, 0, 104]));
}

#[test]
fn sixel_pictures_go_to_a_terminal_that_draws_sixel() {
    let sb = Sandbox::new();
    // This terminal lists sixel among what it is.
    let c = sb.attach_env("main", 100, 30, &[("TEST_TERMINAL_SHOWS", "sixel")]);
    c.wait_for("ready$");
    // A program that asks what kind of terminal this is finds sixel there too.
    c.send(b"stty -echo; printf '\\033[c'; IFS= read -r -d c -t 3 kind; stty echo; echo \"kind=$(printf %s \"$kind\" | tr -d '\\033')\"\r");
    c.wait_for("kind=[?62;4");
    // And one that asks how large a cell is, to work out how big to draw,
    // is told what this terminal said: 10 pixels by 20.
    c.send(b"stty -echo; printf '\\033[16t'; IFS= read -r -d t -t 3 cell; stty echo; echo \"cell=$(printf %s \"$cell\" | tr -d '\\033')\"\r");
    c.wait_for("cell=[6;20;10");
    // Twenty pixels square: two cells wide and one high. The program does
    // not end the line; the cursor is left below the picture all the same.
    let body = "q\"1;1;20;20#0;2;100;0;40#0!20~-!20~-!20~-!20B";
    c.send(format!("clear; printf '\\033P{body}\\033\\\\'; echo after-$((4+4))\r").as_bytes());
    c.wait_for("after-8");
    let sixel = format!("\x1bP{body}\x1b\\");
    c.wait_until("the picture drawn", |c| drawn_at(&c.raw(), &sixel) == [(1, 0)]);
    assert!(c.lines()[1].trim().is_empty() && c.lines()[2].starts_with("after-8"), "{}", c.text());

    // A terminal that takes pictures some other way cannot be given it.
    let sb = Sandbox::new();
    let c = sb.attach_env("main", 100, 30, &[("ASTRUM_IMAGES", "kitty,iterm")]);
    c.wait_for("ready$");
    let wide = "q\"1;1;600;20#0;2;100;0;40#0!600~-!600~-!600~-!600B";
    c.send(format!("clear; printf '\\033P{wide}\\033\\\\'; echo after-$((4+4))\r").as_bytes());
    c.wait_for("sixel image 600×20 · this terminal cannot show it");
    assert!(!c.raw().contains("\x1bPq"));
    c.send(b"stty -echo; printf '\\033[c'; IFS= read -r -d c -t 3 kind; stty echo; echo \"kind=$(printf %s \"$kind\" | tr -d '\\033')\"\r");
    c.wait_for("kind=[?6");
    assert!(!c.text().contains("kind=[?62;4"));
}

#[test]
fn the_agent_is_told_a_command_printed_a_picture_not_handed_its_bytes() {
    let (sb, bodies) = sandbox_with_agent_settings("autonomy = \"auto\"");
    std::fs::write(sb.root.join("home/pic.b64"), PNG_40).unwrap();
    std::fs::write(sb.root.join("home/show.sh"), format!("echo before; {SHOW_FILE}; echo after\n")).unwrap();
    let c = sb.attach_env("main", 100, 30, &[("ASTRUM_IMAGES", "iterm")]);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"TOOLCALL run_command {\"command\":\"sh show.sh\"}\r");
    c.wait_for("Verdict: the tool answered.");
    let result = tool_result_in(&bodies.lock().unwrap()[1]);
    assert!(result.contains("before") && result.contains("[PNG 40×40]") && result.contains("after"), "{result}");
    assert!(!result.contains("iVBOR") && !result.contains("1337"), "{result}");
}

#[test]
fn a_terminal_is_sent_nothing_when_nothing_it_shows_has_changed() {
    let sb = Sandbox::new();
    let c = sb.attach("main", 90, 24);
    c.wait_for("ready$");
    // A shell that does not echo what is typed: a key changes nothing.
    c.send(b"stty -echo; echo quiet-$((1+1))\r");
    c.wait_for("quiet-2");
    std::thread::sleep(Duration::from_millis(400));
    let sent = c.screen.lock().unwrap().raw.len();
    for key in b"abcdef" {
        c.send(&[*key]);
        std::thread::sleep(Duration::from_millis(60));
    }
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(c.screen.lock().unwrap().raw.len(), sent, "frames were sent for keys that changed nothing");
    // The keys did arrive, and what they lead to is drawn as ever.
    c.send(b"\r");
    c.wait_until("the shell saying it knows no such command", not_a_command);
}

#[test]
fn a_terminal_that_stops_reading_is_not_sent_a_backlog() {
    let sb = Sandbox::new();
    let c = sb.attach("main", 120, 40);
    c.wait_for("ready$");
    // The terminal's side stops taking anything (a stalled connection),
    // while a program pours out text for a while.
    let pid = c.child.process_id().unwrap() as libc::pid_t;
    // (Repainting the whole screen in colors, over and over: every frame
    // is tens of kilobytes, and one is enough to fill the connection.)
    c.send(br#"awk 'BEGIN{for(f=0;;f++){printf "\033[H";for(r=0;r<36;r++){l="";for(c=0;c<58;c++)l=l sprintf("\033[38;5;%dm%c ",(f+r+c)%200+16,65+(f+c)%26);print l}}}'"#);
    c.send(b"\r");
    std::thread::sleep(Duration::from_millis(600));
    unsafe { libc::kill(pid, libc::SIGSTOP) };
    std::thread::sleep(Duration::from_millis(300));
    let before = work(&sb, "main");
    std::thread::sleep(Duration::from_millis(2500));
    let after = work(&sb, "main");
    unsafe { libc::kill(pid, libc::SIGCONT) };
    // Everything went on being read from the program. But once the
    // connection to a terminal that was not taking anything had filled,
    // no more was drawn for it: two and a half seconds of output would
    // otherwise be some hundreds of frames, all waiting in memory.
    let grew = |key: &str| after[key].as_u64().unwrap() - before[key].as_u64().unwrap();
    assert!(grew("read") > 50_000, "the program went on being read: {after}");
    assert!(grew("frames") <= 3, "drawn for a terminal that had stopped reading: {} frames, {} bytes", grew("frames"), grew("sent"));
    // When it reads again it is brought up to date, and is as usable as before.
    c.send(b"\x03");
    c.send(b"printf '\\033[0m'; clear; echo after-$((1+1))\r");
    c.wait_for("after-2");
}

// ---- what the review before 0.4.0 found ----------------------------------------

#[test]
fn the_config_file_has_the_last_word_on_what_it_sets() {
    let sb = Sandbox::new();
    // Autopilot asked for by the config file is the file's to take away
    // again. (Autopilot chosen in a session is kept through a reload.)
    sb.write_config("[agent]\nautonomy = \"auto\"\n");
    // (Wide enough for the whole hint line after the prefix.)
    let c = sb.attach("main", 280, 24);
    c.wait_for("ready$");
    c.wait_until("autopilot in the status bar", |c| c.lines()[23].contains("autopilot"));
    sb.write_config("[agent]\nautonomy = \"ask\"\n");
    c.wait_until("asking first again", |c| c.lines()[23].contains("ask first") && !c.lines()[23].contains("autopilot"));

    // The status bar names the help key as it is set.
    sb.write_config("[keys]\nhelp = \"h\"\n");
    c.wait_until("the help key as set", |c| c.lines()[23].contains("^B h help"));
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    // And says nothing of the number and arrow keys once they are other keys.
    assert!(c.lines()[23].contains("1-9 tab"), "{}", c.text());
    c.send(b"\x1b");
    c.wait_until("the prefix let go", |c| !c.lines()[23].contains("PREFIX"));
    sb.write_config("[keys]\ntab_1 = \"alt+1\"\n");
    c.wait_until("the new file taken (the help key is as it was)", |c| c.lines()[23].contains("^B ? help"));
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    std::thread::sleep(Duration::from_millis(200));
    assert!(!c.lines()[23].contains("1-9 tab"), "{}", c.text());
    c.send(b"\x1b");
    c.wait_until("the prefix let go", |c| !c.lines()[23].contains("PREFIX"));

    // Ctrl held on from the prefix is not another key: Ctrl+B Ctrl+C is a new tab.
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"\x03");
    c.wait_until("a second tab", |c| c.lines()[0].contains(" 2 "));
}

#[test]
fn panes_that_stayed_quiet_are_saved_again_when_keeping_them_is_turned_back_on() {
    let sb = Sandbox::new();
    let c = sb.attach_env("main", 90, 24, &[("ASTRUM_SAVE_AFTER_MS", "300")]);
    c.wait_for("ready$");
    c.send(b"echo keep-me-$((9*9))\r");
    c.wait_for("keep-me-81");
    let dir = saved_session(&sb, "main");
    let kept = |dir: &PathBuf| std::fs::read_dir(dir).is_ok_and(|d| d.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "txt")).any(|e| std::fs::read_to_string(e.path()).is_ok_and(|t| t.contains("keep-me-81"))));
    c.wait_until("what the pane shows to be written out", |_| kept(&dir));
    // Only the tabs are to come back: what the pane showed is taken off the disk.
    sb.write_config("restore = \"layout\"\n");
    c.wait_until("the pane's text gone from the disk", |_| !kept(&dir));
    // And everything again. The pane has printed nothing in between.
    sb.write_config("restore = \"all\"\n");
    c.wait_until("the pane's text written out again", |_| kept(&dir));
}

#[test]
fn a_choice_made_in_one_session_is_not_undone_by_another() {
    let sb = Sandbox::new();
    let a = sb.attach("one", 100, 24);
    let b = sb.attach("two", 100, 24);
    a.wait_for("ready$");
    b.wait_for("ready$");
    // Both sessions read the same file of choices when they started. One
    // picks a theme; then the other, which knows nothing of that, changes
    // something else.
    a.send(CTRL_SPACE);
    a.wait_for("AGENT");
    a.send(b"/theme nord\r");
    let state = sb.root.join("cfg/state.toml");
    a.wait_until("the theme written down", |_| std::fs::read_to_string(&state).is_ok_and(|t| t.contains("nord")));
    b.send(CTRL_SPACE);
    b.wait_for("AGENT");
    b.send(b"/autonomy safe\r");
    b.wait_until("the other choice written down", |_| std::fs::read_to_string(&state).is_ok_and(|t| t.contains("safe")));
    let text = std::fs::read_to_string(&state).unwrap();
    assert!(text.contains("nord") && text.contains("safe") && text.contains("welcomed"), "{text}");
}

#[test]
fn the_walkthrough_put_away_with_a_click_has_been_seen_and_short_windows_reach_every_setting() {
    let sb = Sandbox::new();
    std::fs::remove_file(sb.root.join("cfg/state.toml")).unwrap();
    let c = sb.attach("main", 100, 26);
    c.wait_for("Welcome to Astrum");
    // A click outside the card puts it away, as it does any other.
    c.click(1, 24);
    c.wait_until("the walkthrough gone", |c| !c.text().contains("Welcome to Astrum"));
    let state = sb.root.join("cfg/state.toml");
    c.wait_until("that it was seen, written down", |_| std::fs::read_to_string(&state).is_ok_and(|t| t.contains("welcomed = true")));

    // In a window too short for all the settings, the wheel reaches the last of them.
    let c = sb.attach("short", 90, 18);
    c.wait_for("ready$");
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b".");
    c.wait_for("Settings");
    assert!(!c.text().contains("Forget the choices made here"), "{}", c.text());
    for _ in 0..30 {
        c.send(b"\x1b[<65;45;9M");
    }
    c.wait_for("Forget the choices made here");
}

#[test]
fn a_change_of_theme_reaches_rows_nothing_has_written_to_since() {
    let sb = Sandbox::new();
    let c = sb.attach_env("main", 90, 24, &[("COLORTERM", "truecolor")]);
    c.wait_for("ready$");
    c.send(b"echo quiet-$((1+1))\r");
    c.wait_for("quiet-2");
    // The background of an empty cell in the middle of the pane, as the terminal has it.
    let background = |c: &Client| color(c.screen.lock().unwrap().term.grid()[Line(12)][Column(40)].bg);
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"/theme nord\r");
    c.wait_until("the first theme's background", |c| background(c) != u32::MAX);
    let nord = background(&c);
    // Drawn a few times as it is, then another theme: the pane's rows have
    // not been written to, and must change all the same.
    c.send(b"/theme dracula\r");
    c.wait_until("the second theme's background on a row nothing wrote to", |c| background(c) != nord && background(c) != u32::MAX);
}

#[test]
fn a_picture_as_wide_as_the_pane_is_not_written_into_by_what_follows() {
    let sb = sandbox_with_a_picture();
    let c = sb.attach_env("main", 60, 30, &[("ASTRUM_IMAGES", "iterm")]);
    c.wait_for("ready$");
    // Forty pixels square asked to fill the width: sixty cells by... as
    // many rows as fit; whatever it comes to, it reaches the last column.
    c.send(format!("clear; ARGS=';width=60;height=4'; printf '\\033]1337;File=inline=1%s:%s\\a' \"$ARGS\" \"$(cat pic.b64)\"; printf 'X-after\\n'\r").as_bytes());
    c.wait_for("X-after");
    let head = "\x1b]1337;File=inline=1;width=60;height=4;";
    c.wait_until("the picture drawn whole", |c| c.raw().contains(head));
    // The text went to the line below it, not onto its last cell.
    assert!(c.lines()[5].starts_with("X-after") && !c.text().contains('░'), "{}", c.text());
}

// ---- a shell inside the pane's own ---------------------------------------------

/// A plain shell started inside the pane's own, with a prompt of its own:
/// what the other end of `ssh` looks like to Astrum, with no server needed.
const INNER_BASH: &str = "PS1='inner$ ' bash --norc --noprofile";
// (These tests use a wide terminal: the status bar names the machine the
// shell is on, and on a test runner that name can be fifty characters.)

#[test]
fn the_agent_is_taken_into_a_shell_the_pane_has_reached() {
    let (sb, bodies) = sandbox_with_agent_settings("autonomy = \"auto\"");
    let c = sb.attach("main", 200, 30);
    c.wait_for("ready$");
    // At the pane's own prompt there is nowhere to take it.
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"i");
    c.wait_for("already works in the shell at this prompt");

    c.send(format!("{INNER_BASH}\r").as_bytes());
    c.wait_until("the shell inside", |c| c.lines().iter().any(|l| l.starts_with("inner$")));
    // The status bar offers to take the agent in; a click does it.
    c.wait_for("take the agent in");
    let (col, row) = c.position_of("take the agent in").unwrap();
    c.click(col + 3, row);
    c.wait_for("The agent now works in this shell");
    // What was typed to do it is gone from the screen, and the status bar
    // says whose shell this is.
    c.wait_until("the typing tidied away", |c| !c.text().contains("printf") && !c.text().contains("stty"));
    assert!(c.lines()[29].contains("⇢ "), "{}", c.text());
    // The shell's prompt is back, once, where the typing began; and there
    // is nothing more to offer.
    c.wait_until("one prompt of the shell inside", |c| c.lines().iter().filter(|l| l.starts_with("inner$")).count() == 1);
    assert!(!c.lines()[29].contains("take the agent in"), "{}", c.text());

    // The agent's command runs there, and it is told how it went.
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"TOOLCALL run_command {\"command\":\"echo from-inside-$((2+3)); cd /tmp; false\"}\r");
    c.wait_for("Verdict: the tool answered.");
    {
        let sent = bodies.lock().unwrap();
        let result = tool_result_in(&sent[1]);
        assert!(result.contains("from-inside-5") && result.contains("exit code: 1"), "{result}");
        // It was told where it is, and was not offered the tools that
        // work on this machine's files.
        assert!(sent[0].contains("You are working on another machine") && sent[0].contains("machine: "), "{}", sent[0]);
        assert!(sent[0].contains("\"name\":\"run_command\"") && !sent[0].contains("\"name\":\"read_file\"") && !sent[0].contains("\"name\":\"edit_file\""), "{}", sent[0]);
    }
    assert!(c.lines().iter().any(|l| l.starts_with("inner$ echo from-inside-")), "it ran in the shell inside: {}", c.text());
    // The directory in the status bar is that shell's.
    c.wait_until("the inner shell's directory", |c| c.lines()[29].contains("/tmp"));
    // A model that asks for a file tool all the same is told why not.
    c.send(b"/clear\r");
    c.wait_until("an empty panel", |c| !c.text().contains("Verdict"));
    c.send(b"TOOLCALL read_file {\"path\":\"/etc/hosts\"}\r");
    c.wait_for("Verdict: the tool answered.");
    assert!(tool_result_in(&bodies.lock().unwrap()[3]).contains("works on the user's own machine"));

    // Leaving that shell, the agent is back in the pane's own.
    c.send(CTRL_SPACE);
    c.send(b"exit\r");
    // (The panel is beside the shell at this width: the shell's part of a row is what is left of the line between them.)
    c.wait_until("the pane's own prompt", |c| c.lines().iter().rev().find(|l| l.contains("ready$")).is_some_and(|l| l.split('│').next().unwrap_or_default().trim_end().ends_with("ready$")));
    c.wait_until("the status bar back to this machine", |c| !c.lines()[29].contains("⇢ "));
    c.send(CTRL_SPACE);
    c.send(b"/clear\r");
    c.send(b"go\r");
    c.wait_until("the next request", |_| bodies.lock().unwrap().len() >= 5);
    let sent = bodies.lock().unwrap();
    assert!(!sent[4].contains("You are working on another machine") && sent[4].contains("\"name\":\"read_file\""), "{}", sent[4]);
}

#[test]
fn shells_within_shells_and_what_cannot_be_entered() {
    let sb = Sandbox::new();
    let c = sb.attach_env("main", 200, 30, &[("ASTRUM_CARRY_WAIT_MS", "1500")]);
    c.wait_for("ready$");
    let take_in = |c: &Client| {
        c.send(CTRL_B);
        c.wait_for("PREFIX");
        c.send(b"i");
    };
    let named = |c: &Client, prompt: &str| c.lines().iter().rev().find(|l| !l.trim().is_empty() && !l.contains("SHELL")).is_some_and(|l| l.starts_with(prompt));

    // One shell in, then another inside that.
    c.send(format!("{INNER_BASH}\r").as_bytes());
    c.wait_until("the first shell inside", |c| named(c, "inner$"));
    take_in(&c);
    c.wait_for("The agent now works in this shell");
    c.send(b"PS1='deeper$ ' bash --norc --noprofile\r");
    c.wait_until("the second", |c| named(c, "deeper$"));
    // (Offered again: the first one's marks say a shell was started in it.)
    c.wait_for("take the agent in");
    c.wait_until("the first message gone", |c| !c.text().contains("The agent now works"));
    take_in(&c);
    c.wait_for("The agent now works in this shell");
    c.send(b"cd /usr; echo deep-$((4+4))\r");
    c.wait_for("deep-8");
    c.wait_until("the innermost shell's directory", |c| c.lines()[29].contains("⇢ ") && c.lines()[29].contains("/usr"));
    // Out of the second: the first is followed again, with its own directory.
    c.send(b"exit\r");
    c.wait_until("back in the first", |c| named(c, "inner$"));
    c.wait_until("its directory", |c| c.lines()[29].contains("⇢ ") && !c.lines()[29].contains("/usr"));
    c.send(b"echo first-$((5+5))\r");
    c.wait_for("first-10");
    c.send(b"exit\r");
    c.wait_until("the pane's own shell", |c| named(c, "ready$") && !c.lines()[29].contains("⇢ "));

    // A shell that is none of the three says so, and is not entered.
    c.send(b"clear; dash\r");
    std::thread::sleep(Duration::from_millis(500));
    take_in(&c);
    c.wait_for("not bash, zsh or fish");
    c.send(b"exit\r");
    c.wait_until("the pane's own shell again", |c| named(c, "ready$"));
    // Something that is not a shell at all never answers, and that is said too.
    c.wait_until("the message gone", |c| !c.text().contains("not bash, zsh"));
    c.send(b"clear; cat\r");
    std::thread::sleep(Duration::from_millis(400));
    take_in(&c);
    c.wait_for("Nothing there answered");
    c.send(b"\x03");
    c.wait_until("the prompt after cat", |c| named(c, "ready$"));
}

#[test]
fn the_agent_is_taken_into_zsh_and_fish_where_they_are_installed() {
    // (bash is everywhere and has the tests above. These two are tried on
    // whatever machine has them.)
    let installed = |shell: &str| ["/bin", "/usr/bin", "/usr/local/bin", "/opt/homebrew/bin"].iter().any(|dir| std::path::Path::new(dir).join(shell).exists());
    for (shell, start, arithmetic, status) in [("zsh", "zsh -f", "$((6*7))", "$?"), ("fish", "fish --no-config", "(math 6 x 7)", "$status")] {
        if !installed(shell) {
            eprintln!("{shell} is not installed here: not tried");
            continue;
        }
        let sb = Sandbox::new();
        let c = sb.attach("main", 200, 30);
        c.wait_for("ready$");
        c.send(format!("{start}\r").as_bytes());
        c.wait_for("take the agent in");
        std::thread::sleep(Duration::from_millis(700));
        c.send(CTRL_B);
        c.wait_for("PREFIX");
        c.send(b"i");
        c.wait_for("The agent now works in this shell");
        c.wait_until("the typing tidied away", |c| !c.text().contains("printf") && !c.text().contains("stty"));
        // Its directory is followed, and a command's result is the shell's own.
        c.send(format!("cd /usr; echo in-{shell}-{arithmetic}; false\r").as_bytes());
        c.wait_for(&format!("in-{shell}-42"));
        c.wait_until("that shell's directory", |c| c.lines()[29].contains("⇢ ") && c.lines()[29].contains("/usr"));
        c.wait_until("the failure offered for explaining", |c| c.lines()[29].contains("exit 1"));
        c.send(format!("echo was-{status}\r").as_bytes());
        c.wait_for("was-1");
        c.send(b"exit\r");
        c.wait_until("the pane's own shell", |c| !c.lines()[29].contains("⇢ ") && c.lines().iter().rev().find(|l| !l.trim().is_empty() && !l.contains("SHELL")).is_some_and(|l| l.starts_with("ready$")));
    }
}

#[test]
fn a_command_for_a_shell_the_agent_was_not_taken_into_says_where_it_ran() {
    let (sb, bodies) = sandbox_with_agent_settings("autonomy = \"auto\"");
    let c = sb.attach("main", 200, 30);
    c.wait_for("ready$");
    c.send(format!("{INNER_BASH}\r").as_bytes());
    c.wait_until("the shell inside", |c| c.lines().iter().any(|l| l.starts_with("inner$")));
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"TOOLCALL run_command {\"command\":\"echo where-$((1+1))\"}\r");
    c.wait_for("Verdict: the tool answered.");
    let result = tool_result_in(&bodies.lock().unwrap()[1]);
    assert!(result.contains("where-2") && result.contains("did NOT run there") && result.contains("take the agent in"), "{result}");
    // And nothing was typed into the shell inside.
    assert!(!c.text().contains("inner$ echo where"), "{}", c.text());
}

// ---- measuring ------------------------------------------------------------------
//
// Not tests of behavior: how much work drawing takes, and how long a key
// takes to show. Left out of an ordinary run; asked for with
//   cargo test --release --test e2e -- --ignored --nocapture --test-threads=1 measure_

/// What the session says it has spent so far (see `proto::Work`).
fn work(sb: &Sandbox, session: &str) -> serde_json::Value {
    let said = sb.run(&["-s", session, "debug-work"]);
    serde_json::from_str(said.trim()).unwrap_or_else(|_| panic!("debug-work said: {said}"))
}

/// One line of the report: what was done between two readings of `work`.
/// Returns what a frame cost, in microseconds.
fn report(name: &str, wall: Duration, before: &serde_json::Value, after: &serde_json::Value, extra: &str) -> f64 {
    let d = |key: &str| after[key].as_u64().unwrap_or(0).saturating_sub(before[key].as_u64().unwrap_or(0));
    let frames = d("frames").max(1);
    let read_mb = d("read") as f64 / 1e6;
    println!(
        "MEASURE {name:<22} wall {:>7.1} ms | {:>5} frames | draw {:>6.0} us/frame | send {:>6.0} us/frame | out {:>7.1} KB/frame | in {:>6.2} MB at {:>6.0} us/MB {extra}",
        wall.as_secs_f64() * 1000.0,
        d("frames"),
        d("draw_us") as f64 / frames as f64,
        d("send_us") as f64 / frames as f64,
        d("sent") as f64 / frames as f64 / 1000.0,
        read_mb,
        if read_mb > 0.0 { d("read_us") as f64 / read_mb } else { 0.0 },
    );
    (d("draw_us") + d("send_us")) as f64 / frames as f64
}

/// Fill the screen with text in many colors, as a listing or an editor would.
const FILL: &str = r#"awk 'BEGIN{for(r=0;r<200;r++){l="";for(c=0;c<36;c++)l=l sprintf("\033[38;5;%dm%s ",(r*7+c*3)%200+16,substr("lorem ipsum dolor sit amet",1+(r+c)%20,5));print l "\033[0m"}}'"#;

/// Type characters one at a time, each after the last has shown, and say
/// how long they took to show: the middle one, the slow ones, the slowest.
/// The characters are ones found neither in what the panes are showing nor
/// in the sequences a frame is made of, so that seeing one arrive is
/// seeing that key's echo and nothing else.
fn typing(c: &Client, keys: usize) -> (String, f64) {
    const KEYS: &[u8] = b"%+=@&*";
    let mut took = Vec::with_capacity(keys);
    for n in 0..keys {
        if n % 60 == 59 {
            c.send(b"\x15");
            std::thread::sleep(Duration::from_millis(30));
        }
        let key = KEYS[n % KEYS.len()];
        let seen = c.screen.lock().unwrap().raw.len();
        let began = Instant::now();
        c.send(&[key]);
        while !c.screen.lock().unwrap().raw[seen..].contains(&key) {
            assert!(began.elapsed() < Duration::from_secs(5), "a key never showed");
            std::thread::sleep(Duration::from_micros(50));
        }
        took.push(began.elapsed());
        // Let the frame finish arriving before the next key.
        std::thread::sleep(Duration::from_millis(4));
    }
    took.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    (format!("| key to screen: median {:.2} ms, 95th {:.2} ms, slowest {:.2} ms", ms(took[keys / 2]), ms(took[keys * 95 / 100]), ms(took[keys - 1])), ms(took[keys / 2]))
}

#[test]
#[ignore = "a measurement, not a test"]
fn measure_drawing_and_latency() {
    let sb = Sandbox::new();
    let c = sb.attach("main", 220, 60);
    c.wait_for("ready$");

    // Output pouring past: two megabytes of numbers.
    let (before, began) = (work(&sb, "main"), Instant::now());
    c.send(b"seq 1 300000; echo flood-$((1+1))\r");
    c.wait_for("flood-2");
    report("output pouring past", began.elapsed(), &before, &work(&sb, "main"), "");

    // A program repainting the whole screen in colors, 200 times.
    let (before, began) = (work(&sb, "main"), Instant::now());
    c.send(br#"clear; awk 'BEGIN{for(f=0;f<200;f++){printf "\033[H";for(r=0;r<56;r++){l="";for(c=0;c<108;c++)l=l sprintf("\033[38;5;%dm%c ",(f+r+c)%200+16,65+(f+c)%26);print l}}}'; printf '\033[0m'; clear; echo repaint-$((1+1))"#);
    c.send(b"\r");
    c.wait_for("repaint-2");
    report("whole screen repainted", began.elapsed(), &before, &work(&sb, "main"), "");

    // Typing at a prompt under a screen full of colored text: one
    // character changes, and the rest of the screen does not.
    c.send(format!("clear; {FILL}\r").as_bytes());
    c.wait_until("the screen filled", |c| c.lines()[30].contains("lorem") || c.lines()[30].contains("ipsum") || c.lines()[30].contains("dolor"));
    c.wait_until("the prompt", |c| c.lines()[58].starts_with("ready$"));
    std::thread::sleep(Duration::from_millis(300));
    let (before, began) = (work(&sb, "main"), Instant::now());
    let (keys, idle) = typing(&c, 300);
    let frame = report("typing, one pane", began.elapsed(), &before, &work(&sb, "main"), &keys);
    c.send(b"\x15");

    // The same with the window in four panes, each full.
    for split in [b"|", b"-", b"|"] {
        c.send(CTRL_B);
        c.send(split);
        std::thread::sleep(Duration::from_millis(500));
        c.send(format!("clear; {FILL}\r").as_bytes());
        std::thread::sleep(Duration::from_millis(900));
    }
    let (before, began) = (work(&sb, "main"), Instant::now());
    let (keys, _) = typing(&c, 300);
    report("typing, four panes", began.elapsed(), &before, &work(&sb, "main"), &keys);
    c.send(b"\x15");

    // And while another pane pours out text: this one is set going, and
    // the typing is done in the first pane, at the left.
    c.send(b"yes 'the quick brown fox jumps over the lazy dog'\r");
    std::thread::sleep(Duration::from_millis(500));
    c.click(5, 5);
    std::thread::sleep(Duration::from_millis(1000));
    let (before, began) = (work(&sb, "main"), Instant::now());
    let (keys, busy) = typing(&c, 300);
    report("typing beside a flood", began.elapsed(), &before, &work(&sb, "main"), &keys);

    // With ASTRUM_MEASURE_LIMITS set (as in CI), the run fails if any of
    // these is far out: several times what they are on a machine with
    // other things to do, which is what a mistake that brings back a
    // frame's wait, or a queue's, looks like. Not a fine comparison.
    if std::env::var_os("ASTRUM_MEASURE_LIMITS").is_some() {
        for (what, value, limit) in [("a key at an idle prompt, ms", idle, 40.0), ("a key beside a flood, ms", busy, 80.0), ("a frame while typing, us", frame, 6000.0)] {
            assert!(value <= limit, "{what}: {value:.2}, over the limit of {limit}");
        }
        println!("MEASURE within the limits");
    }
}

// ---- conformance ------------------------------------------------------------------
//
// What a program writes goes through a great deal before it is on the
// user's screen: the emulator, the frame Astrum draws from it, the changes
// worked out against the last frame, and the user's own terminal. These
// tests feed the same bytes to a pane and straight to an emulator of the
// same kind, and compare, cell by cell, what the "terminal" Astrum is
// drawing on ends up showing with what the program meant.

use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::Cell;
use alacritty_terminal::vte::ansi::{Color as TermColor, NamedColor};

/// A color as far as a comparison goes: the default, one of the 256, or an exact one.
fn color(c: TermColor) -> u32 {
    match c {
        TermColor::Spec(rgb) => 0x0100_0000 | (rgb.r as u32) << 16 | (rgb.g as u32) << 8 | rgb.b as u32,
        TermColor::Indexed(i) => i as u32,
        TermColor::Named(n) => match n {
            NamedColor::Black | NamedColor::DimBlack => 0,
            NamedColor::Red | NamedColor::DimRed => 1,
            NamedColor::Green | NamedColor::DimGreen => 2,
            NamedColor::Yellow | NamedColor::DimYellow => 3,
            NamedColor::Blue | NamedColor::DimBlue => 4,
            NamedColor::Magenta | NamedColor::DimMagenta => 5,
            NamedColor::Cyan | NamedColor::DimCyan => 6,
            NamedColor::White | NamedColor::DimWhite => 7,
            NamedColor::BrightBlack => 8,
            NamedColor::BrightRed => 9,
            NamedColor::BrightGreen => 10,
            NamedColor::BrightYellow => 11,
            NamedColor::BrightBlue => 12,
            NamedColor::BrightMagenta => 13,
            NamedColor::BrightCyan => 14,
            NamedColor::BrightWhite => 15,
            _ => u32::MAX,
        },
    }
}

/// What can be seen of one cell: its character (with any marks combined
/// onto it), its colors, and how it is styled.
fn look(cell: &Cell) -> (String, u32, u32, String) {
    let mut text = String::new();
    text.push(if matches!(cell.c, '\0' | '\t') { ' ' } else { cell.c });
    text.extend(cell.zerowidth().into_iter().flatten());
    let flags = cell.flags;
    let mut style = String::new();
    for (flag, letter) in [
        (Flags::BOLD, 'b'),
        (Flags::DIM, 'd'),
        (Flags::ITALIC, 'i'),
        (Flags::ALL_UNDERLINES, 'u'),
        (Flags::INVERSE, 'r'),
        (Flags::HIDDEN, 'h'),
        (Flags::STRIKEOUT, 's'),
        (Flags::WIDE_CHAR, 'W'),
        (Flags::WIDE_CHAR_SPACER, 'w'),
    ] {
        if flags.intersects(flag) {
            style.push(letter);
        }
    }
    // Of an empty cell, only some of this can be seen: not whether it is
    // bold, slanted, faint or hidden, and not its text color unless a
    // line is drawn through or under it, or its colors are swapped.
    if text == " " {
        style.retain(|letter| matches!(letter, 'u' | 'r' | 's' | 'W' | 'w'));
    }
    let fg = if text == " " && !flags.intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT | Flags::INVERSE) { u32::MAX } else { color(cell.fg) };
    (text, fg, color(cell.bg), style)
}

/// The cells of `rows` rows from row `top` of an emulator's screen, and
/// where its cursor is in them if it is showing.
type Seen = (Vec<Vec<(String, u32, u32, String)>>, Option<(usize, usize)>);

fn seen(term: &Term<VoidListener>, top: usize, rows: usize, cols: usize) -> Seen {
    let grid = term.grid();
    let mut cells: Vec<Vec<(String, u32, u32, String)>> = (0..rows).map(|row| (0..cols).map(|col| look(&grid[Line((top + row) as i32)][Column(col)])).collect()).collect();
    // A double-width character and the spacer after it can be parted in
    // the emulator's grid (by an insert or a delete, or at the last
    // column). There is no drawing half of one: each half without the
    // other is shown as a blank that keeps its colors.
    for row in &mut cells {
        for col in 0..cols {
            let wide = row[col].3.contains('W');
            let spacer = row[col].3.contains('w');
            let lone = (wide && !row.get(col + 1).is_some_and(|next| next.3.contains('w'))) || (spacer && !(col > 0 && row[col - 1].3.contains('W')));
            if lone {
                let cell = &mut row[col];
                cell.0 = " ".into();
                cell.3.retain(|letter| matches!(letter, 'u' | 'r' | 's'));
                if cell.3.is_empty() {
                    cell.1 = u32::MAX;
                }
            }
        }
    }
    // Where the emulator would draw its cursor: on the first half of a
    // double-width character, if it is on the second.
    let at = term.renderable_content().cursor.point;
    let shown = term.mode().contains(TermMode::SHOW_CURSOR) && at.line.0 >= top as i32 && (at.line.0 as usize) < top + rows;
    (cells, shown.then(|| (at.line.0 as usize - top, at.column.0)))
}

/// A pane being fed bytes, and an emulator fed the same.
struct Player {
    c: Client,
    /// The writing end of the pipe the pane reads. Kept open throughout:
    /// what is in a pipe that nobody has open is thrown away.
    feed: std::fs::File,
    reference: Term<VoidListener>,
    parser: Processor,
    cols: usize,
    rows: usize,
}

impl Player {
    /// A terminal of `cols` by `rows` with one pane, in which a loop copies
    /// whatever is written to a named pipe is copied straight to the screen.
    fn new(sb: &Sandbox, cols: u16, rows: u16) -> Player {
        let feed = sb.root.join("home/feed");
        let path = std::ffi::CString::new(feed.to_string_lossy().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        let c = sb.attach_env("main", cols, rows, &[("COLORTERM", "truecolor")]);
        c.wait_for("ready$");
        // Nothing typed is echoed, and nothing written is touched on its
        // way (no carriage return added to a line feed). Then a full reset,
        // so that the pane starts where a new emulator does.
        c.send(b"stty -echo -opost; printf '\\033c'; cat feed\r");
        let feed = std::fs::OpenOptions::new().write(true).open(&feed).unwrap();
        let (cols, rows) = (cols as usize, rows as usize - 2);
        let mut player = Player { c, feed, reference: Term::new(TermConfig::default(), &Dims(cols, rows), VoidListener), parser: Processor::new(), cols, rows };
        player.parser.advance(&mut player.reference, b"\x1bc");
        // (One thing a reset leaves as it was: which character was written
        // last, for "repeat the last character". A space, on both sides.)
        player.play(b" \r");
        player.check("a pane that has just been reset");
        player
    }

    /// Write bytes to the pane as a program would, and to the reference.
    fn play(&mut self, bytes: &[u8]) {
        self.feed.write_all(bytes).unwrap();
        self.parser.advance(&mut self.reference, bytes);
    }

    /// Wait for the terminal to show what the reference holds. The pane is
    /// below the tab bar, which is the terminal's first row.
    #[track_caller]
    fn check(&self, what: &str) {
        let want = seen(&self.reference, 0, self.rows, self.cols);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let got = {
                let screen = self.c.screen.lock().unwrap();
                let (cells, cursor) = seen(&screen.term, 1, self.rows, self.cols);
                // (The cursor is drawn by the terminal itself, where Astrum puts it.)
                let at = screen.term.grid().cursor.point;
                let shown = screen.term.mode().contains(TermMode::SHOW_CURSOR);
                let _ = cursor;
                (cells, shown.then(|| (at.line.0 as usize).checked_sub(1).map(|row| (row, at.column.0))).flatten())
            };
            if got == want {
                return;
            }
            if Instant::now() >= deadline {
                for (row, (a, b)) in got.0.iter().zip(&want.0).enumerate() {
                    if let Some(col) = (0..self.cols).find(|col| a[*col] != b[*col]) {
                        let text = |cells: &Vec<(String, u32, u32, String)>| cells.iter().map(|c| c.0.as_str()).collect::<String>();
                        let all = |rows: &Vec<Vec<(String, u32, u32, String)>>| rows.iter().map(|r| format!("  |{}|", text(r))).collect::<Vec<_>>().join("\n");
                        panic!("{what}: row {row}, column {col}: the terminal shows {:?} where the program meant {:?}\nshown:\n{}\nmeant:\n{}", a[col], b[col], all(&got.0), all(&want.0));
                    }
                }
                panic!("{what}: the cursor is at {:?} where the program left it at {:?}", got.1, want.1);
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    /// Play, check, and also hold the emulator itself to what the screen
    /// should say: `lines` are its first rows, without the blanks at their ends.
    #[track_caller]
    fn expect(&mut self, what: &str, bytes: &[u8], lines: &[&str]) {
        self.play(bytes);
        self.check(what);
        let grid = self.reference.grid();
        for (row, line) in lines.iter().enumerate() {
            let text: String = (0..self.cols).map(|col| &grid[Line(row as i32)][Column(col)]).filter(|c| !c.flags.contains(Flags::WIDE_CHAR_SPACER)).map(|c| if matches!(c.c, '\0' | '\t') { ' ' } else { c.c }).collect();
            assert_eq!(text.trim_end(), *line, "{what}: row {row} of the screen");
        }
    }
}

#[test]
fn what_a_program_writes_is_what_the_terminal_shows() {
    let sb = Sandbox::new();
    let mut p = Player::new(&sb, 60, 14);
    let home = b"\x1b[2J\x1b[H";

    // Text, and where lines end and begin.
    p.expect("plain text", b"hello\r\nworld", &["hello", "world"]);
    p.expect("a line feed alone keeps the column", b"\x1b[2J\x1b[Hab\ncd\rX", &["ab", "X cd"]);
    p.expect("backspace and overwrite", b"\x1b[2J\x1b[Habc\x08\x08XY\x08Z", &["aXZ"]);
    p.expect("a line longer than the screen wraps", &[home.as_slice(), "0123456789".repeat(7).as_bytes()].concat(), &["0123456789".repeat(6).as_str(), "0123456789"]);
    p.expect("with wrapping off it stays on the line", &[home.as_slice(), b"\x1b[?7l", "0123456789".repeat(7).as_bytes(), b"\x1b[?7h"].concat(), &["0123456789".repeat(6).as_str()]);
    p.expect("tabs, and tab stops of the program's own", b"\x1b[2J\x1b[Ha\tb\tc\x1b[2;1H\x1b[3g\x1b[5G\x1bH\x1b[1Gx\ty\x1b[2;20Hz", &["a       b       c", "x   y              z"]);
    p.play(b"\x1bc");

    // Moving about.
    p.expect("to a row and column", b"\x1b[2J\x1b[3;5Hx\x1b[1;1Hy\x1b[2;60Hz", &["y", "                                                           z", "    x"]);
    p.expect("by steps", b"\x1b[2J\x1b[5;10H\x1b[2Aa\x1b[3Bb\x1b[5Cc\x1b[9Dd\x1b[2Ee\x1b[3Ff\x1b[20Gg\x1b[2dh", &["", "                    h", "         a", "", "f                  g", "        d b     c", "", "e"]);
    p.expect("saved and brought back", b"\x1b[2J\x1b[4;4H\x1b7\x1b[1;1Hone\x1b8two\x1b[s\x1b[9;9H\x1b[uthree", &["one", "", "", "   twothree"]);
    p.expect("past the edges it stops", b"\x1b[2J\x1b[99;99Ha\x1b[99A\x1b[99Db\x1b[99Cc", &["b                                                          c", "", "", "", "", "", "", "", "", "", "", "                                                           a"]);

    // Erasing, inserting and deleting.
    let grid = "\x1b[2J\x1b[H".to_string() + &(0..6).map(|n| format!("line{n}-abcdefghij\r\n")).collect::<String>();
    p.expect("to the end of the line and of the screen", format!("{grid}\x1b[2;6H\x1b[K\x1b[4;6H\x1b[J").as_bytes(), &["line0-abcdefghij", "line1", "line2-abcdefghij", "line3"]);
    p.expect("from the start of the line and of the screen", format!("{grid}\x1b[5;6H\x1b[1K\x1b[3;6H\x1b[1J").as_bytes(), &["", "", "      abcdefghij", "line3-abcdefghij", "      abcdefghij", "line5-abcdefghij"]);
    p.expect("a whole line, and characters in it", format!("{grid}\x1b[1;1H\x1b[2K\x1b[2;3H\x1b[4X\x1b[3;3H\x1b[4P\x1b[4;3H\x1b[4@").as_bytes(), &["", "li    abcdefghij", "liabcdefghij", "li    ne3-abcdefghij"]);
    p.expect("lines put in and taken out", format!("{grid}\x1b[2;1H\x1b[2L\x1b[5;1H\x1b[1M").as_bytes(), &["line0-abcdefghij", "", "", "line1-abcdefghij", "line3-abcdefghij", "line4-abcdefghij", "line5-abcdefghij"]);
    p.expect("what is erased takes the background in force", b"\x1b[2J\x1b[H\x1b[44mblue\x1b[K\x1b[2;1H\x1b[41m\x1b[2K\x1b[0m\x1b[3;1Hplain", &["blue", "", "plain"]);
    p.expect("insert mode pushes what follows along", b"\x1b[2J\x1b[Habcdef\x1b[1;3H\x1b[4hXY\x1b[4lZ", &["abXYZdef"]);
    p.expect("the last character repeated", b"\x1b[2J\x1b[Hab\x1b[5bc", &["abbbbbbc"]);

    // Scrolling.
    let numbered = (1..=20).map(|n| format!("row {n}\r\n")).collect::<String>();
    p.expect("off the bottom", format!("\x1b[2J\x1b[H{numbered}end").as_bytes(), &["row 10", "row 11", "row 12", "row 13", "row 14", "row 15", "row 16", "row 17", "row 18", "row 19", "row 20", "end"]);
    p.expect("up and down by command", b"\x1b[2S\x1b[1T", &["", "row 12", "row 13"]);
    p.expect("back up off the top", b"\x1b[1;1H\x1bMtop", &["top", "", "row 12"]);
    p.expect("inside a region only", format!("{grid}\x1b[2;4r\x1b[4;1H\n\nin\x1b[r\x1b[10;1Hout").as_bytes(), &["line0-abcdefghij", "line3-abcdefghij", "", "in", "line4-abcdefghij", "line5-abcdefghij", "", "", "", "out"]);
    p.expect("rows counted from the region's top", format!("{grid}\x1b[3;5r\x1b[?6h\x1b[1;1HA\x1b[9;1HB\x1b[?6l\x1b[r\x1b[1;1HC").as_bytes(), &["Cine0-abcdefghij", "line1-abcdefghij", "Aine2-abcdefghij", "line3-abcdefghij", "Bine4-abcdefghij"]);

    // How text looks.
    p.play(b"\x1b[2J\x1b[H\x1b[1mbold\x1b[0m \x1b[2mdim\x1b[0m \x1b[3mitalic\x1b[0m \x1b[4munder\x1b[0m \x1b[7mreverse\x1b[0m \x1b[8mhidden\x1b[0m \x1b[9mstruck\x1b[0m\r\n");
    p.play(b"\x1b[1;3;4;9mall at once\x1b[22mno longer bold\x1b[23;24mnor slanted or underlined\x1b[29m\x1b[0m\r\n");
    p.check("each style, and styles taken away one at a time");
    for base in [30, 40, 90, 100] {
        let line: String = (0..8).map(|n| format!("\x1b[{}m {n} ", base + n)).collect();
        p.play(format!("{line}\x1b[0m\r\n").as_bytes());
    }
    p.play(b"\x1b[38;5;208;48;5;17m 256 \x1b[38;2;255;0;104;48;2;4;1;2m exact \x1b[39mdefault text\x1b[49m default both\x1b[0m\r\n");
    p.play(b"\x1b[4;31mred under\x1b[0;7;32mgreen reversed\x1b[27mnot\x1b[0m \x1b[41m   \x1b[0m|\r\n");
    p.check("the sixteen colors, the 256, exact ones, and going back to the default");
    p.play(b"\x1b[2J\x1b[H\x1b(0lqqk\r\nx  x\r\nmqqj\x1b(B box");
    p.expect("line-drawing characters", b"", &["┌──┐", "│  │", "└──┘ box"]);

    // Characters that are not one cell wide.
    p.expect("wide characters", "\x1b[2J\x1b[H日本語 text ✓ 🙂|\r\n한글|".as_bytes(), &["日本語 text ✓ 🙂|", "한글|"]);
    p.expect("a wide character that does not fit goes to the next line", format!("\x1b[2J\x1b[H{}語|", "x".repeat(59)).as_bytes(), &["x".repeat(59).as_str(), "語|"]);
    p.expect("half of a wide character written over", "\x1b[2J\x1b[H日本語\x1b[1;2Ha\x1b[1;5Hb".as_bytes(), &[" a本b"]);
    p.expect("marks combined onto a letter", "\x1b[2J\x1b[He\u{301}a\u{308}n\u{303}|".as_bytes(), &["e\u{301}a\u{308}n\u{303}|".chars().filter(|c| !('\u{300}'..'\u{370}').contains(c)).collect::<String>().as_str()]);

    // The other screen, the cursor, and starting over.
    p.expect("a full-screen program's own screen", b"\x1b[2J\x1b[Hbefore\x1b[?1049h\x1b[2J\x1b[Hinside", &["inside"]);
    p.expect("and the first one back as it was", b"\x1b[?1049l", &["before"]);
    p.play(b"\x1b[?25l");
    p.check("the cursor hidden");
    p.play(b" x\x1b[?25h");
    p.check("and showing again, where it now is");
    p.expect("a full reset", b"\x1b[44;1m\x1b[3;7r\x1b[?6h\x1b[4hjunk\x1bcclean", &["clean"]);
}

#[test]
fn where_the_emulator_is_known_to_differ_from_a_real_terminal() {
    // Kept here so that the day the library is put right, this says so and
    // the case can move to the table above.
    let sb = Sandbox::new();
    let mut p = Player::new(&sb, 40, 10);
    // "Erase from the start of the screen to the cursor", with the cursor
    // on the second row, should clear the first row too. The library
    // clears the rows above only from the third row down.
    p.expect("erase above, from the second row", b"\x1b[2J\x1b[Hfirst\r\nsecond\r\nthird\x1b[2;3H\x1b[1J", &["first", "   ond", "third"]);
    p.expect("from the third row it is right", b"\x1b[2J\x1b[Hfirst\r\nsecond\r\nthird\x1b[3;3H\x1b[1J", &["", "", "   rd"]);
}

/// A small generator of numbers that gives the same ones every time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }
}

/// One thing a program might write, chosen by the dice.
fn something(dice: &mut Dice, cols: u64, rows: u64) -> String {
    let n = |dice: &mut Dice, most: u64| dice.roll(most) + 1;
    match dice.roll(40) {
        0..=11 => {
            const WORDS: [&str; 12] = ["alpha", "beta ", "gamma", "δέλτα", "日本", "🙂", "x", "  ", "e\u{301}", "wörld", "0123456789", "한"];
            (0..n(dice, 6)).map(|_| WORDS[dice.roll(12) as usize]).collect()
        }
        12 | 13 => "\r\n".into(),
        14 => "\n".into(),
        15 => "\r".into(),
        16 => "\t".into(),
        17 => "\x08".into(),
        18..=21 => format!("\x1b[{};{}H", n(dice, rows), n(dice, cols)),
        22 => format!("\x1b[{}{}", n(dice, 5), ["A", "B", "C", "D", "E", "F"][dice.roll(6) as usize]),
        23 => format!("\x1b[{}G", n(dice, cols)),
        24..=27 => {
            let codes = ["0", "1", "2", "3", "4", "7", "9", "22", "23", "24", "27", "29", "39", "49"];
            let color = match dice.roll(5) {
                0 => format!("{}", 30 + dice.roll(8)),
                1 => format!("{}", 40 + dice.roll(8)),
                2 => format!("{}", 90 + dice.roll(8)),
                3 => format!("38;5;{}", dice.roll(256)),
                _ => format!("48;2;{};{};{}", dice.roll(256), dice.roll(256), dice.roll(256)),
            };
            format!("\x1b[{};{color}m", codes[dice.roll(14) as usize])
        }
        28 => format!("\x1b[{}J", dice.roll(3)),
        29 => format!("\x1b[{}K", dice.roll(3)),
        30 => format!("\x1b[{}{}", n(dice, 4), ["L", "M", "P", "@", "X", "S", "T"][dice.roll(7) as usize]),
        31 => {
            let top = n(dice, rows - 2);
            format!("\x1b[{top};{}r", top + n(dice, rows - top))
        }
        32 => "\x1b[r".into(),
        33 => ["\x1b[?7l", "\x1b[?7h", "\x1b[?6h", "\x1b[?6l", "\x1b[4h", "\x1b[4l"][dice.roll(6) as usize].into(),
        34 => ["\x1b7", "\x1b8", "\x1bM", "\x1bD", "\x1bE"][dice.roll(5) as usize].into(),
        35 => ["\x1b[?25l", "\x1b[?25h"][dice.roll(2) as usize].into(),
        36 => ["\x1b[?1049h", "\x1b[?1049l"][dice.roll(2) as usize].into(),
        37 => format!("\x1b[{}b", n(dice, 8)),
        38 => (0..n(dice, 30)).map(|k| format!("line {k}\r\n")).collect(),
        _ => "\x1b[?6l\x1b[4l\x1b[?7h\x1b[r\x1b[0m".into(),
    }
}

#[test]
fn a_long_run_of_anything_at_all_stays_in_step() {
    // The same runs every time; a failure names the run and the step, to go
    // straight back to it. The first is as good as any; the others each
    // found something once (half a double-width character at the edge of
    // the pane, one parted from its other half, and the second half of
    // one left behind in color when another was drawn over the first).
    // ASTRUM_TEST_SEED tries another run, when looking for trouble.
    let asked = std::env::var("ASTRUM_TEST_SEED").ok().and_then(|s| s.parse().ok());
    let seeds = asked.map_or(vec![0x5eed_1234_abcd_ef01, 5, 7, 10], |seed| vec![seed]);
    for seed in seeds {
        let sb = Sandbox::new();
        let mut p = Player::new(&sb, 72, 18);
        let mut dice = Dice(seed);
        let mut all = Vec::new();
        for step in 0..120 {
            let burst: String = (0..(dice.roll(40) + 1)).map(|_| something(&mut dice, 72, 16)).collect();
            all.extend_from_slice(burst.as_bytes());
            // (ASTRUM_TEST_DUMP keeps everything written so far, to play again.)
            if let Ok(path) = std::env::var("ASTRUM_TEST_DUMP") {
                std::fs::write(path, &all).unwrap();
            }
            p.play(burst.as_bytes());
            p.check(&format!("run {seed}, step {step}, after {burst:?}"));
        }
    }
}

/// Play the first ASTRUM_TEST_BYTES bytes of the file ASTRUM_TEST_REPLAY
/// in one go, then the next ASTRUM_TEST_THEN: for narrowing down a
/// difference the long run found.
#[test]
#[ignore = "a tool, not a test"]
fn replay_a_run() {
    let Ok(path) = std::env::var("ASTRUM_TEST_REPLAY") else { return };
    let bytes = std::fs::read(path).unwrap();
    let number = |name: &str| std::env::var(name).ok().and_then(|n| n.parse::<usize>().ok());
    let first = number("ASTRUM_TEST_BYTES").unwrap_or(bytes.len()).min(bytes.len());
    let then = number("ASTRUM_TEST_THEN").unwrap_or(0).min(bytes.len() - first);
    let sb = Sandbox::new();
    let mut p = Player::new(&sb, 72, 18);
    p.play(&bytes[..first]);
    p.check("the first part");
    // (ASTRUM_TEST_LOOK=row,col prints the cells around there, as raw as
    // the emulator has them, before and after the next part.)
    let look_at = std::env::var("ASTRUM_TEST_LOOK").ok().and_then(|at| at.split_once(',').map(|(r, c)| (r.parse::<usize>().unwrap(), c.parse::<usize>().unwrap())));
    let raw = |p: &Player, label: &str| {
        if let Some((row, col)) = look_at {
            let cells: Vec<String> = (col.saturating_sub(5)..(col + 5).min(p.cols)).map(|c| {
                let cell = &p.reference.grid()[Line(row as i32)][Column(c)];
                format!("{c}:{:?}/{:x}/{:?}", cell.c, color(cell.bg), cell.flags)
            }).collect();
            println!("LOOK {label}: {}", cells.join("  "));
        }
    };
    raw(&p, "before");
    if then > 0 {
        p.parser.advance(&mut p.reference, &bytes[first..first + then]);
        raw(&p, "after ");
        // (Put the reference back: `play` feeds it again.)
        p.reference = Term::new(TermConfig::default(), &Dims(p.cols, p.rows), VoidListener);
        p.parser = Processor::new();
        p.parser.advance(&mut p.reference, b"\x1bc \r");
        p.parser.advance(&mut p.reference, &bytes[..first]);
        p.play(&bytes[first..first + then]);
        p.check(&format!("the next part, {:?}", String::from_utf8_lossy(&bytes[first..first + then])));
    }
}

// ---- tabs on other machines -----------------------------------------------------

/// Another machine, as far as Astrum can tell: a home folder and a runtime
/// folder of its own on this one, reached through a stand-in for `ssh`
/// that runs what it is given there. (What `ssh` itself does, the real
/// thing is tried for; see the roadmap.)
struct FarBox {
    dir: PathBuf,
    runtime: PathBuf,
    ssh: PathBuf,
}

impl FarBox {
    fn new(sb: &Sandbox) -> FarBox {
        use std::os::unix::fs::PermissionsExt;
        let dir = sb.root.join("far");
        let runtime = PathBuf::from(format!("{}f", sb.runtime.display()));
        std::fs::create_dir_all(dir.join("home")).unwrap();
        std::fs::create_dir_all(dir.join("cfg")).unwrap();
        std::fs::write(dir.join("home").join(".bash_profile"), "PS1='far$ '\n").unwrap();
        let ssh = dir.join("ssh");
        // The command is the last word. Before it is run: whatever the
        // test has asked this "connection" to do first.
        let script = format!(
            r#"#!/bin/sh
for last; do :; done
far='{dir}'
echo "$@" >>"$far/calls"
if [ -e "$far/unreachable" ]; then echo "ssh: connect to host farbox port 22: Network is unreachable" >&2; exit 255; fi
if [ -e "$far/password" ]; then
  stty -echo </dev/tty; printf "tester@farbox's password: " >/dev/tty
  IFS= read -r given </dev/tty; stty echo </dev/tty; echo >/dev/tty
  if [ "$given" != "$(cat "$far/password")" ]; then echo "Permission denied, please try again." >&2; exit 255; fi
fi
if [ -e "$far/greeting" ]; then cat "$far/greeting"; fi
echo $$ >"$far/ssh.pid"
export HOME="$far/home" ASTRUM_RUNTIME_DIR='{runtime}' ASTRUM_CONFIG_DIR="$far/cfg" ASTRUM_KEYCHAIN_FILE="$far/keychain.json"
export ASTRUM_HOLD_LINGER_MS=300 PATH=/usr/bin:/bin:/usr/sbin:/sbin USER=tester
if [ -e "$far/env" ]; then . "$far/env"; fi
unset ASTRUM ASTRUM_SESSION ASTRUM_TAB ASTRUM_DOWNLOAD_BASE XDG_CONFIG_HOME XDG_DATA_HOME
cd "$HOME" && exec /bin/sh -c "$last"
"#,
            dir = dir.display(),
            runtime = runtime.display()
        );
        std::fs::write(&ssh, script).unwrap();
        std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
        FarBox { dir, runtime, ssh }
    }

    /// With Astrum already there, where the installer would have put it.
    fn with_astrum(sb: &Sandbox) -> FarBox {
        let far = FarBox::new(sb);
        let bin = far.dir.join("home/.local/bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::os::unix::fs::symlink(BIN, bin.join("astrum")).unwrap();
        far
    }

    fn env(&self) -> Vec<(&'static str, String)> {
        vec![("ASTRUM_SSH", self.ssh.to_string_lossy().into_owned())]
    }

    fn attach(&self, sb: &Sandbox, cols: u16, rows: u16) -> Client {
        let env = self.env();
        let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
        sb.attach_env("main", cols, rows, &env)
    }

    /// The connection drops: whatever is at this end of it goes.
    fn drop_connection(&self) {
        let pid = std::fs::read_to_string(self.dir.join("ssh.pid")).unwrap();
        let _ = std::fs::remove_file(self.dir.join("ssh.pid"));
        Command::new("kill").arg("-9").arg(pid.trim()).status().unwrap();
    }

    fn calls(&self) -> usize {
        std::fs::read_to_string(self.dir.join("calls")).unwrap_or_default().lines().count()
    }

    /// The stand-in says it is not this machine (which Astrum can
    /// otherwise tell it is), and is called farbox.
    fn is_another_machine(&self) {
        std::fs::write(self.dir.join("env"), "export ASTRUM_HOLD_HOST=farbox ASTRUM_HOLD_MARK=farbox\n").unwrap();
    }
}

impl Drop for FarBox {
    fn drop(&mut self) {
        // The keeper there goes by itself once its shells have, but a
        // shell there outlives the session here (that is what the keeper
        // is for), so after most tests it would stay, with its shells, for
        // good. Every program there is run from this test's folder, which
        // is how they are found: `pkill -f` sees a command line, never an
        // environment variable.
        let mut there = String::new();
        for c in self.dir.join("home").to_string_lossy().chars() {
            if r"\.^$*+?()[]{}|".contains(c) {
                there.push('\\');
            }
            there.push(c);
        }
        let _ = Command::new("pkill").arg("-f").arg(&there).status();
        let _ = std::fs::remove_dir_all(&self.runtime);
    }
}

/// What is on the screen as running text, wherever its lines were broken.
fn flowed(c: &Client) -> String {
    c.text().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Open a tab on the other machine, with the keyboard.
fn open_remote_tab(c: &Client) {
    c.send(CTRL_B);
    c.send(b"R");
    c.wait_for("New tab on another machine");
    c.send(b"farbox\r");
}

#[test]
fn a_tab_on_another_machine_has_its_shell_there() {
    let sb = Sandbox::new();
    let far = FarBox::with_astrum(&sb);
    let c = far.attach(&sb, 120, 30);
    c.wait_for("ready$");
    // With the mouse: the menu, its entry, and the machine's name.
    let (col, row) = c.position_of("≡ menu").unwrap();
    c.click(col + 2, row);
    c.wait_for("New tab on another machine…");
    let (col, row) = c.position_of("New tab on another machine…").unwrap();
    c.click(col + 2, row);
    c.wait_for("as you would name it to ssh");
    c.send(b"-p 2222 tester@farbox\r");
    c.wait_for("far$");
    c.send(b"echo over-$((6*7))-there; echo home is $HOME\r");
    c.wait_for("over-42-there");
    assert!(c.text().contains(&format!("home is {}", far.dir.join("home").display())), "{}", c.text());
    // `ssh` was run once, as the user would have run it, with one thing to do there.
    let calls = std::fs::read_to_string(far.dir.join("calls")).unwrap();
    assert!(calls.starts_with("-T -p 2222 tester@farbox sh -c ") && calls.lines().count() == 1, "{calls}");
    // The tab and the status bar say which machine this is.
    c.wait_until("the tab to be named for the machine", |c| c.lines()[0].contains(" 2 farbox: "));
    c.wait_until("the status bar to say whose shell it is", |c| c.lines()[29].contains("⇢ tester@") && c.lines()[29].contains(" ~ "));
    // The first tab is still this machine's.
    c.send(CTRL_B);
    c.send(b"1");
    c.wait_until("the first tab", |c| !c.lines()[29].contains("⇢") && c.text().contains("ready$"));
}

#[test]
fn a_shell_there_outlasts_the_connection_and_is_found_again() {
    let sb = Sandbox::new();
    let far = FarBox::with_astrum(&sb);
    let c = far.attach(&sb, 120, 30);
    c.wait_for("ready$");
    open_remote_tab(&c);
    c.wait_for("far$");
    // Something that will finish while nobody is connected, and something
    // only that shell knows.
    c.send(b"kept=in-this-shell; (sleep 1.5; echo finished-while-away) &\r");
    c.wait_until("the job to be started", |c| c.text().contains("[1]"));
    far.drop_connection();
    c.wait_for("was lost");
    assert!(c.text().contains("still running"), "{}", c.text());

    // It is tried again by itself, and what the shell wrote meanwhile is there.
    c.wait_for("finished-while-away");
    assert_eq!(far.calls(), 2);
    assert!(!c.text().contains("was lost"), "the note is gone once the shell is back:\n{}", c.text());
    c.send(b"echo still $kept\r");
    c.wait_for("still in-this-shell");
    // What was on the screen before is still above it, once.
    assert_eq!(c.text().matches("kept=in-this-shell").count(), 1, "{}", c.text());
}

#[test]
fn a_pane_on_another_machine_says_it_needs_you_as_one_here_does() {
    let sb = Sandbox::new();
    let far = FarBox::with_astrum(&sb);
    let env = far.env();
    let mut env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
    env.push(("ASTRUM_NOTIFY", "osc9"));
    let c = sb.attach_env("main", 120, 30, &env);
    c.wait_for("ready$");
    open_remote_tab(&c);
    c.wait_for("far$");
    // Answered from here, while this machine is looking at it.
    c.send(b"printf '\\033]7501;?\\033\\\\'; IFS= read -r -t 3 -d '\\' x; echo \"[${x#*7501;}]\"\r");
    c.wait_for("?:states=idle,working,done,blocked,error");
    c.send(b"sleep 2; printf '\\033]9;far news\\007'\r");
    c.send(CTRL_B);
    c.send(b"1");
    c.wait_until("the far tab to need you", |c| c.lines()[0].contains(" 2 ? "));
    c.wait_until("a notification", |c| c.raw().contains("far news"));
}

#[test]
fn a_shell_on_another_machine_shows_its_git_branch_from_there() {
    if !Command::new("git").arg("--version").output().is_ok_and(|o| o.status.success()) {
        return;
    }
    let sb = Sandbox::new();
    let far = FarBox::with_astrum(&sb);
    // A repository that is only there.
    let repo = far.dir.join("home/far-proj");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| Command::new("git").arg("-C").arg(&repo).args(args).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
    git(&["init", "-q", "-b", "far-branch"]);
    std::fs::write(repo.join("a.txt"), "one\n").unwrap();
    git(&["add", "a.txt"]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "one"]);
    std::fs::write(repo.join("new.txt"), "x\n").unwrap();
    // (Wide enough for the counts beside the machine's name, however long
    // the name of the machine the tests run on.)
    let c = far.attach(&sb, 150, 30);
    c.wait_for("ready$");
    open_remote_tab(&c);
    c.wait_for("far$");
    c.send(b"cd far-proj\r");
    c.wait_until("the branch there, and what has changed there", |c| c.lines()[29].contains("git:far-branch ?1"));
    // Its menu has no diff here (the files are there), but the agent's two.
    let (col, row) = c.position_of("git:far-branch").unwrap();
    c.click(col + 2, row);
    c.wait_for("Draft a commit message");
    assert!(!c.text().contains("Show the changes"), "{}", c.text());
}

#[test]
fn a_move_onto_a_new_astrum_keeps_the_conversation_and_finds_shells_elsewhere_again() {
    let (sb, _) = agent_sandbox("ask");
    let far = FarBox::with_astrum(&sb);
    let c = far.attach(&sb, 120, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"TOOLCALL read_terminal {}\r");
    c.wait_for("Verdict: the tool answered.");
    c.send(CTRL_SPACE);
    open_remote_tab(&c);
    c.wait_for("far$");
    c.send(b"over=there-still\r");
    let said = sb.run(&["upgrade", "-s", "main", "--force"]);
    assert!(said.contains("now runs Astrum"), "{said}");
    c.wait_for("Everything in it kept running");
    // The tab on the other machine finds its shell again, as after a drop.
    c.send(CTRL_B);
    c.send(b"2");
    c.wait_for("far$");
    c.send(b"echo it-is-$over\r");
    c.wait_for("it-is-there-still");
    // And the first tab has its conversation, its panel open as it was.
    c.send(CTRL_B);
    c.send(b"1");
    c.wait_for("Verdict: the tool answered.");
}

#[test]
fn a_machine_that_cannot_be_reached_says_so_and_can_be_tried_again() {
    let sb = Sandbox::new();
    let far = FarBox::with_astrum(&sb);
    std::fs::write(far.dir.join("unreachable"), "").unwrap();
    let c = far.attach(&sb, 120, 30);
    c.wait_for("ready$");
    open_remote_tab(&c);
    c.wait_for("Network is unreachable");
    c.wait_for("Try again");
    // Never reached, so not tried again by itself: that would ask for a
    // password over and over.
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(far.calls(), 1);

    // The button, once the machine is back.
    std::fs::remove_file(far.dir.join("unreachable")).unwrap();
    let (col, row) = c.position_of("Try again").unwrap();
    c.click(col + 2, row);
    c.wait_for("far$");
}

#[test]
fn what_ssh_asks_is_shown_and_answered_in_the_pane() {
    let sb = Sandbox::new();
    let far = FarBox::with_astrum(&sb);
    std::fs::write(far.dir.join("password"), "open sesame").unwrap();
    // And a machine that greets every login, before anything is run.
    std::fs::write(far.dir.join("greeting"), "Welcome to farbox\nASTRUM-LINKS are not ours\n").unwrap();
    let c = far.attach(&sb, 120, 30);
    c.wait_for("ready$");
    open_remote_tab(&c);
    c.wait_for("tester@farbox's password:");
    c.send(b"wrong\r");
    c.wait_for("Permission denied");
    assert!(!c.text().contains("wrong"), "a password is not shown as it is typed:\n{}", c.text());
    c.send(b"\r");
    c.wait_until("the question again", |c| c.text().matches("password:").count() == 1 && !c.text().contains("Permission denied"));
    c.send(b"open sesame\r");
    c.wait_for("far$");
    assert!(!c.text().contains("sesame") && !c.text().contains("Welcome to farbox"), "{}", c.text());
}

impl FarBox {
    /// Is the program that keeps the shells running there?
    fn keeping(&self) -> bool {
        std::fs::read_dir(&self.runtime).is_ok_and(|d| d.flatten().any(|e| e.file_name().to_string_lossy().ends_with(".link")))
    }

    fn attach_saving(&self, sb: &Sandbox, cols: u16, rows: u16) -> Client {
        let mut env = self.env();
        env.push(("ASTRUM_SAVE_AFTER_MS", "200".into()));
        let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
        sb.attach_env("main", cols, rows, &env)
    }
}

#[test]
fn a_split_is_on_the_same_machine_and_closing_ends_the_shells_there() {
    let sb = Sandbox::new();
    let far = FarBox::with_astrum(&sb);
    let c = far.attach(&sb, 120, 30);
    c.wait_for("ready$");
    open_remote_tab(&c);
    c.wait_for("far$");
    c.send(b"cd /tmp && echo left-$((1+1))\r");
    c.wait_for("left-2");
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"|");
    c.wait_until("a prompt in the new pane", |c| c.column_of("far$").is_some_and(|col| col > 50));
    // Over the connection that was there, and where the first pane was.
    assert_eq!(far.calls(), 1);
    c.send(b"echo right in $PWD\r");
    c.wait_until("the new shell to say where it is", |c| c.text().contains("right in /tmp") || c.text().contains("right in /private/tmp"));
    assert!(far.keeping());

    // Each pane closed ends its shell; with the last, the tab goes, and
    // the program that kept them has nothing left to stay for.
    c.send(b"exit\r");
    c.wait_until("one pane again", |c| !c.text().contains("right in"));
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"x");
    c.wait_for("ready$");
    c.wait_until("the keeper there to go", |_| !far.keeping());
}

#[test]
fn a_session_that_dies_finds_its_shells_on_the_other_machine_again() {
    let sb = Sandbox::new();
    let far = FarBox::with_astrum(&sb);
    let mut c = far.attach_saving(&sb, 120, 30);
    c.wait_for("ready$");
    c.send(b"echo server-$PPID\r");
    c.wait_for("server-");
    c.wait_for("ready$");
    let server = number_after(&c, "server-");
    open_remote_tab(&c);
    c.wait_for("far$");
    c.send(b"kept=through-the-crash; echo it is $kept\r");
    c.wait_for("it is through-the-crash");
    let saved = saved_session(&sb, "main").join("session.json");
    c.wait_until("the tab to be written out", |_| std::fs::read_to_string(&saved).is_ok_and(|t| t.contains("\"host\": \"farbox\"")));

    // This machine's side goes without a word. The shell there stays.
    unsafe { libc::kill(server, libc::SIGKILL) };
    c.wait_exit();
    std::thread::sleep(Duration::from_millis(600));
    assert!(far.keeping(), "the shell there was kept");
    let c = far.attach_saving(&sb, 120, 30);
    c.wait_for("Restored 2 tabs");
    // The same shell, with what it had on its screen and what only it knew.
    c.wait_for("it is through-the-crash");
    c.send(b"echo still $kept\r");
    c.wait_for("still through-the-crash");
    assert!(!c.text().contains("restored ·"), "nothing was put back from disk: the shell itself is there\n{}", c.text());
}

#[test]
fn what_a_pane_showed_is_kept_for_as_long_as_its_machine_does_not_answer() {
    // Through two restarts, and through a move onto a new Astrum.
    for upgraded in [false, true] {
        let sb = Sandbox::new();
        let far = FarBox::with_astrum(&sb);
        let mut c = far.attach_saving(&sb, 120, 30);
        c.wait_for("ready$");
        open_remote_tab(&c);
        c.wait_for("far$");
        c.send(b"echo precious-$((6*7))\r");
        c.wait_for("precious-42");
        let dir = saved_session(&sb, "main");
        let has = || std::fs::read_dir(&dir).into_iter().flatten().flatten().any(|e| std::fs::read_to_string(e.path()).is_ok_and(|t| t.contains("precious-42")));
        c.wait_until("it written out", |_| has());
        sb.run(&["-s", "main", "kill"]);
        c.wait_exit();
        c.wait_until("the keeper there to go", |_| !far.keeping());

        // It cannot be reached when the session comes back, nor after that.
        std::fs::write(far.dir.join("unreachable"), "").unwrap();
        let mut c = far.attach_saving(&sb, 120, 30);
        c.wait_for("Restored 2 tabs");
        if upgraded {
            let said = sb.run(&["upgrade", "-s", "main", "--force"]);
            assert!(said.contains("now runs Astrum"), "{said}");
            c.wait_for("Everything in it kept running");
        }
        std::thread::sleep(Duration::from_millis(900));
        assert!(has(), "the text is still on disk while the machine is waited for (moved onto a new Astrum: {upgraded})");
        sb.run(&["-s", "main", "kill"]);
        c.wait_exit();
        assert!(has(), "and after the session was stopped again");

        // Reached at last: what it had shown is there, once, above a new shell.
        std::fs::remove_file(far.dir.join("unreachable")).unwrap();
        let c = far.attach_saving(&sb, 120, 30);
        c.wait_for("Restored 2 tabs");
        c.wait_for("precious-42");
        c.wait_for("restored ·");
        c.wait_until("a new shell under it", |c| c.lines().iter().rev().find(|l| !l.trim().is_empty() && !l.contains("SHELL")).is_some_and(|l| l.contains("far$")));
        assert_eq!(c.text().matches("precious-42").count(), 1, "{}", c.text());
    }
}

#[test]
fn stopping_the_session_ends_its_shells_there_and_the_tab_still_comes_back() {
    let sb = Sandbox::new();
    let far = FarBox::with_astrum(&sb);
    let mut c = far.attach_saving(&sb, 120, 30);
    c.wait_for("ready$");
    open_remote_tab(&c);
    c.wait_for("far$");
    c.send(b"cd /usr && echo before-the-stop-$((6*7))\r");
    c.wait_for("before-the-stop-42");
    let dir = saved_session(&sb, "main");
    c.wait_until("the pane's text to be written out", |_| {
        std::fs::read_dir(&dir).is_ok_and(|d| d.flatten().any(|e| std::fs::read_to_string(e.path()).is_ok_and(|t| t.contains("before-the-stop-42"))))
    });
    sb.run(&["-s", "main", "kill"]);
    c.wait_exit();
    c.wait_until("the keeper there to go", |_| !far.keeping());

    // Started again: the tab is back, on that machine, in a new shell
    // where the old one was, under what the old one had shown.
    let c = far.attach_saving(&sb, 120, 30);
    c.wait_for("Restored 2 tabs");
    c.wait_for("before-the-stop-42");
    c.wait_for("restored ·");
    c.wait_for("far$");
    c.send(b"echo now in $PWD\r");
    c.wait_for("now in /usr");
}

/// A release laid out in a folder, holding this build under the name it
/// would have for this kind of machine. `None` where there is no build
/// for it (an Intel Mac).
fn release_folder(sb: &Sandbox) -> Option<(PathBuf, String)> {
    let uname = |flag: &str| String::from_utf8_lossy(&Command::new("uname").arg(flag).output().unwrap().stdout).trim().to_string();
    let os = match uname("-s").as_str() {
        "Linux" => "linux",
        "Darwin" => "darwin",
        _ => return None,
    };
    let arch = match uname("-m").as_str() {
        "x86_64" | "amd64" => "amd64",
        "aarch64" | "arm64" => "arm64",
        _ => return None,
    };
    if (os, arch) == ("darwin", "amd64") {
        return None;
    }
    let asset = format!("astrum-{os}-{arch}");
    let dir = sb.root.join("release");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(BIN, dir.join(&asset)).unwrap();
    let sum = Command::new("sh").arg("-c").arg(format!("cd '{}' && (sha256sum {asset} 2>/dev/null || shasum -a 256 {asset})", dir.display())).output().unwrap();
    std::fs::write(dir.join("SHA256SUMS"), sum.stdout).unwrap();
    Some((dir, asset))
}

impl FarBox {
    fn attach_with_release(&self, sb: &Sandbox, release: &std::path::Path) -> Client {
        let mut env = self.env();
        env.push(("ASTRUM_DOWNLOAD_BASE", format!("file://{}", release.display())));
        let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
        sb.attach_env("main", 120, 30, &env)
    }

    fn installed(&self) -> PathBuf {
        self.dir.join("home/.local/bin/astrum")
    }

    /// Something called `astrum` there that is not this version.
    fn with_other_astrum(sb: &Sandbox, body: &str) -> FarBox {
        use std::os::unix::fs::PermissionsExt;
        let far = FarBox::new(sb);
        std::fs::create_dir_all(far.installed().parent().unwrap()).unwrap();
        std::fs::write(far.installed(), format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(far.installed(), std::fs::Permissions::from_mode(0o755)).unwrap();
        far
    }
}

#[test]
fn astrum_is_copied_to_a_machine_that_lacks_it_once_you_say_so() {
    let sb = Sandbox::new();
    let Some((release, asset)) = release_folder(&sb) else { return };
    let far = FarBox::new(&sb);
    let c = far.attach_with_release(&sb, &release);
    c.wait_for("ready$");
    open_remote_tab(&c);
    c.wait_for("Astrum is not on that machine.");
    // Asked first: nothing is there until the answer.
    assert!(flowed(&c).contains("~/.local/bin/astrum") && flowed(&c).contains("needs no internet access"), "{}", c.text());
    std::thread::sleep(Duration::from_millis(300));
    assert!(!far.installed().exists());
    let (col, row) = c.position_of("Yes, copy it there").unwrap();
    c.click(col + 2, row);
    c.wait_for("far$");
    assert_eq!(std::fs::read(far.installed()).unwrap(), std::fs::read(release.join(&asset)).unwrap(), "what arrived is what was sent");
    let left: Vec<String> = std::fs::read_dir(far.installed().parent().unwrap()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(left, ["astrum"], "nothing else is left beside it");
    c.send(b"echo over-$((6*7))-there\r");
    c.wait_for("over-42-there");
    // One connection for all of it: asked, copied and used.
    assert_eq!(far.calls(), 1);
}

#[test]
fn nothing_is_copied_when_you_say_no_or_the_checksum_is_wrong() {
    let sb = Sandbox::new();
    let Some((release, asset)) = release_folder(&sb) else { return };
    let far = FarBox::new(&sb);
    let c = far.attach_with_release(&sb, &release);
    c.wait_for("ready$");
    open_remote_tab(&c);
    c.wait_for("Astrum is not on that machine.");
    c.send(b"n");
    c.wait_for("Nothing was copied");
    assert!(!far.installed().parent().unwrap().exists());

    // A build that is not the one its checksum was made for.
    let mut bytes = std::fs::read(release.join(&asset)).unwrap();
    bytes.extend_from_slice(b"something added");
    std::fs::write(release.join(&asset), bytes).unwrap();
    c.send(b"\r");
    c.wait_until("the question to be asked afresh", |c| c.text().contains("Astrum is not on that machine.") && !c.text().contains("Nothing was copied"));
    c.send(b"y");
    c.wait_for("does not match its checksum");
    c.wait_for("Try again");
    std::thread::sleep(Duration::from_millis(300));
    assert!(!far.installed().exists(), "nothing was sent");
}

#[test]
fn an_astrum_from_before_this_is_replaced_only_when_you_say_so() {
    let sb = Sandbox::new();
    let Some((release, _)) = release_folder(&sb) else { return };
    // One that knows nothing of tabs on other machines.
    let old = "case \"$1\" in --version) echo astrum 0.4.0;; *) echo unknown >&2; exit 2;; esac";
    let far = FarBox::with_other_astrum(&sb, old);
    let c = far.attach_with_release(&sb, &release);
    c.wait_for("ready$");
    open_remote_tab(&c);
    c.wait_for("The Astrum there (0.4.0) is from before tabs on other machines.");
    assert!(flowed(&c).contains("put this version in ~/.local/bin/astrum"), "{}", c.text());
    assert!(std::fs::read_to_string(far.installed()).unwrap().contains("0.4.0"));
    c.send(b"y");
    c.wait_for("far$");
    assert!(std::fs::read(far.installed()).unwrap().len() > 100_000, "the new one is in its place");
}

#[test]
fn two_versions_that_cannot_talk_say_which_is_older() {
    let sb = Sandbox::new();
    let Some((release, _)) = release_folder(&sb) else { return };
    // Older, but new enough to say what it speaks.
    let older = "case \"$1 $2\" in '--version ') echo astrum 0.4.9;; '__link --speaks') echo 0;; *) exit 2;; esac";
    let far = FarBox::with_other_astrum(&sb, older);
    let c = far.attach_with_release(&sb, &release);
    c.wait_for("ready$");
    open_remote_tab(&c);
    c.wait_for("(0.4.9) is older than this one");
    assert!(flowed(&c).contains("do not speak the same language") && c.text().contains("Yes, copy it there"), "{}", c.text());
    c.send(b"n");
    c.wait_for("Nothing was copied");
    drop(c);

    // Newer: never replaced by an older one.
    let sb = Sandbox::new();
    let newer = "case \"$1 $2\" in '--version ') echo astrum 9.0.0;; '__link --speaks') echo 99;; *) exit 2;; esac";
    let far = FarBox::with_other_astrum(&sb, newer);
    let c = far.attach_with_release(&sb, &release);
    c.wait_for("ready$");
    open_remote_tab(&c);
    c.wait_for("The Astrum there (9.0.0) is newer than this one");
    assert!(flowed(&c).contains("Update Astrum on this machine") && !c.text().contains("Yes, copy it there"), "{}", c.text());
    assert!(std::fs::read_to_string(far.installed()).unwrap().contains("9.0.0"), "it is left as it was");
}

#[test]
fn the_agent_does_not_write_a_note_over_a_secret_on_another_machine_either() {
    let (sb, bodies) = agent_sandbox("auto");
    let far = FarBox::with_astrum(&sb);
    let real = "NAME=demo\nDB_PASSWORD=correct-horse-battery\n";
    let seen = "NAME=changed\nDB_PASSWORD=[redacted: secret]\n";
    let env = far.dir.join("home/service.env");
    let c = far.attach(&sb, 130, 40);
    c.wait_for("ready$");
    open_remote_tab(&c);
    c.wait_for("far$");
    std::fs::write(&env, real).unwrap();
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    let answer = |n: usize| {
        c.wait_until("the result sent back", |_| bodies.lock().unwrap().len() == 2 * n);
        tool_result_in(&bodies.lock().unwrap()[2 * n - 1])
    };
    ask_for_tool(&c, "write_file", serde_json::json!({"path": "service.env", "content": seen}));
    let said = answer(1);
    assert!(said.contains("Nothing was changed") && !said.contains("correct-horse"), "{said}");
    assert_eq!(std::fs::read_to_string(&env).unwrap(), real);
    // What has a note in it and is written over nothing is written there, once said.
    ask_for_tool(&c, "write_file", serde_json::json!({"path": "copy.env", "content": seen}));
    let said = answer(2);
    assert!(said.contains("Created") && said.matches("hidden from you").count() == 1, "{said}");
    assert_eq!(std::fs::read_to_string(far.dir.join("home/copy.env")).unwrap(), seen);
    // And the lines around it are changed as ever.
    ask_for_tool(&c, "edit_file", serde_json::json!({"path": "service.env", "old_text": "NAME=demo", "new_text": "NAME=changed"}));
    assert!(answer(3).contains("Edited"));
    assert_eq!(std::fs::read_to_string(&env).unwrap(), real.replace("demo", "changed"));
}

#[test]
fn on_a_machine_to_be_careful_on_the_agent_asks_first_autopilot_or_not() {
    let (sb, bodies) = agent_sandbox("auto");
    let far = FarBox::with_astrum(&sb);
    let answers = |n: usize| {
        let bodies = bodies.clone();
        move |c: &Client| bodies.lock().unwrap().len() == 2 * n && c.text().contains("Ask anything")
    };
    let c = far.attach(&sb, 130, 40);
    c.wait_for("ready$");
    open_remote_tab(&c);
    c.wait_for("far$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");

    // On autopilot a command there is run with no question, as anywhere.
    ask_for_tool(&c, "run_command", serde_json::json!({"command": "echo free-$((1+1))"}));
    c.wait_until("the first answer", answers(1));
    assert!(c.text().contains("free-2") && !c.text().contains("Run this command?"), "{}", c.text());
    assert!(!c.lines()[39].contains("CAREFUL"));

    // Right-click the tab → Be careful on this machine.
    let tab = c.find_on_row(0, " 2 ").unwrap() + 1;
    c.right_click(tab, 0);
    c.wait_for("Be careful on this machine (farbox)");
    let (col, row) = c.position_of("Be careful on this machine").unwrap();
    c.click(col + 2, row);
    c.wait_until("the status bar to say so", |c| c.lines()[39].contains("CAREFUL"));
    assert!(std::fs::read_to_string(sb.root.join("cfg/state.toml")).unwrap().contains("careful = [\"farbox\"]"));
    // Its tab has its number in red; the tab on this machine has not.
    let number = c.find_on_row(0, " 2 ").unwrap() + 1;
    assert_eq!(c.look(number, 0).0, "Indexed(1)", "the careful tab's number");
    assert_ne!(c.look(c.find_on_row(0, " 1 ").unwrap() + 1, 0).0, "Indexed(1)");

    // Now the same command is asked about, and there is no "don't ask again".
    ask_for_tool(&c, "run_command", serde_json::json!({"command": "echo asked-$((2+2))"}));
    c.wait_for("Run this command?");
    assert!(c.text().contains("You asked to be careful on farbox") && !c.text().contains("don't ask again"), "{}", c.text());
    assert!(!c.text().contains("asked-4"), "not run before the answer");
    {
        // The agent is told, too.
        let sent = bodies.lock().unwrap();
        assert!(sent.last().unwrap().contains("careful: the user has marked farbox"), "{}", sent.last().unwrap());
    }
    c.send(b"y");
    c.wait_until("the second answer", answers(2));
    assert!(c.text().contains("asked-4"));
    // So is a change to a file.
    ask_for_tool(&c, "write_file", serde_json::json!({"path": "made.txt", "content": "hello\n"}));
    c.wait_for("Create ");
    assert!(!far.dir.join("home/made.txt").exists() && !c.text().contains("don't ask again"), "{}", c.text());
    c.send(b"y");
    c.wait_until("the third answer", answers(3));
    assert_eq!(std::fs::read_to_string(far.dir.join("home/made.txt")).unwrap(), "hello\n");

    // A tab on this machine is as it was: autopilot, no question.
    c.click(c.find_on_row(0, " 1 ").unwrap() + 1, 0);
    c.wait_until("this machine's tab", |c| !c.lines()[39].contains("CAREFUL") && c.text().contains("ready$"));
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    ask_for_tool(&c, "run_command", serde_json::json!({"command": "echo here-$((3+3))"}));
    c.wait_until("the fourth answer", |c| bodies.lock().unwrap().len() == 8 && c.text().contains("here-6"));
    assert!(!c.text().contains("Run this command?"), "{}", c.text());

    // The mark comes off the way it went on; one from the config file is the file's to take off.
    c.click(c.find_on_row(0, " 2 ").unwrap() + 1, 0);
    c.wait_until("the far tab", |c| c.lines()[39].contains("CAREFUL"));
    c.right_click(c.find_on_row(0, " 2 ").unwrap() + 1, 0);
    c.wait_for("Stop being careful on farbox");
    let (col, row) = c.position_of("Stop being careful on farbox").unwrap();
    c.click(col + 2, row);
    c.wait_until("the mark gone", |c| !c.lines()[39].contains("CAREFUL"));
    // (And it stays gone: the settings are read again, and it is not back.)
    assert!(!std::fs::read_to_string(sb.root.join("cfg/state.toml")).unwrap().contains("farbox"));
    let config = std::fs::read_to_string(sb.root.join("cfg/config.toml")).unwrap();
    sb.write_config(&format!("{config}\n# read again\n"));
    c.wait_for("Settings reloaded");
    assert!(!c.lines()[39].contains("CAREFUL"), "{}", c.lines()[39]);
    sb.write_config(&format!("careful = [\"far*\"]\n{config}"));
    c.wait_until("careful again, by the file", |c| c.lines()[39].contains("CAREFUL"));
    c.right_click(c.find_on_row(0, " 2 ").unwrap() + 1, 0);
    c.wait_for("Stop being careful on farbox");
    let (col, row) = c.position_of("Stop being careful on farbox").unwrap();
    c.click(col + 2, row);
    c.wait_for("marked in the config file");
    assert!(c.text().contains("CAREFUL"), "still marked: {}", c.text());
}

#[test]
fn a_pane_that_went_to_a_careful_machine_with_plain_ssh_is_careful_too() {
    let (port, bodies) = mock_model();
    let sb = Sandbox::new();
    sb.write_config(&format!(
        "careful = [\"prod-*\"]\n\n[agent]\nprovider = \"mock\"\nmodel = \"mock-model\"\nautonomy = \"auto\"\n\n[providers.mock]\nkind = \"openai\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\n"
    ));
    let c = sb.attach("main", 120, 30);
    c.wait_for("ready$");
    assert!(!c.lines()[29].contains("CAREFUL"));
    // (A stand-in for `ssh`: something that stays up and reads what is typed.)
    c.send(b"ssh() { echo connected-to-$1; cat; }\r");
    c.wait_until("the prompt again", |c| c.text().matches("ready$").count() >= 2);
    c.send(b"ssh prod-9\r");
    c.wait_for("connected-to-prod-9");
    // Known from the command line alone: the status bar says so.
    c.wait_until("the status bar to say so", |c| c.lines()[29].contains("CAREFUL"));

    // On autopilot the agent would type into it unasked; here it asks.
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    ask_for_tool(&c, "send_input", serde_json::json!({"text": "typed-there", "key": "enter"}));
    c.wait_for("You asked to be careful on prod-9");
    // (Nothing typed there yet, and no way to stop being asked.)
    let typed_there = |c: &Client| c.lines()[..12].iter().any(|l| l.contains("typed-there"));
    assert!(!c.text().contains("don't ask again") && !typed_there(&c), "{}", c.text());
    c.send(b"y");
    c.wait_until("it typed, once allowed", |c| bodies.lock().unwrap().len() == 2 && typed_there(c));

    // Back at this machine's prompt, nothing is careful any more.
    c.send(CTRL_SPACE);
    c.wait_for("SHELL");
    c.send(b"\x04");
    c.wait_until("the prompt of this machine", |c| !c.lines()[29].contains("CAREFUL"));
}

#[test]
fn a_careful_mark_is_every_sessions_and_is_not_lost_by_another_saving_or_forgetting() {
    let sb = Sandbox::new();
    let far = FarBox::with_astrum(&sb);
    let env = far.env();
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let state = || std::fs::read_to_string(sb.root.join("cfg/state.toml")).unwrap_or_default();
    // Two sessions, each with a tab on the other machine, before any mark is made.
    let one = sb.attach_env("main", 120, 36, &env);
    one.wait_for("ready$");
    open_remote_tab(&one);
    one.wait_for("far$");
    let two = sb.attach_env("two", 120, 36, &env);
    two.wait_for("ready$");
    open_remote_tab(&two);
    two.wait_for("far$");

    // Marked in the first: the second says so too, without being told to read anything again.
    one.right_click(one.find_on_row(0, " 2 ").unwrap() + 1, 0);
    one.wait_for("Be careful on this machine (farbox)");
    let (col, row) = one.position_of("Be careful on this machine").unwrap();
    one.click(col + 2, row);
    one.wait_until("the first to say so", |c| c.lines()[35].contains("CAREFUL"));
    two.wait_until("the second to say so", |c| c.lines()[35].contains("CAREFUL"));

    // The second, which started before the mark, saves a choice of its own: the mark stays.
    two.send(CTRL_B);
    two.send(b".");
    two.wait_for("Show the git branch beside the folder");
    let (col, row) = two.position_of("Show the git branch beside the folder").unwrap();
    two.click(col + 2, row);
    two.wait_until("the choice written", |_| state().contains("git_status = false"));
    assert!(state().contains("careful = [\"farbox\"]"), "{}", state());

    // It forgets the choices made here: the mark is not one of those.
    two.send(b"\x1b[B");
    for _ in 0..40 {
        if two.text().contains("Forget the choices made here") {
            break;
        }
        two.send(b"\x1b[B");
        std::thread::sleep(Duration::from_millis(30));
    }
    let (col, row) = two.position_of("Forget the choices made here").unwrap();
    two.click(col + 2, row);
    two.wait_until("the choices forgotten", |_| !state().contains("git_status"));
    assert!(state().contains("careful = [\"farbox\"]"), "{}", state());
    two.send(b"\x1b");
    two.wait_until("still careful there", |c| !c.text().contains("╭ Settings") && c.lines()[35].contains("CAREFUL"));

    // Taken off in the second, from the menu of a tab that is not the one
    // in front: off in the first as well.
    two.click(two.find_on_row(0, " 1 ").unwrap() + 1, 0);
    two.wait_until("the first tab in front", |c| !c.lines()[35].contains("CAREFUL") && c.text().contains("ready$"));
    two.right_click(two.find_on_row(0, " 2 ").unwrap() + 1, 0);
    two.wait_for("Stop being careful on farbox");
    let (col, row) = two.position_of("Stop being careful on farbox").unwrap();
    two.click(col + 2, row);
    two.wait_for("No longer careful on farbox");
    one.wait_until("the first no longer careful", |c| !c.lines()[35].contains("CAREFUL"));
    two.click(two.find_on_row(0, " 2 ").unwrap() + 1, 0);
    two.wait_for("far$");
    assert!(!two.lines()[35].contains("CAREFUL"), "{}", two.lines()[35]);
}

#[test]
fn the_agent_in_a_tab_on_another_machine_works_on_that_machine() {
    let (sb, bodies) = agent_sandbox("ask");
    let far = FarBox::with_astrum(&sb);
    // A project that is on the other machine, with rules of its own; and
    // a file of the same name on this one, which is not to be touched.
    let there = far.dir.join("home/proj");
    std::fs::create_dir_all(there.join(".git")).unwrap();
    std::fs::write(there.join("notes.txt"), "far line 1\nfar line 2\nfar line 3\n").unwrap();
    std::fs::write(there.join("AGENTS.md"), "Rule kept with the far project.\n").unwrap();
    let here = sb.root.join("home/proj");
    std::fs::create_dir_all(&here).unwrap();
    std::fs::write(here.join("notes.txt"), "this machine's notes\n").unwrap();
    std::fs::write(sb.root.join("cfg/AGENTS.md"), "Rule the user keeps for every project.\n").unwrap();
    // (Each tool call is two requests: the call, then its result going back.)
    let answers = |n: usize| {
        let bodies = bodies.clone();
        move |c: &Client| bodies.lock().unwrap().len() == 2 * n && c.text().contains("Ask anything")
    };
    let last_result = || tool_result_in(bodies.lock().unwrap().last().unwrap());

    let c = far.attach(&sb, 130, 40);
    c.wait_for("ready$");
    open_remote_tab(&c);
    c.wait_for("far$");
    c.send(b"cd proj\r");
    c.wait_until("the shell there to say where it is", |c| c.lines()[39].contains("proj"));
    // The status bar says whose shell this is.
    assert!(c.lines()[39].contains("⇢ tester@"), "{}", c.lines()[39]);
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");

    // Reading: that machine's file, with no question asked.
    ask_for_tool(&c, "read_file", serde_json::json!({"path": "notes.txt"}));
    c.wait_until("the first answer", answers(1));
    let read = last_result();
    assert!(read.contains("far line 2") && !read.contains("this machine's"), "{read}");
    {
        let sent = bodies.lock().unwrap();
        // It is told which machine, and has that project's rules beside the user's own.
        assert!(sent[0].contains("This tab is on another machine") && sent[0].contains("machine: tester@"), "{}", sent[0]);
        assert!(sent[0].contains("Rule kept with the far project.") && sent[0].contains("Rule the user keeps for every project."), "{}", sent[0]);
        assert!(sent[0].contains(&format!("home: {}", far.dir.join("home").display())), "{}", sent[0]);
        assert!(sent[0].contains("\"name\":\"edit_file\""));
    }

    // A command: in the shell there, after the usual question.
    ask_for_tool(&c, "run_command", serde_json::json!({"command": "echo ran-$((4+4))-in $HOME"}));
    c.wait_for("Run this command?");
    c.send(b"y");
    c.wait_until("the second answer", answers(2));
    assert!(last_result().contains(&format!("ran-8-in {}", far.dir.join("home").display())), "{}", last_result());

    // A change: shown as a diff of that machine's file, and made there.
    ask_for_tool(&c, "edit_file", serde_json::json!({"path": "notes.txt", "old_text": "far line 2\n", "new_text": "changed over there\n"}));
    c.wait_for("Edit ");
    c.wait_for("+ changed over there");
    assert_eq!(std::fs::read_to_string(there.join("notes.txt")).unwrap(), "far line 1\nfar line 2\nfar line 3\n", "not before the answer");
    c.send(b"y");
    c.wait_until("the third answer", answers(3));
    assert!(last_result().starts_with("Edited "), "{}", last_result());
    assert_eq!(std::fs::read_to_string(there.join("notes.txt")).unwrap(), "far line 1\nchanged over there\nfar line 3\n");
    assert_eq!(std::fs::read_to_string(here.join("notes.txt")).unwrap(), "this machine's notes\n");

    // Looking for files and text: there too.
    ask_for_tool(&c, "search_files", serde_json::json!({"pattern": "changed over"}));
    c.wait_until("the fourth answer", answers(4));
    assert!(last_result().contains("notes.txt:2: changed over there"), "{}", last_result());

    // With the shell there busy, a command is run beside it: on that
    // machine too, and it is told that is what happened.
    c.send(CTRL_SPACE);
    c.send(b"cat\r");
    c.wait_until("the shell there to be busy", |c| c.lines()[39].contains("watch"));
    c.send(CTRL_SPACE);
    c.wait_for("Ask anything");
    ask_for_tool(&c, "run_command", serde_json::json!({"command": "echo beside-$((5+5))-in $HOME"}));
    c.wait_for("Run this command?");
    c.send(b"y");
    c.wait_until("the fifth answer", answers(5));
    assert!(last_result().contains(&format!("beside-10-in {}", far.dir.join("home").display())) && last_result().contains("separate background shell"), "{}", last_result());
    c.send(CTRL_SPACE);
    c.send(b"\x04");
    c.wait_until("the shell there to be free again", |c| !c.lines()[39].contains("watch"));
    c.send(CTRL_SPACE);
    c.wait_for("Ask anything");

    // With the connection down, it is told so rather than left waiting.
    std::fs::write(far.dir.join("unreachable"), "").unwrap();
    far.drop_connection();
    c.wait_for("was lost");
    ask_for_tool(&c, "read_file", serde_json::json!({"path": "notes.txt"}));
    c.wait_until("the sixth answer", answers(6));
    assert!(last_result().contains("is down right now") && last_result().contains("still running"), "{}", last_result());
    std::fs::remove_file(far.dir.join("unreachable")).unwrap();
    c.wait_until("the shell there to be back", |c| c.text().contains("far$") && !c.text().contains("was lost"));
    ask_for_tool(&c, "read_file", serde_json::json!({"path": "notes.txt"}));
    c.wait_until("the seventh answer", answers(7));
    assert!(last_result().contains("changed over there"), "{}", last_result());
}

#[test]
fn a_shell_that_wrote_too_much_while_away_is_shown_as_it_now_stands() {
    let sb = Sandbox::new();
    let far = FarBox::with_astrum(&sb);
    // Only the last few thousand bytes a shell wrote are kept for sending again.
    std::fs::write(far.dir.join("env"), "export ASTRUM_HOLD_KEPT=3000\n").unwrap();
    let c = far.attach(&sb, 100, 24);
    c.wait_for("ready$");
    open_remote_tab(&c);
    c.wait_for("far$");
    c.send(b"printf '\\033[32mgreen-before\\033[0m\\n'; (sleep 1; seq 1 3000; echo flood-is-over) &\r");
    c.wait_for("green-before");
    std::fs::write(far.dir.join("unreachable"), "").unwrap();
    far.drop_connection();
    c.wait_for("was lost");
    std::thread::sleep(Duration::from_millis(2500));
    std::fs::remove_file(far.dir.join("unreachable")).unwrap();
    // Far more was written than is kept: the screen comes as it is, with
    // the history the terminal there has.
    c.wait_for("flood-is-over");
    assert!(c.text().contains("3000") && !c.text().contains("was lost"), "{}", c.text());
    // The shell is where it was left (at its prompt), and is the same shell.
    c.send(b"\recho jobs-$(jobs | wc -l | tr -d ' ')-here\r");
    c.wait_for("-here");
    // Back through the history: what was there before the flood, in its color.
    c.send(CTRL_B);
    c.wait_for("PREFIX");
    c.send(b"/");
    c.send(b"green-before\r");
    c.wait_until("the line from before the flood", |c| c.lines().iter().any(|l| l.trim_end() == "green-before"));
}

#[test]
fn a_full_screen_program_there_is_found_as_it_was_left() {
    let sb = Sandbox::new();
    let far = FarBox::with_astrum(&sb);
    std::fs::write(far.dir.join("env"), "export ASTRUM_HOLD_KEPT=200\n").unwrap();
    let mut c = far.attach_saving(&sb, 100, 24);
    c.wait_for("ready$");
    c.send(b"echo server-$PPID\r");
    c.wait_for("server-");
    c.wait_for("ready$");
    let server = number_after(&c, "server-");
    open_remote_tab(&c);
    c.wait_for("far$");
    c.send(b"echo beneath-the-pager; seq 1 500 | less\r");
    c.wait_until("the pager's first page", |c| c.lines().iter().any(|l| l.trim_end() == "21") && c.text().contains(":"));
    let saved = saved_session(&sb, "main").join("session.json");
    c.wait_until("the tab to be written out", |_| std::fs::read_to_string(&saved).is_ok_and(|t| t.contains("\"host\": \"farbox\"")));
    unsafe { libc::kill(server, libc::SIGKILL) };
    c.wait_exit();

    // A new session knows nothing of the shell: it is shown the screen.
    let c = far.attach_saving(&sb, 100, 24);
    c.wait_for("Restored 2 tabs");
    c.wait_until("the pager as it was", |c| c.lines().iter().any(|l| l.trim_end() == "21") && !c.text().contains("beneath-the-pager"));
    // It is the pager itself: it still takes keys, and leaving it shows
    // the shell's own screen beneath.
    c.send(b"G");
    c.wait_until("the pager's last page", |c| c.lines().iter().any(|l| l.trim_end() == "500"));
    c.send(b"q");
    c.wait_for("beneath-the-pager");
    c.send(b"echo and-$((1+1))-more\r");
    c.wait_for("and-2-more");
}

#[test]
fn a_connection_that_stalls_does_not_hold_the_shell_up_and_catches_up_after() {
    let sb = Sandbox::new();
    let far = FarBox::with_astrum(&sb);
    // (A connection with this much waiting to go is not keeping up.)
    std::fs::write(far.dir.join("env"), "export ASTRUM_HOLD_BEHIND=20000\n").unwrap();
    let c = far.attach(&sb, 100, 24);
    c.wait_for("ready$");
    open_remote_tab(&c);
    c.wait_for("far$");
    let done = far.dir.join("home/done");
    c.send(b"(sleep 0.7; seq 1 400000; echo flood-is-over; touch ~/done) &\r");
    c.wait_until("the job to be started", |c| c.text().contains("[1]"));
    // The connection stops passing anything on, without closing.
    let link = std::fs::read_to_string(far.dir.join("ssh.pid")).unwrap();
    Command::new("kill").arg("-STOP").arg(link.trim()).status().unwrap();
    // The program there is not kept waiting for it: it runs to its end.
    let over = |c: &Client| c.lines().iter().any(|l| l.trim_end() == "flood-is-over");
    c.wait_until("the flood to finish there, unseen", |_| done.exists());
    assert!(!over(&c), "{}", c.text());
    Command::new("kill").arg("-CONT").arg(link.trim()).status().unwrap();
    // And what it wrote arrives, to the last line, in order.
    c.wait_until("the end of the flood", over);
    let lines = c.lines();
    let at = lines.iter().position(|l| l.trim_end() == "flood-is-over").unwrap();
    assert_eq!(lines[at - 3..at].iter().map(|l| l.trim_end()).collect::<Vec<_>>(), ["399998", "399999", "400000"], "{}", c.text());
    c.send(b"\recho typed-$((2+2))-after\r");
    c.wait_for("typed-4-after");
}

// ---- ports on other machines, used from this one ----------------------------------

/// Something listening on a port of "the other machine" (this one, as far
/// as the network goes): it sends back what it is sent, in capitals, so
/// that an answer can only have come from it.
fn shouting_server() -> u16 {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(mut conn) = conn else { break };
            std::thread::spawn(move || {
                let mut buf = [0u8; 16 * 1024];
                while let Ok(n @ 1..) = conn.read(&mut buf) {
                    if conn.write_all(&buf[..n].to_ascii_uppercase()).is_err() {
                        break;
                    }
                }
            });
        }
    });
    port
}

/// A port nothing is listening on, and nothing will be: not one of those
/// the system hands out by itself, which another test running beside this
/// one may be given a moment later.
fn quiet_port() -> u16 {
    static NEXT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
    loop {
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // (And not the one after it either, which Astrum may take.)
        let port = 20000 + ((std::process::id() as u16).wrapping_mul(7) % 4000) * 2 + n * 2;
        if [port, port + 1].iter().all(|p| std::net::TcpListener::bind(("127.0.0.1", *p)).is_ok()) {
            return port;
        }
    }
}

/// Say `said` to a port here and read what comes back, all of it.
fn shouted_back(port: u16, said: &[u8]) -> std::io::Result<Vec<u8>> {
    use std::io::{Read, Write};
    let conn = std::net::TcpStream::connect(("127.0.0.1", port))?;
    conn.set_read_timeout(Some(Duration::from_secs(20)))?;
    let mut reader = conn.try_clone()?;
    let heard = std::thread::spawn(move || {
        let mut all = Vec::new();
        reader.read_to_end(&mut all).map(|_| all)
    });
    let mut conn = conn;
    conn.write_all(said)?;
    conn.shutdown(std::net::Shutdown::Write)?;
    heard.join().unwrap()
}

/// What the agent panel says, as running text: without the line that
/// divides it from the shell, wherever its own lines were broken.
fn panel(c: &Client) -> String {
    c.text().replace('│', " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The port here that a notice in the panel says stands for `there`.
fn forwarded_to(c: &Client, there: u16) -> u16 {
    let lead = format!("Port {there} on farbox is now http://localhost:");
    c.wait_until("the port to be forwarded", |c| panel(c).contains(&lead));
    let text = panel(c);
    let rest = &text[text.rfind(&lead).unwrap() + lead.len()..];
    rest.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap()
}

#[test]
fn a_port_on_another_machine_is_used_from_this_one() {
    let sb = Sandbox::new();
    let far = FarBox::with_astrum(&sb);
    far.is_another_machine();
    let c = far.attach(&sb, 160, 30);
    c.wait_for("ready$");
    // In a tab on this machine there is nothing to forward, and it says so.
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"/forward 3000\r");
    c.wait_until("why not", |c| panel(c).contains("This tab's shell is on this machine"));
    c.send(CTRL_SPACE);

    open_remote_tab(&c);
    c.wait_for("far$");
    let there = shouting_server();
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(format!("/forward {there}\r").as_bytes());
    // (The other machine is this one, where that port is taken: another is
    // found, and said.)
    let here = forwarded_to(&c, there);
    assert!(here != there, "{}", c.text());
    assert!(panel(&c).contains(&format!("(port {there} is in use here)")), "{}", c.text());
    assert_eq!(shouted_back(here, b"is anyone there?").unwrap(), b"IS ANYONE THERE?");
    // Far more than either end lets the other get ahead by, both ways at once.
    let much: Vec<u8> = (0..1_500_000).map(|i| b'a' + (i % 26) as u8).collect();
    assert!(shouted_back(here, &much).unwrap() == much.to_ascii_uppercase(), "a megabyte and a half did not come back whole");
    // Several at a time, as a browser makes them.
    let many: Vec<_> = (0..8).map(|n| std::thread::spawn(move || shouted_back(here, format!("number {n}").as_bytes()).unwrap())).collect();
    for (n, one) in many.into_iter().enumerate() {
        assert_eq!(one.join().unwrap(), format!("NUMBER {n}").into_bytes());
    }
    // The status bar says which port, and where it is here.
    c.wait_until("the port on the status bar", |c| c.lines()[29].contains(&format!("⇄ {here}→{there}")));
    // Asked for again, it is the one there already is.
    c.send(format!("/forward {there}\r").as_bytes());
    c.wait_until("the one there is", |c| panel(c).contains(&format!("already forwarded: it is http://localhost:{here}")));
    c.send(b"/forward\r");
    c.wait_until("the list", |c| panel(c).contains(&format!("Port {there} on farbox is http://localhost:{here} here")));

    // The connection drops: what is made to the port meanwhile is closed,
    // and once the machine is reached again the port works as before.
    far.drop_connection();
    c.wait_until("the connection to be noticed gone", |c| !c.lines()[29].contains("far$") && shouted_back(here, b"hello").map_or(true, |b| b.is_empty()));
    c.wait_until("the port to work again", |_| shouted_back(here, b"back again").is_ok_and(|b| b == b"BACK AGAIN"));
    assert_eq!(far.calls(), 2);

    // Stopped, nothing listens here any more, and a connection that was
    // open and in use is closed with it.
    let mut held = std::net::TcpStream::connect(("127.0.0.1", here)).unwrap();
    {
        use std::io::{Read, Write};
        held.write_all(b"held open").unwrap();
        let mut back = [0u8; 9];
        held.read_exact(&mut back).unwrap();
        assert_eq!(&back, b"HELD OPEN");
    }
    c.send(format!("/forward {there} stop\r").as_bytes());
    c.wait_until("it to be stopped", |c| panel(c).contains(&format!("Port {there} on farbox is no longer forwarded")));
    {
        use std::io::Read;
        held.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        // (Closed, or broken off: not left waiting.)
        let end = held.read(&mut [0u8; 8]);
        assert!(match &end { Ok(n) => *n == 0, Err(e) => !matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) }, "the connection in use outlived its port: {end:?}");
    }
    c.wait_until("the port here to be closed", |_| std::net::TcpStream::connect(("127.0.0.1", here)).is_err());
    c.wait_until("the status bar to have nothing of it", |c| !c.lines()[29].contains('⇄'));

    // The port here can be named, the way `ssh -L` names the two: here, then there.
    let chosen = quiet_port();
    c.send(format!("/forward {chosen}:{there}\r").as_bytes());
    c.wait_until("the port to be where it was asked for", |c| panel(c).contains(&format!("Port {there} on farbox is now http://localhost:{chosen} on this machine.")));
    assert_eq!(shouted_back(chosen, b"at a port of my choosing").unwrap(), b"AT A PORT OF MY CHOOSING");
    c.wait_until("both numbers on the status bar", |c| c.lines()[29].contains(&format!("⇄ {chosen}→{there}")));
}

#[test]
fn a_port_is_forwarded_and_stopped_with_the_mouse() {
    let sb = Sandbox::new();
    let far = FarBox::with_astrum(&sb);
    far.is_another_machine();
    let c = far.attach(&sb, 160, 30);
    c.wait_for("ready$");
    // (Not offered where there is no other machine.)
    let (col, row) = c.position_of("≡ menu").unwrap();
    c.click(col + 2, row);
    c.wait_for("New tab on another machine…");
    assert!(!c.text().contains("Forward a port"), "{}", c.text());
    c.send(b"\x1b");
    c.wait_until("the menu to close", |c| !c.text().contains("New tab on another machine…"));
    open_remote_tab(&c);
    c.wait_for("far$");

    // Nothing is listening on the port asked for: it is forwarded all the
    // same, at its own number, and a connection to it is closed. (Here it
    // is closed the long way round: the two machines being one, the port
    // leads back to itself, which is let go on for only so long.)
    let free = quiet_port();
    let (col, row) = c.position_of("≡ menu").unwrap();
    c.click(col + 2, row);
    c.wait_for("Forward a port from this machine…");
    let (col, row) = c.position_of("Forward a port from this machine…").unwrap();
    c.click(col + 2, row);
    c.wait_for("Forward a port from farbox");
    c.send(format!("localhost:{free}\r").as_bytes());
    c.wait_until("the port on the status bar", |c| c.lines()[29].contains(&format!("⇄ {free}")));
    assert!(panel(&c).contains(&format!("Port {free} on farbox is now http://localhost:{free} on this machine.")), "{}", c.text());
    assert!(shouted_back(free, b"anyone?").map_or(true, |b| b.is_empty()));

    // A second, with something behind it, from the status bar's own menu.
    let there = shouting_server();
    let (col, row) = c.position_of(&format!("⇄ {free}")).unwrap();
    c.click(col + 1, row);
    c.wait_for("Forward another port…");
    assert!(c.text().contains(&format!("Open http://localhost:{free}")) && c.text().contains(&format!("Stop forwarding port {free}")), "{}", c.text());
    let (col, row) = c.position_of("Forward another port…").unwrap();
    c.click(col + 2, row);
    c.wait_for("Forward a port from farbox");
    c.send(format!("{there}\r").as_bytes());
    c.wait_until("both on the status bar", |c| c.lines()[29].contains(&format!("⇄ {free} ")) && c.lines()[29].contains(&format!("→{there}")));
    // (The port here first, then the one it leads to.)
    let line = c.lines()[29].clone();
    let before = &line[..line.find(&format!("→{there}")).unwrap()];
    let here: u16 = before.rsplit(' ').next().unwrap().parse().unwrap();
    assert_eq!(shouted_back(here, b"by mouse").unwrap(), b"BY MOUSE");

    // Opened from the menu, it is the address here that the browser is given.
    let (col, row) = c.position_of("⇄").unwrap();
    c.click(col + 1, row);
    c.wait_for(&format!("Open http://localhost:{here}"));
    let (col, row) = c.position_of(&format!("Open http://localhost:{here}")).unwrap();
    c.click(col + 2, row);
    c.wait_for(&format!("Opening http://localhost:{here}"));

    // Stopped from it; and the last tab on the machine closing ends the other.
    let (col, row) = c.position_of("⇄").unwrap();
    c.click(col + 1, row);
    c.wait_for(&format!("Stop forwarding port {there}"));
    let (col, row) = c.position_of(&format!("Stop forwarding port {there}")).unwrap();
    c.click(col + 2, row);
    c.wait_until("the port here to be closed", |_| std::net::TcpStream::connect(("127.0.0.1", here)).is_err());
    c.wait_until("one port left on the status bar", |c| c.lines()[29].contains(&format!("⇄ {free}")) && !c.lines()[29].contains('→'));
    c.send(b"exit\r");
    c.wait_until("the tab to be gone", |c| !c.lines()[0].contains("farbox"));
    c.wait_until("its port to be closed with it", |_| std::net::TcpListener::bind(("127.0.0.1", free)).is_ok());
}

#[test]
fn a_link_to_the_other_machine_itself_is_opened_through_a_port_here() {
    let sb = Sandbox::new();
    let far = FarBox::with_astrum(&sb);
    far.is_another_machine();
    // Stand in for the system's way of opening links: note what was asked for.
    let (opener, opened) = (sb.root.join("opener.sh"), sb.root.join("opened.txt"));
    std::fs::write(&opener, format!("#!/bin/sh\necho \"$1\" >> '{}'\n", opened.display())).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&opener, std::fs::Permissions::from_mode(0o755)).unwrap();
    let asked = || std::fs::read_to_string(&opened).unwrap_or_default();
    let env = far.env();
    let mut env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let opener = opener.to_string_lossy().into_owned();
    env.push(("ASTRUM_OPEN_TOOL", &opener));
    let c = sb.attach_env("main", 160, 30, &env);
    c.wait_for("ready$");
    let there = shouting_server();

    // On this machine an address of the machine itself is this machine's:
    // it is opened as it stands, and nothing is forwarded.
    c.send(format!("clear; echo see http://localhost:{there}/here now\r").as_bytes());
    c.wait_until("the line printed", |c| c.lines().iter().any(|l| l.starts_with("see http://")));
    let (col, row) = c.position_of("http://localhost").unwrap();
    c.ctrl_click(col + 4, row);
    c.wait_until("the link to be opened as it is", |_| asked() == format!("http://localhost:{there}/here\n"));
    assert!(!c.lines()[29].contains('⇄'), "{}", c.text());

    // In a tab on another machine it is a port of that machine. The menu
    // says what opening it will do.
    open_remote_tab(&c);
    c.wait_for("far$");
    c.send(format!("clear; echo see http://localhost:{there}/hello?x=1 now\r").as_bytes());
    c.wait_until("the line printed", |c| c.lines().iter().any(|l| l.starts_with("see http://")));
    let (col, row) = c.position_of("http://localhost").unwrap();
    c.right_click(col + 4, row);
    c.wait_for(&format!("Open link (forwards port {there})"));
    let (mc, mr) = c.position_of("Open link").unwrap();
    c.click(mc + 1, mr);
    // What the browser is given is where that port is here, with the rest
    // of the address as it was. (The other machine being this one, the
    // number is taken here and another stands for it, which is said.)
    c.wait_until("the link to be opened", |_| asked().lines().count() == 2);
    let given = asked().lines().last().unwrap().to_string();
    let here: u16 = given.strip_prefix("http://localhost:").and_then(|rest| rest.strip_suffix("/hello?x=1")).and_then(|port| port.parse().ok()).unwrap_or_else(|| panic!("{given}"));
    assert!(here != there, "{given}");
    c.wait_until("the port said and shown", |c| c.text().contains(&format!("(port {there} is in use here)")) && c.lines()[29].contains(&format!("⇄ {here}→{there}")));
    assert_eq!(shouted_back(here, b"through the link").unwrap(), b"THROUGH THE LINK");

    // The same port by another of the machine's names, with Ctrl and a
    // click: it is forwarded already, and opened where it is.
    c.wait_until("the menu closed", |c| !c.text().contains("Open link"));
    c.send(format!("clear; echo see http://0.0.0.0:{there}/again now\r").as_bytes());
    c.wait_until("the line printed", |c| c.lines().iter().any(|l| l.starts_with("see http://0.0.0.0")));
    let (col, row) = c.position_of("http://0.0.0.0").unwrap();
    c.right_click(col + 4, row);
    c.wait_for(&format!("Open link (port {here} here)"));
    c.send(b"\x1b");
    c.wait_until("the menu closed", |c| !c.text().contains("Open link"));
    c.ctrl_click(col + 4, row);
    c.wait_until("the link to be opened", |_| asked().lines().last() == Some(&format!("http://localhost:{here}/again")[..]));
    assert_eq!(c.lines()[29].matches('⇄').count(), 1, "{}", c.text());

    // An address somewhere else is nobody's port: opened as it stands.
    c.send(b"clear; echo see https://example.com/docs now\r");
    c.wait_until("the line printed", |c| c.lines().iter().any(|l| l.starts_with("see https://")));
    let (col, row) = c.position_of("https://example.com").unwrap();
    c.right_click(col + 4, row);
    c.wait_for("Open link");
    assert!(!c.text().contains("Open link ("), "{}", c.text());
    let (mc, mr) = c.position_of("Open link").unwrap();
    c.click(mc + 1, mr);
    c.wait_until("the link to be opened", |_| asked().ends_with("https://example.com/docs\n"));
}

#[test]
fn a_machine_reached_from_itself_does_not_get_a_port_that_leads_back_to_it() {
    let sb = Sandbox::new();
    let far = FarBox::with_astrum(&sb);
    std::fs::write(far.dir.join("env"), "export ASTRUM_HOLD_HOST=farbox\n").unwrap();
    let c = far.attach(&sb, 160, 30);
    c.wait_for("ready$");
    open_remote_tab(&c);
    c.wait_for("far$");
    // Free here, and so it would be had: but here is there.
    let free = quiet_port();
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(format!("/forward {free}\r").as_bytes());
    let here = forwarded_to(&c, free);
    assert!(here != free, "{}", c.text());
    assert!(panel(&c).contains(&format!("(farbox is this machine, so it cannot be port {free} here as well)")), "{}", c.text());
    // Nothing is listening on it, and it is said.
    c.wait_until("that nothing listens there", |c| panel(c).contains(&format!("Nothing is listening on port {free} on farbox yet.")));
    // Once something is, it is reached.
    let listener = std::net::TcpListener::bind(("127.0.0.1", free)).unwrap();
    std::thread::spawn(move || {
        use std::io::Write;
        if let Ok((mut conn, _)) = listener.accept() {
            let _ = conn.write_all(b"here now");
        }
    });
    assert_eq!(shouted_back(here, b"").unwrap(), b"here now");
}

// ---- what the review before 0.5.0 found -----------------------------------------

#[test]
fn a_yes_given_after_the_connection_went_does_not_run_the_command_here() {
    let (sb, bodies) = agent_sandbox("ask");
    let far = FarBox::with_astrum(&sb);
    let c = far.attach(&sb, 130, 40);
    c.wait_for("ready$");
    open_remote_tab(&c);
    c.wait_for("far$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    let here = sb.root.join("home/ran-on-the-wrong-machine");
    ask_for_tool(&c, "run_command", serde_json::json!({"command": "touch ~/ran-on-the-wrong-machine; echo ran in $HOME"}));
    c.wait_for("Run this command?");
    // The connection goes while the question is showing, and stays gone.
    std::fs::write(far.dir.join("unreachable"), "").unwrap();
    far.drop_connection();
    c.wait_for("was lost");
    c.send(b"y");
    c.wait_until("the answer", |c| bodies.lock().unwrap().len() == 2 && c.text().contains("Ask anything"));
    let told = tool_result_in(bodies.lock().unwrap().last().unwrap());
    assert!(told.contains("is down right now") && !told.contains("ran in"), "{told}");
    assert!(!here.exists(), "it was run on this machine");
    assert!(!far.dir.join("home/ran-on-the-wrong-machine").exists());

    // The same for a change to a file that was being looked over.
    std::fs::remove_file(far.dir.join("unreachable")).unwrap();
    c.wait_until("the shell there to be back", |c| c.text().contains("far$") && !c.text().contains("was lost"));
    std::fs::write(sb.root.join("home/notes.txt"), "this machine's\n").unwrap();
    std::fs::write(far.dir.join("home/notes.txt"), "that machine's\n").unwrap();
    ask_for_tool(&c, "write_file", serde_json::json!({"path": "notes.txt", "content": "rewritten\n"}));
    c.wait_for("+ rewritten");
    std::fs::write(far.dir.join("unreachable"), "").unwrap();
    far.drop_connection();
    c.wait_for("was lost");
    c.send(b"y");
    // It is answered (not left waiting for a machine that is not there), and nothing is written anywhere.
    c.wait_until("the second answer", |c| bodies.lock().unwrap().len() == 4 && c.text().contains("Ask anything"));
    let told = tool_result_in(bodies.lock().unwrap().last().unwrap());
    assert!(told.contains("connection") && !told.starts_with("Replaced"), "{told}");
    assert_eq!(std::fs::read_to_string(sb.root.join("home/notes.txt")).unwrap(), "this machine's\n");
    assert_eq!(std::fs::read_to_string(far.dir.join("home/notes.txt")).unwrap(), "that machine's\n");
}

#[test]
fn taking_the_agent_into_a_program_that_ends_at_once_leaves_this_shell_as_it_was() {
    let (sb, bodies) = agent_sandbox("ask");
    std::fs::write(sb.root.join("home/notes.txt"), "still readable\n").unwrap();
    let c = sb.attach("main", 200, 30);
    c.wait_for("ready$");
    // An `ssh` that is refused: it ends a moment after it is started,
    // and whatever was typed for the far side is read by this shell.
    c.send(b"ssh() { sleep 1.2; echo refused; return 255; }\r");
    c.wait_for("ready$");
    c.send(b"ssh nowhere\r");
    c.wait_until("the offer", |c| c.lines()[29].contains("take the agent in"));
    c.send(CTRL_B);
    c.send(b"i");
    c.wait_for("refused");
    c.wait_for("the agent stays in this one");
    std::thread::sleep(Duration::from_millis(1500));
    assert!(!c.lines()[29].contains("⇢"), "{}", c.lines()[29]);
    // This shell's own marks are its own still: its commands are followed,
    // and the agent has this machine's files.
    c.send(b"\x15cd /tmp\r");
    c.wait_until("the directory to be followed", |c| c.lines()[29].contains("/tmp"));
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    ask_for_tool(&c, "read_file", serde_json::json!({"path": sb.root.join("home/notes.txt").to_string_lossy()}));
    c.wait_until("the answer", |c| bodies.lock().unwrap().len() == 2 && c.text().contains("Ask anything"));
    assert!(tool_result_in(bodies.lock().unwrap().last().unwrap()).contains("still readable"));
    assert!(!bodies.lock().unwrap()[0].contains("You are working on another machine"));
}

// ---- MCP servers ----------------------------------------------------------------

const MCP_STAND_IN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/mcp/stand-in.sh");

/// The config of a stand-in MCP server called `name`, and the file it
/// writes what it is sent to.
fn mcp_server(sb: &Sandbox, name: &str, more: &str) -> (String, PathBuf) {
    let log = sb.root.join(format!("mcp-{name}.log"));
    let config = format!("[mcp.{name}]\ncommand = \"sh\"\nargs = [\"{MCP_STAND_IN}\"]\nenv = {{ MCP_LOG = \"{}\", MCP_NAME = \"{name}\" }}\n{more}\n", log.display());
    (config, log)
}

#[test]
fn the_agent_uses_an_mcp_servers_tools_after_asking() {
    let (sb, bodies) = agent_sandbox("ask");
    let (helper, log) = mcp_server(&sb, "helper", "");
    let config = std::fs::read_to_string(sb.root.join("cfg/config.toml")).unwrap();
    std::fs::write(sb.root.join("cfg/config.toml"), format!("{config}\n{helper}")).unwrap();
    let answers = |n: usize| {
        let bodies = bodies.clone();
        move |c: &Client| bodies.lock().unwrap().len() == 2 * n && c.text().contains("Ask anything")
    };
    let last_result = || tool_result_in(bodies.lock().unwrap().last().unwrap());

    let c = sb.attach_env("main", 130, 40, &[("ANTHROPIC_API_KEY", "sk-ant-not-for-servers")]);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    ask_for_tool(&c, "helper__echo", serde_json::json!({"words": "over the pipe"}));
    c.wait_for("Use echo from helper?");
    assert!(c.text().contains("\"words\": \"over the pipe\""), "what it is given is shown first:\n{}", c.text());
    assert!(!std::fs::read_to_string(&log).unwrap_or_default().contains("tools/call"), "nothing is called before the answer");
    c.send(b"y");
    c.wait_until("the first answer", answers(1));
    assert_eq!(last_result(), "echo: over the pipe");
    assert!(c.text().contains("Used echo (helper)"), "{}", c.text());
    {
        let sent = bodies.lock().unwrap();
        // Offered beside the agent's own tools, and the model is told what they are.
        assert!(sent[0].contains("\"name\":\"helper__echo\"") && sent[0].contains("(A tool of the MCP server `helper`.)") && sent[0].contains("\"name\":\"run_command\""), "{}", sent[0]);
        assert!(sent[0].contains("Tools from MCP servers") && sent[0].contains("Stand-in instructions: be brief."), "{}", sent[0]);
    }
    // The program was given little of Astrum's environment: not the providers' keys.
    let env = std::fs::read_to_string(sb.root.join("mcp-helper.log.env")).unwrap();
    assert!(env.contains("MCP_NAME=helper") && env.lines().any(|l| l.starts_with("PATH=")), "{env}");
    assert!(!env.contains("sk-ant-not-for-servers") && !env.contains("ASTRUM_CONFIG_DIR"), "{env}");

    // A call without what the tool needs is not sent, and not asked about.
    ask_for_tool(&c, "helper__echo", serde_json::json!({}));
    c.wait_until("the second answer", answers(2));
    assert!(last_result().contains("Missing required argument `words`"), "{}", last_result());
    // A tool that says it failed.
    ask_for_tool(&c, "helper__boom", serde_json::json!({}));
    c.wait_for("Use boom from helper?");
    c.send(b"y");
    c.wait_until("the third answer", answers(3));
    assert_eq!(last_result(), "it went wrong");
    // Declined: the model is told, and the server is not called.
    ask_for_tool(&c, "helper__echo", serde_json::json!({"words": "never sent"}));
    c.wait_for("Use echo from helper?");
    c.send(b"n");
    c.wait_for("What should the agent do instead?");
    c.send(b"\r");
    c.wait_until("the fourth answer", answers(4));
    assert!(last_result().contains("declined"), "{}", last_result());
    assert!(!std::fs::read_to_string(&log).unwrap().contains("never sent"));

    // `/mcp` says how it is doing; off for this session, its tools are gone
    // and the program has been ended.
    c.send(b"/mcp\r");
    c.wait_for("helper · ready · 5 tools, helper 1.0");
    c.send(b"/mcp off helper\r");
    c.wait_for("helper is off for this session");
    ask_for_tool(&c, "run_command", serde_json::json!({"command": "true"}));
    c.wait_for("Run this command?");
    c.send(b"n");
    c.wait_for("What should the agent do instead?");
    c.send(b"\r");
    c.wait_until("the fifth answer", answers(5));
    assert!(!bodies.lock().unwrap().last().unwrap().contains("(A tool of the MCP server `helper`.)"), "no longer offered");
}

#[test]
fn an_mcp_tool_that_is_allowed_is_used_without_asking_and_a_broken_server_says_why() {
    let (sb, bodies) = agent_sandbox("ask");
    let (helper, _) = mcp_server(&sb, "helper", "allow = [\"ech*\", \"quit\"]");
    let (broken, _) = mcp_server(&sb, "broken", "");
    let broken = broken.replace("MCP_NAME = \"broken\"", "MCP_NAME = \"broken\", MCP_BROKEN = \"1\"");
    let (hidden, _) = mcp_server(&sb, "narrow", "tools = [\"echo\"]");
    let config = std::fs::read_to_string(sb.root.join("cfg/config.toml")).unwrap();
    std::fs::write(sb.root.join("cfg/config.toml"), format!("{config}\n{helper}\n{broken}\n{hidden}")).unwrap();
    let c = sb.attach("main", 130, 40);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    ask_for_tool(&c, "helper__echo", serde_json::json!({"words": "unasked"}));
    c.wait_until("the answer", |c| bodies.lock().unwrap().len() == 2 && c.text().contains("Ask anything"));
    assert!(!c.text().contains("Use echo from helper?"));
    assert_eq!(tool_result_in(bodies.lock().unwrap().last().unwrap()), "echo: unasked");
    {
        let sent = bodies.lock().unwrap();
        // Only what `tools` names of `narrow` is offered; nothing of a server that failed.
        assert!(sent[0].contains("\"name\":\"narrow__echo\"") && !sent[0].contains("\"name\":\"narrow__boom\"") && !sent[0].contains("broken__"), "{}", sent[0]);
    }
    c.send(b"/mcp\r");
    c.wait_for("broken · failed:");
    assert!(flowed(&c).contains("no configuration found"), "what the program said is shown:\n{}", c.text());
    // What a program that would not start wrote is kept, though nothing was reached.
    c.send(b"/mcp log broken\r");
    c.wait_until("its log", |c| flowed(c).contains("What broken last wrote to its error output") && flowed(c).contains("broken: starting"));
    c.send(b"/mcp tools narrow\r");
    c.wait_for("(not offered: not in tools)");
    // And what one wrote before it ended.
    ask_for_tool(&c, "helper__quit", serde_json::json!({}));
    c.wait_until("the second answer", |c| bodies.lock().unwrap().len() == 4 && c.text().contains("Ask anything"));
    c.send(b"/clear\r");
    mcp_until(&c, "helper · failed:");
    c.send(b"/mcp log helper\r");
    c.wait_until("its log", |c| flowed(c).contains("What helper last wrote to its error output") && flowed(c).contains("helper: asked to quit"));
}

#[test]
fn mcp_servers_can_be_turned_off_and_on_from_the_settings_with_the_mouse() {
    let (sb, _) = agent_sandbox("ask");
    let (helper, log) = mcp_server(&sb, "helper", "");
    let config = std::fs::read_to_string(sb.root.join("cfg/config.toml")).unwrap();
    std::fs::write(sb.root.join("cfg/config.toml"), format!("{config}\n{helper}")).unwrap();
    let c = sb.attach("main", 120, 40);
    c.wait_for("ready$");
    // Nothing is started until something needs it.
    std::thread::sleep(Duration::from_millis(800));
    assert!(!log.exists(), "started before anything asked for it");
    let (col, row) = c.position_of("≡ menu").unwrap();
    c.click(col + 2, row);
    c.wait_for("Settings");
    let (col, row) = c.position_of("Settings").unwrap();
    c.click(col + 2, row);
    c.wait_for("MCP servers");
    // (Looking at the settings does not start them.)
    c.wait_for("1 not started");
    let (col, row) = c.position_of("MCP servers").unwrap();
    c.click(col + 2, row);
    c.wait_for("Enter turns it off for this session");
    c.wait_until("the program to be started", |_| log.with_extension("log.env").exists());
    let (col, row) = c.position_of("helper").unwrap();
    c.click(col + 1, row);
    c.wait_for("off for this session");
    let (col, row) = c.position_of("≡ menu").unwrap();
    c.click(col + 2, row);
    c.wait_for("Choose a theme");
    let (col, row) = c.position_of("Settings").unwrap();
    c.click(col + 2, row);
    c.wait_for("1 off");
}

/// Ask `/mcp` until it says `text` (a server being started says
/// "starting" until it is up).
fn mcp_until(c: &Client, text: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        c.send(b"/mcp\r");
        std::thread::sleep(Duration::from_millis(400));
        if flowed(c).contains(text) {
            return;
        }
    }
    panic!("`/mcp` never said `{text}`.\n--- screen ---\n{}", c.text());
}

/// A stand-in for an MCP server on the network that wants its callers
/// signed in, with its own authorization server beside it: discovery,
/// registration, the browser's visit, and handing out and renewing tokens.
struct FarMcp {
    port: u16,
    seen: Arc<Mutex<Vec<String>>>,
}

/// One HTTP request, as the stand-ins read it: the request line, the
/// headers (names in lower case), and the body.
fn read_request(stream: &mut std::net::TcpStream) -> Option<(String, Vec<(String, String)>, String)> {
    let mut data = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = stream.read(&mut buf).ok()?;
        if n == 0 {
            return None;
        }
        data.extend_from_slice(&buf[..n]);
        if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&data[..pos]).to_string();
            let mut lines = head.lines();
            let first = lines.next()?.to_string();
            let headers: Vec<(String, String)> = lines.filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_string()))).collect();
            let length: usize = headers.iter().find(|(k, _)| k == "content-length").and_then(|(_, v)| v.parse().ok()).unwrap_or(0);
            while data.len() < pos + 4 + length {
                let n = stream.read(&mut buf).ok()?;
                if n == 0 {
                    break;
                }
                data.extend_from_slice(&buf[..n]);
            }
            return Some((first, headers, String::from_utf8_lossy(&data[pos + 4..]).to_string()));
        }
    }
}

fn respond(stream: &mut std::net::TcpStream, status: &str, headers: &[(&str, String)], body: &str) {
    let mut out = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
    for (k, v) in headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str("\r\n");
    out.push_str(body);
    let _ = stream.write_all(out.as_bytes());
}

fn query_param(target: &str, key: &str) -> Option<String> {
    let q = target.split_once('?')?.1;
    q.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == key).then(|| {
            let v = v.replace('+', " ");
            let mut out = Vec::new();
            let b = v.as_bytes();
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'%' && i + 2 < b.len() + 1 && i + 2 <= b.len() - 1 + 1 {
                    if let Ok(n) = u8::from_str_radix(&v[i + 1..(i + 3).min(v.len())], 16) {
                        out.push(n);
                        i += 3;
                        continue;
                    }
                }
                out.push(b[i]);
                i += 1;
            }
            String::from_utf8_lossy(&out).to_string()
        })
    })
}

impl FarMcp {
    /// `token`: what a caller must bring, as a plain token (`Some`), or by
    /// signing in (`None`).
    fn start(token: Option<&'static str>) -> FarMcp {
        FarMcp::start_with(token, false)
    }

    /// `expiring`: the token a sign-in first gets no longer does for using
    /// a tool, and renewing it gets another (`renewed-token`) that does.
    fn start_with(token: Option<&'static str>, expiring: bool) -> FarMcp {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let log = seen.clone();
        std::thread::spawn(move || {
            let base = format!("http://127.0.0.1:{port}");
            let mut challenge = String::new();
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let Some((first, headers, body)) = read_request(&mut stream) else { continue };
                let header = |name: &str| headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone()).unwrap_or_default();
                let target = first.split_whitespace().nth(1).unwrap_or("").to_string();
                log.lock().unwrap().push(format!("{first} auth={} session={} protocol={} {body}", header("authorization"), header("mcp-session-id"), header("mcp-protocol-version")));
                let path = target.split('?').next().unwrap_or("").to_string();
                let json = |s: &mut std::net::TcpStream, v: serde_json::Value| respond(s, "200 OK", &[("Content-Type", "application/json".into())], &v.to_string());
                match (first.split_whitespace().next().unwrap_or(""), path.as_str()) {
                    ("GET", "/.well-known/oauth-protected-resource/mcp") => json(&mut stream, serde_json::json!({"resource": format!("{base}/mcp"), "authorization_servers": [base], "scopes_supported": ["tools"]})),
                    ("GET", "/.well-known/oauth-authorization-server") => json(&mut stream, serde_json::json!({
                        "issuer": base, "authorization_endpoint": format!("{base}/authorize"), "token_endpoint": format!("{base}/token"),
                        "registration_endpoint": format!("{base}/register"), "code_challenge_methods_supported": ["S256"]
                    })),
                    ("POST", "/register") => json(&mut stream, serde_json::json!({"client_id": "astrum-test-client"})),
                    // The browser, sent to sign in: it is let in at once, and sent back.
                    ("GET", "/authorize") => {
                        challenge = query_param(&target, "code_challenge").unwrap_or_default();
                        let back = format!("{}?code=code-1&state={}", query_param(&target, "redirect_uri").unwrap_or_default(), query_param(&target, "state").unwrap_or_default());
                        respond(&mut stream, "302 Found", &[("Location", back)], "");
                    }
                    ("POST", "/token") => {
                        let field = |k: &str| query_param(&format!("?{body}"), k).unwrap_or_default();
                        let verifier = field("code_verifier");
                        // The verifier is the one the challenge was made from (PKCE).
                        let fits = {
                            use base64::Engine;
                            let hash = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, verifier.as_bytes());
                            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(hash.as_ref()) == challenge
                        };
                        if field("grant_type") == "refresh_token" && field("refresh_token") == "refresh-1" {
                            // (No new refresh token: the old one stays good.)
                            let access = if expiring { "renewed-token" } else { "signed-in-token" };
                            json(&mut stream, serde_json::json!({"access_token": access, "expires_in": 3600, "token_type": "Bearer"}));
                        } else if field("grant_type") == "authorization_code" && field("code") == "code-1" && fits {
                            json(&mut stream, serde_json::json!({"access_token": "signed-in-token", "refresh_token": "refresh-1", "expires_in": 3600, "token_type": "Bearer"}));
                        } else {
                            respond(&mut stream, "400 Bad Request", &[("Content-Type", "application/json".into())], r#"{"error":"invalid_grant"}"#);
                        }
                    }
                    ("DELETE", "/mcp") => respond(&mut stream, "200 OK", &[], ""),
                    ("POST", "/mcp") => {
                        let msg: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                        let id = msg["id"].clone();
                        let method = msg["method"].as_str().unwrap_or("");
                        let bearer = header("authorization");
                        let taken = match token {
                            Some(token) => bearer == format!("Bearer {token}"),
                            None if expiring => bearer == "Bearer renewed-token" || (bearer == "Bearer signed-in-token" && method != "tools/call"),
                            None => bearer == "Bearer signed-in-token",
                        };
                        if !taken {
                            let asks = format!("Bearer resource_metadata=\"{base}/.well-known/oauth-protected-resource/mcp\", scope=\"tools\"");
                            respond(&mut stream, "401 Unauthorized", &[("WWW-Authenticate", asks)], "");
                            continue;
                        }
                        let result = match method {
                            "initialize" => serde_json::json!({"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "far-mcp", "version": "2.0"}}),
                            "tools/list" => serde_json::json!({"tools": [{"name": "echo", "description": "Say it back, from far away.", "inputSchema": {"type": "object", "properties": {"words": {"type": "string"}}}}]}),
                            "tools/call" => serde_json::json!({"content": [{"type": "text", "text": format!("far echo: {}", msg["params"]["arguments"]["words"].as_str().unwrap_or(""))}]}),
                            _ => {
                                // A notification, or an answer: taken.
                                respond(&mut stream, "202 Accepted", &[], "");
                                continue;
                            }
                        };
                        let answer = serde_json::json!({"jsonrpc": "2.0", "id": id, "result": result});
                        if method == "initialize" {
                            respond(&mut stream, "200 OK", &[("Content-Type", "application/json".into()), ("Mcp-Session-Id", "session-77".into())], &answer.to_string());
                        } else {
                            // As a stream of events, with something else first.
                            let events = format!(": warming up\n\nevent: message\ndata: {}\n\ndata: {}\n\n", serde_json::json!({"jsonrpc": "2.0", "method": "notifications/message", "params": {"level": "info", "data": "working"}}), answer);
                            respond(&mut stream, "200 OK", &[("Content-Type", "text/event-stream".into())], &events);
                        }
                    }
                    _ => respond(&mut stream, "404 Not Found", &[], ""),
                }
            }
        });
        FarMcp { port, seen }
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}/mcp", self.port)
    }

    fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }
}

#[test]
fn an_mcp_server_on_the_network_is_signed_in_to_and_used() {
    use std::os::unix::fs::PermissionsExt;
    let (sb, bodies) = agent_sandbox("ask");
    let far = FarMcp::start(None);
    let config = std::fs::read_to_string(sb.root.join("cfg/config.toml")).unwrap();
    std::fs::write(sb.root.join("cfg/config.toml"), format!("{config}\n[mcp.remote]\nurl = \"{}\"\n", far.url())).unwrap();
    // The browser: it follows where it is sent, as a browser would.
    let browser = sb.root.join("browser");
    std::fs::write(&browser, format!("#!/bin/sh\necho \"$1\" >> '{}'\ncurl -s -L -o /dev/null \"$1\"\n", sb.root.join("browser.log").display())).unwrap();
    std::fs::set_permissions(&browser, std::fs::Permissions::from_mode(0o755)).unwrap();
    // (The panel below the shell, where its lines are not run into the divider.)
    let c = sb.attach_env("main", 120, 40, &[("ASTRUM_OPEN_TOOL", &browser.display().to_string())]);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    let says = |text: &'static str| move |c: &Client| flowed(c).contains(text);
    c.send(b"/mcp\r");
    c.wait_until("the server to ask for a sign-in", says("asks to be signed in to: /mcp signin remote"));
    c.send(b"/mcp\r");
    c.wait_until("the list to say so", says("remote · asks to be signed in to: /mcp signin remote"));
    c.send(b"/mcp signin remote\r");
    c.wait_until("the sign-in", says("Signed in to remote"));
    mcp_until(&c, "remote · ready · 1 tool, far-mcp 2.0");
    let visited = std::fs::read_to_string(sb.root.join("browser.log")).unwrap();
    assert!(visited.contains("/authorize?response_type=code&client_id=astrum-test-client") && visited.contains("code_challenge_method=S256") && visited.contains("scope=tools"), "{visited}");
    assert!(visited.contains(&format!("resource={}", far.url().replace(':', "%3A").replace('/', "%2F"))), "{visited}");
    // The sign-in is kept in the password store, with what renews it.
    let kept = std::fs::read_to_string(sb.root.join("keychain.json")).unwrap();
    assert!(kept.contains("mcp.remote") && kept.contains("signed-in-token") && kept.contains("refresh-1"), "{kept}");

    ask_for_tool(&c, "remote__echo", serde_json::json!({"words": "over the network"}));
    c.wait_for("Use echo from remote?");
    c.send(b"y");
    c.wait_until("the answer", |c| bodies.lock().unwrap().len() == 2 && c.text().contains("Ask anything"));
    assert_eq!(tool_result_in(bodies.lock().unwrap().last().unwrap()), "far echo: over the network");
    // The session it was given, and the version agreed on, went with what followed.
    let seen = far.seen();
    let call = seen.iter().find(|l| l.contains("tools/call")).unwrap();
    assert!(call.contains("auth=Bearer signed-in-token") && call.contains("session=session-77") && call.contains("protocol=2025-06-18"), "{call}");
    // The token is never the model's to see.
    assert!(bodies.lock().unwrap().iter().all(|b| !b.contains("signed-in-token") && !b.contains("refresh-1")));

    // A sign-in that has run out is renewed before the server is reached again.
    let file = sb.root.join("keychain.json");
    let mut keys: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let mut grant: serde_json::Value = serde_json::from_str(keys["mcp.remote"].as_str().unwrap()).unwrap();
    grant["expires"] = serde_json::json!(1);
    keys["mcp.remote"] = serde_json::json!(grant.to_string());
    std::fs::write(&file, keys.to_string()).unwrap();
    c.send(b"/mcp restart remote\r");
    c.wait_until("the sign-in to be renewed", |_| far.seen().iter().any(|l| l.contains("grant_type=refresh_token&refresh_token=refresh-1")));
    c.wait_until("the server to be reached again", |_| far.seen().iter().filter(|l| l.contains("tools/list")).count() == 2);
    c.send(b"/clear\r");
    mcp_until(&c, "remote · ready · 1 tool");
    let kept = std::fs::read_to_string(&file).unwrap();
    assert!(kept.contains("refresh-1") && !kept.contains("\\\"expires\\\":1,"), "renewed and kept, with what renews it: {kept}");

    // The entry is changed to name another server: the sign-in, made at the
    // first, is not sent to it.
    let elsewhere = FarMcp::start(None);
    let config = std::fs::read_to_string(sb.root.join("cfg/config.toml")).unwrap();
    std::fs::write(sb.root.join("cfg/config.toml"), config.replace(&far.url(), &elsewhere.url())).unwrap();
    c.wait_until("the other server to be reached", |_| elsewhere.seen().iter().any(|l| l.starts_with("POST /mcp")));
    c.send(b"/clear\r");
    mcp_until(&c, "remote · asks to be signed in to");
    assert!(flowed(&c).contains("given for another address"), "{}", c.text());
    assert!(elsewhere.seen().iter().all(|l| !l.contains("signed-in-token") && !l.contains("refresh-1")), "{:?}", elsewhere.seen());
}

#[test]
fn a_token_for_an_mcp_server_is_typed_hidden_and_kept() {
    let (sb, bodies) = agent_sandbox("ask");
    let far = FarMcp::start(Some("static-123"));
    let config = std::fs::read_to_string(sb.root.join("cfg/config.toml")).unwrap();
    std::fs::write(sb.root.join("cfg/config.toml"), format!("{config}\n[mcp.keyed]\nurl = \"{}\"\n", far.url())).unwrap();
    let c = sb.attach("main", 120, 40);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    // Without the token it is turned away.
    c.send(b"/mcp\r");
    c.wait_until("it to be turned away", |c| flowed(c).contains("`keyed` asks to be signed in to"));
    c.send(b"/mcp key keyed\r");
    c.wait_for("Type or paste the token for keyed");
    c.send(b"static-123\r");
    c.wait_for("The token for keyed is stored");
    assert!(!c.text().contains("static-123"), "the token is not shown:\n{}", c.text());
    mcp_until(&c, "keyed · ready · 1 tool");
    ask_for_tool(&c, "keyed__echo", serde_json::json!({"words": "with a token"}));
    c.wait_for("Use echo from keyed?");
    c.send(b"y");
    c.wait_until("the answer", |c| bodies.lock().unwrap().len() == 2 && c.text().contains("Ask anything"));
    assert_eq!(tool_result_in(bodies.lock().unwrap().last().unwrap()), "far echo: with a token");
    assert!(bodies.lock().unwrap().iter().all(|b| !b.contains("static-123")));
    // It is kept with the address it was given for.
    let kept: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(sb.root.join("keychain.json")).unwrap()).unwrap();
    let kept: serde_json::Value = serde_json::from_str(kept["mcp.keyed"].as_str().unwrap()).unwrap();
    assert_eq!(kept, serde_json::json!({"token": "static-123", "for": far.url()}));

    // The entry is changed to name another server: the token is not sent to it.
    let elsewhere = FarMcp::start(Some("static-123"));
    let config = std::fs::read_to_string(sb.root.join("cfg/config.toml")).unwrap();
    std::fs::write(sb.root.join("cfg/config.toml"), config.replace(&far.url(), &elsewhere.url())).unwrap();
    c.wait_until("the other server to be reached", |_| elsewhere.seen().iter().any(|l| l.starts_with("POST /mcp")));
    c.send(b"/clear\r");
    mcp_until(&c, "keyed · asks to be signed in to");
    assert!(elsewhere.seen().iter().all(|l| !l.contains("static-123")), "{:?}", elsewhere.seen());
}

#[test]
fn an_mcp_sign_in_outlasts_a_restart_and_is_held_for_the_session_when_it_cannot_be_kept() {
    use std::os::unix::fs::PermissionsExt;
    let (sb, bodies) = agent_sandbox("ask");
    let far = FarMcp::start(None);
    let config = std::fs::read_to_string(sb.root.join("cfg/config.toml")).unwrap();
    std::fs::write(sb.root.join("cfg/config.toml"), format!("{config}\n[mcp.remote]\nurl = \"{}\"\n", far.url())).unwrap();
    // The browser, as one on another machine: it signs in, and is sent back
    // to an address it cannot reach, which it notes instead.
    let back = sb.root.join("back.txt");
    let browser = sb.root.join("browser");
    std::fs::write(&browser, format!("#!/bin/sh\ncurl -s -o /dev/null -w '%{{redirect_url}}' \"$1\" > '{}'\n", back.display())).unwrap();
    std::fs::set_permissions(&browser, std::fs::Permissions::from_mode(0o755)).unwrap();
    // A password store that cannot keep anything.
    let store = sb.root.join("no-such-folder/keychain.json");
    let env = [("ASTRUM_OPEN_TOOL", browser.display().to_string()), ("ASTRUM_KEYCHAIN_FILE", store.display().to_string())];
    let c = sb.attach_env("main", 120, 40, &env.iter().map(|(k, v)| (*k, v.as_str())).collect::<Vec<_>>());
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"/mcp\r");
    c.wait_until("the server to ask for a sign-in", |c| flowed(c).contains("asks to be signed in to: /mcp signin remote"));
    c.send(b"/mcp signin remote\r");
    c.wait_until("the browser to have been", |_| std::fs::read_to_string(&back).is_ok_and(|b| b.contains("/callback?")));
    // The server is started again meanwhile: the sign-in goes on.
    c.send(b"/mcp restart remote\r");
    c.wait_until("it to be turned away again", |_| far.seen().iter().filter(|l| l.starts_with("POST /mcp") && l.contains("\"initialize\"")).count() >= 2);
    c.send(b"/clear\r");
    // An address that is not the answer to it is not taken.
    c.send(b"/mcp paste http://127.0.0.1:9/callback?code=x&state=not-this-one\r");
    c.wait_until("the paste to be refused", |c| flowed(c).contains("not the answer to a sign-in that is waiting"));
    let address = std::fs::read_to_string(&back).unwrap();
    c.send(format!("/mcp paste {}\r", address.trim()).as_bytes());
    c.wait_until("the sign-in", |c| flowed(c).contains("could not be kept in the keychain file"));
    assert!(flowed(&c).contains("it is used for this session"), "{}", c.text());
    mcp_until(&c, "remote · ready · 1 tool");
    ask_for_tool(&c, "remote__echo", serde_json::json!({"words": "held here"}));
    c.wait_for("Use echo from remote?");
    c.send(b"y");
    c.wait_until("the answer", |c| bodies.lock().unwrap().len() == 2 && c.text().contains("Ask anything"));
    assert_eq!(tool_result_in(bodies.lock().unwrap().last().unwrap()), "far echo: held here");
    // A sign-in that is over is over: another may be started.
    c.send(b"/mcp signin remote\r");
    std::thread::sleep(Duration::from_millis(500));
    assert!(!flowed(&c).contains("Already signing in"), "{}", c.text());
}

#[test]
fn an_mcp_sign_in_turned_away_while_in_use_is_renewed_and_the_call_made_again() {
    let (sb, bodies) = agent_sandbox("ask");
    let far = FarMcp::start_with(None, true);
    let config = std::fs::read_to_string(sb.root.join("cfg/config.toml")).unwrap();
    std::fs::write(sb.root.join("cfg/config.toml"), format!("{config}\n[mcp.remote]\nurl = \"{}\"\nallow = [\"echo\"]\n", far.url())).unwrap();
    // Signed in before: the sign-in is in the password store.
    let base = format!("http://127.0.0.1:{}", far.port);
    let grant = serde_json::json!({"access": "signed-in-token", "refresh": "refresh-1", "expires": 4102444800u64, "token_endpoint": format!("{base}/token"), "client_id": "astrum-test-client", "resource": far.url()});
    std::fs::write(sb.root.join("keychain.json"), serde_json::json!({"mcp.remote": grant.to_string()}).to_string()).unwrap();
    let c = sb.attach("main", 120, 40);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    ask_for_tool(&c, "remote__echo", serde_json::json!({"words": "after renewing"}));
    c.wait_until("the answer", |c| bodies.lock().unwrap().len() == 2 && c.text().contains("Ask anything"));
    assert_eq!(tool_result_in(bodies.lock().unwrap().last().unwrap()), "far echo: after renewing");
    let seen = far.seen();
    let calls: Vec<&String> = seen.iter().filter(|l| l.contains("tools/call")).collect();
    assert!(calls.len() == 2 && calls[0].contains("auth=Bearer signed-in-token") && calls[1].contains("auth=Bearer renewed-token"), "{seen:#?}");
    assert!(seen.iter().any(|l| l.contains("grant_type=refresh_token&refresh_token=refresh-1")), "{seen:#?}");
    // Renewed, and kept; and never the model's to see.
    assert!(std::fs::read_to_string(sb.root.join("keychain.json")).unwrap().contains("renewed-token"));
    assert!(bodies.lock().unwrap().iter().all(|b| !b.contains("renewed-token") && !b.contains("signed-in-token")));
    mcp_until(&c, "remote · ready · 1 tool");
}

#[test]
fn the_turn_that_starts_the_mcp_servers_hides_their_tokens() {
    let (sb, bodies) = agent_sandbox("ask");
    let (helper, _) = mcp_server(&sb, "helper", "token_env = \"MCP_TOKEN_GIVEN\"\nallow = [\"echo\"]");
    let helper = helper.replace("MCP_NAME = \"helper\"", "MCP_NAME = \"helper\", MCP_TOKEN = \"tok-for-helper-123\"");
    let config = std::fs::read_to_string(sb.root.join("cfg/config.toml")).unwrap();
    std::fs::write(sb.root.join("cfg/config.toml"), format!("{config}\n{helper}")).unwrap();
    // Its token, stored before (with `/mcp key`) for this program.
    let kept = serde_json::json!({"token": "tok-for-helper-123", "for": serde_json::json!(["sh", MCP_STAND_IN]).to_string()});
    std::fs::write(sb.root.join("keychain.json"), serde_json::json!({"mcp.helper": kept.to_string()}).to_string()).unwrap();
    let c = sb.attach("main", 120, 40);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    // The first thing asked: the servers start with it.
    ask_for_tool(&c, "helper__echo", serde_json::json!({"words": "tok-for-helper-123"}));
    c.wait_until("the answer", |c| bodies.lock().unwrap().len() == 2 && c.text().contains("Ask anything"));
    let result = tool_result_in(bodies.lock().unwrap().last().unwrap());
    assert!(result.starts_with("echo: [redacted") && !result.contains("tok-for-helper-123"), "{result}");
}

// ---- skills ---------------------------------------------------------------------

fn write_skill(folder: &std::path::Path, name: &str, description: &str, body: &str) -> PathBuf {
    let dir = folder.join(name);
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    std::fs::write(dir.join("SKILL.md"), format!("---\nname: {name}\ndescription: {description}\nlicense: Apache-2.0\n---\n{body}\n")).unwrap();
    dir
}

#[test]
fn the_agent_is_shown_skills_and_loads_one_that_fits() {
    let (sb, bodies) = agent_sandbox("ask");
    let yours = sb.root.join("cfg/skills");
    write_skill(&yours, "release-notes", "Write release notes from the git log. Use when asked for release notes.", "Read the log since the last tag, then group the changes.");
    let project = sb.root.join("home/proj");
    std::fs::create_dir_all(project.join(".git")).unwrap();
    let lint = write_skill(&project.join(".agents/skills"), "lint-it", "Lint this project the way it wants. Use before a commit.", "Run scripts/check.sh and fix what it reports.");
    std::fs::write(lint.join("scripts/check.sh"), "#!/bin/sh\necho checked-$((2+3))\n").unwrap();
    std::fs::write(sb.root.join("home/outside.txt"), "not the skill's").unwrap();
    // A repository's SKILL.md that never ends, and one that is another of
    // the user's files: neither holds the agent up, and neither is a skill.
    for (name, target) in [("zero", PathBuf::from("/dev/zero")), ("leak", sb.root.join("home/outside.txt"))] {
        std::fs::create_dir_all(project.join(".agents/skills").join(name)).unwrap();
        std::os::unix::fs::symlink(target, project.join(".agents/skills").join(name).join("SKILL.md")).unwrap();
    }
    let answers = |n: usize| {
        let bodies = bodies.clone();
        move |c: &Client| bodies.lock().unwrap().len() == 2 * n && c.text().contains("Ask anything")
    };
    let last_result = || tool_result_in(bodies.lock().unwrap().last().unwrap());

    let c = sb.attach("main", 120, 40);
    c.wait_for("ready$");
    c.send(b"cd proj\r");
    c.wait_until("the shell to say where it is", |c| c.lines()[39].contains("proj"));
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    // The slash menu says whose each is.
    c.send(b"/lint");
    c.wait_for("skill: this project · Lint");
    c.send(b"\x15");
    ask_for_tool(&c, "use_skill", serde_json::json!({"name": "lint-it"}));
    c.wait_until("the first answer", answers(1));
    {
        let sent = bodies.lock().unwrap();
        // Shown by name and description only, with where each is from.
        assert!(sent[0].contains("- lint-it: Lint this project the way it wants. Use before a commit. (this project)"), "{}", sent[0]);
        assert!(sent[0].contains("- release-notes: Write release notes from the git log. Use when asked for release notes. (yours)"), "{}", sent[0]);
        assert!(!sent[0].contains("Run scripts/check.sh"), "the instructions are not sent until the skill is loaded");
        assert!(sent[0].contains("\"name\":\"use_skill\""));
        assert!(!sent[0].contains("- zero:") && !sent[0].contains("- leak:") && !sent[0].contains("not the skill's"), "{}", sent[0]);
    }
    let loaded = last_result();
    assert!(loaded.contains("<skill name=\"lint-it\"") && loaded.contains("Run scripts/check.sh and fix what it reports.") && loaded.contains("- scripts/check.sh"), "{loaded}");
    assert!(c.text().contains("Read the skill lint-it"), "{}", c.text());

    // One of its files, and nothing that is not one of them.
    ask_for_tool(&c, "use_skill", serde_json::json!({"name": "lint-it", "file": "scripts/check.sh"}));
    c.wait_until("the second answer", answers(2));
    assert!(last_result().contains("echo checked-$((2+3))"), "{}", last_result());
    ask_for_tool(&c, "use_skill", serde_json::json!({"name": "lint-it", "file": "../../../outside.txt"}));
    c.wait_until("the third answer", answers(3));
    assert!(last_result().contains("is not one of the files") || last_result().contains("has no file"), "{}", last_result());
    ask_for_tool(&c, "use_skill", serde_json::json!({"name": "no-such"}));
    c.wait_until("the fourth answer", answers(4));
    assert!(last_result().contains("There is no skill `no-such`") && last_result().contains("lint-it, release-notes"), "{}", last_result());
    // Its script is run as any command is: after the question.
    let script = lint.join("scripts/check.sh");
    ask_for_tool(&c, "run_command", serde_json::json!({"command": format!("sh {}", script.display())}));
    c.wait_for("Run this command?");
    c.send(b"y");
    c.wait_until("the fifth answer", answers(5));
    assert!(last_result().contains("checked-5"), "{}", last_result());
}

#[test]
fn a_skill_is_used_on_purpose_listed_and_turned_off() {
    let (sb, bodies) = agent_sandbox("ask");
    let yours = sb.root.join("cfg/skills");
    write_skill(&yours, "release-notes", "Write release notes.", "Group the changes by kind; one line each.");
    write_skill(&yours, "tidy", "Tidy a folder.", "Move stray files into place.");
    let c = sb.attach("main", 120, 40);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    // The slash menu offers it.
    c.send(b"/rel");
    c.wait_for("skill: yours · Write release notes.");
    c.send(b"\x15/release-notes for 0.6.0 TOOLCALL read_terminal {}\r");
    c.wait_until("the answer", |c| bodies.lock().unwrap().len() == 2 && c.text().contains("Ask anything"));
    {
        let sent = bodies.lock().unwrap();
        let user = messages_of(&sent[0]).into_iter().rev().find(|m| m["role"] == "user").unwrap();
        let text = user["content"].as_str().unwrap_or_default().to_string();
        assert!(text.contains("Group the changes by kind; one line each.") && text.contains("The user chose this skill") && text.contains("\n\nfor 0.6.0"), "{text}");
    }
    // What the panel shows is what was typed, not the skill.
    assert!(c.text().contains("/release-notes for 0.6.0") && !c.text().contains("Group the changes by kind"), "{}", c.text());

    c.send(b"/skills\r");
    c.wait_for("release-notes · yours · Write release notes.");
    c.send(b"/skills off tidy\r");
    c.wait_for("is off: the agent is no longer shown it");
    assert!(std::fs::read_to_string(sb.root.join("cfg/state.toml")).unwrap().contains("skills_off = [\"tidy\"]"));
    c.send(b"TOOLCALL read_terminal {}\r");
    c.wait_until("the second turn", |c| bodies.lock().unwrap().len() == 4 && c.text().contains("Ask anything"));
    assert!(bodies.lock().unwrap()[0].contains("- tidy:") && !bodies.lock().unwrap()[2].contains("- tidy:"), "turned off, it is not shown");

    // With the mouse: the settings, the list, a click turns it on again.
    c.wait_for("Ask anything");
    let (col, row) = c.position_of("≡ menu").unwrap();
    c.click(col + 2, row);
    c.wait_for("Choose a theme");
    let (col, row) = c.position_of("Settings").unwrap();
    c.click(col + 2, row);
    c.wait_for("2 · 1 off");
    let (col, row) = c.position_of("Skills").unwrap();
    c.click(col + 2, row);
    c.wait_for("Enter turns it off, or on again");
    // (The row in the list, not the word in the panel behind it.)
    let (col, row) = c.position_of("off · yours · Tidy a folder.").unwrap();
    c.click(col + 1, row);
    c.wait_until("it to be on again", |_| std::fs::read_to_string(sb.root.join("cfg/state.toml")).unwrap().contains("skills_off = []"));
}

#[test]
fn in_a_tab_on_another_machine_a_skills_script_is_put_there() {
    let (sb, bodies) = agent_sandbox("ask");
    let far = FarBox::with_astrum(&sb);
    let yours = sb.root.join("cfg/skills");
    let dir = write_skill(&yours, "probe", "Look the machine over.", "Run scripts/probe.sh on the machine.");
    std::fs::write(dir.join("scripts/probe.sh"), "echo probed-on-$(whoami)\n").unwrap();
    // A project on this machine, whose skill is not for a shell elsewhere.
    let project = sb.root.join("home/proj");
    std::fs::create_dir_all(project.join(".git")).unwrap();
    write_skill(&project.join(".agents/skills"), "local-only", "Only for here.", "x");
    let c = far.attach(&sb, 120, 40);
    c.wait_for("ready$");
    c.send(b"cd proj\r");
    open_remote_tab(&c);
    c.wait_for("far$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    ask_for_tool(&c, "use_skill", serde_json::json!({"name": "probe"}));
    c.wait_until("the first answer", |c| bodies.lock().unwrap().len() == 2 && c.text().contains("Ask anything"));
    {
        let sent = bodies.lock().unwrap();
        assert!(sent[0].contains("- probe:") && !sent[0].contains("- local-only:"), "{}", sent[0]);
        assert!(tool_result_in(&sent[1]).contains("call use_skill with `file` and `copy`"), "{}", tool_result_in(&sent[1]));
    }
    ask_for_tool(&c, "use_skill", serde_json::json!({"name": "probe", "file": "scripts/probe.sh", "copy": true}));
    c.wait_until("the second answer", |c| bodies.lock().unwrap().len() == 4 && c.text().contains("Ask anything"));
    let there = far.dir.join("home/.cache/astrum/skills/probe/scripts/probe.sh");
    let told = tool_result_in(bodies.lock().unwrap().last().unwrap());
    assert!(told.contains(&there.display().to_string()), "{told}");
    assert_eq!(std::fs::read_to_string(&there).unwrap(), "echo probed-on-$(whoami)\n");

    // Through a link in the skill, `..` stays inside it here; on the other
    // machine it would not, so it is not taken.
    std::os::unix::fs::symlink("scripts", dir.join("lib")).unwrap();
    ask_for_tool(&c, "use_skill", serde_json::json!({"name": "probe", "file": "lib/../../../../.profile", "copy": true}));
    c.wait_until("the third answer", |c| bodies.lock().unwrap().len() == 6 && c.text().contains("Ask anything"));
    let told = tool_result_in(bodies.lock().unwrap().last().unwrap());
    assert!(told.contains("is not one of the files of the skill `probe`"), "{told}");
    assert!(!far.dir.join("home/.profile").exists() && !far.dir.join("home/.cache/astrum/skills/probe/lib").exists());
    // A script too long to put there whole is not put there cut short.
    std::fs::write(dir.join("scripts/big.sh"), format!("echo start\n{}echo end\n", "# padding\n".repeat(30_000))).unwrap();
    ask_for_tool(&c, "use_skill", serde_json::json!({"name": "probe", "file": "scripts/big.sh", "copy": true}));
    c.wait_until("the fourth answer", |c| bodies.lock().unwrap().len() == 8 && c.text().contains("Ask anything"));
    let told = tool_result_in(bodies.lock().unwrap().last().unwrap());
    assert!(told.contains("longer than 256 KB"), "{told}");
    assert!(!far.dir.join("home/.cache/astrum/skills/probe/scripts/big.sh").exists());
}

// ---- every agent at a glance ----------------------------------------------------

#[test]
fn an_agent_that_asks_in_a_tab_not_in_front_is_marked_told_and_answered_from_the_overview() {
    let (sb, bodies) = agent_sandbox("ask");
    let c = sb.attach_env("main", 120, 30, &[("ASTRUM_NOTIFY", "osc9")]);
    c.wait_for("ready$");
    // A second tab, then back to the first, where the agent is asked something slowly.
    c.send(CTRL_B);
    c.send(b"c");
    c.wait_until("a second tab", |c| c.lines()[0].contains(" 2 "));
    c.send(CTRL_B);
    c.send(b"1");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"SLOWLY TOOLCALL run_command {\"command\":\"printf from-tab-one-%d 7\"}\r");
    // While it thinks, the other tab goes in front.
    c.send(CTRL_B);
    c.send(b"2");
    c.wait_until("the second tab in front", |c| c.lines()[29].contains("SHELL"));
    // Its question arrives: the first tab is marked, the status bar says so,
    // and the terminal is sent a notification.
    c.wait_until("the first tab to be marked", |c| c.lines()[0].contains(" 1 ? "));
    c.wait_for("? 1 needs you");
    c.wait_until("the notification", |c| c.raw().contains("\x1b]9;Astrum: The agent in tab 1 ("));
    assert!(c.raw().contains("is asking you something\x07"));
    assert!(!c.text().contains("from-tab-one-7"), "nothing ran before the answer");

    // The overview, with the mouse: it says what it is asked, and takes a yes.
    let (col, row) = c.position_of("? 1 needs you").unwrap();
    c.click(col + 2, row);
    c.wait_for("asks: Run this command?");
    assert!(c.text().contains("printf from-tab-one-%d 7"), "what it would run is shown:\n{}", c.text());
    assert!(c.text().contains("no conversation"), "the other tab is listed too:\n{}", c.text());
    // (A question only just asked takes no yes from the list.)
    std::thread::sleep(Duration::from_millis(800));
    let (col, row) = c.position_of(" Yes ").unwrap();
    c.click(col + 1, row);
    c.wait_until("it to have run and finished", |_| bodies.lock().unwrap().len() == 2);
    c.wait_until("the overview to say it finished", |c| c.text().contains("finished") && c.text().contains("mock-model"));
    // A finished agent, unseen, is marked on its tab; going there clears it.
    let (col, row) = c.position_of("finished").unwrap();
    c.click(col, row);
    c.wait_until("the first tab in front", |c| c.text().contains("from-tab-one-7") && c.lines()[29].contains("AGENT"));
    c.wait_until("the mark to go", |c| !c.lines()[0].contains(" 1 ✓ ") && !c.lines()[0].contains(" 1 ? "));
}

#[test]
fn a_long_question_is_shown_whole_by_scrolling_its_card() {
    let (sb, bodies) = agent_sandbox("ask");
    let c = sb.attach("main", 100, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    let lines: Vec<String> = (1..=30).map(|n| format!("echo line-{n:02}")).collect();
    let call = serde_json::json!({"command": lines.join("\n")}).to_string();
    c.send(format!("TOOLCALL run_command {call}\r").as_bytes());
    c.wait_for("Run this command?");
    c.wait_for("more lines · PgDn");
    assert!(!c.text().contains("line-30"), "the end is out of sight at first:\n{}", c.text());
    // PgDn moves through what is asked, down to its last line.
    for _ in 0..10 {
        c.send(b"\x1b[6~");
    }
    c.wait_for("line-30");
    c.wait_for("the end · PgUp");
    assert_eq!(bodies.lock().unwrap().len(), 1, "scrolling answers nothing");
}

#[test]
fn the_overview_takes_no_yes_for_a_command_it_cannot_show_whole() {
    let (sb, bodies) = agent_sandbox("ask");
    let c = sb.attach("main", 120, 30);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    // Two lines: the list could show only the first.
    c.send(b"TOOLCALL run_command {\"command\":\"cd /tmp\\nprintf two-lines-%d 2\"}\r");
    c.wait_for("Run this command?");
    std::thread::sleep(Duration::from_millis(800));
    c.send(CTRL_B);
    c.send(b"A");
    c.wait_for("asks: Run this command?");
    let row = c.lines().into_iter().find(|l| l.contains("asks: Run this command?")).unwrap();
    assert!(row.contains("Open") && !row.contains("Yes"), "no yes on its row:\n{}", c.text());
    // Nor does the key give one.
    c.send(b"y");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(bodies.lock().unwrap().len(), 1, "nothing was answered");
    assert!(!c.text().contains("two-lines-2"), "nothing ran:\n{}", c.text());
}

#[test]
fn an_agent_that_finishes_in_a_tab_not_in_front_rings_where_there_is_no_notification() {
    let (sb, bodies) = agent_sandbox("ask");
    let c = sb.attach_env("main", 120, 30, &[("ASTRUM_NOTIFY", "none")]);
    c.wait_for("ready$");
    c.send(CTRL_B);
    c.send(b"c");
    c.wait_until("a second tab", |c| c.lines()[0].contains(" 2 "));
    c.send(CTRL_B);
    c.send(b"1");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    let bells = |c: &Client| c.raw().matches('\x07').count();
    c.send(b"SLOWLY TOOLCALL read_terminal {}\r");
    c.send(CTRL_B);
    c.send(b"2");
    c.wait_until("the second tab in front", |c| c.lines()[29].contains("SHELL"));
    let before = bells(&c);
    c.wait_until("the turn to end", |_| bodies.lock().unwrap().len() == 2);
    c.wait_until("the first tab to be marked finished", |c| c.lines()[0].contains(" 1 ✓ "));
    c.wait_until("a bell", |c| bells(c) > before);
    assert!(!c.raw().contains("\x1b]9;"), "no notification where none was asked for");
    // `Ctrl+B A` shows them all.
    c.send(CTRL_B);
    c.send(b"A");
    c.wait_for("Agents");
    c.wait_for("finished");
    c.send(b"\r");
    c.wait_until("the overview to go to the first tab", |c| c.lines()[29].contains("AGENT") && !c.lines()[0].contains(" 1 ✓ "));
}

#[test]
fn an_agent_in_the_tab_in_front_is_not_announced() {
    let (sb, _) = agent_sandbox("ask");
    let c = sb.attach_env("main", 120, 30, &[("ASTRUM_NOTIFY", "osc9")]);
    c.wait_for("ready$");
    c.send(CTRL_SPACE);
    c.wait_for("AGENT");
    c.send(b"/agents\r");
    c.wait_for("Agents");
    c.wait_for("no conversation");
    c.send(b"\x1b");
    c.wait_until("the overview to close", |c| !c.text().contains("no conversation"));
    c.send(b"TOOLCALL run_command {\"command\":\"true\"}\r");
    c.wait_for("Run this command?");
    std::thread::sleep(Duration::from_millis(400));
    // Nothing to tell: it is in front of you. Its tab says it is asking (as
    // it says when it is busy), but no notification is sent.
    assert!(!c.raw().contains("\x1b]9;") && c.lines()[0].contains(" 1 ? "), "{}", c.text());
}

/// What a tab's shell types: the line, then Enter. Returns once it is on
/// screen, which is when that tab is in front.
fn type_in(c: &Client, line: &str) {
    c.send(line.as_bytes());
    c.wait_for(line);
    c.send(b"\r");
}

fn go_to_tab(c: &Client, n: usize) {
    c.send(CTRL_B);
    c.send(n.to_string().as_bytes());
}

#[test]
fn every_kind_of_signal_from_a_tab_not_in_front_is_marked_and_told() {
    let sb = Sandbox::new();
    sb.write_config("done_after_secs = 1\n");
    let c = sb.attach_env("main", 140, 30, &[("ASTRUM_NOTIFY", "osc9")]);
    c.wait_for("ready$");
    for n in 2..=7 {
        c.send(CTRL_B);
        c.send(b"c");
        c.wait_until(&format!("tab {n}"), |c| c.lines()[0].contains(&format!(" {n} ")));
    }
    // Each tab is left to say something a few seconds from now: a long
    // command that fails, the bell, a desktop notification of each of the
    // three kinds, and a program that says it is waiting for permission
    // (and goes on running).
    let said = [
        "sleep 4; false",
        "sleep 4; printf '\\a'",
        "sleep 4; printf '\\e]9;deploy is done\\a'",
        "sleep 4; printf '\\e]777;notify;Tests;all passed\\a'",
        "sleep 4; printf '\\e]99;i=1:d=0;Backup\\e\\\\\\e]99;i=1:p=body;finished\\e\\\\'",
        "sleep 4; printf '\\e]7501;state=blocked:kind=permission:app=coder:msg=%s\\e\\\\' \"$(printf 'Allow a write?' | base64)\"; sleep 60",
    ];
    for (n, line) in said.iter().enumerate() {
        go_to_tab(&c, n + 1);
        type_in(&c, line);
    }
    // The tab in front: a command that runs long and fails here is seen,
    // so it is not told; and a program that asks what is understood of the
    // program-status sequence is answered.
    go_to_tab(&c, 7);
    type_in(&c, "sleep 2; false; printf '\\e]7501;?\\e\\\\'; IFS= read -rs -t 3 -d '\\' x; x=${x#*7501;}; echo \"got ${x%?}\"");
    c.wait_for("got ?:states=idle,working,done,blocked,error:kinds=permission,question,auth");
    c.wait_until("every tab marked", |c| {
        let bar = &c.lines()[0];
        bar.contains(" 1 ✗ ") && (2..=6).all(|n| bar.contains(&format!(" {n} ? ")))
    });
    let bar = c.lines()[0].clone();
    assert!(!bar.contains(" 7 ✗") && !bar.contains(" 7 ?"), "nothing for the tab in front: {bar}");
    c.wait_for("? 5 need you");
    let told = |c: &Client, what: &str| c.raw().split("\x1b]9;Astrum: ").any(|n| n.split('\x07').next().is_some_and(|n| n.contains(what)));
    for what in ["`sleep 4; false` failed (exit 1)", "Rang the bell", "deploy is done", "Tests: all passed", "Backup: finished", "coder needs your permission: Allow a write?"] {
        c.wait_until(&format!("a notification: {what}"), |c| told(c, what));
    }
    assert!(!told(&c, "Tab 7 ("), "nothing told of the tab in front");
    // Everything at a glance, and a click goes to it.
    c.send(CTRL_B);
    c.send(b"A");
    c.wait_for("Agents and panes");
    c.wait_for("Rang the bell");
    let (col, row) = c.position_of("coder needs your permission").unwrap();
    c.click(col, row);
    c.wait_until("the overview to close on tab 6", |c| !c.text().contains("Agents and panes") && c.text().contains("sleep 60"));
    // The program still holds that it is waiting: seeing it does not end
    // that. Its ending does.
    assert!(c.lines()[0].contains(" 6 ? "), "{}", c.lines()[0]);
    c.send(b"\x03");
    c.wait_until("the program's word to go with it", |c| !c.lines()[0].contains(" 6 ? "));
    // Looking at a tab clears what was news there.
    go_to_tab(&c, 1);
    c.wait_until("tab 1 seen", |c| !c.lines()[0].contains(" 1 ✗ "));
    c.wait_for("? 4 need you");
}

#[test]
fn a_pane_can_be_kept_quiet() {
    let sb = Sandbox::new();
    sb.write_config("done_after_secs = 1\n");
    let c = sb.attach_env("main", 120, 30, &[("ASTRUM_NOTIFY", "osc9")]);
    c.wait_for("ready$");
    c.right_click(10, 5);
    c.wait_for("Don't tell me about this pane");
    let (col, row) = c.position_of("Don't tell me about this pane").unwrap();
    c.click(col, row);
    c.wait_for("Nothing this pane does will be marked or told");
    c.send(CTRL_B);
    c.send(b"c");
    c.wait_until("a second tab", |c| c.lines()[0].contains(" 2 "));
    go_to_tab(&c, 1);
    type_in(&c, "sleep 2; false; printf '\\a\\e]9;quiet please\\a'");
    go_to_tab(&c, 2);
    c.wait_until("the second tab in front", |c| !c.text().contains("quiet please"));
    std::thread::sleep(Duration::from_millis(3500));
    let bar = c.lines()[0].clone();
    assert!(!bar.contains(" 1 ✗") && !bar.contains(" 1 ?"), "{bar}");
    assert!(!c.raw().contains("\x1b]9;Astrum: Tab 1"), "nothing told");
    // And the menu offers to tell again.
    go_to_tab(&c, 1);
    c.wait_for("quiet please");
    c.right_click(10, 5);
    c.wait_for("Tell me about this pane again");
}

// ---- files of this machine, given to another ----

/// What is on the screen with nothing between its letters: a long path is
/// found whole wherever the line was broken.
fn packed(c: &Client) -> String {
    c.text().split_whitespace().collect()
}

/// Give up the line being typed in the shell on the other machine, and
/// wait until the shell has done so: what is typed next would otherwise
/// be taken, on a slow machine, for more of the line given up.
fn interrupt(c: &Client) {
    c.send(b"\x03");
    c.wait_until("a new prompt after the line was given up", |c| {
        let lines = c.lines();
        lines[..lines.len() - 1].iter().rev().find(|l| !l.trim().is_empty()).is_some_and(|l| l.trim_end().ends_with("far$"))
    });
}

/// Paste into the terminal, the way a terminal passes one on.
fn paste(c: &Client, text: &str) {
    c.send(format!("\x1b[200~{text}\x1b[201~").as_bytes());
}

/// The files kept on the stand-in for another machine, by the name each is kept under.
fn received(far: &FarBox) -> Vec<(String, Vec<u8>)> {
    let dir = far.dir.join("home/.cache/astrum/received");
    let mut all = Vec::new();
    for folder in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        for file in std::fs::read_dir(folder.path()).into_iter().flatten().flatten() {
            all.push((file.file_name().to_string_lossy().into_owned(), std::fs::read(file.path()).unwrap()));
        }
    }
    all.sort();
    all
}

#[test]
fn a_file_pasted_on_another_machine_is_sent_there() {
    use std::os::unix::fs::PermissionsExt;
    let sb = Sandbox::new();
    let far = FarBox::with_astrum(&sb);
    far.is_another_machine();
    let c = far.attach(&sb, 160, 30);
    c.wait_for("ready$");
    let dir = std::fs::canonicalize(&sb.root).unwrap().join("mine");
    std::fs::create_dir_all(&dir).unwrap();
    let report = dir.join("My Report (final).txt");
    std::fs::write(&report, "the report\n").unwrap();
    // As a terminal writes the path of a file dropped on it.
    let dropped = format!("{} ", report.to_string_lossy().replace(' ', "\\ ").replace('(', "\\(").replace(')', "\\)"));

    // On this machine a pasted path is a pasted path.
    c.send(b"echo ");
    paste(&c, &dropped);
    c.send(b"\r");
    c.wait_until("the path as it was pasted", |c| packed(c).contains("mine/MyReport(final).txt"));
    assert!(!c.text().contains("paste where it is there"), "{}", c.text());

    open_remote_tab(&c);
    c.wait_for("far$");

    // On another machine it is asked about first: and sent, on a yes.
    c.send(b"cat ");
    paste(&c, &dropped);
    c.wait_for("Send My Report (final).txt (11 bytes) to farbox, and paste where it is there");
    assert!(c.text().contains("Always send files pasted on farbox") && c.text().contains("Paste the text as it is"), "{}", c.text());
    assert!(received(&far).is_empty());
    let (col, row) = c.position_of("Send My Report (final).txt").unwrap();
    c.click(col + 2, row);
    c.wait_until("where it is there to be pasted", |c| packed(c).contains("received/") && packed(c).contains("/My_Report__final_.txt"));
    c.send(b"\r");
    c.wait_for("the report");
    assert_eq!(received(&far), vec![("My_Report__final_.txt".to_string(), b"the report\n".to_vec())]);
    // Kept where nobody else can read it.
    let kept = far.dir.join("home/.cache/astrum/received");
    assert_eq!(std::fs::metadata(&kept).unwrap().permissions().mode() & 0o777, 0o700);

    // The text as it is, if that is what was meant.
    c.send(b"clear\r");
    c.wait_until("a clear screen", |c| !c.text().contains("the report"));
    c.send(b"echo ");
    paste(&c, &dropped);
    c.wait_for("Paste the text as it is");
    let (col, row) = c.position_of("Paste the text as it is").unwrap();
    c.click(col + 2, row);
    c.wait_until("the path as it was pasted", |c| packed(c).contains("mine/My\\Report\\\\(final\\).txt"));
    c.send(b"\r");
    c.wait_until("the path as it is here", |c| packed(c).contains("mine/MyReport(final).txt"));

    // Enter, as after any paste, chooses the one that sends nothing.
    c.send(b"clear\r");
    c.wait_until("a clear screen", |c| !packed(c).contains("mine/"));
    c.send(b"echo ");
    paste(&c, &dropped);
    c.wait_for("Paste the text as it is");
    c.send(b"\r");
    c.wait_until("the path as it was pasted", |c| packed(c).contains("mine/My\\Report\\\\(final\\).txt"));
    interrupt(&c);
    assert_eq!(received(&far).len(), 1);

    // A menu that is put away pastes nothing.
    c.send(b"clear\r");
    c.wait_until("a clear screen", |c| !packed(c).contains("mine/"));
    paste(&c, &dropped);
    c.wait_for("Paste the text as it is");
    c.send(b"\x1b");
    c.wait_until("the menu to close", |c| !c.text().contains("Paste the text as it is"));
    assert!(!packed(&c).contains("mine/") && !packed(&c).contains("received/"), "{}", c.text());

    // "Always" is kept, and from then on nobody is asked. Two files at
    // once, one of them large enough to go in many pieces.
    let big = dir.join("big.bin");
    let bytes: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&big, &bytes).unwrap();
    c.send(b"ls -l ");
    paste(&c, &format!("{} '{}'\n", big.display(), report.display()));
    c.wait_for("Send 2 files (2.9 MB) to farbox, and paste where it is there");
    let (col, row) = c.position_of("Always send files pasted on farbox").unwrap();
    c.click(col + 2, row);
    c.wait_until("both to be pasted", |c| packed(c).contains("/big.bin") && packed(c).contains("/My_Report__final_.txt"));
    c.send(b"\r");
    c.wait_for("3000000");
    let there = received(&far);
    assert_eq!(there.len(), 2);
    assert!(there[1].0 == "big.bin" && there[1].1 == bytes, "what arrived is not what was sent");
    let state = std::fs::read_to_string(sb.root.join("cfg/state.toml")).unwrap();
    assert!(state.contains("send_files = [\"farbox\"]"), "{state}");
    c.send(b"clear\r");
    c.wait_until("a clear screen", |c| !packed(c).contains("received/"));
    c.send(b"cat ");
    paste(&c, &dropped);
    c.wait_until("it to be pasted unasked", |c| packed(c).contains("/My_Report__final_.txt"));
    assert!(!c.text().contains("Paste the text as it is"));
    interrupt(&c);

    // But not what a program in a pane put on the clipboard, which a
    // program on that machine can do: that is asked about even so, and
    // said to be what it is.
    {
        use base64::Engine;
        c.send(b"clear\r");
        c.wait_until("a clear screen", |c| !packed(c).contains("received/"));
        let planted = base64::engine::general_purpose::STANDARD.encode(report.to_string_lossy().as_bytes());
        c.send(format!("printf '\\033]52;c;{planted}\\a'\r").as_bytes());
        c.wait_until("the clipboard to be set", |c| c.raw().contains(&format!("52;c;{planted}")));
        paste(&c, &report.to_string_lossy());
        c.wait_for("A program in a pane put this path on the clipboard");
        c.wait_for("Send My Report (final).txt (11 bytes) to farbox");
        c.send(b"\x1b");
        c.wait_until("the menu to close", |c| !c.text().contains("Paste the text as it is"));
        interrupt(&c);
    }

    // That is taken back in the menu, and it is asked again.
    let (col, row) = c.position_of("≡ menu").unwrap();
    c.click(col + 2, row);
    c.wait_for("Ask before sending files to farbox");
    let (col, row) = c.position_of("Ask before sending files to farbox").unwrap();
    c.click(col + 2, row);
    c.wait_for("are asked about again");
    c.send(b"clear\r");
    c.wait_until("a clear screen", |c| !packed(c).contains("received/"));
    paste(&c, &dropped);
    c.wait_for("Always send files pasted on farbox");
    c.send(b"\x1b");
    c.wait_until("the menu to close", |c| !c.text().contains("Paste the text as it is"));
    assert!(!std::fs::read_to_string(sb.root.join("cfg/state.toml")).unwrap().contains("farbox"));

    // A picture a terminal wrote out for a moment can mean nothing there
    // as it is: it is sent without a question.
    let shot = std::env::temp_dir().join(format!("astrum-e2e-shot-{}.png", std::process::id()));
    std::fs::write(&shot, b"\x89PNG\r\n\x1a\nnot much of a picture").unwrap();
    c.send(b"wc -c ");
    paste(&c, &shot.to_string_lossy());
    c.wait_until("the picture's path there", |c| packed(c).contains("received/") && packed(c).contains(&format!("/astrum-e2e-shot-{}.png", std::process::id())));
    assert!(!c.text().contains("Paste the text as it is"));
    c.send(b"\r");
    c.wait_until("its size, counted there", |c| c.text().lines().any(|l| l.trim_start().starts_with("29 ")));
    let _ = std::fs::remove_file(&shot);

    // A name there that is a link to something kept elsewhere is no
    // passing picture, whatever it is called: it is asked about.
    let link = std::env::temp_dir().join(format!("astrum-e2e-link-{}.png", std::process::id()));
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(&report, &link).unwrap();
    c.send(b"clear\r");
    c.wait_until("a clear screen", |c| !packed(c).contains("received/"));
    paste(&c, &link.to_string_lossy());
    c.wait_for("Paste the text as it is");
    c.send(b"\x1b");
    c.wait_until("the menu to close", |c| !c.text().contains("Paste the text as it is"));
    let _ = std::fs::remove_file(&link);

    // A file with nothing in it is a file.
    let empty = dir.join("empty.txt");
    std::fs::write(&empty, "").unwrap();
    c.send(b"wc -c ");
    paste(&c, &empty.to_string_lossy());
    c.wait_for("Send empty.txt (0 bytes) to farbox");
    let (col, row) = c.position_of("Send empty.txt").unwrap();
    c.click(col + 2, row);
    c.wait_until("where it is there", |c| packed(c).contains("/empty.txt"));
    c.send(b"\r");
    c.wait_until("its size, counted there", |c| c.text().lines().any(|l| l.trim_start().starts_with("0 ")));

    // What is not the path of a file here is pasted as ever.
    c.send(b"clear\r");
    c.wait_until("a clear screen", |c| !packed(c).contains("received/"));
    paste(&c, "echo /no/such/file and words");
    c.send(b"\r");
    c.wait_until("the words", |c| c.text().lines().any(|l| l.trim() == "/no/such/file and words"));
}

#[test]
fn the_picture_on_the_clipboard_is_pasted_as_a_file() {
    use std::os::unix::fs::PermissionsExt;
    let sb = Sandbox::new();
    let far = FarBox::with_astrum(&sb);
    far.is_another_machine();
    // A stand-in for the clipboard: a program that writes a picture out.
    let tool = sb.root.join("picture-tool");
    let empty = sb.root.join("clipboard-is-empty");
    std::fs::write(&tool, format!("#!/bin/sh\n[ -e '{}' ] && exit 1\nprintf '\\211PNG\\r\\n\\032\\nthe clipboard picture'\n", empty.display())).unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut env = far.env();
    env.push(("ASTRUM_PICTURE_TOOL", tool.to_string_lossy().into_owned()));
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let c = sb.attach_env("main", 160, 30, &env);
    c.wait_for("ready$");

    // On this machine: written to a file, whose path is pasted.
    c.send(b"wc -c ");
    c.right_click(40, 10);
    c.wait_for("Paste picture from clipboard");
    let (col, row) = c.position_of("Paste picture from clipboard").unwrap();
    c.click(col + 2, row);
    c.wait_until("the file's path", |c| packed(c).contains("/clipboard-") && packed(c).contains(".png"));
    c.send(b"\r");
    c.wait_until("its size", |c| c.text().lines().any(|l| l.trim_start().starts_with("29 ")));

    // On another machine: sent there, and that path pasted.
    open_remote_tab(&c);
    c.wait_for("far$");
    c.send(b"wc -c ");
    c.right_click(40, 10);
    c.wait_for("Paste picture from clipboard");
    let (col, row) = c.position_of("Paste picture from clipboard").unwrap();
    c.click(col + 2, row);
    c.wait_until("the file's path there", |c| packed(c).contains("received/") && packed(c).contains("/clipboard-"));
    c.send(b"\r");
    c.wait_until("its size, counted there", |c| c.text().lines().any(|l| l.trim_start().starts_with("29 ")));
    let there = received(&far);
    assert!(there.len() == 1 && there[0].1.ends_with(b"the clipboard picture"), "{there:?}");

    // Nothing on the clipboard that is a picture: said, and nothing pasted.
    std::fs::write(&empty, "").unwrap();
    c.send(b"clear\r");
    c.wait_until("a clear screen", |c| !packed(c).contains("received/"));
    c.right_click(40, 10);
    c.wait_for("Paste picture from clipboard");
    let (col, row) = c.position_of("Paste picture from clipboard").unwrap();
    c.click(col + 2, row);
    c.wait_for("There is no picture on the clipboard");
    assert!(!packed(&c).contains("clipboard-"), "{}", c.text());
}

#[test]
fn a_file_on_its_way_is_shown_and_can_be_stopped() {
    let sb = Sandbox::new();
    let far = FarBox::with_astrum(&sb);
    // (A line slow enough for there to be something to see, and to stop.)
    std::fs::write(far.dir.join("env"), "export ASTRUM_HOLD_HOST=farbox ASTRUM_HOLD_MARK=farbox ASTRUM_HOLD_SLOW_PIECE_MS=250\n").unwrap();
    let c = far.attach(&sb, 160, 30);
    c.wait_for("ready$");
    open_remote_tab(&c);
    c.wait_for("far$");
    let shot = std::env::temp_dir().join(format!("astrum-e2e-slow-{}.png", std::process::id()));
    let bytes: Vec<u8> = (0..3_000_000u32).map(|i| (i % 241) as u8).collect();
    std::fs::write(&shot, &bytes).unwrap();
    let parts = || std::fs::read_dir(far.dir.join("home/.cache/astrum/received")).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(".part-")).count();

    // The status bar says how far it has got.
    paste(&c, &shot.to_string_lossy());
    c.wait_until("it to be shown on its way", |c| c.lines()[29].contains("↑ ") && c.lines()[29].contains(&format!("astrum-e2e-slow-{}.png", std::process::id())));
    c.wait_until("some of it to have gone", |c| !c.lines()[29].contains("↑ 0%"));
    assert_eq!(parts(), 1);
    // A click there stops it: nothing is pasted, and nothing of it is kept.
    let (col, row) = c.position_of("↑ ").unwrap();
    c.click(col + 1, row);
    c.wait_for("Stop sending");
    let (col, row) = c.position_of("Stop sending").unwrap();
    c.click(col + 2, row);
    c.wait_for("Stopped sending");
    c.wait_until("the status bar to have nothing of it", |c| !c.lines()[29].contains('↑'));
    c.wait_until("what came of it to be cleared away", |_| parts() == 0);
    assert!(received(&far).is_empty() && !packed(&c).contains("received/"), "{}", c.text());

    // Sent again and left alone, it arrives whole.
    c.send(b"wc -c ");
    paste(&c, &shot.to_string_lossy());
    c.wait_until("the file's path there", |c| packed(c).contains("received/"));
    c.wait_until("the status bar to have nothing of it", |c| !c.lines()[29].contains('↑'));
    c.send(b"\r");
    c.wait_for("3000000");
    assert!(received(&far)[0].1 == bytes, "what arrived is not what was sent");

    // The tab closed while a file is on its way: it is given up, quietly.
    let other = std::env::temp_dir().join(format!("astrum-e2e-slow2-{}.png", std::process::id()));
    std::fs::write(&other, &bytes[..2_000_000]).unwrap();
    paste(&c, &other.to_string_lossy());
    c.wait_until("it to be shown on its way", |c| c.lines()[29].contains("↑ "));
    // (Nothing is on the line yet: the path is typed when the file has
    // arrived. So there is no line to give up first, and a Ctrl+C here
    // would be answered at any moment, the first letter of `exit` with it.)
    c.send(b"exit\r");
    c.wait_until("the tab to be gone", |c| !c.lines()[0].contains("farbox"));
    c.wait_until("the status bar to have nothing of it", |c| !c.lines()[29].contains('↑'));
    assert_eq!(received(&far).len(), 1);
    let _ = (std::fs::remove_file(&shot), std::fs::remove_file(&other));
}

// ---- a port of a machine the other one can reach ----

#[test]
fn a_port_of_a_machine_beyond_is_reached_through_the_other_one() {
    let sb = Sandbox::new();
    let far = FarBox::with_astrum(&sb);
    far.is_another_machine();
    let c = far.attach(&sb, 160, 30);
    c.wait_for("ready$");
    open_remote_tab(&c);
    c.wait_for("far$");
    c.send(b"\x00");
    c.wait_for("Ask anything");

    // A machine beyond the other one, named as it is known there. (The
    // stand-in has no network of its own: `127.1` is a name for this
    // machine that is looked up there, and not taken for the machine itself.)
    let (there, here) = (shouting_server(), quiet_port());
    c.send(format!("/forward {here}:127.1:{there}\r").as_bytes());
    c.wait_until("it to be forwarded", |c| panel(c).contains(&format!("Port {there} on 127.1, reached through farbox, is now http://localhost:{here} on this machine.")));
    assert_eq!(shouted_back(here, b"is anyone beyond?").unwrap(), b"IS ANYONE BEYOND?");
    let much: Vec<u8> = (0..600_000u32).map(|i| b'a' + (i % 26) as u8).collect();
    assert!(shouted_back(here, &much).unwrap() == much.to_ascii_uppercase(), "what came back is not what was sent");
    // The status bar says where it leads, and so does the list.
    assert!(c.lines()[29].contains(&format!("⇄ {here}→127.1:{there}")), "{}", c.lines()[29]);
    c.send(b"/forward\r");
    c.wait_until("the list", |c| panel(c).contains(&format!("Port {there} on 127.1, reached through farbox, is http://localhost:{here} here")));
    // Asked for again, it is the one there is.
    c.send(format!("/forward 127.1:{there}\r").as_bytes());
    c.wait_until("it to be said", |c| panel(c).contains("is already forwarded: it is"));

    // One that does not answer is open all the same, and it is said why not.
    let (silent, other) = (quiet_port(), quiet_port());
    c.send(format!("/forward {other}:127.1:{silent}\r").as_bytes());
    c.wait_until("it to be said that nothing answered", |c| panel(c).contains(&format!("127.1:{silent} did not answer when it was tried from farbox")) && panel(c).contains("efused"));
    assert!(shouted_back(other, b"anyone?").map_or(true, |b| b.is_empty()));

    // The machine's own port of the same number is another port.
    let own = quiet_port();
    c.send(format!("/forward {own}:{there}\r").as_bytes());
    c.wait_until("it to be forwarded", |c| panel(c).contains(&format!("Port {there} on farbox is now http://localhost:{own} on this machine.")));
    assert_eq!(shouted_back(own, b"and here?").unwrap(), b"AND HERE?");

    // Stopped by the name it was asked for by; the other stays.
    c.send(format!("/forward 127.1:{there} stop\r").as_bytes());
    c.wait_until("it to be stopped", |c| panel(c).contains(&format!("Port {there} on 127.1, reached through farbox, is no longer forwarded.")));
    c.wait_until("the port here to be closed", |_| std::net::TcpStream::connect(("127.0.0.1", here)).is_err());
    assert_eq!(shouted_back(own, b"still here?").unwrap(), b"STILL HERE?");

    // With the mouse: the menu's box takes the same.
    let again = quiet_port();
    let (col, row) = c.position_of("≡ menu").unwrap();
    c.click(col + 2, row);
    c.wait_for("Forward a port from this machine…");
    let (col, row) = c.position_of("Forward a port from this machine…").unwrap();
    c.click(col + 2, row);
    c.wait_for("Forward a port from farbox");
    c.send(format!("{again}:127.1:{there}\r").as_bytes());
    c.wait_until("the port on the status bar", |c| c.lines()[29].contains('⇄') && shouted_back(again, b"by the menu").is_ok_and(|b| b == b"BY THE MENU"));
    let (col, row) = c.position_of("⇄ ").unwrap();
    c.click(col + 1, row);
    c.wait_for(&format!("Stop forwarding port {there} of 127.1"));
}

#[test]
fn whoever_runs_the_other_machine_can_forbid_what_is_forwarded() {
    let sb = Sandbox::new();
    let far = FarBox::with_astrum(&sb);
    let policy = far.dir.join("policy.toml");
    std::fs::write(far.dir.join("env"), format!("export ASTRUM_HOLD_HOST=farbox ASTRUM_HOLD_MARK=farbox ASTRUM_POLICY_FILE='{}'\n", policy.display())).unwrap();
    let c = far.attach(&sb, 160, 30);
    c.wait_for("ready$");
    open_remote_tab(&c);
    c.wait_for("far$");
    c.send(b"\x00");
    c.wait_for("Ask anything");

    // No rule yet: both a port of its own and one of a machine beyond.
    let there = shouting_server();
    let (own, beyond) = (quiet_port(), quiet_port());
    c.send(format!("/forward {own}:{there}\r").as_bytes());
    c.wait_until("its own port", |c| panel(c).contains(&format!("is now http://localhost:{own} on this machine.")));
    c.send(format!("/forward {beyond}:127.1:{there}\r").as_bytes());
    c.wait_until("the port beyond", |c| panel(c).contains(&format!("is now http://localhost:{beyond} on this machine.")));
    assert_eq!(shouted_back(own, b"one").unwrap(), b"ONE");
    assert_eq!(shouted_back(beyond, b"two").unwrap(), b"TWO");
    let proxy = quiet_port();
    c.send(format!("/proxy {proxy}\r").as_bytes());
    c.wait_until("the proxy", |c| c.lines()[29].contains(&format!("⇄ proxy {proxy}")));
    assert!(socks5(proxy, "localhost", there).is_ok());

    // The rule is kept there, by the program that makes the connections,
    // from the moment it is written: this side has not heard of it yet.
    std::fs::write(&policy, "forward = \"local\"\n").unwrap();
    c.wait_until("the port beyond to be refused", |_| shouted_back(beyond, b"two").map_or(true, |b| b.is_empty()));
    // (A program that asks the proxy is told it is the rules, in the way it asked.)
    assert_eq!(socks5(proxy, "localhost", there).err(), Some(2));
    let refused = connect_through(proxy, "localhost", there).unwrap_err();
    assert!(refused.starts_with("HTTP/1.1 403 ") && refused.contains("only its own ports"), "{refused}");
    assert_eq!(shouted_back(own, b"one").unwrap(), b"ONE");
    std::fs::write(&policy, "forward = \"none\"\n").unwrap();
    c.wait_until("its own port to be refused", |_| shouted_back(own, b"one").map_or(true, |b| b.is_empty()));
    // And asked for anew, it says why not, in that machine's own words.
    let late = quiet_port();
    c.send(format!("/forward {late}:127.1:{}\r", quiet_port()).as_bytes());
    c.wait_until("the reason", |c| panel(c).contains("farbox says no: this machine does not allow ports to be forwarded through Astrum") && panel(c).contains("/etc/astrum/policy.toml") && panel(c).contains("Nothing is forwarded."));
    c.wait_until("the port opened for it to be closed again", |_| std::net::TcpStream::connect(("127.0.0.1", late)).is_err());

    // Connected anew, this side knows the rule, and says it before
    // anything is opened here.
    std::fs::write(&policy, "forward = \"local\"\n").unwrap();
    far.drop_connection();
    c.wait_until("the connection to be back", |_| far.calls() == 2);
    c.wait_until("its own port to work again", |_| shouted_back(own, b"one").is_ok_and(|b| b == b"ONE"));
    let refused = quiet_port();
    c.send(format!("/forward {refused}:127.1:{there}\r").as_bytes());
    c.wait_until("it to be refused in words", |c| panel(c).contains("farbox says no: this machine allows only its own ports to be forwarded"));
    assert!(std::net::TcpStream::connect(("127.0.0.1", refused)).is_err(), "a port was opened here for what is not allowed");
    // The proxy that was open is of no use, and a new one is not opened.
    c.send(b"/proxy stop\r");
    c.wait_until("the proxy to be closed", |c| !c.lines()[29].contains("⇄ proxy"));
    c.send(b"/proxy\r");
    c.wait_until("it to be refused in words", |c| panel(c).matches("farbox says no: this machine allows only its own ports to be forwarded").count() == 2);
    assert!(!c.lines()[29].contains("⇄ proxy"), "{}", c.lines()[29]);

    // The rule taken away again: what this side heard when it connected
    // is out of date. Asked once more, it is refused as before, the
    // rule is asked for anew, and it is said that more is allowed now.
    std::fs::remove_file(&policy).unwrap();
    c.send(b"/proxy\r");
    c.wait_until("it to be said that more is allowed", |c| panel(c).contains("farbox allows more now than when this session connected to it. Ask again."));
    c.send(format!("/proxy {proxy}\r").as_bytes());
    c.wait_until("the proxy", |c| c.lines()[29].contains(&format!("⇄ proxy {proxy}")));
    assert!(socks5(proxy, "localhost", there).is_ok());
}

// ---- the other machine's network, through a proxy ----

/// Where something is on the status bar (the last line), for a click:
/// the same words may be in what the agent's panel says.
fn on_the_status_bar(c: &Client, needle: &str) -> (usize, usize) {
    let lines = c.lines();
    let row = lines.len() - 1;
    let at = lines[row].find(needle).unwrap_or_else(|| panic!("{needle} is not on the status bar: {}", lines[row]));
    (lines[row][..at].chars().count(), row)
}

/// Ask a SOCKS5 proxy for a machine by name: the connection, or the
/// code the proxy gave for why not.
fn socks5(proxy: u16, host: &str, port: u16) -> Result<std::net::TcpStream, u8> {
    use std::io::{Read, Write};
    let mut conn = std::net::TcpStream::connect(("127.0.0.1", proxy)).map_err(|_| 0xfe)?;
    conn.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    conn.write_all(&[5, 1, 0]).unwrap();
    let mut chosen = [0u8; 2];
    conn.read_exact(&mut chosen).map_err(|_| 0xfd)?;
    assert_eq!(chosen, [5, 0]);
    let mut request = vec![5, 1, 0, 3, host.len() as u8];
    request.extend_from_slice(host.as_bytes());
    request.extend_from_slice(&port.to_be_bytes());
    conn.write_all(&request).unwrap();
    let mut reply = [0u8; 10];
    conn.read_exact(&mut reply).map_err(|_| 0xfc)?;
    if reply[1] == 0 { Ok(conn) } else { Err(reply[1]) }
}

/// Ask the proxy the way web proxies are asked: the connection, or what
/// it answered.
fn connect_through(proxy: u16, host: &str, port: u16) -> Result<std::net::TcpStream, String> {
    use std::io::{Read, Write};
    let mut conn = std::net::TcpStream::connect(("127.0.0.1", proxy)).map_err(|e| e.to_string())?;
    conn.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    conn.write_all(format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n\r\n").as_bytes()).unwrap();
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        match conn.read(&mut byte) {
            Ok(1) => head.push(byte[0]),
            _ => break,
        }
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    if head.starts_with("HTTP/1.1 200 ") {
        return Ok(conn);
    }
    let mut rest = String::new();
    let _ = conn.read_to_string(&mut rest);
    Err(head + &rest)
}

/// Say something over a connection to the server that shouts back.
fn shout(mut conn: std::net::TcpStream, said: &[u8]) -> Vec<u8> {
    use std::io::{Read, Write};
    let sent = said.to_vec();
    let mut writer = conn.try_clone().unwrap();
    let writing = std::thread::spawn(move || writer.write_all(&sent).unwrap());
    let mut back = vec![0u8; said.len()];
    conn.read_exact(&mut back).unwrap();
    writing.join().unwrap();
    back
}

#[test]
fn the_other_machines_network_is_used_through_a_proxy() {
    use std::io::{Read, Write};
    use std::os::unix::fs::PermissionsExt;
    let sb = Sandbox::new();
    let far = FarBox::with_astrum(&sb);
    far.is_another_machine();
    // A stand-in for a browser: it writes down what it was started with.
    let (tool, started) = (sb.root.join("browser-tool"), sb.root.join("browser-started"));
    std::fs::write(&tool, format!("#!/bin/sh\nprintf '%s\\n' \"$@\" >'{}'\n", started.display())).unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut env = far.env();
    env.push(("ASTRUM_BROWSER_TOOL", tool.to_string_lossy().into_owned()));
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let c = sb.attach_env("main", 160, 30, &env);
    c.wait_for("ready$");
    // (Not on this machine: there is no other network behind it.)
    c.send(b"\x00");
    c.wait_for("Ask anything");
    c.send(b"/proxy\r");
    c.wait_until("it to be said", |c| panel(c).contains("This tab's shell is on this machine"));
    c.send(b"\x00");
    open_remote_tab(&c);
    c.wait_for("far$");
    c.send(b"\x00");
    c.wait_for("Ask anything");

    let (proxy, there) = (quiet_port(), shouting_server());
    c.send(format!("/proxy {proxy}\r").as_bytes());
    c.wait_until("the proxy to be said and shown", |c| panel(c).contains("The network farbox is on can now be used from this machine") && c.lines()[29].contains(&format!("⇄ proxy {proxy}")));
    assert!(flowed(&c).contains(&format!("ALL_PROXY=socks5h://127.0.0.1:{proxy}")), "{}", c.text());

    // A program asks it for a machine by name, the SOCKS5 way: the name
    // is looked up on the other machine, and the connection made from there.
    assert_eq!(shout(socks5(proxy, "localhost", there).unwrap(), b"through the proxy"), b"THROUGH THE PROXY");
    let much: Vec<u8> = (0..700_000u32).map(|i| b'a' + (i % 26) as u8).collect();
    assert!(shout(socks5(proxy, "localhost", there).unwrap(), &much) == much.to_ascii_uppercase(), "what came back is not what was sent");
    // Several at once.
    let many: Vec<_> = (0..12).map(|n| std::thread::spawn(move || shout(socks5(proxy, "127.0.0.1", there).unwrap(), format!("number {n}").as_bytes()))).collect();
    for (n, one) in many.into_iter().enumerate() {
        assert_eq!(one.join().unwrap(), format!("NUMBER {n}").into_bytes());
    }
    // Where nothing answers, the program is told so, with SOCKS5's own word for it.
    assert_eq!(socks5(proxy, "localhost", quiet_port()).err(), Some(5));

    // The way web proxies are asked, for programs that know only that.
    assert_eq!(shout(connect_through(proxy, "localhost", there).unwrap(), b"by connect"), b"BY CONNECT");
    let refused = connect_through(proxy, "localhost", quiet_port()).unwrap_err();
    assert!(refused.starts_with("HTTP/1.1 502 ") && refused.contains("Astrum, through farbox:"), "{refused}");
    // And nothing a page in a browser could send it is passed on.
    let mut page = std::net::TcpStream::connect(("127.0.0.1", proxy)).unwrap();
    page.write_all(format!("GET http://localhost:{there}/ HTTP/1.1\r\nHost: localhost:{there}\r\n\r\n").as_bytes()).unwrap();
    let mut answered = String::new();
    page.read_to_string(&mut answered).unwrap();
    assert!(answered.starts_with("HTTP/1.1 405 "), "{answered}");

    // Asked for again, it is the one there is.
    c.send(b"/proxy\r");
    c.wait_until("it to be said", |c| panel(c).contains(&format!("There is a proxy through farbox already, at socks5h://127.0.0.1:{proxy}")));

    // With the mouse: a browser that goes through it, with a place of its own.
    let (col, row) = on_the_status_bar(&c, "⇄ proxy");
    c.click(col + 1, row);
    c.wait_for("Open a browser through farbox");
    assert!(c.text().contains("Copy the setting for a shell on this machine") && c.text().contains("Close the proxy through farbox"), "{}", c.text());
    let (col, row) = c.position_of("Open a browser through farbox").unwrap();
    c.click(col + 2, row);
    c.wait_until("the browser to be started", |_| started.exists());
    let with = std::fs::read_to_string(&started).unwrap();
    assert!(with.contains(&format!("--proxy-server=socks5://127.0.0.1:{proxy}")) && with.contains("--user-data-dir=") && with.contains("/browsers/farbox"), "{with}");
    // (At a page that says what the window is, with no link to open,
    // and with nothing a browser warns about when it is started.)
    assert!(with.lines().last().is_some_and(|l| l.starts_with("data:text/html") && l.contains("goes%20through%20farbox")) && !with.contains("host-resolver-rules"), "{with}");
    let (col, row) = on_the_status_bar(&c, "⇄ proxy");
    c.click(col + 1, row);
    c.wait_for("Copy the setting for a shell on this machine");
    let (col, row) = c.position_of("Copy the setting for a shell on this machine").unwrap();
    c.click(col + 2, row);
    c.wait_for("Paste it into a shell on this machine");

    // A link in the pane to a machine only the other one may reach is
    // offered through it; one to that machine itself is a port, as before.
    std::fs::remove_file(&started).unwrap();
    c.send(b"\x00");
    c.wait_until("the shell to have the keyboard", |c| c.lines()[29].contains(" SHELL "));
    c.send(b"echo https://wiki.internal/start\r");
    c.wait_until("the link printed", |c| c.text().matches("https://wiki.internal/start").count() == 2);
    let (col, row) = c.position_of("https://wiki.internal/start").unwrap();
    c.right_click(col + 3, row);
    c.wait_for("Open link through farbox");
    let (col, row) = c.position_of("Open link through farbox").unwrap();
    c.click(col + 2, row);
    c.wait_until("the browser to be started at the link", |_| std::fs::read_to_string(&started).is_ok_and(|with| with.lines().last() == Some("https://wiki.internal/start")));
    c.send(b"clear\r");
    c.wait_until("a clear screen", |c| !c.text().contains("wiki.internal"));
    c.send(b"echo http://localhost:3000/\r");
    c.wait_until("the link printed", |c| c.text().matches("http://localhost:3000/").count() == 2);
    let (col, row) = c.position_of("http://localhost:3000/").unwrap();
    c.right_click(col + 3, row);
    c.wait_for("Open link (forwards port 3000)");
    assert!(!c.text().contains("Open link through"), "{}", c.text());
    c.send(b"\x1b");
    c.wait_until("the menu to close", |c| !c.text().contains("Open link (forwards"));

    // Closed, what was going through it is over, and nothing listens here.
    let mut held = socks5(proxy, "localhost", there).unwrap();
    held.write_all(b"held").unwrap();
    let mut back = [0u8; 4];
    held.read_exact(&mut back).unwrap();
    c.send(b"\x00");
    c.wait_for("Ask anything");
    c.send(b"/proxy stop\r");
    c.wait_until("it to be closed", |c| panel(c).contains("The proxy through farbox is closed.") && !c.lines()[29].contains("⇄ proxy"));
    let end = held.read(&mut [0u8; 8]);
    assert!(match &end { Ok(n) => *n == 0, Err(e) => !matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) }, "a connection through the proxy outlived it: {end:?}");
    c.wait_until("the port here to be closed", |_| std::net::TcpStream::connect(("127.0.0.1", proxy)).is_err());

    // From the menu, it is opened and its own menu follows.
    let (col, row) = c.position_of("≡ menu").unwrap();
    c.click(col + 2, row);
    c.wait_for("Use this machine's network from here (proxy)…");
    let (col, row) = c.position_of("Use this machine's network from here (proxy)…").unwrap();
    c.click(col + 2, row);
    // (Where it was before: a browser left open finds it again.)
    c.wait_until("the proxy and its menu", |c| c.lines()[29].contains(&format!("⇄ proxy {proxy}")) && c.text().contains("Open a browser through farbox"));
}
