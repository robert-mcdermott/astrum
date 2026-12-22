//! Keeping a session across a restart.
//!
//! While a session runs, what it would take to bring it back is kept on
//! disk: its tabs, how each is divided into panes, where each shell is, and
//! (unless turned off) what each pane shows and remembers. A session that is
//! stopped, or that goes down with the machine, comes back from this the
//! next time it is started; one whose shells were all closed is finished
//! and leaves nothing behind.
//!
//! One directory per session under the data directory: `session.json` for
//! the layout and a text file per pane for its screen and scrollback.

use super::panes::{Node, Panes};
use super::session::AgentSession;
use super::{Focus, Server, Tab, store};
use crate::config::{Restore, ResumeClaude};
use crate::pane::Pane;
use crate::paths;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const VERSION: u32 = 1;

/// How long after something happens before the session is written out.
const SAVE_AFTER: Duration = Duration::from_secs(15);

fn save_after() -> Duration {
    // Tests of what survives a crash cannot wait that long.
    if cfg!(debug_assertions) {
        if let Some(ms) = std::env::var("ASTRUM_SAVE_AFTER_MS").ok().and_then(|v| v.parse().ok()) {
            return Duration::from_millis(ms);
        }
    }
    SAVE_AFTER
}

/// After a shell has ended, nothing is written for this long: if the whole
/// machine is going down, the shells go one by one, and what was saved
/// before the first of them went is the session to bring back.
const HOLD_AFTER_KILL: Duration = Duration::from_secs(10);

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SavedSession {
    pub version: u32,
    /// When this was written, in seconds since the Unix epoch.
    pub saved: u64,
    pub active: usize,
    pub tabs: Vec<SavedTab>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SavedTab {
    #[serde(default)]
    pub name: Option<String>,
    /// The color it was given, if it was given one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<super::TabColor>,
    pub layout: Node,
    pub focus: u64,
    #[serde(default)]
    pub zoomed: bool,
    pub panes: Vec<SavedPane>,
    /// The agent conversation the tab had open, and whether its panel showed.
    #[serde(default)]
    pub conversation: Option<String>,
    #[serde(default)]
    pub panel: bool,
    /// The pane that floats over the others, where it is, and whether shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub float: Option<super::panes::Float>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SavedPane {
    pub id: u64,
    #[serde(default)]
    pub cwd: Option<String>,
    /// The folder what was running was started in, where a program there
    /// had said it was in another one (`ssh` does, of the machine it went to).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// For a shell on another machine: the machine, as it is named to
    /// `ssh`, and the name the shell goes by there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<u64>,
    /// The command line that was running, to be offered again (never one
    /// with a secret in it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running: Option<String>,
    /// Claude Code, when that is what was running: its conversation, to be
    /// resumed (see `resume_claude`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude: Option<crate::claudecode::Found>,
}

/// Does a command line look as if it carries a secret? What the redaction
/// finds, and words that say one is there (`PGPASSWORD=…`, `--password x`,
/// `--token …`), whether or not the value itself looks like one.
fn secret_in(cmd: &str) -> bool {
    let lower = cmd.to_lowercase();
    crate::agent::redact::scrub(cmd, &[]).1 > 0 || ["pass", "token", "secret", "apikey", "api_key", "api-key", "credential", "auth"].iter().any(|w| lower.contains(w))
}

fn root() -> PathBuf {
    paths::data_dir().join("sessions")
}

pub fn dir(session: &str) -> PathBuf {
    root().join(session)
}

fn pane_file(session: &str, id: u64) -> PathBuf {
    dir(session).join(format!("pane-{id}.txt"))
}

/// Write a file that only its owner can read, replacing it in one step.
fn write_private(path: &PathBuf, bytes: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    if let Some(parent) = path.parent() {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(parent)?;
    }
    let tmp = path.with_extension("tmp");
    let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
    file.write_all(bytes)?;
    // On disk before it takes the old one's place: a power cut must not
    // leave an empty file where there was a good one.
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, path)
}

