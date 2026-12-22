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
    let (p, n): (Vec<char>, Vec<char>) = (pattern.trim().to_lowercase().chars().collect(), name.to_lowercase().chars().collect());
    if p.is_empty() {
        return false;
    }
    // (One pass, going back to the last star when the way on fails: a
    // pattern of many stars costs no more than a short one.)
    let (mut i, mut j) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while j < n.len() {
        if i < p.len() && p[i] == '*' {
            star = Some((i, j));
            i += 1;
        } else if i < p.len() && p[i] == n[j] {
            i += 1;
            j += 1;
        } else if let Some((at, took)) = star {
            star = Some((at, took + 1));
            i = at + 1;
            j = took + 1;
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

/// The machines a command line goes to, where it is `ssh` or one of its
/// kind: `ssh -p 2222 deploy@prod-1 uptime` goes to `deploy@prod-1`. (Of
/// a line of several commands, any of them may be the one that is
/// running: `cd ops && ssh prod-1` goes there too.)
pub fn destinations(cmd: &str) -> Vec<String> {
    parts(cmd).iter().filter_map(|words| destination(words)).collect()
}

/// A command line in its commands (at `;`, `|` and `&`), each in its
/// words, with the quotes taken off.
pub(super) fn parts(cmd: &str) -> Vec<Vec<String>> {
    let mut all = vec![Vec::new()];
    let (mut word, mut begun, mut quote) = (String::new(), false, None);
    let mut chars = cmd.chars();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => word.push(c),
            None if c == '\'' || c == '"' => (quote, begun) = (Some(c), true),
            None if c == '\\' => {
                word.extend(chars.next());
                begun = true;
            }
            None if c.is_whitespace() || matches!(c, ';' | '|' | '&') => {
                if begun || !word.is_empty() {
                    all.last_mut().expect("one at least").push(std::mem::take(&mut word));
                    begun = false;
                }
                if !c.is_whitespace() {
                    all.push(Vec::new());
                }
            }
            None => word.push(c),
        }
    }
    if begun || !word.is_empty() {
        all.last_mut().expect("one at least").push(word);
    }
    all
}

fn destination(words: &[String]) -> Option<String> {
    // The options of `ssh` that take what follows them.
    const WITH_VALUE: &str = "BbcDEeFIiJLlmOopQRSWw";
    // What may stand before the program: `VAR=value`, and the like of `exec`.
    let mut words = words.iter().map(String::as_str).skip_while(|w| (w.contains('=') && !w.starts_with('-')) || matches!(*w, "exec" | "command" | "time" | "nohup" | "env"));
    let program = words.next()?;
    let program = program.rsplit('/').next().unwrap_or(program);
    if program == "sshpass" {
        // (Its own options, then the `ssh` it runs.)
        words.by_ref().find(|w| w.rsplit('/').next() == Some("ssh"))?;
    } else if !matches!(program, "ssh" | "mosh" | "autossh" | "et" | "telnet" | "slogin") {
        return None;
    }
    let mut skip = false;
    for word in words {
        if skip {
            skip = false;
        } else if let Some(option) = word.strip_prefix('-') {
            // (`-p 22` is two words, `-p22` one; `--` and long options take none.)
            skip = option.len() == 1 && option.chars().all(|c| WITH_VALUE.contains(c));
        } else {
            let dest = word.strip_prefix("ssh://").unwrap_or(word);
            let dest = dest.split('/').next().unwrap_or(dest);
            // (A port after the name is not part of it; nor the brackets of an address.)
            let (user, host) = dest.rsplit_once('@').map_or(("", dest), |(u, h)| (u, h));
            let host = host.strip_prefix('[').and_then(|h| h.split(']').next()).unwrap_or_else(|| if host.matches(':').count() == 1 { host.split(':').next().unwrap_or(host) } else { host });
            return Some(if user.is_empty() { host.to_string() } else { format!("{user}@{host}") }).filter(|d| !d.is_empty());
        }
    }
    None
}

