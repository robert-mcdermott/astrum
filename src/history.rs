//! The commands that were run, kept from session to session.
//!
//! Shell integration tells Astrum of every command that ends at a prompt:
//! its line, its folder, how it ended and how long it took. A pane forgets
//! that when it closes; this keeps it, in one file that every session adds
//! lines to: `~/.local/share/astrum/history/commands.jsonl`, readable only
//! by its owner. A command's output is never kept here.
//!
//! What is left out: a line typed with a space before it (as shells have
//! it, for what is not to be remembered), and anything older than the days
//! the config file gives. A secret in a line is taken out before the line
//! is written (the caller sees to it: see `server::history_ops`).

use crate::paths;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;

/// One command that was run.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub cmd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// The machine it ran on, where that was not this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<i32>,
    /// When it started, in seconds since 1970.
    pub at: u64,
    /// How long it ran, in milliseconds.
    #[serde(default)]
    pub ms: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub session: String,
}

/// The longest command line kept whole; a longer one is cut. (A line is
/// added to the file in one write, which several sessions may do at once.)
const MAX_CMD: usize = 3000;
/// The most commands kept, whatever their age.
const MAX_KEPT: usize = 50_000;

pub fn dir() -> PathBuf {
    paths::data_dir().join("history")
}

fn file() -> PathBuf {
    dir().join("commands.jsonl")
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// A command line as it is to be kept, or `None` for one that is not:
/// nothing at all, or a line typed with a space before it.
pub fn kept(cmd: &str) -> Option<String> {
    if cmd.starts_with([' ', '\t']) || cmd.trim().is_empty() {
        return None;
    }
    let cmd = cmd.trim_end();
    if cmd.len() <= MAX_CMD {
        return Some(cmd.to_string());
    }
    let mut end = MAX_CMD;
    while !cmd.is_char_boundary(end) {
        end -= 1;
    }
    Some(format!("{}…", &cmd[..end]))
}

/// Add a command to the file.
pub fn append(entry: &Entry) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let dir = dir();
    if !dir.exists() {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
    }
    let mut line = serde_json::to_vec(entry)?;
    line.push(b'\n');
    let mut file = std::fs::OpenOptions::new().append(true).create(true).mode(0o600).open(file())?;
    file.write_all(&line)
}

/// Every command kept, the oldest first. Lines that cannot be read (one
/// cut short by a full disk, say) are passed over, and cost only themselves.
pub fn load() -> Vec<Entry> {
    let Ok(bytes) = std::fs::read(file()) else { return Vec::new() };
    String::from_utf8_lossy(&bytes).lines().filter_map(|line| serde_json::from_str(line).ok()).collect()
}

/// Let go of what is older than `days` days (0: nothing is too old), and
/// of the oldest beyond the most that are kept. Returns how many went.
pub fn prune(days: u64) -> usize {
    prune_file(&file(), days, MAX_KEPT)
}

fn prune_file(path: &std::path::Path, days: u64, most: usize) -> usize {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    // (Read through a file kept open: see `carry_over`.)
    let Ok(mut old) = std::fs::File::open(path) else { return 0 };
    let mut bytes = Vec::new();
    if old.read_to_end(&mut bytes).is_err() {
        return 0;
    }
    let text = String::from_utf8_lossy(&bytes);
    let oldest = now().saturating_sub(days.saturating_mul(86_400));
    // The lines as they are written, not as they are understood here: a
    // later Astrum may have put more in them than this one knows of.
    let lines: Vec<&str> = text.lines().collect();
    let mut keep: Vec<&str> = lines.iter().copied().filter(|line| serde_json::from_str::<Entry>(line).is_ok_and(|e| days == 0 || e.at >= oldest)).collect();
    if keep.len() > most {
        keep.drain(..keep.len() - most);
    }
    let gone = lines.len() - keep.len();
    if gone == 0 {
        return 0;
    }
    let mut data = Vec::with_capacity(bytes.len());
    for line in keep {
        data.extend_from_slice(line.as_bytes());
        data.push(b'\n');
    }
    // (Under a name of this process's own: two sessions starting together
    // do not write the one file.)
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let written = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp).and_then(|mut f| f.write_all(&data));
    if written.is_err() || std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return 0;
    }
    carry_over(&mut old, path);
    gone
}

