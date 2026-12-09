//! Machines to be careful on.
//!
//! Some machines are not for trying things out on: the one that serves
//! the customers, the one with the only copy. A machine can be marked as
//! one to be careful on, by a right-click on a tab that is on it (or on a
//! shell that has reached it) or with `careful = ["prod-*"]` in the config
//! file. Its tabs then have their numbers in red, the status bar says
//! CAREFUL while the keyboard is there, and the agent asks before every
//! command and every change to a file there, whatever it may do elsewhere:
//! autopilot does not apply, nor the list of commands that need no asking,
//! nor "don't ask again this session". Looking (reading a file, searching)
//! is still not asked about.

use super::{MenuAction, Server, Tab};
use crate::pane::Pane;

/// Does a name match a pattern in which `*` stands for anything? Capitals
/// are not told apart.
pub fn matches(pattern: &str, name: &str) -> bool {
    fn at(p: &[char], n: &[char]) -> bool {
        match p.split_first() {
            None => n.is_empty(),
            Some(('*', rest)) => (0..=n.len()).any(|skip| at(rest, &n[skip..])),
            Some((c, rest)) => n.first().is_some_and(|d| d == c) && at(rest, &n[1..]),
        }
    }
    let (p, n): (Vec<char>, Vec<char>) = (pattern.trim().to_lowercase().chars().collect(), name.to_lowercase().chars().collect());
    !p.is_empty() && at(&p, &n)
}

impl Server {
    /// The names the machine a pane's shell is on goes by, the one to
    /// call it by first: as it was named to `ssh` (with and without the
    /// user), and as it names itself. None for a shell on this machine.
    fn machine_names(&self, pane: &Pane) -> Vec<String> {
        let mut names = Vec::new();
        if let Some(inner) = pane.inner() {
            names.extend([inner.host.clone(), inner.label()]);
        } else if let Some(there) = pane.there() {
            let dest = there.host.split_whitespace().last().unwrap_or(&there.host).to_string();
            names.push(dest.rsplit('@').next().unwrap_or(&dest).to_string());
            names.push(dest);
            if let Some(m) = self.far(&there.host).and_then(|f| f.there.as_ref()) {
                names.extend([m.host.clone(), format!("{}@{}", m.user, m.host)]);
            }
        }
        names.retain(|n| !n.is_empty());
        names
    }

    /// The machine a pane's shell is on, if it is one to be careful on.
    pub fn careful_on(&self, pane: &Pane) -> Option<String> {
        let names = self.machine_names(pane);
        let marked = self.cfg.careful.iter().chain(self.cfg.state.careful.iter().flatten()).any(|pattern| names.iter().any(|name| matches(pattern, name)));
        if marked { names.into_iter().next() } else { None }
    }

    /// Is any of a tab's shells on a machine to be careful on?
    pub fn tab_careful(&self, tab: &Tab) -> bool {
        tab.panes.iter().any(|p| self.careful_on(p).is_some())
    }

    /// The machine the agent of a tab works on, if it is one to be careful on.
    pub fn agent_careful(&self, idx: usize) -> Option<String> {
        self.careful_on(self.tabs.get(idx)?.panes.agent())
    }

    /// The entry for a tab's menu, where the tab is on another machine.
    pub(super) fn careful_menu_item(&self, tab: &Tab) -> Option<(String, MenuAction)> {
        let pane = tab.panes.focused();
        let name = self.machine_names(pane).into_iter().next()?;
        let label = match self.careful_on(pane) {
            None => format!("Be careful on this machine ({name})"),
            Some(_) => format!("Stop being careful on {name}"),
        };
        Some((label, MenuAction::Careful(tab.id)))
    }

    /// Mark the machine a tab is on as one to be careful on, or take the
    /// mark off.
    pub(super) fn toggle_careful(&mut self, idx: usize) {
        let Some(tab) = self.tabs.get(idx) else { return };
        let pane = tab.panes.focused();
        let names = self.machine_names(pane);
        let Some(name) = names.first().cloned() else { return };
        if self.careful_on(pane).is_none() {
            self.cfg.state.careful.get_or_insert_with(Vec::new).push(name.clone());
            self.cfg.save_state();
            self.toast(format!("Careful on {name}: the agent asks before every command and change there, autopilot or not"));
        } else {
            if let Some(marks) = self.cfg.state.careful.as_mut() {
                let before = marks.len();
                marks.retain(|pattern| !names.iter().any(|n| matches(pattern, n)));
                if marks.len() != before {
                    self.cfg.save_state();
                }
            }
            // (What the config file marks is the file's to unmark.)
            match self.careful_on(self.tabs[idx].panes.focused()) {
                Some(_) => self.toast(format!("{name} is marked in the config file (`careful = […]`): take it out there")),
                None => self.toast(format!("No longer careful on {name}")),
            }
        }
        self.force_redraw();
    }

    /// A click on CAREFUL in the status bar: what it means.
    pub(super) fn explain_careful(&mut self) {
        let name = self.tab().and_then(|t| self.careful_on(t.panes.focused())).unwrap_or_else(|| "this machine".into());
        self.toast(format!("You asked to be careful on {name}: the agent asks before every command and change there · right-click the tab to change that"));
    }
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn a_star_stands_for_anything() {
        assert!(matches("prod-*", "prod-web-3") && matches("PROD-*", "prod-") && matches("*.example.com", "db.example.com"));
        assert!(matches("db", "DB") && matches("*", "anything") && matches("a*c*e", "abcde"));
        assert!(!matches("prod-*", "preprod-1") && !matches("db", "db2") && !matches("", "x") && !matches("*.example.com", "example.com"));
    }
}
