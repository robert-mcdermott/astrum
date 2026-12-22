//! What is in a pane, taken somewhere it can be used: put to the agent
//! with a question ("Ask the agent about this"), or written to a file to
//! keep or pass on ("Save this command and its output").
//!
//! Both start from a right-click in a pane: on text that is selected, or
//! on a command that has ended (its rows are known from the shell's
//! marks). What is attached for the agent is shown above its prompt until
//! the question is sent, and can be taken off again. A file is text, or a
//! web page that keeps the colors; secrets are taken out of either as
//! they are of what goes to the model.

use super::session::Attached;
use super::{Focus, Menu, MenuAction, Overlay, Server};
use crate::pane::{Rows, Run};
use crate::paths;
use crate::theme::Theme;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::vte::ansi::{Color as CellColor, NamedColor};
use ratatui::style::Color;
use std::path::PathBuf;

fn lines_of(n: usize) -> String {
    format!("{n} line{}", if n == 1 { "" } else { "s" })
}

/// A command's rows as plain text, a line each.
fn plain(lines: &[Vec<Run>]) -> Vec<String> {
    lines.iter().map(|line| line.iter().map(|run| run.text.as_str()).collect::<String>().trim_end().to_string()).collect()
}

impl Server {
    /// Put text from the terminal above the agent's prompt, for a question
    /// to be typed under it.
    fn attach_for_agent(&mut self, label: String, text: String) {
        let Some(tab) = self.tab_mut() else { return };
        tab.agent.attached = Some(Attached { label, text });
        tab.agent.visible = true;
        tab.agent.scroll = 0;
        tab.focus = Focus::Agent;
        self.toast("Attached · type your question about it and press Enter");
        self.force_redraw();
    }

    /// Right-click → Ask the agent about the selection.
    pub(super) fn ask_about_selection(&mut self) {
        let Some(text) = self.tab().and_then(|t| t.panes.focused().selection_text()) else {
            self.toast("Nothing is selected");
            return;
        };
        let label = format!("{} selected in the terminal", lines_of(text.trim_end().lines().count()));
        self.attach_for_agent(label, text);
    }

    /// Right-click → Ask the agent about this command.
    pub(super) fn ask_about_command(&mut self, rows: &Rows) {
        let Some(lines) = self.tab().and_then(|t| t.panes.focused().command_runs(rows)) else {
            self.toast("That command's lines are no longer kept");
            return;
        };
        let text = plain(&lines).join("\n");
        // (Its secrets out before it is cut short: half of one is no longer
        // known for what it is. The label goes to the model with the text.)
        let cmd = if rows.cmd.is_empty() { "a command".to_string() } else { format!("`{}`", crate::ui::text::truncate(&self.scrubbed(&rows.cmd), 40)) };
        let label = format!("{cmd} and what it printed ({})", lines_of(lines.len().saturating_sub(1)));
        self.attach_for_agent(label, text);
    }

    /// The agent's prompt lets go of what was attached to it.
    pub(super) fn unattach(&mut self) {
        if let Some(tab) = self.tab_mut() {
            tab.agent.attached = None;
        }
        self.dirty = true;
    }

    /// Right-click → Save this command and its output…: as what?
    pub(super) fn open_save_menu(&mut self) {
        let items = vec![("Save it as text".to_string(), MenuAction::SaveAs(false)), ("Save it as a web page, with its colors".to_string(), MenuAction::SaveAs(true))];
        self.ui.overlay = Some(Overlay::Menu(Menu { at: self.ui.menu_at, items, selected: 0 }));
        self.dirty = true;
    }

    /// Where saved files go: `save_dir`, or the Downloads folder where
    /// there is one, or the home folder.
    fn save_dir(&self) -> PathBuf {
        let home = paths::home();
        if !self.cfg.save_dir.trim().is_empty() {
            return paths::resolve(self.cfg.save_dir.trim(), &home.to_string_lossy());
        }
        let downloads = home.join("Downloads");
        if downloads.is_dir() { downloads } else { home }
    }