/// What was added to the old file after it was read (by another session,
/// while this one was writing the new file) goes on the end of the new
/// one: `old` is still open, though the file has no name any more.
fn carry_over(old: &mut std::fs::File, path: &std::path::Path) {
    use std::io::Read;
    let mut late = Vec::new();
    if old.read_to_end(&mut late).is_err() || late.is_empty() {
        return;
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().append(true).open(path) {
        let _ = file.write_all(&late);
    }
}

/// Delete everything that is kept.
pub fn forget() -> std::io::Result<()> {
    match std::fs::remove_file(file()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// What to look for among the commands kept.
#[derive(Default, Debug)]
pub struct Query {
    /// Words that must all be in the command line, in any order.
    pub words: Vec<String>,
    /// The folder it ran in, or one above it.
    pub folder: Option<String>,
    /// The machine it ran on (part of its name is enough).
    pub host: Option<String>,
    /// Only commands that failed.
    pub failed: bool,
    /// Only commands from the last this many days.
    pub days: Option<u64>,
}

impl Query {
    pub fn words(text: &str) -> Self {
        Query { words: text.split_whitespace().map(|w| w.to_lowercase()).collect(), ..Default::default() }
    }

    fn matches(&self, e: &Entry, now: u64) -> bool {
        let cmd = e.cmd.to_lowercase();
        self.words.iter().all(|w| cmd.contains(w.as_str()))
            && self.folder.as_deref().is_none_or(|f| {
                let f = f.trim_end_matches('/');
                e.cwd.as_deref().is_some_and(|cwd| cwd == f || cwd.strip_prefix(f).is_some_and(|rest| rest.starts_with('/')))
            })
            && self.host.as_deref().is_none_or(|h| e.host.as_deref().is_some_and(|host| host.to_lowercase().contains(&h.to_lowercase())))
            && (!self.failed || e.exit.is_some_and(|code| code != 0))
            && self.days.is_none_or(|d| e.at >= now.saturating_sub(d.saturating_mul(86_400)))
    }
}

/// The commands that match, the newest first, at most `limit` of them.
pub fn search<'a>(all: &'a [Entry], query: &Query, limit: usize) -> Vec<&'a Entry> {
    let now = now();
    all.iter().rev().filter(|e| query.matches(e, now)).take(limit).collect()
}

/// When a command was run, as the clock on the wall had it: `2026-12-08 14:02`.
pub fn when(at: u64) -> String {
    unsafe {
        let secs = at as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&secs, &mut tm);
        format!("{:04}-{:02}-{:02} {:02}:{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min)
    }
}

/// How long a command ran, in a few characters: `0.4s`, `12s`, `3m 04s`, `1h 02m`.
pub fn took(ms: u64) -> String {
    let secs = ms / 1000;
    match secs {
        0..=9 => format!("{}.{}s", secs, ms % 1000 / 100),
        10..=59 => format!("{secs}s"),
        60..=3599 => format!("{}m {:02}s", secs / 60, secs % 60),
        _ => format!("{}h {:02}m", secs / 3600, secs % 3600 / 60),
    }
}

/// A line for each command, as the agent and `astrum history` are shown
/// them: when, where, how it ended, how long it took, and the line.
pub fn line(e: &Entry) -> String {
    let mut out = when(e.at);
    if let Some(host) = &e.host {
        out.push_str(&format!(" · on {host}"));
    }
    if let Some(cwd) = &e.cwd {
        out.push_str(&format!(" · {}", if e.host.is_some() { cwd.clone() } else { paths::tildify(cwd) }));
    }
    match e.exit {
        Some(0) => {}
        Some(code) => out.push_str(&format!(" · exit {code}")),
        None => out.push_str(" · interrupted"),
    }
    out.push_str(&format!(" · {}", took(e.ms)));
    format!("{out}\n  {}", e.cmd.replace('\n', "\n  "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(cmd: &str, cwd: &str, exit: i32, at: u64) -> Entry {
        Entry { cmd: cmd.into(), cwd: Some(cwd.into()), host: None, exit: Some(exit), at, ms: 1200, session: "s".into() }
    }

    #[test]
    fn the_old_are_let_go_and_nothing_else_is_lost() {
        use std::io::Read;
        let dir = std::env::temp_dir().join(format!("astrum-history-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("commands.jsonl");
        let now = now();
        let line = |cmd: &str, at: u64| serde_json::to_string(&entry(cmd, "/tmp", 0, at)).unwrap();
        // One too old, one cut short, and one with more in it than this Astrum knows of.
        let newer = line("kept", now - 60).replacen('{', "{\"added_later\":\"x\",", 1);
        std::fs::write(&path, format!("{}\n{{\"cmd\":\"cut sho\n{newer}\n", line("old", now - 100 * 86_400))).unwrap();
        assert_eq!(prune_file(&path, 90, 10), 2);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), format!("{newer}\n"), "kept as it was written");
        // Nothing to let go: the file is left alone.
        assert_eq!(prune_file(&path, 90, 10), 0);
        // No age is too old; the most that are kept still holds, the newest staying.
        std::fs::write(&path, format!("{}\n{}\n{}\n", line("one", 5), line("two", 6), line("three", 7))).unwrap();
        assert_eq!(prune_file(&path, 0, 2), 1);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), format!("{}\n{}\n", line("two", 6), line("three", 7)));

        // What another session adds to the old file while the new one is written is not lost.
        let mut old = std::fs::File::open(&path).unwrap();
        let mut read = Vec::new();
        old.read_to_end(&mut read).unwrap();
        let late = format!("{}\n", line("late", 8));
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(late.as_bytes()).unwrap();
        let new = dir.join("new");
        std::fs::write(&new, &read).unwrap();
        std::fs::rename(&new, &path).unwrap();
        carry_over(&mut old, &path);
        assert!(std::fs::read_to_string(&path).unwrap().ends_with(&late));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_is_kept_of_a_command_line() {
        assert_eq!(kept("cargo test  ").as_deref(), Some("cargo test"));
        // A space before it: not to be remembered, as shells have it.
        assert_eq!(kept(" export TOKEN=abc"), None);
        assert_eq!(kept("   "), None);
        let long = "é".repeat(4000);
        let cut = kept(&long).unwrap();
        assert!(cut.len() <= MAX_CMD + 3 && cut.ends_with('…'));
    }

    #[test]
    fn commands_are_found_by_words_folder_and_how_they_ended() {
        let now = now();
        let all = vec![
            entry("cargo test", "/home/ada/src/app", 0, now - 300),
            entry("./deploy.sh production", "/home/ada/src/app/ops", 1, now - 200),
            entry("git push", "/home/ada/src/other", 0, now - 100),
            Entry { host: Some("deploy@web-3".into()), ..entry("systemctl restart app", "/srv/app", 0, now - 40 * 86_400) },
        ];
        let found = |q: Query| search(&all, &q, 10).into_iter().map(|e| e.cmd.as_str()).collect::<Vec<_>>();
        assert_eq!(found(Query::words("")), vec!["systemctl restart app", "git push", "./deploy.sh production", "cargo test"]);
        assert_eq!(found(Query::words("DEPLOY production")), vec!["./deploy.sh production"]);
        assert_eq!(found(Query { folder: Some("/home/ada/src/app/".into()), ..Default::default() }), vec!["./deploy.sh production", "cargo test"]);
        assert_eq!(found(Query { failed: true, ..Default::default() }), vec!["./deploy.sh production"]);
        assert_eq!(found(Query { host: Some("web-3".into()), ..Default::default() }), vec!["systemctl restart app"]);
        assert_eq!(found(Query { days: Some(30), ..Query::words("app") }), Vec::<&str>::new());
        assert_eq!(search(&all, &Query::words(""), 2).len(), 2);
    }

    #[test]
    fn how_long_it_took_is_said_briefly() {
        assert_eq!(took(420), "0.4s");
        assert_eq!(took(12_900), "12s");
        assert_eq!(took(184_000), "3m 04s");
        assert_eq!(took(3_720_000), "1h 02m");
    }
}
