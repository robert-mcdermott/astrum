//! Bringing back a tab or pane that was closed by hand.
//!
//! Closing a pane ends its shell, and whatever ran in it: one slip on a
//! tab's `✕` and an hour's work is gone. So what is closed by hand (the
//! `✕`, a middle-click, the menu, the key) is not ended at once. It is
//! taken out of the session and kept here, still running, for
//! `undo_close_secs`; "undo" on the status bar puts it back where it was.
//! When the time is up it is dropped, which is what ends its shells.
//!
//! Not kept: a shell that ended by itself, the session's last tab (closing
//! it ends the session, as it always did), and a pane whose shell is on
//! another machine (the machines a session reaches are worked out from its
//! tabs, and one put aside would be lost sight of across a reconnection).
//! Nothing here is saved with the session or carried onto a new Astrum.

use super::panes::{Panes, Seat};
use super::session::AgentSession;
use super::{Focus, Server, Tab};
use crate::keys::Action;
use crate::pane::Pane;
use std::time::{Duration, Instant};

pub(super) struct Closed {
    at: Instant,
    /// What it was called, for saying what would come back.
    name: String,
    what: What,
}

enum What {
    /// A tab, and the place it had in the bar.
    Tab(Box<Tab>, usize),
    /// A pane, the tab it was in, and how it sat in that tab's splits.
    Pane(Box<Pane>, u64, Option<Seat>),
}

impl Server {
    /// How long what is closed by hand is kept, if it is kept at all.
    fn keeps_closed(&self) -> Option<Duration> {
        (self.cfg.undo_close_secs > 0).then(|| Duration::from_secs(self.cfg.undo_close_secs))
    }

    /// What "undo" would bring back: the name of what was closed last.
    pub fn closed_last(&self) -> Option<String> {
        self.closed.last().map(|c| c.name.clone())
    }

    fn say_closed(&mut self, what: &str) {
        let key = self.keymap.label(Action::UndoClose, &self.prefix.label());
        let secs = self.cfg.undo_close_secs;
        self.toast(format!("Closed {what}, still running for {secs}s · undo on the status bar, or {key}"));
    }

    /// Close a tab because someone asked to. Unless it is the last one, it
    /// is kept for a while.
    pub(super) fn close_tab_by_hand(&mut self, idx: usize) {
        let Some(tab) = self.tabs.get(idx) else { return };
        let far = tab.panes.iter().any(|p| p.there().is_some());
        if self.keeps_closed().is_none() || self.tabs.len() < 2 || far {
            self.remove_tab(idx);
            return;
        }
        let name = crate::ui::tab_title(tab, self.cfg.tab_title);
        // Its agent stops, as it does when a tab closes for good; whoever
        // waits for a command in it (`astrum run --wait`) hears now.
        self.cancel_turn(idx, "The tab was closed.");
        self.tabs[idx].agent.detached = false;
        let panes: Vec<u64> = self.tabs[idx].panes.iter().map(|p| p.id).collect();
        for pane in panes {
            self.pane_ended(pane, None);
        }
        let Some(tab) = self.take_tab(idx) else { return };
        self.closed.push(Closed { at: Instant::now(), name: format!("tab \"{name}\""), what: What::Tab(Box::new(tab), idx) });
        self.say_closed("the tab");
    }

    /// Close a pane because someone asked to. The last pane of a tab is
    /// the tab.
    pub(super) fn close_pane_by_hand(&mut self, idx: usize, pane: u64) {
        let Some(tab) = self.tabs.get(idx) else { return };
        if tab.panes.len() < 2 {
            self.close_tab_by_hand(idx);
            return;
        }
        let Some(p) = tab.panes.get(pane) else { return };
        if self.keeps_closed().is_none() || p.there().is_some() {
            self.remove_pane(idx, pane);
            return;
        }
        let name = p.running_cmd().map(str::to_string).unwrap_or_else(|| p.shell_name.clone());
        let (tab_id, seat) = (tab.id, tab.panes.seat_of(pane));
        self.pane_ended(pane, None);
        let Some(taken) = self.take_pane(idx, pane) else { return };
        self.closed.push(Closed { at: Instant::now(), name: format!("pane \"{}\"", name.split_whitespace().next().unwrap_or(&name)), what: What::Pane(Box::new(taken), tab_id, seat) });
        self.say_closed("the pane");
    }

    /// Bring back what was closed last, where it was.
    pub fn undo_close(&mut self) {
        let Some(closed) = self.closed.pop() else {
            self.toast("Nothing closed is still kept");
            return;
        };
        match closed.what {
            What::Tab(tab, at) => {
                let at = at.min(self.tabs.len());
                let id = tab.id;
                let others = self.views_tabs();
                self.tabs.insert(at, *tab);
                self.repoint_views(others, None);
                self.active = self.tab_index(id).unwrap_or(at);
            }
            What::Pane(pane, tab, seat) => match self.tab_index(tab) {
                Some(idx) => {
                    let tab = &mut self.tabs[idx];
                    tab.panes.put(*pane, seat);
                    tab.focus = Focus::Shell;
                    Self::agent_follows(tab);
                    self.active = idx;
                }
                // (The tab it was in has gone since: it is a tab of its own.)
                None => {
                    let id = pane.id;
                    self.tabs.push(Tab { id, panes: Panes::new(*pane), name: None, agent: AgentSession::new(), focus: Focus::Shell, activity: false, owner: None, sized: (0, 0), color: None });
                    self.active = self.tabs.len() - 1;
                }
            },
        }
        self.toast(format!("Brought back the {}", closed.name));
        self.force_redraw();
    }

    /// What has been kept for its time is let go of: its shells end.
    pub(super) fn closed_tick(&mut self, now: Instant) {
        let Some(keep) = self.keeps_closed() else {
            self.closed.clear();
            return;
        };
        let before = self.closed.len();
        self.closed.retain(|c| now.duration_since(c.at) < keep);
        self.dirty |= self.closed.len() != before;
    }

    /// Output of a pane that is kept here: it is taken in, so that the
    /// pane shows what it should if it comes back.
    pub(super) fn closed_pty(&mut self, pane: u64, data: &[u8]) {
        let mut events = Vec::new();
        for closed in &mut self.closed {
            let found = match &mut closed.what {
                What::Tab(tab, _) => tab.panes.get_mut(pane),
                What::Pane(p, ..) => (p.id == pane).then_some(&mut **p),
            };
            if let Some(p) = found {
                p.feed(data, &mut events);
                break;
            }
        }
        // Nothing it says is acted on while it is put aside, but a command
        // that ended there is still one that was run.
        for event in events {
            let crate::pane::PaneEvent::CommandFinished(block) = event else { continue };
            let kept = self.closed.iter().find_map(|closed| match &closed.what {
                What::Tab(tab, _) => tab.panes.get(pane),
                What::Pane(p, ..) => (p.id == pane).then_some(&**p),
            });
            if let Some(p) = kept {
                self.record_block(p, &block);
            }
        }
    }

    /// A shell that is kept here has ended by itself: there is nothing of
    /// it left to bring back.
    pub(super) fn closed_pane_ended(&mut self, pane: u64) {
        let before = self.closed.len();
        self.closed.retain_mut(|closed| match &mut closed.what {
            What::Pane(p, ..) => p.id != pane,
            What::Tab(tab, _) if tab.panes.get(pane).is_some() => tab.panes.len() > 1 && tab.panes.remove(pane),
            What::Tab(..) => true,
        });
        self.dirty |= self.closed.len() != before;
    }
}