    /// Write a command and what it printed to a file, and copy the file's path.
    pub(super) fn save_command(&mut self, rows: &Rows, html: bool) {
        let Some(lines) = self.tab().and_then(|t| t.panes.focused().command_runs(rows)) else {
            self.toast("That command's lines are no longer kept");
            return;
        };
        let text = plain(&lines);
        // Secrets are taken out, as for the model. A line with one in it
        // is written without its colors (the text is no longer the cells').
        let scrubbed = self.scrubbed(&text.join("\n"));
        // (Line for line, an empty last one too: what was printed often
        // ends in one, and the lines have to match up to keep their colors.)
        let clean: Vec<String> = if text.is_empty() { Vec::new() } else { scrubbed.split('\n').map(str::to_string).collect() };
        // (The page and the file are named after the command: none in
        // those either.)
        let title = self.scrubbed(&rows.cmd);
        let content = if !html {
            format!("{}\n", scrubbed.trim_end())
        } else if clean.len() == text.len() {
            page(&title, &lines, &text, &clean, &self.theme, self.cfg.theme_terminal)
        } else {
            // (Something of several lines was taken out: the lines no
            // longer match up, and none keeps its colors.)
            page(&title, &[], &[], &clean, &self.theme, self.cfg.theme_terminal)
        };
        let dir = self.save_dir();
        match write_new(&dir, &title, if html { "html" } else { "txt" }, &content) {
            Ok(path) => {
                let shown = paths::tildify(&path.to_string_lossy());
                self.copy_to_clipboard(path.to_string_lossy().into_owned());
                self.toast(format!("Saved to {shown} · its path is copied"));
            }
            Err(e) => self.toast(format!("Could not save it in {}: {e}", paths::tildify(&dir.to_string_lossy()))),
        }
    }
}

/// A name for the file from the command's first words: `cargo-test`.
fn slug(cmd: &str) -> String {
    let mut out = String::new();
    for ch in cmd.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= 24 {
            break;
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() { "command".to_string() } else { out }
}

fn stamp() -> String {
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut tm);
        format!("{:04}{:02}{:02}-{:02}{:02}{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
    }
}