impl Server {
    /// The names the machine a pane's shell is on goes by, the one to
    /// call it by first: as it was named to `ssh` (with and without the
    /// user), and as it names itself. None for a shell on this machine.
    ///
    /// A shell is on another machine when its tab is (`there`), when the
    /// pane has reached one and Astrum was carried in (`inner`), or when
    /// the pane is simply running `ssh` to one: that last is known from
    /// the command line alone, and is enough to be careful by.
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
        for dest in pane.running_cmd().map(destinations).unwrap_or_default() {
            names.push(dest.rsplit('@').next().unwrap_or(&dest).to_string());
            names.push(dest);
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
            self.cfg.change_careful(|marks| marks.push(name.clone()));
            self.toast(format!("Careful on {name}: the agent asks before every command and change there, autopilot or not"));
        } else {
            self.cfg.change_careful(|marks| marks.retain(|pattern| !names.iter().any(|n| matches(pattern, n))));
            // (What the config file marks is the file's to unmark.)
            match self.careful_on(self.tabs[idx].panes.focused()) {
                Some(_) => self.toast(format!("{name} is marked in the config file (`careful = […]`): take it out there")),
                None => self.toast(format!("No longer careful on {name}")),
            }
        }
        self.force_redraw();
    }

    /// The state file has changed: the marks on machines are read again,
    /// so that one made in another session holds in this one too.
    pub(super) fn careful_read_again(&mut self) {
        // (A file that cannot be read just now changes nothing.)
        let Some(marks) = crate::config::Config::careful_in_file() else { return };
        if marks != self.cfg.state.careful {
            self.cfg.state.careful = marks;
            self.force_redraw();
        }
    }

    /// A click on CAREFUL in the status bar: what it means.
    pub(super) fn explain_careful(&mut self) {
        let name = self.tab().and_then(|t| self.careful_on(t.panes.focused())).unwrap_or_else(|| "this machine".into());
        self.toast(format!("You asked to be careful on {name}: the agent asks before every command and change there · right-click the tab to change that"));
    }
}

#[cfg(test)]
mod tests {
    use super::{destinations, matches};

    #[test]
    fn where_a_command_line_goes() {
        let to = |cmd: &str| destinations(cmd).join(" ");
        assert_eq!(to("ssh prod-1"), "prod-1");
        assert_eq!(to("ssh -p 2222 -i ~/.ssh/key deploy@prod-1 uptime"), "deploy@prod-1");
        assert_eq!(to("TERM=xterm /usr/bin/ssh -A -o StrictHostKeyChecking=no db.example.com"), "db.example.com");
        assert_eq!(to("ssh -p2222 ssh://ada@prod-2:2222"), "ada@prod-2");
        assert_eq!(to("sshpass -p x ssh -tt root@[fe80::1]"), "root@fe80::1");
        assert_eq!(to("mosh web-3 -- tmux a"), "web-3");
        // What is in quotes is one word, whatever is in it.
        assert_eq!(to("ssh -o 'ProxyCommand ssh jump nc %h %p' -J \"a b\" prod-3 'ls; ssh other'"), "prod-3");
        // Any command of the line may be the one that is running.
        assert_eq!(to("cd ops && exec ssh prod-4; echo back"), "prod-4");
        assert_eq!(to("ssh one 'uptime'; ssh two"), "one two");
        assert_eq!(to("git push ssh://host/repo"), "");
        assert_eq!(to("ssh"), "");
        assert_eq!(to("echo ssh prod-1 | cat"), "");
        assert_eq!(to("ssh-keygen -t ed25519"), "");
    }

    #[test]
    fn a_star_stands_for_anything() {
        assert!(matches("prod-*", "prod-web-3") && matches("PROD-*", "prod-") && matches("*.example.com", "db.example.com"));
        assert!(matches("db", "DB") && matches("*", "anything") && matches("a*c*e", "abcde"));
        assert!(!matches("prod-*", "preprod-1") && !matches("db", "db2") && !matches("", "x") && !matches("*.example.com", "example.com"));
        assert!(matches("*a*b", "xxaxxb") && !matches("*a*b", "xxaxxbx") && matches("a*", "a") && !matches("a*b", "a"));
        // Many stars cost no more than one.
        assert!(!matches(&"*a".repeat(40), &"a".repeat(39)) && matches(&"*a".repeat(40), &"a".repeat(60)));
    }
}