/// What there is of a session that was saved.
enum Kept {
    Nothing,
    Session(SavedSession),
    /// Something that this Astrum cannot make out, and why.
    Unread(&'static str),
}

fn read(session: &str) -> Kept {
    #[derive(Deserialize)]
    struct Form {
        version: u32,
    }
    let bytes = match std::fs::read(dir(session).join("session.json")) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Kept::Nothing,
        Err(_) => return Kept::Unread("could not be read"),
    };
    // (A later form may have other things in it: its number is looked at first.)
    if serde_json::from_slice::<Form>(&bytes).is_ok_and(|form| form.version > VERSION) {
        return Kept::Unread("was written by a later version of Astrum");
    }
    match serde_json::from_slice::<SavedSession>(&bytes) {
        Ok(saved) if saved.version == VERSION && saved.tabs.is_empty() => Kept::Nothing,
        Ok(saved) if saved.version == VERSION => Kept::Session(saved),
        _ => Kept::Unread("could not be read"),
    }
}

pub fn load(session: &str) -> Option<SavedSession> {
    match read(session) {
        Kept::Session(saved) => Some(saved),
        _ => None,
    }
}

/// A saved session that cannot be made out is not written over by the one
/// that starts in its place: it is moved to a name of its own, which is
/// not one a session can have, and stays there.
fn keep_unread(session: &str) -> std::io::Result<PathBuf> {
    let when = wall_time(store::now()).replace(':', "").replace(' ', "-");
    let named = |n: usize| root().join(if n < 2 { format!("{session}{UNREAD}{when}") } else { format!("{session}{UNREAD}{when}-{n}") });
    let to = (1..).map(named).find(|to| !to.exists()).expect("a name that is free");
    std::fs::rename(dir(session), &to)?;
    Ok(to)
}

/// What comes after the session's name in the name of one put aside so.
const UNREAD: &str = ".unread-";

/// Everything in the folder of saved sessions, by name.
fn entries() -> Vec<String> {
    std::fs::read_dir(root()).into_iter().flatten().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect()
}

/// Every name something is kept under, whether or not it can be read.
pub fn names() -> Vec<String> {
    let mut all: Vec<String> = entries().iter().map(|name| name.split('.').next().unwrap_or(name).to_string()).filter(|name| crate::valid_session(name)).collect();
    all.sort();
    all.dedup();
    all
}

pub fn pane_text(session: &str, id: u64) -> Option<String> {
    std::fs::read_to_string(pane_file(session, id)).ok().filter(|t| !t.is_empty())
}

/// Throw away what is kept of a session. True if there was something.
pub fn forget(session: &str) -> bool {
    let _ = std::fs::remove_dir_all(aside(session));
    let unread = format!("{session}{UNREAD}");
    let mut any = false;
    for name in entries().iter().filter(|name| name.starts_with(&unread)) {
        any |= std::fs::remove_dir_all(root().join(name)).is_ok();
    }
    let dir = dir(session);
    (dir.is_dir() && std::fs::remove_dir_all(dir).is_ok()) || any
}

/// Where a session's saved state waits while it is not yet certain that
/// the session is over (see `set_aside`). The name is not one a session
/// can have, so it is never restored or listed.
fn aside(session: &str) -> PathBuf {
    root().join(format!("{session}.ending"))
}

/// The last shell of a session has ended, which normally means the session
/// is over and nothing of it is kept. But when the whole machine is going
/// down, shells that end by themselves when told to (fish does) look just
/// the same, a moment before the server is told to stop too. So the saved
/// session is put out of the way at once, where a session starting afresh
/// will not find it, and only thrown away once that moment has passed.
pub fn set_aside(session: &str) {
    let _ = std::fs::remove_dir_all(aside(session));
    let _ = std::fs::rename(dir(session), aside(session));
}

/// The server was told to stop after all: the session was not closed, it
/// went down with the machine. Keep it.
pub fn put_back(session: &str) {
    if dir(session).exists() {
        let _ = std::fs::remove_dir_all(aside(session));
    } else {
        let _ = std::fs::rename(aside(session), dir(session));
    }
}

/// The session really is over.
pub fn discard_aside(session: &str) {
    let _ = std::fs::remove_dir_all(aside(session));
}