/// Write a new file in `dir`, never over one that is there.
fn write_new(dir: &std::path::Path, cmd: &str, ext: &str, content: &str) -> std::io::Result<PathBuf> {
    use std::io::Write;
    std::fs::create_dir_all(dir)?;
    let base = format!("astrum-{}-{}", slug(cmd), stamp());
    for n in 1..100 {
        let name = if n == 1 { format!("{base}.{ext}") } else { format!("{base}-{n}.{ext}") };
        let path = dir.join(name);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                file.write_all(content.as_bytes())?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("too many files of that name"))
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn hex(color: Color) -> Option<String> {
    match color {
        Color::Rgb(r, g, b) => Some(format!("#{r:02x}{g:02x}{b:02x}")),
        _ => None,
    }
}

/// A cell's color as a web page has it, or `None` for the page's own.
fn css(color: CellColor, th: &Theme, recolor: bool, is_fg: bool) -> Option<String> {
    let default = matches!(color, CellColor::Named(NamedColor::Foreground | NamedColor::Background | NamedColor::BrightForeground | NamedColor::DimForeground));
    if default {
        return None;
    }
    // As the pane shows it: the theme's sixteen colors where the theme
    // gives them to programs, else the usual ones.
    hex(crate::ui::term_color(color, th, recolor, is_fg)).or_else(|| Some(crate::snapshot::css(color, if is_fg { "#d0d0d8" } else { "#14141c" })))
}

/// The web page: the command's rows with their colors. `shown` is the
/// text of each row as it is to be written; a row whose text is not what
/// its cells hold (a secret was taken out of it) is written plain.
fn page(cmd: &str, lines: &[Vec<Run>], text: &[String], shown: &[String], th: &Theme, recolor: bool) -> String {
    let themed = recolor && !th.flat;
    let fg = themed.then_some(th.term_fg).and_then(hex).unwrap_or_else(|| "#d0d0d8".into());
    let bg = themed.then_some(th.term_bg).and_then(hex).unwrap_or_else(|| "#14141c".into());
    let mut body = String::new();
    for (i, row) in shown.iter().enumerate() {
        match lines.get(i).filter(|_| text.get(i) == Some(row)) {
            Some(runs) => {
                // (What was blank at the end of the row is not written.)
                let mut left = row.chars().count();
                for run in runs {
                    let part: String = run.text.chars().take(left).collect();
                    left -= part.chars().count();
                    if part.is_empty() {
                        break;
                    }
                    let (mut f, mut b) = (css(run.fg, th, recolor, true), css(run.bg, th, recolor, false));
                    if run.flags.contains(Flags::INVERSE) {
                        (f, b) = (Some(b.unwrap_or_else(|| bg.clone())), Some(f.unwrap_or_else(|| fg.clone())));
                    }
                    let mut style = String::new();
                    if let Some(f) = f {
                        style.push_str(&format!("color:{f};"));
                    }
                    if let Some(b) = b {
                        style.push_str(&format!("background:{b};"));
                    }
                    for (flag, rule) in [(Flags::BOLD, "font-weight:700;"), (Flags::ITALIC, "font-style:italic;"), (Flags::DIM, "opacity:.65;"), (Flags::STRIKEOUT, "text-decoration:line-through;"), (Flags::HIDDEN, "visibility:hidden;")] {
                        if run.flags.contains(flag) {
                            style.push_str(rule);
                        }
                    }
                    if run.flags.intersects(Flags::ALL_UNDERLINES) {
                        style.push_str("text-decoration:underline;");
                    }
                    if style.is_empty() {
                        body.push_str(&escape(&part));
                    } else {
                        body.push_str(&format!("<span style=\"{style}\">{}</span>", escape(&part)));
                    }
                }
            }
            None => body.push_str(&escape(row)),
        }
        body.push('\n');
    }
    let title = if cmd.is_empty() { "A command and its output".to_string() } else { escape(cmd) };
    format!(
        "<!doctype html>\n<html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{title}</title>\n\
         <style>body{{background:{bg};color:{fg};margin:24px}}pre{{font:13px/1.4 ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;margin:0;white-space:pre-wrap;word-break:break-word}}</style>\n\
         </head><body>\n<pre>{body}</pre>\n</body></html>\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, fg: CellColor, flags: Flags) -> Run {
        Run { text: text.into(), fg, bg: CellColor::Named(NamedColor::Background), flags }
    }

    #[test]
    fn a_file_is_named_after_its_command() {
        assert_eq!(slug("cargo test --release"), "cargo-test-release");
        assert_eq!(slug("./deploy.sh production && echo done-with-a-long-tail"), "deploy-sh-production-ech");
        assert_eq!(slug("  ||  "), "command");
    }

    #[test]
    fn a_page_keeps_the_colors_and_leaves_out_what_was_taken_out() {
        let th = crate::theme::default_theme();
        let plain_fg = CellColor::Named(NamedColor::Foreground);
        let lines = vec![
            vec![run("$ make <all>", plain_fg, Flags::empty())],
            vec![run("error", CellColor::Named(NamedColor::Red), Flags::BOLD), run(": no rule   ", plain_fg, Flags::empty())],
            vec![run("TOKEN=abc123", plain_fg, Flags::empty())],
        ];
        let text = plain(&lines);
        let shown = vec![text[0].clone(), text[1].clone(), "TOKEN=[redacted]".to_string()];
        let html = page("make <all>", &lines, &text, &shown, &th, true);
        assert!(html.contains("<title>make &lt;all&gt;</title>") && html.contains("$ make &lt;all&gt;\n"), "{html}");
        assert!(html.contains("font-weight:700;\">error</span>: no rule\n"), "{html}");
        assert!(html.contains("TOKEN=[redacted]") && !html.contains("abc123"), "{html}");
    }
}
