//! The history of commands (see `crate::history`), as the session uses it:
//! each command that ends at a prompt is written down, and the list of
//! them is there to choose from, which types one at the prompt without
//! running it.

use super::{Overlay, PickItem, Picker, PickerKind, Server};
use crate::history::{self, Entry};
use crate::pane::Block;
use crate::paths;
use std::collections::HashSet;

/// How many commands the list offers at most (the newest, each once).
const LISTED: usize = 2000;

impl Server {
    /// A command has ended in a pane: it is kept, where a history is kept.
    pub(super) fn record_command(&mut self, idx: usize, pane: u64, block: &Block) {
        if let Some(p) = self.tabs.get(idx).and_then(|t| t.panes.get(pane)) {
            self.record_block(p, block);
        }
    }

    /// The same for the pane itself, wherever it is (one closed by hand
    /// and still kept is in no tab).
    pub(super) fn record_block(&self, p: &crate::pane::Pane, block: &Block) {
        // (Nor a line typed with a space in front, as shells have it.)
        if !self.cfg.history || block.aside {
            return;
        }
        let Some(cmd) = history::kept(&block.cmd) else { return };
        // A secret in it is taken out, whatever is sent to the model or not.
        let known: Vec<String> = self.cfg.providers.values().filter_map(|p| p.resolved_key()).collect();
        let (cmd, _) = crate::agent::redact::scrub(&cmd, &known);
        // The machine, where the shell is on another: one a tab is on, or
        // one reached from the pane with the agent taken in.
        let host = match (p.inner(), p.there()) {
            (Some(inner), _) => Some(inner.label()),
            (None, Some(there)) => Some(there.host.split_whitespace().last().unwrap_or(&there.host).to_string()),
            (None, None) => None,
        };
        let ms = block.took.as_millis() as u64;
        let entry = Entry { cmd, cwd: block.cwd.clone(), host, exit: block.exit, at: history::now().saturating_sub(ms / 1000), ms, session: self.session.clone() };
        // (A failure is said once, not for every command while it lasts.)
        static FAILING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        match history::append(&entry) {
            Ok(()) => FAILING.store(false, std::sync::atomic::Ordering::Relaxed),
            Err(e) if !FAILING.swap(true, std::sync::atomic::Ordering::Relaxed) => eprintln!("astrum: could not add to the history of commands: {e}"),
            Err(_) => {}
        }
    }

    /// The list of commands that were run, to choose one from: the newest
    /// first, each once, those run in this folder marked.
    pub fn open_history(&mut self, filter: &str) {
        if !self.cfg.history {
            self.toast("No history of commands is kept: Settings → Keep a history of commands");
            return;
        }
        let all = history::load();
        let now = history::now();
        let here = self.tab().and_then(|t| t.panes.focused().cwd.clone());
        let mut seen: HashSet<&str> = HashSet::new();
        let items: Vec<PickItem> = all
            .iter()
            .rev()
            .filter(|e| seen.insert(e.cmd.as_str()))
            .take(LISTED)
            .map(|e| {
                let mut detail = super::store::ago(e.at, now);
                if let Some(host) = &e.host {
                    detail.push_str(&format!(" · {host}"));
                }
                if let Some(cwd) = &e.cwd {
                    let place = if e.host.is_some() { cwd.clone() } else { paths::tildify(cwd) };
                    detail.push_str(&format!(" · {}", if e.host.is_none() && Some(cwd) == here.as_ref() { "here".to_string() } else { place }));
                }
                if let Some(code) = e.exit.filter(|code| *code != 0) {
                    detail.push_str(&format!(" · exit {code}"));
                }
                let first = e.cmd.lines().next().unwrap_or("");
                let label = if e.cmd.lines().count() > 1 { format!("{first} …") } else { first.to_string() };
                PickItem { label, detail, value: e.cmd.clone() }
            })
            .collect();
        let note = if items.is_empty() {
            "Nothing yet: commands are kept from now on, as each one ends".to_string()
        } else {
            "Enter types it at the prompt without running it · Esc closes".to_string()
        };
        self.ui.overlay = Some(Overlay::Picker(Picker { kind: PickerKind::History, title: "History of commands".into(), items, filter: filter.trim().to_string(), selected: 0, loading: false, note, original_theme: None, pending_delete: None }));
        self.dirty = true;
    }

    /// What the agent is told when it searches the history.
    pub(super) fn history_for_agent(&self, call: &crate::agent::ToolCall) -> String {
        if !self.cfg.history {
            return "The user keeps no history of commands (it is turned off in their settings).".to_string();
        }
        let query = history::Query {
            words: call.str_arg("query").unwrap_or_default().split_whitespace().map(|w| w.to_lowercase()).collect(),
            folder: call.str_arg("folder").filter(|f| !f.trim().is_empty()).map(|f| paths::resolve(f, "/").display().to_string()),
            host: call.str_arg("machine").filter(|h| !h.trim().is_empty()).map(str::to_string),
            failed: call.bool_arg("failed"),
            days: call.u64_arg("days"),
        };
        let limit = call.u64_arg("limit").unwrap_or(20).clamp(1, 100) as usize;
        let all = history::load();
        let found = history::search(&all, &query, limit);
        if found.is_empty() {
            return format!("No command in the history matches ({} kept in all). The history holds commands run in Astrum since it began to be kept, not the shell's own history file.", all.len());
        }
        let mut out = format!("{} command{}, the newest first:\n\n", found.len(), if found.len() == 1 { "" } else { "s" });
        out.push_str(&found.iter().map(|e| history::line(e)).collect::<Vec<_>>().join("\n"));
        out
    }
}