/// Every session that has something saved, by name.
pub fn list() -> Vec<(String, SavedSession)> {
    let mut all: Vec<(String, SavedSession)> = entries().into_iter().filter_map(|name| load(&name).map(|saved| (name, saved))).collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

/// Remove the pane files of panes that are no longer part of the session.
fn prune_panes(session: &str, keep: &[u64]) {
    for entry in std::fs::read_dir(dir(session)).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(id) = name.strip_prefix("pane-").and_then(|n| n.strip_suffix(".txt")).and_then(|n| n.parse::<u64>().ok()) else { continue };
        if !keep.contains(&id) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// A date and time as the clock on the wall shows it: `2026-11-11 10:42`.
pub fn wall_time(unix: u64) -> String {
    unsafe {
        let secs = unix as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&secs, &mut tm);
        format!("{:04}-{:02}-{:02} {:02}:{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min)
    }
}

/// What goes under what a pane showed at a time before this.
pub fn note_of(unix: u64) -> String {
    format!("restored · as it was on {}", wall_time(unix).replace(' ', " at "))
}

/// What the server remembers about its own saving.
#[derive(Default)]
pub struct Saving {
    /// When the session is next to be written out, if anything has happened.
    pub due: Option<Instant>,
    /// The layout as it was last written, to write it only when it changes.
    layout: String,
    /// For each pane, the moment of the output its saved text goes up to.
    panes: HashMap<u64, Instant>,
    /// Nothing is written before this (see `HOLD_AFTER_KILL`).
    hold: Option<Instant>,
    /// The session ended because its last shell was closed: nothing of it
    /// is to be kept.
    pub finished: bool,
    /// The shell whose end is being handled right now was killed from
    /// outside, not closed.
    pub killed_now: bool,
    /// What to say in the first pane of a session that starts in place of
    /// a saved one that could not be made out.
    pub unread: Vec<String>,
}

impl Server {
    /// Something happened; write the session out before long.
    pub(super) fn schedule_save(&mut self) {
        if self.saving.due.is_none() && self.cfg.restore != Restore::Off {
            self.saving.due = Some(Instant::now() + save_after());
        }
    }

    /// What a pane shows has been replaced, though nothing was printed in
    /// it: what is saved of it is written again.
    pub(super) fn save_again(&mut self, pane: u64) {
        self.saving.panes.remove(&pane);
        self.schedule_save();
    }

    /// A shell has ended, by itself or killed from outside.
    pub(super) fn hold_saves(&mut self) {
        self.saving.hold = Some(Instant::now() + HOLD_AFTER_KILL);
    }

    pub(super) fn saves_held(&self) -> bool {
        self.saving.hold.is_some_and(|until| Instant::now() < until)
    }

    fn snapshot(&self) -> SavedSession {
        let tabs = self
            .tabs
            .iter()
            .map(|tab| SavedTab {
                name: tab.name.clone(),
                color: tab.color,
                layout: tab.panes.layout().clone(),
                focus: tab.panes.focus,
                zoomed: tab.panes.zoomed,
                panes: tab
                    .panes
                    .iter()
                    .map(|p| SavedPane {
                        id: p.id,
                        cwd: p.cwd.clone(),
                        from: p.started_in().map(str::to_string),
                        host: p.there().map(|t| t.host.clone()),
                        key: p.there().map(|t| t.key),
                        // (Kept with what was on screen: `layout` keeps none of that.)
                        // (Or what it was offered again, while it still is.)
                        running: p.running_line().or_else(|| p.was_running.clone()).filter(|cmd| self.cfg.restore == Restore::All && !secret_in(cmd)),
                        claude: self.claude_in(p),
                    })
                    .collect(),
                conversation: tab.agent.saved.as_ref().map(|s| s.id.clone()),
                panel: tab.agent.visible,
                float: tab.panes.float.clone(),
            })
            .collect();
        SavedSession { version: VERSION, saved: store::now(), active: self.active, tabs }
    }

    /// Claude Code in this pane, to be resumed after a restart: running
    /// there now, or resumed there already and not yet run again.
    fn claude_in(&self, p: &Pane) -> Option<crate::claudecode::Found> {
        if self.cfg.restore != Restore::All || self.cfg.resume_claude == ResumeClaude::Off || p.there().is_some() {
            return None;
        }
        // (Running, though the shell may not have said what was typed: a
        // line sent with `astrum send`, a shell without the integration.)
        let running = p.running_line().is_some() || p.job().is_some_and(|j| !crate::procinfo::is_shell(&j.name) && j.name != "a program");
        if !running {
            return p.was_running.as_ref().and(p.claude_was.clone());
        }
        let mut found = p.foreground_group().and_then(crate::claudecode::in_group)?;
        if secret_in(&found.args.join(" ")) {
            found.args.clear();
        }
        Some(found)
    }

    /// The command line that brings back Claude Code where it was running
    /// in `was`, if it was and it can be.
    /// With it, whether that is sure enough to be typed unasked.
    fn claude_again(was: &SavedPane, alone: bool) -> Option<(String, bool)> {
        use crate::claudecode::{args_in, is_claude, resume_line, talks};
        let typed = was.running.as_deref().filter(|cmd| is_claude(cmd));
        // (Where the system does not say what it was started with, what was typed does.)
        let args = |found: &[String]| if found.is_empty() { typed.map(args_in).unwrap_or_default() } else { found.to_vec() };
        match &was.claude {
            Some(found) => Some(resume_line(&args(&found.args), Some(&found.session), found.busy)),
            // Without its id, the newest conversation of the directory is
            // its own only if no other pane there was running one, and
            // then only likely so: it is not told to go on.
            None if alone => typed.filter(|cmd| talks(cmd)).map(|_| resume_line(&args(&[]), None, false)),
            None => None,
        }
    }

    /// Write out whatever has changed since the last time.
    pub(super) fn save_session(&mut self) {
        self.saving.due = None;
        if self.cfg.restore == Restore::Off || self.tabs.is_empty() {
            return;
        }
        if self.saves_held() {
            self.saving.due = self.saving.hold;
            return;
        }
        let session = self.session.clone();
        let snapshot = self.snapshot();
        // The time of saving aside, has the layout changed?
        let layout = serde_json::to_string(&SavedSession { saved: 0, ..snapshot.clone() }).unwrap_or_default();
        let mut failed = None;
        if layout != self.saving.layout {
            match serde_json::to_vec_pretty(&snapshot).map_err(std::io::Error::other).and_then(|bytes| write_private(&dir(&session).join("session.json"), &bytes)) {
                Ok(()) => self.saving.layout = layout,
                Err(e) => failed = Some(e),
            }
        }
        let keep: Vec<u64> = self.tabs.iter().flat_map(|t| t.panes.iter().map(|p| p.id)).collect();
        if self.cfg.restore == Restore::All {
            for pane in self.tabs.iter().flat_map(|t| t.panes.iter()) {
                if self.saving.panes.get(&pane.id) == Some(&pane.last_output) {
                    continue;
                }
                // (A shell on a machine that has not answered yet: what it
                // showed, which is not on the screen until then.)
                let waiting = pane.there().and_then(|there| there.before.as_ref()).map(|(text, note)| crate::pane::noted(text, note));
                // (A full-screen program has the screen: keep what was saved before it.)
                let Some(text) = waiting.or_else(|| pane.dump()) else { continue };
                match write_private(&pane_file(&session, pane.id), text.as_bytes()) {
                    Ok(()) => {
                        self.saving.panes.insert(pane.id, pane.last_output);
                    }
                    Err(e) => failed = Some(e),
                }
            }
            prune_panes(&session, &keep);
        } else {
            // Nothing of what the panes showed is kept: so nothing is
            // remembered as saved either, or a pane that stayed quiet
            // would not be written again if this is turned back on.
            prune_panes(&session, &[]);
            self.saving.panes.clear();
        }
        self.saving.panes.retain(|id, _| keep.contains(id));
        if let Some(e) = failed {
            eprintln!("astrum: could not save the session: {e}");
        }
    }

    /// The last thing a server does with its saved session, unless the
    /// session is over (see `set_aside`): write it one more time. Stopped
    /// on purpose (`astrum kill`), always; told to stop from outside while
    /// shells have just been ending, not: that is the machine going down,
    /// and what is on disk is from before it began.
    pub(super) fn save_at_exit(&mut self, on_purpose: bool) {
        if self.cfg.restore == Restore::Off {
            forget(&self.session);
        } else if on_purpose || !self.saves_held() {
            self.saving.hold = None;
            self.save_session();
        }
    }

    /// Has the session ended by its last shell being closed?
    pub(super) fn finished(&self) -> bool {
        self.saving.finished && self.cfg.restore != Restore::Off
    }

    /// Bring back the tabs of the session of this name that was running
    /// before, if there is one saved. False if there was nothing to restore.
    pub(super) fn restore_session(&mut self) -> bool {
        if self.cfg.restore == Restore::Off {
            forget(&self.session);
            return false;
        }
        // (What an earlier server set aside and never got to throw away.)
        discard_aside(&self.session);
        let saved = match read(&self.session) {
            Kept::Session(saved) => saved,
            Kept::Nothing => return false,
            Kept::Unread(why) => {
                self.saving.unread = vec![
                    format!("the saved session {why}, so this one starts afresh"),
                    match keep_unread(&self.session) {
                        Ok(to) => format!("It is kept in {}", paths::tildify(&to.to_string_lossy())),
                        Err(e) => format!("It could not be put aside, and will be written over: {e}"),
                    },
                ];
                return false;
            }
        };
        let (cols, rows) = self.pane_size(false);
        let note = note_of(saved.saved);
        let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
        let mut conversations = Vec::new();
        // Directories where more than one pane was running Claude Code with no id known.
        let unknown: Vec<&Option<String>> = saved.tabs.iter().flat_map(|t| &t.panes).filter(|p| p.claude.is_none() && p.running.as_deref().is_some_and(crate::claudecode::talks)).map(|p| &p.cwd).collect();
        for tab in &saved.tabs {
            let mut ids = HashMap::new();
            let mut list = Vec::new();
            for was in &tab.panes {
                // A shell on another machine is looked for there: it may
                // well still be running. What it showed is put back only
                // if it turns out not to be (see `far`).
                if let (Some(host), Some(key)) = (&was.host, was.key) {
                    let mut pane = self.held_again(host, key, cols, rows, was.cwd.clone());
                    if self.cfg.restore == Restore::All {
                        if let (Some(text), Some(there)) = (pane_text(&self.session, was.id), pane.there_mut()) {
                            there.before = Some((text, note.clone()));
                        }
                    }
                    ids.insert(was.id, pane.id);
                    list.push(pane);
                    continue;
                }
                // Where its shell was; or, where that is no folder of this
                // machine's, where what it was running was started.
                let dirs = [was.cwd.as_deref(), was.from.as_deref()];
                let found = dirs.into_iter().flatten().find(|dir| std::path::Path::new(dir).is_dir());
                // (For a command that goes to another machine, the folder it
                // is given from does not matter; and `cwd` may be one there.)
                let goes_away = was.running.as_deref().is_some_and(|cmd| !super::careful::destinations(cmd).is_empty());
                let gone = was.from.as_deref().or(was.cwd.as_deref()).filter(|_| found.is_none() && !goes_away);
                let Some(mut pane) = self.spawn_pane(Some(found.unwrap_or(&home)), cols, rows) else { continue };
                if self.cfg.restore == Restore::All {
                    if let Some(text) = pane_text(&self.session, was.id) {
                        pane.preload(&text, &note);
                    }
                }
                let again = match self.cfg.resume_claude {
                    ResumeClaude::Off => None,
                    _ => Self::claude_again(was, unknown.iter().filter(|cwd| **cwd == &was.cwd).count() <= 1),
                };
                // The shell is in the home folder instead: what was running
                // is neither run nor offered there, where it could work on
                // other files than it was meant for.
                if let Some(dir) = gone {
                    pane.say(&format!("there is no folder {} now, so this shell is in your home folder", paths::tildify(dir)));
                    if let Some(line) = again.map(|(line, _)| line).or_else(|| was.running.clone()) {
                        pane.say(&format!("was running there, and is not run again: {line}"));
                    }
                    ids.insert(was.id, pane.id);
                    list.push(pane);
                    continue;
                }
                match (again, &was.running) {
                    (Some((line, true)), _) if self.cfg.resume_claude == ResumeClaude::Auto => pane.resume_claude(&line, was.claude.clone()),
                    (Some((line, _)), _) => {
                        pane.offer_again(&line);
                        pane.claude_was = was.claude.clone();
                    }
                    (None, Some(cmd)) => pane.offer_again(cmd),
                    (None, None) => {}
                }
                ids.insert(was.id, pane.id);
                list.push(pane);
            }
            let Some(first) = list.first().map(|p| p.id) else { continue };
            let panes = Panes::restored_with(list, &tab.layout, &ids, tab.focus, tab.zoomed, tab.float.clone());
            let mut agent = AgentSession::new();
            agent.visible = tab.panel;
            self.tabs.push(Tab { id: first, panes, name: tab.name.clone(), agent, focus: Focus::Shell, activity: false, owner: None, sized: (0, 0), color: tab.color });
            if let Some(id) = &tab.conversation {
                conversations.push((self.tabs.len() - 1, id.clone(), tab.panel));
            }
        }
        if self.tabs.is_empty() {
            return false;
        }
        self.active = saved.active.min(self.tabs.len() - 1);
        // Each tab's conversation with the agent comes back with it.
        for (idx, id, panel) in conversations {
            if store::load(&id).is_ok() && self.load_conversation(idx, &id) {
                self.tabs[idx].agent.visible = panel;
            }
            // Wherever the keyboard was, a restored tab starts in its shell.
            self.tabs[idx].focus = Focus::Shell;
        }
        let n = self.tabs.len();
        self.toast(format!("Restored {n} tab{} from {}", if n == 1 { "" } else { "s" }, store::ago(saved.saved, store::now())));
        // The new panes have new numbers: write the session out under them.
        self.save_session();
        self.dirty = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_session_reads_back_and_tolerates_older_files() {
        let saved = SavedSession {
            version: VERSION,
            saved: 1_700_000_000,
            active: 1,
            tabs: vec![SavedTab {
                name: Some("build".into()),
                color: Some(crate::server::TabColor::Green),
                layout: Node::Split { side_by_side: true, share: 400, a: Box::new(Node::Leaf(3)), b: Box::new(Node::Leaf(7)) },
                focus: 7,
                zoomed: false,
                panes: vec![
                    SavedPane { id: 3, cwd: Some("/tmp".into()), from: None, host: None, key: None, running: Some("npm run dev".into()), claude: None },
                    SavedPane { id: 5, cwd: Some("/src".into()), from: Some("/elsewhere".into()), host: None, key: None, running: Some("claude --model opus".into()), claude: Some(crate::claudecode::Found { session: "s-1".into(), busy: true, args: vec!["--model".into(), "opus".into()] }) },
                    SavedPane { id: 7, cwd: None, from: None, host: Some("-p 2222 me@far".into()), key: Some(u64::MAX), running: None, claude: None },
                ],
                conversation: Some("2026-11-11-abc".into()),
                panel: true,
                float: None,
            }],
        };
        let text = serde_json::to_string(&saved).unwrap();
        assert_eq!(serde_json::from_str::<SavedSession>(&text).unwrap(), saved);
        // Fields added later may be missing from a file written earlier.
        let old = r#"{"version":1,"saved":5,"active":0,"tabs":[{"layout":{"Leaf":1},"focus":1,"panes":[{"id":1}]}]}"#;
        let read: SavedSession = serde_json::from_str(old).unwrap();
        assert_eq!(read.tabs[0].panes[0].cwd, None);
        assert!(!read.tabs[0].panel && read.tabs[0].conversation.is_none());
    }

    #[test]
    fn claude_code_is_resumed_with_its_own_conversation_when_that_is_known() {
        use crate::claudecode::{CONTINUE, Found};
        let pane = |running: &str, claude: Option<Found>| SavedPane { id: 1, cwd: Some("/src".into()), from: None, host: None, key: None, running: Some(running.into()), claude };
        let idle = Found { session: "s-1".into(), busy: false, args: vec![] };
        // (The options come from what was typed when the system did not say.)
        let again = |was: &SavedPane, alone: bool| Server::claude_again(was, alone);
        assert_eq!(again(&pane("claude --model opus 'fix it'", Some(idle.clone())), false), Some(("claude --model opus --resume s-1".to_string(), true)));
        let busy = Found { busy: true, args: vec!["--verbose".into()], ..idle.clone() };
        assert_eq!(again(&pane("cc", Some(busy)), false), Some((format!("claude --verbose --resume s-1 '{CONTINUE}'"), true)));
        // An option not known here: resumed without it, and only when asked.
        let newer = Found { args: vec!["--newer-option".into(), "something".into()], ..idle };
        assert_eq!(again(&pane("claude", Some(newer)), false), Some(("claude --resume s-1".to_string(), false)));
        // Its id not known: the newest conversation of the directory, only when asked, and not told to go on.
        assert_eq!(again(&pane("claude --model opus", None), true), Some(("claude --model opus --continue".to_string(), false)));
        // Another pane in the same directory was running one too: which is whose is not known.
        assert_eq!(again(&pane("claude", None), false), None);
        // Not a conversation, though the command is Claude Code's.
        assert_eq!(again(&pane("claude mcp list", None), true), None);
        assert_eq!(again(&pane("claude -p 'say hi'", None), true), None);
        assert_eq!(again(&pane("npm run dev", None), true), None);
    }

    #[test]
    fn wall_time_reads_as_a_date() {
        let text = wall_time(1_700_000_000);
        assert_eq!(text.len(), 16, "{text}");
        assert!(text.starts_with("2023-11-1"), "{text}");
    }
}
