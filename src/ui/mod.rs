//! Drawing. Every frame is composed into a ratatui `Buffer`; the server then
//! diffs it against the previous frame and ships only the changed cells.

pub mod code;
pub mod text;

use crate::config::{Autonomy, TabTitle};
use crate::pane::{CopyMode, Pane};
use crate::paths;
use crate::server::session::{AgentSession, InputMode, Item, ToolItem, ToolState};
use crate::keys::Action;
use crate::server::settings::{SECTIONS, SettingsView};
use crate::server::{Focus, Hit, Menu, OFFERED, Overlay, PanelMap, PanelRow, Picker, Server, Tab, WALKTHROUGH_STEPS, Walk};
use crate::theme::Theme;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::vte::ansi::{Color as TermColor, CursorShape, NamedColor};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Widget};
use text::{Styles, truncate, truncate_left, width};
use unicode_width::UnicodeWidthChar;

const SPINNER: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub struct Cursor {
    pub x: u16,
    pub y: u16,
    /// DECSCUSR parameter (0 = the host terminal's default).
    pub shape: u8,
}

pub struct Layout {
    pub tabbar: Rect,
    pub pane: Rect,
    pub panel: Option<Rect>,
    /// With the panel beside the shell: the line between them, which is
    /// also the handle for resizing.
    pub edge: Option<Rect>,
    pub status: Option<Rect>,
}

/// Where everything goes. `side`, when the agent panel is docked beside the
/// shell, is the share of the width it takes, in thousandths; otherwise the
/// panel sits below the shell and takes `panel_pct` of the height.
///
/// `tabs_w` is the width of the list of tabs down the left side, where
/// there is one: it takes those columns for the whole height, and the row
/// the tab bar would have had goes to the shell. With 0 the tabs are in
/// the bar along the top.
pub fn layout(cols: u16, rows: u16, panel: bool, panel_pct: u16, side: Option<u16>, status_bar: bool, tabs_w: u16) -> Layout {
    let status_h = if status_bar && rows >= 6 { 1 } else { 0 };
    let status = (status_h > 0).then(|| Rect::new(0, rows - 1, cols, 1));
    // The tabs, and what is left for everything else.
    let (tabbar, area) = if tabs_w > 0 && tabs_w < cols {
        let h = rows.saturating_sub(status_h).max(1);
        (Rect::new(0, 0, tabs_w, h), Rect::new(tabs_w, 0, cols - tabs_w, h))
    } else {
        (Rect::new(0, 0, cols, 1), Rect::new(0, 1, cols, rows.saturating_sub(1 + status_h).max(1)))
    };
    let body = area.height;
    // Beside the shell, if both keep a usable width.
    if let (true, Some(share)) = (panel && area.width >= 80, side) {
        let panel_w = (((cols as u32 * share as u32 + 500) / 1000) as u16).clamp(36, area.width - 41);
        let pane_w = area.width - panel_w - 1;
        return Layout {
            tabbar,
            pane: Rect::new(area.x, area.y, pane_w, body),
            panel: Some(Rect::new(area.x + pane_w + 1, area.y, panel_w, body)),
            edge: Some(Rect::new(area.x + pane_w, area.y, 1, body)),
            status,
        };
    }
    let panel_h = if panel && body >= 8 {
        ((rows as u32 * panel_pct as u32 / 100) as u16).clamp(7.min(body - 3), body - 3)
    } else if panel {
        body.saturating_sub(1)
    } else {
        0
    };
    let pane_h = body - panel_h;
    Layout {
        tabbar,
        pane: Rect::new(area.x, area.y, area.width, pane_h),
        panel: (panel_h > 0).then(|| Rect::new(area.x, area.y + pane_h, area.width, panel_h)),
        edge: None,
        status,
    }
}

/// The narrowest window in which the tabs can be a list at the side.
pub const SIDE_TABS_FROM: u16 = 70;
/// How many columns that list takes when it is folded.
pub const SIDE_TABS_FOLDED: u16 = 5;

pub fn tab_title(tab: &Tab, by: TabTitle) -> String {
    if let Some(name) = &tab.name {
        return name.clone();
    }
    // A tab on another machine says which, before what it is doing there.
    match tab.panes.focused().there() {
        Some(there) => {
            let host = there.host.split_whitespace().last().unwrap_or(&there.host);
            let host = host.rsplit('@').next().unwrap_or(host);
            format!("{}: {}", truncate(host, 16), doing_title(tab, by))
        }
        None => doing_title(tab, by),
    }
}

/// A tab's title from what its shell is doing or where it is, the one
/// `by` names first.
fn doing_title(tab: &Tab, by: TabTitle) -> String {
    let pane = tab.panes.focused();
    let program = || {
        let cmd = pane.running_cmd()?;
        let word = cmd
            .split_whitespace()
            .find(|w| !w.contains('=') && !matches!(*w, "sudo" | "env" | "command" | "exec" | "nohup" | "time"))
            .unwrap_or("");
        let base = word.rsplit('/').next().unwrap_or(word);
        (!base.is_empty()).then(|| base.to_string())
    };
    let folder = || {
        let cwd = pane.cwd.as_ref().filter(|_| pane.integrated)?;
        let tilde = paths::tildify(cwd);
        if tilde == "~" || tilde == "/" {
            return Some(tilde);
        }
        Some(tilde.rsplit('/').next().unwrap_or(&tilde).to_string())
    };
    let first = match by {
        TabTitle::Program => program().or_else(folder),
        TabTitle::Folder => folder().or_else(program),
    };
    if let Some(title) = first {
        return title;
    }
    match &pane.osc_title {
        Some(t) if !t.trim().is_empty() => t.trim().to_string(),
        _ => pane.shell_name.clone(),
    }
}

/// Write text at (x, y), clipped to `max_x` (exclusive). Returns the next x.
fn put(buf: &mut Buffer, x: u16, y: u16, s: &str, style: Style, max_x: u16) -> u16 {
    if x >= max_x || y >= buf.area.height {
        return x;
    }
    let (nx, _) = buf.set_stringn(x, y, s, (max_x - x) as usize, style);
    nx
}

fn fill(buf: &mut Buffer, area: Rect, style: Style) {
    for y in area.y..area.y + area.height {
        for x in area.x..area.x + area.width {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.reset();
                cell.set_style(style);
            }
        }
    }
}

/// A filled label. Flat themes have no backgrounds, so they invert instead.
fn chip_style(th: &Theme, bg: Color, fg: Color) -> Style {
    if th.flat { Style::default().fg(bg).add_modifier(Modifier::REVERSED | Modifier::BOLD) } else { Style::default().fg(fg).bg(bg).add_modifier(Modifier::BOLD) }
}

fn hover_bg(th: &Theme, base: Style, hovered: bool) -> Style {
    if !hovered {
        base
    } else if th.flat {
        base.add_modifier(Modifier::UNDERLINED)
    } else {
        base.bg(th.overlay)
    }
}

pub fn draw(s: &mut Server, buf: &mut Buffer) -> Option<Cursor> {
    let th = s.theme.clone();
    let mut hits: Vec<(Rect, Hit)> = Vec::new();
    let active = s.active.min(s.tabs.len().saturating_sub(1));
    let panel_visible = s.tabs[active].agent.visible;
    let l = s.layout(panel_visible);

    if l.tabbar.height > 1 {
        draw_tabs_side(s, &th, l.tabbar, buf, &mut hits);
    } else {
        draw_tabbar(s, &th, l.tabbar, buf, &mut hits);
    }

    let mut cursor = draw_panes(s, &th, l.pane, buf, &mut hits);
    if s.tabs[active].focus != Focus::Shell {
        cursor = None;
    }
    if let Some(edge) = l.edge {
        // The line between the shell and a panel beside it; drag it to resize.
        let lit = s.ui.hover == Some(Hit::Divider);
        let style = Style::default().fg(if lit { th.accent } else { th.border }).bg(th.bg);
        for y in edge.y..edge.y + edge.height {
            if let Some(cell) = buf.cell_mut((edge.x, y)) {
                cell.reset();
                cell.set_symbol("│");
                cell.set_style(style);
            }
        }
        hits.push((edge, Hit::Divider));
    }
    if let Some(area) = l.panel {
        let c = draw_panel(s, &th, area, buf, &mut hits, l.edge.is_some());
        if s.tabs[active].focus == Focus::Agent {
            cursor = c;
        }
    }
    if let Some(area) = l.status {
        draw_status(s, &th, area, buf, &mut hits);
    }
    if let Some((msg, _)) = &s.ui.toast {
        let w = (width(msg) as u16 + 4).min(s.cols.saturating_sub(2));
        let area = Rect::new(s.cols.saturating_sub(w + 1), 1.min(s.rows.saturating_sub(1)), w, 1);
        let style = if th.flat { Style::default().add_modifier(Modifier::REVERSED) } else { Style::default().fg(th.text).bg(th.overlay) };
        fill(buf, area, style);
        let x = put(buf, area.x, area.y, "▌ ", style.fg(th.accent), area.x + area.width);
        put(buf, x, area.y, &truncate(msg, w.saturating_sub(3) as usize), style, area.x + area.width);
    }
    if s.ui.overlay.is_some() {
        cursor = draw_overlay(s, &th, buf, &mut hits);
    }
    pair_wide_cells(buf);
    s.ui.hits = hits;
    cursor
}

/// Make a frame say what its double-width characters do on a terminal.
///
/// A terminal draws such a character over two cells, and gives the second
/// the character's colors. A frame holds it in one cell, and whatever was
/// drawn there in the next. Left like that, what Astrum believes is on the
/// terminal's screen and what is there drift apart: the second cell, once
/// the character has gone, can keep a background nobody asked for.
///
/// So the cell after each double-width character is made its second half:
/// blank, in the character's colors, and not to be sent on its own. Where
/// something else was drawn in that cell (the edge of a menu, or the end
/// of the row), the character cannot be shown, and a blank stands in.
fn pair_wide_cells(buf: &mut Buffer) {
    use ratatui::buffer::{Cell, CellDiffOption};
    let width = buf.area.width as usize;
    if width == 0 {
        return;
    }
    for row in buf.content.chunks_mut(width) {
        let mut x = 0;
        while x < row.len() {
            let symbol = row[x].symbol();
            if symbol.is_ascii() || crate::ui::text::width(symbol) < 2 {
                x += 1;
                continue;
            }
            let (fg, bg, modifier) = (row[x].fg, row[x].bg, row[x].modifier);
            let free = row.get(x + 1).is_some_and(|next| next.symbol() == " " && (next.bg == bg || *next == Cell::EMPTY));
            if free {
                let next = &mut row[x + 1];
                next.reset();
                next.fg = fg;
                next.bg = bg;
                next.modifier = modifier;
                next.diff_option = CellDiffOption::Skip;
                x += 2;
            } else {
                row[x].set_char(' ');
                x += 1;
            }
        }
    }
}

// ---- tab bar ----------------------------------------------------------------

fn draw_tabbar(s: &Server, th: &Theme, area: Rect, buf: &mut Buffer, hits: &mut Vec<(Rect, Hit)>) {
    let bar = Style::default().fg(th.subtext).bg(th.bar);
    fill(buf, area, bar);
    let y = area.y;
    let end = area.x + area.width;
    let mut x = put(buf, area.x, y, " ✦ ", Style::default().fg(th.accent).bg(th.bar).add_modifier(Modifier::BOLD), end);

    // The session's name, which a click turns into the list of sessions.
    let session = format!(" {} ▾ ", s.session);
    let right_w = width(&session) as u16;
    let n = s.tabs.len().max(1) as u16;
    let avail = area.width.saturating_sub(x + 3 + right_w);
    // " 1 title ✕ " costs the title plus 7 columns.
    let title_w = (avail / n).saturating_sub(7).clamp(3, 22) as usize;

    for (i, tab) in s.tabs.iter().enumerate() {
        if x + 8 > end.saturating_sub(right_w + 3) {
            put(buf, x, y, "…", bar, end);
            x += 1;
            break;
        }
        let is_active = i == s.active;
        let hovered = s.ui.hover == Some(Hit::Tab(i)) || s.ui.hover == Some(Hit::CloseTab(i));
        let base = if is_active {
            if th.flat { Style::default().add_modifier(Modifier::BOLD | Modifier::REVERSED) } else { Style::default().fg(th.text).bg(th.surface).add_modifier(Modifier::BOLD) }
        } else {
            hover_bg(th, bar, hovered)
        };
        let start = x;
        // (A tab on a machine to be careful on has its number in red.)
        let num_style = if s.tab_careful(tab) {
            base.fg(th.red).add_modifier(Modifier::BOLD)
        } else if is_active && !th.flat {
            base.fg(th.accent)
        } else {
            base
        };
        // (A tab given a color has a bar of it where the space was.)
        match tab.color {
            Some(color) => {
                x = put(buf, x, y, "▎", base.fg(color.of(th)), end);
                x = put(buf, x, y, &format!("{} ", i + 1), num_style, end);
            }
            None => x = put(buf, x, y, &format!(" {} ", i + 1), num_style, end),
        }
        if let Some((glyph, color)) = tab_marker(s, th, i, tab, is_active) {
            x = put(buf, x, y, glyph, base.fg(color), end);
            x = put(buf, x, y, " ", base, end);
        }
        x = put(buf, x, y, &truncate(&tab_title(tab, s.cfg.tab_title), title_w), base, end);
        x = put(buf, x, y, " ", base, end);
        let close_start = x;
        let close_hover = s.ui.hover == Some(Hit::CloseTab(i));
        let close_style = if close_hover { base.fg(th.red).add_modifier(Modifier::BOLD) } else { base.fg(th.muted) };
        x = put(buf, x, y, "✕", close_style, end);
        x = put(buf, x, y, " ", base, end);
        hits.push((Rect::new(start, y, x - start, 1), Hit::Tab(i)));
        hits.push((Rect::new(close_start.saturating_sub(1), y, (x - close_start + 1).min(3), 1), Hit::CloseTab(i)));
    }

    let plus_start = x;
    let plus = hover_bg(th, bar.fg(th.accent2).add_modifier(Modifier::BOLD), s.ui.hover == Some(Hit::NewTab));
    x = put(buf, x, y, " + ", plus, end);
    hits.push((Rect::new(plus_start, y, x - plus_start, 1), Hit::NewTab));

    if right_w > 0 && end > x + right_w {
        let hovered = s.ui.hover == Some(Hit::SessionName);
        put(buf, end - right_w, y, &session, hover_bg(th, bar.fg(th.muted), hovered), end);
        hits.push((Rect::new(end - right_w, y, right_w, 1), Hit::SessionName));
    }
}

/// A tab's activity marker: agent working, command running, or unseen
/// output. (An agent waiting for an answer is told apart from one at work,
/// and one that finished while the tab was not in front is marked. And the
/// same for what its panes say: one needs you, or has finished or failed
/// while nobody could see it.)
fn tab_marker(s: &Server, th: &Theme, i: usize, tab: &Tab, is_active: bool) -> Option<(&'static str, Color)> {
    use crate::signal::Need;
    let panes = s.panes_say(i).map(|said| (said.need, said.news));
    if tab.agent.approval.is_some() || matches!(panes, Some((Need::NeedsYou, _))) {
        Some(("?", th.yellow))
    } else if tab.agent.busy {
        Some((SPINNER[s.ui.spinner % SPINNER.len()], th.accent2))
    } else if (tab.agent.unseen && matches!(&tab.agent.ended, Some((_, crate::server::session::Ended::Failed(_))))) || panes == Some((Need::Failed, true)) {
        Some(("✗", th.red))
    } else if tab.agent.unseen || panes == Some((Need::Done, true)) {
        Some(("✓", th.green))
    } else if tab.activity {
        Some(("●", th.accent))
    } else if (tab.panes.iter().any(|p| p.is_busy()) || matches!(panes, Some((Need::Working, _)))) && !is_active {
        Some(("●", th.yellow))
    } else {
        None
    }
}

/// What a tab is doing, in a few words, for the line under its name in the
/// list at the side: its agent's question or work, what a pane of it says,
/// or else where its shell is and what runs there.
fn tab_doing(s: &Server, th: &Theme, i: usize, tab: &Tab, room: usize) -> (String, Color) {
    use crate::server::agents_ops::{headline, Doing};
    match s.doing(i) {
        // (The mark before the tab's name says that its agent asks, or
        // is at work: this is what about. A command is itself what is
        // asked; of a file's path the end tells most.)
        Doing::Asks { question, first, .. } => {
            let about = if !first.is_empty() && (question == "Run this command?" || question.starts_with("Type this")) { first } else { question };
            let text = match about.split_once(' ') {
                Some((verb @ ("Edit" | "Create" | "Rewrite"), path)) => format!("{verb} {}", truncate_left(path, room.saturating_sub(width(verb) + 1))),
                _ => truncate(&about, room),
            };
            return (text, th.yellow);
        }
        Doing::Working { status, on, .. } => return (truncate(if on.is_empty() { &status } else { &on }, room), th.accent2),
        Doing::Following => return (truncate("following a command", room), th.accent2),
        _ => {}
    }
    if let Some(said) = s.panes_say(i) {
        return (truncate(&headline(said), room), th.subtext);
    }
    let pane = tab.panes.focused();
    let place = pane.cwd.as_ref().filter(|_| pane.integrated).map(|cwd| if pane.there().is_some() { cwd.clone() } else { paths::tildify(cwd) });
    // (Whichever of the two the tab's name does not already say.)
    let named_by_folder = tab.name.is_none() && (s.cfg.tab_title == TabTitle::Folder || pane.running_cmd().is_none());
    let panes = if tab.panes.len() > 1 { format!("{} panes · ", tab.panes.len()) } else { String::new() };
    let room = room.saturating_sub(width(&panes));
    let text = match (pane.running_cmd(), place) {
        (Some(cmd), _) if named_by_folder || tab.name.is_some() => truncate(cmd, room),
        // (Not the name over again, where the name is all there is to say.)
        (_, Some(place)) if place == tab_title(tab, s.cfg.tab_title) => (if pane.at_prompt() { "at the prompt" } else { "" }).to_string(),
        // (Of a long path, the end is what tells one from another.)
        (_, Some(place)) => truncate_left(&place, room),
        (Some(cmd), None) => truncate(cmd, room),
        (None, None) => String::new(),
    };
    (format!("{panes}{text}").trim_end_matches(" · ").to_string(), th.muted)
}

/// The tabs as a list down the left side of the window, in place of the
/// bar along the top: for each its number, its marker and its name, and
/// under that what it is doing. The top row has the session's name and the
/// button that folds the list to a few columns (numbers and markers only).
fn draw_tabs_side(s: &Server, th: &Theme, area: Rect, buf: &mut Buffer, hits: &mut Vec<(Rect, Hit)>) {
    let bar = Style::default().fg(th.subtext).bg(th.bar);
    fill(buf, area, bar);
    // The line between the list and everything else.
    let edge = area.x + area.width - 1;
    for y in area.y..area.y + area.height {
        if let Some(cell) = buf.cell_mut((edge, y)) {
            cell.set_symbol("│");
            cell.set_style(bar.fg(th.border));
        }
    }
    let (x0, end) = (area.x, edge);
    let w = (end - x0) as usize;
    let folded = s.cfg.tabs_folded;
    let fold_style = hover_bg(th, bar.fg(th.accent2).add_modifier(Modifier::BOLD), s.ui.hover == Some(Hit::FoldTabs));

    // The top row.
    let y = area.y;
    if folded {
        put(buf, x0, y, &format!("{:^w$}", "»"), fold_style, end);
        hits.push((Rect::new(x0, y, w as u16, 1), Hit::FoldTabs));
    } else {
        let x = put(buf, x0, y, " ✦ ", Style::default().fg(th.accent).bg(th.bar).add_modifier(Modifier::BOLD), end);
        let name = format!("{} ▾", truncate(&s.session, w.saturating_sub(9)));
        let stop = put(buf, x, y, &name, hover_bg(th, bar.fg(th.muted), s.ui.hover == Some(Hit::SessionName)), end);
        hits.push((Rect::new(x0, y, stop - x0, 1), Hit::SessionName));
        let fx = end.saturating_sub(3);
        put(buf, fx, y, " « ", fold_style, end);
        hits.push((Rect::new(fx, y, 3, 1), Hit::FoldTabs));
    }

    // The tabs: two rows each where there is room for that, else one; and
    // in a window too short for them all, those around the one in front.
    let room = area.height.saturating_sub(2) as usize;
    let n = s.tabs.len();
    let each = if !folded && n * 2 <= room { 2 } else { 1 };
    let shown = (room / each).min(n);
    let first = s.active.min(n.saturating_sub(1)).saturating_sub(shown.saturating_sub(1)).min(n.saturating_sub(shown));
    let mut y = area.y + 1;
    for (i, tab) in s.tabs.iter().enumerate().skip(first).take(shown) {
        let is_active = i == s.active;
        let hovered = s.ui.hover == Some(Hit::Tab(i)) || s.ui.hover == Some(Hit::CloseTab(i));
        let base = if is_active {
            if th.flat { Style::default().add_modifier(Modifier::BOLD | Modifier::REVERSED) } else { Style::default().fg(th.text).bg(th.surface).add_modifier(Modifier::BOLD) }
        } else {
            hover_bg(th, bar, hovered)
        };
        fill(buf, Rect::new(x0, y, w as u16, each as u16), base);
        let marker = tab_marker(s, th, i, tab, is_active);
        let num_style = if s.tab_careful(tab) {
            base.fg(th.red).add_modifier(Modifier::BOLD)
        } else if is_active && !th.flat {
            base.fg(th.accent)
        } else {
            base
        };
        if folded {
            // (A tab given a color has its number in it.)
            let number = tab.color.filter(|_| !s.tab_careful(tab)).map_or(num_style, |color| base.fg(color.of(th)));
            let x = put(buf, x0, y, &format!("{:>2} ", i + 1), number, end);
            if let Some((glyph, color)) = marker {
                put(buf, x, y, glyph, base.fg(color), end);
            }
            hits.push((Rect::new(x0, y, w as u16, 1), Hit::Tab(i)));
            y += 1;
            continue;
        }
        let mut x = match tab.color {
            Some(color) => {
                // (Down both of its rows.)
                for row in 0..each as u16 {
                    put(buf, x0, y + row, "▎", base.fg(color.of(th)), end);
                }
                put(buf, x0 + 1, y, &format!("{} ", i + 1), num_style, end)
            }
            None => put(buf, x0, y, &format!(" {} ", i + 1), num_style, end),
        };
        if let Some((glyph, color)) = marker {
            x = put(buf, x, y, glyph, base.fg(color), end);
            x = put(buf, x, y, " ", base, end);
        }
        let close = end.saturating_sub(3);
        put(buf, x, y, &truncate(&tab_title(tab, s.cfg.tab_title), close.saturating_sub(x) as usize), base, close);
        let close_hover = s.ui.hover == Some(Hit::CloseTab(i));
        put(buf, close, y, " ✕ ", if close_hover { base.fg(th.red).add_modifier(Modifier::BOLD) } else { base.fg(th.muted) }, end);
        if each == 2 {
            let (text, color) = tab_doing(s, th, i, tab, w.saturating_sub(4));
            let quiet = if th.flat { base.remove_modifier(Modifier::BOLD) } else { base.fg(color).remove_modifier(Modifier::BOLD) };
            put(buf, x0 + 3, y + 1, &text, quiet, end);
        }
        hits.push((Rect::new(x0, y, w as u16, each as u16), Hit::Tab(i)));
        hits.push((Rect::new(close, y, 3, 1), Hit::CloseTab(i)));
        y += each as u16;
    }
    // (Tabs there is no room for: how many, where the next would be.)
    let hidden = n - shown;
    let plus = hover_bg(th, bar.fg(th.accent2).add_modifier(Modifier::BOLD), s.ui.hover == Some(Hit::NewTab));
    if y < area.y + area.height {
        let label = match (folded, hidden) {
            (true, _) => format!("{:^w$}", "+"),
            (false, 0) => " + new tab".to_string(),
            (false, more) => format!(" + new tab · {more} more"),
        };
        let stop = put(buf, x0, y, &label, plus, end);
        hits.push((Rect::new(x0, y, (stop - x0).max(3), 1), Hit::NewTab));
    }
}

// ---- terminal pane ------------------------------------------------------------

pub(crate) fn term_color(c: TermColor, th: &Theme, recolor: bool, is_fg: bool) -> Color {
    let recolor = recolor && !th.flat;
    let indexed = |i: u8| if recolor && i < 16 { th.ansi[i as usize] } else { Color::Indexed(i) };
    let default = || if !recolor { Color::Reset } else if is_fg { th.term_fg } else { th.term_bg };
    match c {
        TermColor::Spec(rgb) => Color::Rgb(rgb.r, rgb.g, rgb.b),
        TermColor::Indexed(i) => indexed(i),
        TermColor::Named(n) => match n {
            NamedColor::Black => indexed(0),
            NamedColor::Red => indexed(1),
            NamedColor::Green => indexed(2),
            NamedColor::Yellow => indexed(3),
            NamedColor::Blue => indexed(4),
            NamedColor::Magenta => indexed(5),
            NamedColor::Cyan => indexed(6),
            NamedColor::White => indexed(7),
            NamedColor::BrightBlack => indexed(8),
            NamedColor::BrightRed => indexed(9),
            NamedColor::BrightGreen => indexed(10),
            NamedColor::BrightYellow => indexed(11),
            NamedColor::BrightBlue => indexed(12),
            NamedColor::BrightMagenta => indexed(13),
            NamedColor::BrightCyan => indexed(14),
            NamedColor::BrightWhite => indexed(15),
            NamedColor::DimBlack => indexed(0),
            NamedColor::DimRed => indexed(1),
            NamedColor::DimGreen => indexed(2),
            NamedColor::DimYellow => indexed(3),
            NamedColor::DimBlue => indexed(4),
            NamedColor::DimMagenta => indexed(5),
            NamedColor::DimCyan => indexed(6),
            NamedColor::DimWhite => indexed(7),
            _ => default(),
        },
    }
}

/// Draw the front tab's panes and the dividers between them. Returns the
/// cursor of the pane the keyboard is in.
/// Make what is drawn in `rect` fainter: a pane the keyboard is not in,
/// for someone who has asked for those to be dimmed. Where the theme
/// colors what programs print, each color goes part of the way to the
/// background; elsewhere the terminal is asked to draw the text faint.
/// (A picture is left as it is: the cells under it say which picture.)
fn dim(buf: &mut Buffer, rect: Rect, th: &Theme, recolor: bool) {
    let toward = match th.term_bg {
        Color::Rgb(r, g, b) if recolor && !th.flat => Some((r as u16, g as u16, b as u16)),
        _ => None,
    };
    let picture = crate::image::PLACEHOLDER.to_string();
    for y in rect.y..rect.y + rect.height {
        for x in rect.x..rect.x + rect.width {
            let Some(cell) = buf.cell_mut((x, y)) else { continue };
            if cell.symbol() == picture {
                continue;
            }
            match (cell.fg, toward) {
                (Color::Rgb(r, g, b), Some((br, bg, bb))) => {
                    let mix = |c: u8, b: u16| ((c as u16 * 55 + b * 45) / 100) as u8;
                    cell.fg = Color::Rgb(mix(r, br), mix(g, bg), mix(b, bb));
                }
                _ => cell.modifier.insert(Modifier::DIM),
            }
        }
    }
}

fn draw_panes(s: &Server, th: &Theme, area: Rect, buf: &mut Buffer, hits: &mut Vec<(Rect, Hit)>) -> Option<Cursor> {
    let tab = s.tab()?;
    let recolor = s.cfg.theme_terminal;
    // Another terminal may be using this tab, with its panes sized for
    // that one: they are shown here as they are there, as far as they fit.
    let foreign = s.foreign_size();
    if foreign.is_some() {
        return draw_foreign_panes(s, th, tab, area, foreign.unwrap_or_default(), buf, hits);
    }
    let (placed, dividers) = tab.panes.place(area);
    let mut cursor = None;
    let mut focused = area;
    for (id, rect) in &placed {
        let Some(pane) = tab.panes.get(*id) else { continue };
        // A shell on a machine that is not reached: what `ssh` and Astrum
        // have to say about that, in its place.
        if let Some(far) = s.cover_of(pane) {
            let here = *id == tab.panes.focus;
            hits.push((*rect, if here { Hit::Pane } else { Hit::OtherPane(*id) }));
            let at = draw_cover(far, *rect, buf, th, recolor, here.then_some((&s.ui.hover, &mut *hits)));
            if here {
                cursor = at;
                focused = *rect;
            }
            continue;
        }
        if *id == tab.panes.focus {
            hits.push((*rect, Hit::Pane));
            cursor = draw_pane(pane, *rect, buf, th, recolor, Some((&s.ui.hover, &mut *hits)));
            // The link under the pointer stands out.
            if let Some(link) = &s.ui.link {
                light_link(pane, link, *rect, buf, th);
            }
            focused = *rect;
        } else {
            draw_pane(pane, *rect, buf, th, recolor, None);
            if s.cfg.dim_panes {
                dim(buf, *rect, th, recolor);
            }
            hits.push((*rect, Hit::OtherPane(*id)));
        }
    }
    // A divider is lit where it runs along the pane the keyboard is in.
    let background = if recolor && !th.flat { th.term_bg } else { Color::Reset };
    for d in &dividers {
        for y in d.rect.y..d.rect.y + d.rect.height {
            for x in d.rect.x..d.rect.x + d.rect.width {
                let beside = if d.vertical {
                    (x + 1 == focused.x || x == focused.x + focused.width) && y >= focused.y && y < focused.y + focused.height
                } else {
                    (y + 1 == focused.y || y == focused.y + focused.height) && x >= focused.x && x < focused.x + focused.width
                };
                let hovered = s.ui.hover == Some(Hit::Border(d.split));
                let color = if beside || hovered { th.accent } else { th.border };
                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.reset();
                    cell.set_symbol(if d.vertical { "│" } else { "─" });
                    cell.set_style(Style::default().fg(color).bg(background));
                }
            }
        }
        hits.push((d.rect, Hit::Border(d.split)));
    }
    // A pane being moved: it is marked, and so is where it would go.
    if let Some(moving) = s.ui.moving {
        let mark = |buf: &mut Buffer, rect: Rect, text: &str, color: Color| {
            if rect.width < 4 || rect.height < 2 {
                return;
            }
            let edge = Style::default().fg(color).bg(background).add_modifier(Modifier::BOLD);
            Block::bordered().border_type(BorderType::Rounded).border_style(edge).render(rect, buf);
            let text = truncate(text, rect.width.saturating_sub(4) as usize);
            let x = rect.x + (rect.width.saturating_sub(text.chars().count() as u16 + 2)) / 2;
            put(buf, x, rect.y + rect.height / 2, &format!(" {text} "), edge.add_modifier(Modifier::REVERSED), rect.x + rect.width);
        };
        if let Some((_, rect)) = placed.iter().find(|(id, _)| *id == moving) {
            mark(buf, *rect, "moving this pane · Esc lets go", th.muted);
        }
        if let Some((space, _, side)) = s.move_target() {
            mark(buf, space, if side.is_some() { "put it here" } else { "change places" }, th.accent);
        }
    }
    // The floating pane, over all of that.
    draw_float(s, th, tab, area, buf, hits).or(cursor)
}

/// Draw the tab's floating pane, if it has one that is shown: a frame with
/// its title, a ✕ to put it away and a corner to size it by, and the pane
/// inside. Returns its cursor when the keyboard is in it.
fn draw_float(s: &Server, th: &Theme, tab: &crate::server::Tab, area: Rect, buf: &mut Buffer, hits: &mut Vec<(Rect, Hit)>) -> Option<Cursor> {
    let (id, frame) = tab.panes.float_rect(area)?;
    let pane = tab.panes.get(id)?;
    let here = tab.panes.focus == id;
    let recolor = s.cfg.theme_terminal;
    let inside = crate::server::panes::Panes::inside(frame);
    let background = if recolor && !th.flat { th.term_bg } else { Color::Reset };
    let hovered = matches!(s.ui.hover, Some(Hit::FloatTitle | Hit::FloatCorner | Hit::FloatFrame | Hit::FloatClose));
    let edge = Style::default().fg(if here || hovered { th.accent } else { th.border }).bg(background);
    Clear.render(frame, buf);
    Block::bordered().border_type(BorderType::Rounded).border_style(edge).style(Style::default().bg(background)).render(frame, buf);
    let end = frame.x + frame.width - 1;
    let name = pane.running_cmd().map(str::to_string).or_else(|| pane.osc_title.clone()).unwrap_or_else(|| pane.shell_name.clone());
    let room = frame.width.saturating_sub(10) as usize;
    put(buf, frame.x + 2, frame.y, &format!(" {} ", truncate(&name, room)), edge.add_modifier(Modifier::BOLD), end.saturating_sub(4));
    let close = end.saturating_sub(3);
    put(buf, close, frame.y, " ✕ ", edge.fg(if s.ui.hover == Some(Hit::FloatClose) { th.red } else { th.muted }), end);
    put(buf, end, frame.y + frame.height - 1, "◢", edge.fg(if s.ui.hover == Some(Hit::FloatCorner) { th.accent } else { th.muted }), end + 1);
    hits.push((frame, Hit::FloatFrame));
    hits.push((Rect::new(frame.x, frame.y, frame.width, 1), Hit::FloatTitle));
    hits.push((Rect::new(close, frame.y, 3, 1), Hit::FloatClose));
    hits.push((Rect::new(end.saturating_sub(1), frame.y + frame.height - 1, 2, 1), Hit::FloatCorner));
    if let Some(far) = s.cover_of(pane) {
        hits.push((inside, if here { Hit::Pane } else { Hit::OtherPane(id) }));
        let at = draw_cover(far, inside, buf, th, recolor, here.then_some((&s.ui.hover, &mut *hits)));
        return at.filter(|_| here);
    }
    if here {
        hits.push((inside, Hit::Pane));
        let cursor = draw_pane(pane, inside, buf, th, recolor, Some((&s.ui.hover, &mut *hits)));
        if let Some(link) = &s.ui.link {
            light_link(pane, link, inside, buf, th);
        }
        cursor
    } else {
        draw_pane(pane, inside, buf, th, recolor, None);
        hits.push((inside, Hit::OtherPane(id)));
        None
    }
}

/// Draw, in place of a pane, the little terminal of the machine it is
/// waiting for: `ssh`'s questions, Astrum's notes, and along the bottom
/// the buttons there are (for the pane the keyboard is in).
fn draw_cover(far: &crate::server::far::Far, area: Rect, buf: &mut Buffer, th: &Theme, recolor: bool, live: Option<(&Option<Hit>, &mut Vec<(Rect, Hit)>)>) -> Option<Cursor> {
    use alacritty_terminal::grid::Dimensions;
    use alacritty_terminal::index::{Column, Line};
    if area.width == 0 || area.height == 0 {
        return None;
    }
    let base = if recolor && !th.flat { Style::default().fg(th.term_fg).bg(th.term_bg) } else { Style::default() };
    fill(buf, area, base);
    let grid = far.cover.grid();
    let at = grid.cursor.point;
    // The row the cursor is on is kept in sight, above the buttons.
    let room = area.height.saturating_sub(2).max(1) as i32;
    let first = (at.line.0 + 1 - room).max(0);
    for row in 0..room.min(grid.screen_lines() as i32 - first) {
        for col in 0..(area.width as usize).min(grid.columns()) {
            let cell = &grid[Line(first + row)][Column(col)];
            if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let Some(out) = buf.cell_mut((area.x + col as u16, area.y + row as u16)) else { continue };
            let mut style = Style::default().fg(term_color(cell.fg, th, recolor, true)).bg(term_color(cell.bg, th, recolor, false));
            if cell.flags.contains(Flags::BOLD) {
                style = style.add_modifier(Modifier::BOLD);
            }
            out.set_char(if cell.c.is_control() { ' ' } else { cell.c });
            out.set_style(style);
        }
    }
    let (hover, hits) = live?;
    let (y, end) = (area.y + area.height - 1, area.x + area.width);
    let mut x = area.x + 1;
    for (button, label) in far.buttons() {
        let hit = Hit::Far(*button);
        let style = if *hover == Some(hit.clone()) { chip_style(th, th.accent2, th.on_accent) } else { chip_style(th, th.accent, th.on_accent) };
        let start = x;
        x = put(buf, x, y, &format!(" {label} "), style, end);
        hits.push((Rect::new(start, y, x - start, 1), hit));
        x += 2;
    }
    let shown = at.line.0 - first;
    (shown >= 0 && shown < room && at.column.0 < area.width as usize).then(|| Cursor { x: area.x + at.column.0 as u16, y: area.y + shown as u16, shape: 0 })
}

/// Draw a pane. `live` is given for the pane the keyboard is in: what the
/// pointer is over, and where to record what can be clicked.
/// A tab that is laid out for another terminal's window: its panes at that
/// size, cut off at the edges of this window or padded out, with a note.
/// The first click or key here brings the tab over.
fn draw_foreign_panes(s: &Server, th: &Theme, tab: &Tab, area: Rect, size: (u16, u16), buf: &mut Buffer, hits: &mut Vec<(Rect, Hit)>) -> Option<Cursor> {
    let recolor = s.cfg.theme_terminal;
    let background = if recolor && !th.flat { th.term_bg } else { Color::Reset };
    // The part of this window the other layout does not reach.
    for y in area.y..area.y + area.height {
        for x in area.x..area.x + area.width {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.reset();
                cell.set_symbol("·");
                cell.set_style(Style::default().fg(th.border).bg(background));
            }
        }
    }
    let within = |r: Rect| -> Option<Rect> {
        let (right, bottom) = ((r.x + r.width).min(area.x + area.width), (r.y + r.height).min(area.y + area.height));
        (r.x < right && r.y < bottom).then(|| Rect::new(r.x, r.y, right - r.x, bottom - r.y))
    };
    let (placed, dividers) = tab.panes.place(Rect::new(area.x, area.y, size.0, size.1));
    let mut cursor = None;
    for (id, rect) in &placed {
        let (Some(pane), Some(rect)) = (tab.panes.get(*id), within(*rect)) else { continue };
        fill(buf, rect, Style::default().bg(background));
        let drawn = draw_pane(pane, rect, buf, th, recolor, None);
        if *id == tab.panes.focus {
            cursor = drawn;
        }
    }
    for d in &dividers {
        let Some(rect) = within(d.rect) else { continue };
        for y in rect.y..rect.y + rect.height {
            for x in rect.x..rect.x + rect.width {
                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.reset();
                    cell.set_symbol(if d.vertical { "│" } else { "─" });
                    cell.set_style(Style::default().fg(th.border).bg(background));
                }
            }
        }
    }
    // (Said to a terminal that could bring it over: not to one that only watches.)
    if !s.ui.watching {
        let note = " in use in another window · click or type to bring it here ";
        let w = (width(note) as u16).min(area.width);
        put(buf, area.x + area.width - w, area.y, note, chip_style(th, th.yellow, th.on_accent), area.x + area.width);
    }
    hits.push((area, Hit::Pane));
    cursor
}

fn draw_pane(pane: &Pane, area: Rect, buf: &mut Buffer, th: &Theme, recolor: bool, live: Option<(&Option<Hit>, &mut Vec<(Rect, Hit)>)>) -> Option<Cursor> {
    if area.width == 0 || area.height == 0 {
        return None;
    }
    if recolor && !th.flat {
        fill(buf, area, Style::default().fg(th.term_fg).bg(th.term_bg));
    }
    let content = pane.term.renderable_content();
    let offset = content.display_offset as i32;
    let selection = content.selection;
    let mut sym = String::new();
    // Most frames differ from the last by a row or two of one pane: a key
    // echoed, a line of output. So the cells a pane was last drawn as are
    // kept, and only the rows its program has written to since are worked
    // out again; the rest are copied. That holds while the pane is shown
    // as the program left it. With a selection, a search, or the history
    // on screen, it is worked out afresh every time, as it always was.
    let (wide, high) = (area.width as usize, area.height as usize);
    let made_for = (area.width, area.height, recolor, th.flat);
    let mut drawn = pane.drawn.borrow_mut();
    let plain = selection.is_none() && pane.copy.is_none() && offset == 0;
    // (When every row has been written to, as with output pouring past or
    // a program repainting its whole screen, nothing would be saved by
    // keeping a copy: such a frame is worked out straight into place.)
    let keeping = plain && !drawn.all;
    let kept = keeping && drawn.made_for == Some(made_for) && drawn.cells.len() == wide * high;
    // Which rows to work out, and where the cells go: into the kept copy
    // (then copied to the frame), or straight into the frame.
    let rows: Option<Vec<bool>> = kept.then(|| std::mem::take(&mut drawn.rows));
    drawn.rows.clear();
    drawn.all = !plain;
    drawn.made_for = keeping.then_some(made_for);
    if keeping && !kept {
        drawn.cells.clear();
        let blank = if recolor && !th.flat { Style::default().fg(th.term_fg).bg(th.term_bg) } else { Style::default() };
        let mut cell = ratatui::buffer::Cell::EMPTY;
        cell.set_style(blank);
        drawn.cells.resize(wide * high, cell);
    }
    let frame_wide = buf.area.width as usize;
    let frame_at = (area.y - buf.area.y) as usize * frame_wide + (area.x - buf.area.x) as usize;
    let (target, stride, origin): (&mut [ratatui::buffer::Cell], usize, usize) = if keeping { (&mut drawn.cells[..], wide, 0) } else { (&mut buf.content[..], frame_wide, frame_at) };
    // Looking back through the pane: what a search has found, and the cursor.
    let find = pane.copy.as_ref().and_then(|c| c.find.as_ref());
    let block = pane.copy.as_ref().filter(|c| !c.typing).and(pane.copy_cursor());
    let at = pane.copy_cursor();
    let mut next_match = 0;
    // A double-width character takes two cells of the grid: itself, and a
    // spacer after it. Inserting and deleting can part the two, and then
    // neither half can be drawn as it is: on the terminal a wide character
    // would cover its neighbor, and what Astrum believes is on the screen
    // would no longer be. A half without the other is drawn as a blank
    // that keeps its colors.
    // The cells to work out: every one on screen; or, with rows kept from
    // last time, only those of the rows written to since. (Then nothing
    // of the history is showing, and a row of the screen is that row of
    // the grid.)
    use alacritty_terminal::index::{Column, Line, Point};
    let grid = pane.term.grid();
    let every = content.display_iter.map(|indexed| (indexed.point, indexed.cell));
    let written = rows.iter().flat_map(|rows| rows.iter().enumerate()).filter(|(row, written)| **written && *row < high.min(pane.rows as usize)).flat_map(|(row, _)| {
        let line = Line(row as i32);
        (0..wide.min(pane.cols as usize)).map(move |col| (Point::new(line, Column(col)), &grid[line][Column(col)]))
    });
    let mut cells: std::iter::Peekable<Box<dyn Iterator<Item = (Point, &alacritty_terminal::term::cell::Cell)>>> = if rows.is_some() { (Box::new(written) as Box<dyn Iterator<Item = _>>).peekable() } else { (Box::new(every) as Box<dyn Iterator<Item = _>>).peekable() };
    let mut wide_before = None;
    while let Some((point, cell)) = cells.next() {
        let row = point.line.0 + offset;
        let col = point.column.0;
        let mut flags = cell.flags;
        let after_wide = wide_before == Some((point.line, col.wrapping_sub(1)));
        wide_before = flags.contains(Flags::WIDE_CHAR).then_some((point.line, col));
        if row < 0 || row >= area.height as i32 || col >= area.width as usize {
            continue;
        }
        let whole = flags.contains(Flags::WIDE_CHAR)
            && col + 1 < area.width as usize
            && cells.peek().is_some_and(|(next, after)| next.line == point.line && after.flags.contains(Flags::WIDE_CHAR_SPACER));
        let lone = (flags.contains(Flags::WIDE_CHAR) && !whole) || (flags.contains(Flags::WIDE_CHAR_SPACER) && !after_wide);
        // (The spacer of a whole one is drawn like any cell: a blank in the
        // character's colors, which `pair_wide_cells` then ties to it.)
        if lone {
            flags.remove(Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER);
        }
        let Some(out) = target.get_mut(origin + row as usize * stride + col) else { continue };
        // A cell of a picture is carried through as it is; what is put
        // there is settled once the whole frame is drawn (`settle_pictures`).
        if let (crate::image::PLACEHOLDER, TermColor::Spec(fg), TermColor::Spec(bg)) = (cell.c, cell.fg, cell.bg) {
            out.reset();
            out.set_char(crate::image::PLACEHOLDER);
            out.set_style(Style::default().fg(Color::Rgb(fg.r, fg.g, fg.b)).bg(Color::Rgb(bg.r, bg.g, bg.b)));
            continue;
        }
        let mut style = Style::default().fg(term_color(cell.fg, th, recolor, true)).bg(term_color(cell.bg, th, recolor, false));
        let mut m = Modifier::empty();
        if flags.contains(Flags::BOLD) {
            m |= Modifier::BOLD;
        }
        if flags.contains(Flags::ITALIC) {
            m |= Modifier::ITALIC;
        }
        if flags.intersects(Flags::ALL_UNDERLINES) {
            m |= Modifier::UNDERLINED;
        }
        if flags.contains(Flags::DIM) {
            m |= Modifier::DIM;
        }
        if flags.contains(Flags::INVERSE) {
            m |= Modifier::REVERSED;
        }
        if flags.contains(Flags::HIDDEN) {
            m |= Modifier::HIDDEN;
        }
        if flags.contains(Flags::STRIKEOUT) {
            m |= Modifier::CROSSED_OUT;
        }
        // What a program marked as a link looks like one.
        if cell.hyperlink().is_some() {
            m |= Modifier::UNDERLINED;
        }
        if selection.is_some_and(|sel| sel.contains(point)) {
            if th.flat {
                m ^= Modifier::REVERSED;
            } else {
                style = style.bg(th.selection);
                if style.fg == Some(Color::Reset) {
                    style = style.fg(th.text);
                }
                m.remove(Modifier::REVERSED);
            }
        }
        if let Some(find) = find {
            while find.visible.get(next_match).is_some_and(|found| *found.end() < point) {
                next_match += 1;
            }
            if let Some(found) = find.visible.get(next_match).filter(|found| found.contains(&point)) {
                // The match the cursor is on stands out from the others.
                let current = Some(*found.start()) == at;
                if th.flat {
                    m ^= Modifier::REVERSED;
                    if current {
                        m |= Modifier::BOLD | Modifier::UNDERLINED;
                    }
                } else {
                    style = style.bg(if current { th.accent } else { th.yellow }).fg(th.on_accent);
                    m.remove(Modifier::REVERSED);
                }
            }
        }
        if block == Some(point) {
            if th.flat {
                m ^= Modifier::REVERSED;
            } else {
                style = style.bg(th.text).fg(th.bg);
                m.remove(Modifier::REVERSED);
            }
        }
        style = style.add_modifier(m);
        let c = if cell.c == '\0' || cell.c == '\t' { ' ' } else { cell.c };
        // (A kept cell holds what was there before: it starts again from nothing.)
        out.reset();
        if lone {
            out.set_char(' ');
            out.set_style(style);
            continue;
        }
        match cell.zerowidth() {
            Some(extra) if !extra.is_empty() => {
                sym.clear();
                sym.push(c);
                sym.extend(extra.iter());
                out.set_symbol(&sym);
            }
            _ => {
                out.set_char(c);
            }
        }
        out.set_style(style);
    }
    if keeping {
        for row in 0..high {
            let to = frame_at + row * frame_wide;
            if let (Some(to), Some(from)) = (buf.content.get_mut(to..to + wide), drawn.cells.get(row * wide..(row + 1) * wide)) {
                to.clone_from_slice(from);
            }
        }
    }
    drop(drawn);

    if let Some(copy) = &pane.copy {
        return draw_copy_bar(copy, area, buf, th, live);
    }
    if offset > 0 {
        let label = format!(" ↑ {offset} lines back · scroll down or type to return ");
        let w = (width(&label) as u16).min(area.width);
        put(buf, area.x + area.width - w, area.y, &label, chip_style(th, th.yellow, th.on_accent), area.x + area.width);
        return None;
    }
    let cur = content.cursor;
    if cur.shape == CursorShape::Hidden {
        return None;
    }
    let (cx, cy) = (cur.point.column.0 as u16, cur.point.line.0);
    if cy < 0 || cy as u16 >= area.height || cx >= area.width {
        return None;
    }
    let style = pane.term.cursor_style();
    let shape = match (style.shape, style.blinking) {
        // An untouched cursor keeps whatever the host terminal uses.
        (CursorShape::Block, false) => 0,
        (CursorShape::Block, true) => 1,
        (CursorShape::Underline, true) => 3,
        (CursorShape::Underline, false) => 4,
        (CursorShape::Beam, true) => 5,
        (CursorShape::Beam, false) => 6,
        _ => 0,
    };
    Some(Cursor { x: area.x + cx, y: area.y + cy as u16, shape })
}

/// Show the cells of a link as something to click: underlined, in the
/// accent color.
fn light_link(pane: &Pane, link: &crate::pane::Link, area: Rect, buf: &mut Buffer, th: &Theme) {
    let content = pane.term.renderable_content();
    let offset = content.display_offset as i32;
    for indexed in content.display_iter {
        let on = match &link.cells {
            Some(cells) => cells.contains(&indexed.point),
            None => indexed.cell.hyperlink().is_some_and(|h| h.uri() == link.uri),
        };
        let (row, col) = (indexed.point.line.0 + offset, indexed.point.column.0);
        if !on || row < 0 || row >= area.height as i32 || col >= area.width as usize {
            continue;
        }
        if let Some(cell) = buf.cell_mut((area.x + col as u16, area.y + row as u16)) {
            let style = cell.style().add_modifier(Modifier::UNDERLINED);
            cell.set_style(if th.flat { style.add_modifier(Modifier::BOLD) } else { style.fg(th.accent2) });
        }
    }
}

/// The key of a label such as `^B ←`, without the prefix it shares with
/// the labels beside it.
fn short(label: &str) -> String {
    label.rsplit(' ').next().unwrap_or(label).to_string()
}

/// The bar along the top of a pane that is being looked back through: the
/// search with its buttons, or a reminder of the cursor's keys.
fn draw_copy_bar(copy: &CopyMode, area: Rect, buf: &mut Buffer, th: &Theme, live: Option<(&Option<Hit>, &mut Vec<(Rect, Hit)>)>) -> Option<Cursor> {
    let base = Style::default().fg(th.text).bg(th.surface);
    let button = |label: &str, hit: Hit, hover: &Option<Hit>| {
        let style = hover_bg(th, base.fg(th.accent2).add_modifier(Modifier::BOLD), hover.as_ref() == Some(&hit));
        (label.to_string(), style, Some(hit))
    };
    let none = None;
    let hover = live.as_ref().map(|(h, _)| *h).unwrap_or(&none);
    let mut parts: Vec<(String, Style, Option<Hit>)> = Vec::new();
    let hint: String;
    // Where the search text ends, counted in cells from the start of the bar.
    let mut caret = None;
    match &copy.find {
        Some(find) => {
            let room = (area.width as usize).saturating_sub(30).clamp(8, 40);
            let shown = truncate_left(&find.query, room);
            let field = format!(" find: {shown:<12} ");
            caret = Some(width(" find: ") + width(&shown));
            parts.push((field, base, Some(Hit::FindBox)));
            let count = match (find.query.is_empty(), find.total, find.index) {
                (true, _, _) => String::new(),
                (_, 0, _) => " no match ".into(),
                (_, n, _) if n > crate::pane::MAX_COUNTED => format!(" {}+ ", crate::pane::MAX_COUNTED),
                (_, n, 0) => format!(" {n} found "),
                (_, n, i) => format!(" {i} of {n} "),
            };
            let color = if find.total == 0 && !find.query.is_empty() { th.red } else { th.subtext };
            parts.push((count, base.fg(color), None));
            parts.push(button(" ↑ ", Hit::FindOlder, hover));
            parts.push(button(" ↓ ", Hit::FindNewer, hover));
            hint = match (copy.typing, copy.search_only) {
                (true, true) => " enter older · ↑↓ step · esc close ".into(),
                (true, false) => " enter done · esc back ".into(),
                (false, _) => " n older · N newer · v select · y copy · q quit ".into(),
            };
        }
        None => {
            parts.push((" COPY ".into(), chip_style(th, th.yellow, th.on_accent), None));
            hint = " arrows move · v select · y copy · / find · q quit ".into();
        }
    }
    parts.push(button(" ✕ ", Hit::CopyClose, hover));

    let parts_w: usize = parts.iter().map(|(t, _, _)| width(t)).sum();
    let end = area.x + area.width;
    let with_hint = parts_w + width(&hint) <= area.width as usize;
    let total = (parts_w + if with_hint { width(&hint) } else { 0 }).min(area.width as usize) as u16;
    let mut x = end - total;
    if with_hint {
        x = put(buf, x, area.y, &hint, base.fg(th.muted), end);
    }
    let mut cursor = None;
    let mut live = live;
    for (label, style, hit) in parts {
        let start = x;
        x = put(buf, x, area.y, &label, style, end);
        if hit == Some(Hit::FindBox) && copy.typing {
            if let Some(cells) = caret {
                let cx = start + cells as u16;
                if cx < end {
                    cursor = Some(Cursor { x: cx, y: area.y, shape: 0 });
                }
            }
        }
        if let (Some(hit), Some((_, hits))) = (hit, live.as_mut()) {
            hits.push((Rect::new(start, area.y, x - start, 1), hit));
        }
    }
    cursor
}

// ---- status bar ---------------------------------------------------------------

fn draw_status(s: &Server, th: &Theme, area: Rect, buf: &mut Buffer, hits: &mut Vec<(Rect, Hit)>) {
    let bar = Style::default().fg(th.subtext).bg(th.bar);
    fill(buf, area, bar);
    let y = area.y;
    let end = area.x + area.width;
    let Some(tab) = s.tab() else { return };

    // A terminal that only watches is told so, and nothing else is offered.
    if s.ui.watching {
        let x = put(buf, area.x, y, " ◉ WATCHING ", chip_style(th, th.yellow, th.on_accent), end);
        let leave = s.keymap.label(Action::Detach, &s.prefix.label());
        let x = put(buf, x, y, " watching · read only", bar.fg(th.text), end);
        put(buf, x, y, &format!(" · nothing typed here reaches the session · click a tab to look at it · {leave} leaves"), bar.fg(th.muted), end);
        return;
    }

    // Left: which thing the keyboard is talking to.
    let (label, color) = match tab.focus {
        Focus::Shell => (" SHELL ", th.accent2),
        Focus::Agent => (" ✦ AGENT ", th.accent),
    };
    let mut x = put(buf, area.x, y, label, chip_style(th, color, th.on_accent), end);
    hits.push((Rect::new(area.x, y, x - area.x, 1), Hit::Mode));

    // Over a link: where it goes, and how to follow it.
    if let Some(link) = s.ui.link.as_ref().filter(|_| s.ui.prefix.is_none()) {
        let how = "  Ctrl+click or right-click to open ";
        let room = (end.saturating_sub(x) as usize).saturating_sub(width(how) + 4);
        if room >= 12 {
            x = put(buf, x, y, " ↗ ", bar.fg(th.accent2), end);
            x = put(buf, x, y, &truncate(&link.uri, room), bar.fg(th.text).add_modifier(Modifier::UNDERLINED), end);
            put(buf, x, y, how, bar.fg(th.muted), end);
            return;
        }
    }

    if s.ui.prefix.is_some() {
        x = put(buf, x, y, " PREFIX ", chip_style(th, th.yellow, th.on_accent), end);
        // Each entry can be clicked as well as typed. What does not fit is
        // one click away, in the menu.
        let more = " ≡ more ";
        // What has a key to press after the prefix, with that key.
        let entries: Vec<(Action, String, &str)> = OFFERED
            .iter()
            // (Bringing back what was closed: only while something is kept.
            // And not what has no short name: that is for the menu.)
            .filter(|&&(action, name, _)| !name.is_empty() && (action != Action::UndoClose || s.closed_last().is_some()))
            .filter_map(|&(action, name, _)| s.keymap.prefix_key(action).map(|key| (action, key.label(), name)))
            .collect();
        let entry_w = |key: &str, name: &str| (width(name) + width(key)) as u16 + 3;
        let all: u16 = entries.iter().map(|(_, k, n)| entry_w(k, n)).sum();
        let everything_fits = x + all + 1 <= end;
        let limit = if everything_fits { end } else { end.saturating_sub(width(more) as u16) };
        for (action, key, name) in &entries {
            if x + entry_w(key, name) > limit {
                break;
            }
            let hovered = s.ui.hover == Some(Hit::Do(*action));
            let start = x;
            x = put(buf, x, y, &format!(" {key}"), hover_bg(th, bar.fg(th.yellow).add_modifier(Modifier::BOLD), hovered), end);
            x = put(buf, x, y, &format!(" {name} "), hover_bg(th, bar.fg(th.text), hovered), end);
            hits.push((Rect::new(start, y, x - start, 1), Hit::Do(*action)));
        }
        // (Said only while those keys are the ones they started as.)
        let also = "  1-9 tab · arrows pane";
        let as_they_were = s.keymap.specs(Action::Tab(0)) == ["1"] && s.keymap.specs(Action::FocusLeft) == ["left"];
        if everything_fits && as_they_were {
            // The two that are keys only, when there is room to say so.
            if x + width(also) as u16 <= end {
                put(buf, x, y, also, bar.fg(th.muted), end);
            }
        } else {
            let start = end.saturating_sub(width(more) as u16).max(x);
            let stop = put(buf, start, y, more, hover_bg(th, bar.fg(th.accent2), s.ui.hover == Some(Hit::Menu)), end);
            hits.push((Rect::new(start, y, stop - start, 1), Hit::Menu));
        }
        return;
    }

    // Right side, built first so the left can use what remains.
    let auto = if tab.agent.session_auto { Autonomy::Auto } else { s.cfg.agent.autonomy };
    let (auto_label, auto_color) = match auto {
        Autonomy::Ask => (" ask first ".to_string(), th.green),
        Autonomy::Safe => (" auto read-only ".to_string(), th.blue),
        Autonomy::Auto => (" ▶▶ autopilot ".to_string(), th.yellow),
    };
    let model = if s.cfg.agent.model.is_empty() { "choose model".to_string() } else { truncate(&s.cfg.agent.model, 28) };
    let model_label = format!(" ◆ {model} ");
    let help_key = s.keymap.label(Action::Help, &s.prefix.label());
    let help_label = if help_key.is_empty() { " help ".to_string() } else { format!(" {help_key} help ") };
    let menu_label = " ≡ menu ".to_string();
    let hint = match tab.focus {
        Focus::Shell => format!(" {} agent ", s.agent_key.label()),
        Focus::Agent => format!(" {} shell ", s.agent_key.label()),
    };
    let mut right: Vec<(String, Style, Option<Hit>)> = Vec::new();
    right.push((hint, bar.fg(th.muted), Some(Hit::Mode)));
    right.push((model_label, hover_bg(th, bar.fg(th.text), s.ui.hover == Some(Hit::Model)), Some(Hit::Model)));
    // How hard that model thinks, where it can be told.
    if !s.effort_levels().is_empty() {
        let level = match s.effort() {
            crate::agent::models::Effort::Default => "effort",
            level => level.name(),
        };
        right.push((format!("◔ {level} "), hover_bg(th, bar.fg(th.muted), s.ui.hover == Some(Hit::Effort)), Some(Hit::Effort)));
    }
    right.push((auto_label, hover_bg(th, bar.fg(auto_color), s.ui.hover == Some(Hit::Autonomy)), Some(Hit::Autonomy)));
    // What needs you, or agents at work, in tabs not in front: a click
    // shows them all.
    let (busy, waiting) = s.agents_elsewhere();
    let plural = |n: usize| if n == 1 { "" } else { "s" };
    let others = match (busy, waiting) {
        (_, w @ 1..) => Some((format!(" ? {w} need{} you ", if w == 1 { "s" } else { "" }), th.yellow)),
        (b @ 1.., 0) => Some((format!(" {} {b} agent{} working ", SPINNER[s.ui.spinner % SPINNER.len()], plural(b)), th.accent2)),
        _ => None,
    };
    if let Some((label, color)) = others {
        let hit = Hit::Do(Action::Agents);
        right.push((label, hover_bg(th, bar.fg(color), s.ui.hover == Some(hit.clone())), Some(hit)));
    }
    right.push((help_label, hover_bg(th, bar.fg(th.muted), s.ui.hover == Some(Hit::Help)), Some(Hit::Help)));
    right.push((menu_label, hover_bg(th, bar.fg(th.accent2), s.ui.hover == Some(Hit::Menu)), Some(Hit::Menu)));
    // Drop the least important pieces on narrow terminals.
    let total = |r: &Vec<(String, Style, Option<Hit>)>| r.iter().map(|(t, _, _)| width(t) as u16).sum::<u16>();
    while right.len() > 1 && x + total(&right) + 2 > end {
        right.remove(0);
    }
    let right_w = total(&right);
    let mut rx = end.saturating_sub(right_w);
    let left_end = rx.saturating_sub(1);

    // Offers that fit the moment: a command just failed, or one is running.
    let mut offers: Vec<(String, Style, Option<Hit>)> = Vec::new();
    let offer = |label: &str, hit: Hit| {
        let style = hover_bg(th, bar.fg(th.accent2).add_modifier(Modifier::UNDERLINED), s.ui.hover == Some(hit.clone()));
        (label.to_string(), style, Some(hit))
    };
    // The ports of the pane's machine that are used from this one: a
    // click opens one, or stops it.
    let ports = s.ports_in_front();
    if !ports.is_empty() {
        let which = match ports.len() {
            1..=3 => ports.iter().map(|p| p.label()).collect::<Vec<_>>().join(" "),
            n => format!("{n} ports"),
        };
        offers.push(("  ".into(), bar, None));
        offers.push((format!("⇄ {which}"), hover_bg(th, bar.fg(th.accent2), s.ui.hover == Some(Hit::Ports)), Some(Hit::Ports)));
    }
    // The proxy through the pane's machine: a click opens what there
    // is to do with it.
    if let Some(proxy) = s.proxy_in_front() {
        offers.push(("  ".into(), bar, None));
        offers.push((format!("⇄ proxy {}", proxy.here), hover_bg(th, bar.fg(th.accent2), s.ui.hover == Some(Hit::Proxy)), Some(Hit::Proxy)));
    }
    // Files on their way to another machine: a click stops one.
    if let Some(first) = s.sending.first() {
        let what = if s.sending.len() == 1 { first.what.clone() } else { format!("{} files", s.sending.len()) };
        let (sent, total) = s.sending.iter().fold((0u64, 0u64), |(sent, total), f| (sent + f.percent() * f.total / 100, total + f.total));
        let percent = if total == 0 { 100 } else { sent * 100 / total };
        offers.push(("  ".into(), bar, None));
        offers.push((format!("↑ {percent}% {what}"), hover_bg(th, bar.fg(th.accent2), s.ui.hover == Some(Hit::Sending)), Some(Hit::Sending)));
    }
    // (And a reminder that the other panes are only hidden.)
    if tab.panes.zoomed {
        offers.push((format!("  ⤢ zoomed · 1 of {} panes", tab.panes.len()), bar.fg(th.yellow), None));
    }
    if let Some(name) = s.closed_last() {
        // A tab or pane was closed, and is kept for a while yet.
        offers.push((format!("  closed {} · ", truncate(&name, 18)), bar.fg(th.yellow), None));
        offers.push(offer("undo", Hit::Undo));
    } else if let Some((version, _)) = s.newer_installed() {
        // A newer Astrum is installed than this session runs.
        offers.push((format!("  ⬆ {version} installed · "), bar.fg(th.green), None));
        offers.push(offer("upgrade", Hit::Upgrade));
    } else if tab.panes.focused().was_running.is_some() && tab.panes.focused().at_prompt() {
        // After a restore: what was running here (the pane says what), to
        // run again. (Only the word: it has to fit beside the folder.)
        offers.push(("  ↻ ".into(), bar.fg(th.muted), None));
        offers.push(offer("run again", Hit::RunAgain));
    } else if let Some(code) = s.unexplained_failure(s.active) {
        offers.push((format!("  ✗ exit {code} "), bar.fg(th.red), None));
        offers.push(offer("explain", Hit::Explain));
        offers.push((" ".into(), bar, None));
        offers.push(offer("fix", Hit::Fix));
    } else if tab.panes.focused().offers_inner() {
        // In `ssh`, or something else that ends in another shell: the
        // agent can be taken in there.
        offers.push(("  ".into(), bar, None));
        offers.push(offer("take the agent in", Hit::Do(Action::AgentHere)));
    } else if tab.panes.focused().is_busy() && !tab.agent.busy && !tab.agent.detached {
        offers.push(("  ".into(), bar, None));
        offers.push(offer("watch", Hit::Watch));
    }
    let offers_w: u16 = offers.iter().map(|(t, _, _)| width(t) as u16).sum();
    let offers_fit = x + offers_w + 8 <= left_end;

    // Left: where the shell is. For a shell on another machine, which
    // machine comes first, and its directory is given as it is there.
    let inner = tab.panes.focused().inner();
    // (The same for a tab that is on another machine altogether.)
    let far = tab.panes.focused().there().and_then(|t| s.far(&t.host));
    let far_home = far.and_then(|f| f.there.as_ref()).map(|m| m.home.clone()).filter(|h| h.len() > 1);
    if let Some(inner) = inner {
        x = put(buf, x, y, &format!(" ⇢ {}", truncate(&inner.label(), 28)), bar.fg(th.accent2), left_end);
    } else if let Some(there) = tab.panes.focused().there() {
        let who = match far.and_then(|f| f.there.as_ref()) {
            Some(m) if !m.host.is_empty() => format!("{}@{}", m.user, m.host),
            // (Before it has said: the machine as it was named, without
            // whatever options were given with it.)
            _ => there.host.split_whitespace().last().unwrap_or(&there.host).to_string(),
        };
        x = put(buf, x, y, &format!(" ⇢ {}", truncate(&who, 28)), bar.fg(th.accent2), left_end);
    }
    // A machine the user asked to be careful on says so, in red.
    if s.careful_on(tab.panes.focused()).is_some() {
        let start = x + 1;
        x = put(buf, start, y, " CAREFUL ", chip_style(th, th.red, th.on_accent), left_end);
        hits.push((Rect::new(start, y, x.saturating_sub(start), 1), Hit::Careful));
    }
    if let Some(cwd) = tab.panes.focused().cwd_shown() {
        let shown = match (&inner, &far_home, tab.panes.focused().there()) {
            (Some(inner), ..) => inner.tildify(cwd),
            // (Its home folder is not this machine's.)
            (None, Some(home), Some(_)) => match cwd.strip_prefix(home.as_str()) {
                Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
                _ => cwd.to_string(),
            },
            (None, None, Some(_)) => cwd.to_string(),
            _ => paths::tildify(cwd),
        };
        let mut room = left_end.saturating_sub(x + 2 + if offers_fit { offers_w } else { 0 }) as usize;
        // The git branch it is on, beside it, and what has changed after
        // that. (Only for a shell on this machine, whose files can be read.)
        // (For a shell on another machine, as that machine said it.)
        let git = match (inner.is_none(), tab.panes.focused().there()) {
            (true, None) => s.git_for(cwd),
            (true, Some(there)) => there.git.as_ref().filter(|_| s.cfg.git_status),
            _ => None,
        };
        let (mut branch, mut changes) = git.map(|info| git_pieces(info, th, bar)).unwrap_or_default();
        let w = |pieces: &Vec<(String, Style)>| pieces.iter().map(|(t, _)| width(t)).sum::<usize>();
        // The folder is shortened from the left first. Then, on a narrow
        // terminal, what has changed gives way, and after it the branch: the
        // folder keeps the last 20 columns of itself, then the last 12.
        if room < width(&shown).min(20) + w(&branch) + w(&changes) {
            changes.clear();
        }
        if !branch.is_empty() && room < width(&shown).min(12) + w(&branch) {
            branch.clear();
        }
        room -= w(&branch) + w(&changes);
        if room >= width(&shown).min(6) {
            x = put(buf, x, y, &format!(" {}", truncate_left(&shown, room)), bar, left_end);
            // The branch and what has changed: a click opens its menu.
            let start = x;
            let hovered = s.ui.hover == Some(Hit::Git);
            for (label, style) in branch.into_iter().chain(changes) {
                x = put(buf, x, y, &label, if hovered { style.add_modifier(Modifier::UNDERLINED) } else { style }, left_end);
            }
            if x > start {
                hits.push((Rect::new(start, y, x - start, 1), Hit::Git));
                s.ui.chip_at.set(Some(start));
            }
        }
    }
    if offers_fit {
        for (label, style, hit) in offers {
            let start = x;
            x = put(buf, x, y, &label, style, left_end);
            if let Some(h) = hit {
                hits.push((Rect::new(start, y, x - start, 1), h));
            }
        }
    }
    if tab.agent.detached {
        put(buf, x, y, "  ⧗ the agent is following a running command", bar.fg(th.yellow), left_end);
    } else if s.cover_of(tab.panes.focused()).is_some() {
        // (Nothing to say of a shell that is not reached yet.)
    } else if !tab.panes.focused().integrated && tab.panes.focused().shell_name != "zsh" && tab.panes.focused().shell_name != "bash" && tab.panes.focused().shell_name != "fish" {
        put(buf, x, y, "  (no shell integration)", bar.fg(th.muted), left_end);
    }

    if x + right_w <= end {
        for (label, style, hit) in right {
            let start = rx;
            rx = put(buf, rx, y, &label, style, end);
            if let Some(h) = hit {
                hits.push((Rect::new(start, y, rx - start, 1), h));
            }
        }
    }
}

/// The git branch for the status bar, and what has changed, as pieces of
/// text in their colors: `git:main`, then `+2` staged, `*3` changed and not
/// staged, `?1` not tracked, `!1` in conflict, `↑1` and `↓1` commits ahead
/// of the upstream and behind it.
fn git_pieces(info: &crate::git::Info, th: &Theme, bar: Style) -> (Vec<(String, Style)>, Vec<(String, Style)>) {
    let color = if info.detached { th.yellow } else { th.accent };
    // (Spelled out: a symbol for a branch is missing from many fonts.)
    let mut branch = vec![("  git:".to_string(), bar.fg(th.muted)), (truncate(&info.branch, 32), bar.fg(color))];
    if let Some(doing) = &info.doing {
        branch.push((format!(" {doing}"), bar.fg(th.yellow)));
    }
    let mut changes = Vec::new();
    if let Some(c) = info.status {
        for (n, mark, color) in [
            (c.conflicts, "!", th.red),
            (c.staged, "+", th.green),
            (c.changed, "*", th.yellow),
            (c.untracked, "?", th.muted),
            (c.ahead, "↑", th.blue),
            (c.behind, "↓", th.blue),
        ] {
            if n > 0 {
                changes.push((format!(" {mark}{n}"), bar.fg(color)));
            }
        }
    }
    (branch, changes)
}

// ---- agent panel --------------------------------------------------------------

fn md_styles(th: &Theme) -> Styles {
    let base = Style::default().fg(th.text).bg(th.bg);
    Styles {
        text: base,
        bold: base.add_modifier(Modifier::BOLD),
        italic: base.add_modifier(Modifier::ITALIC),
        code: base.fg(th.accent2),
        code_block: base.fg(th.green),
        code_comment: base.fg(th.muted).add_modifier(Modifier::ITALIC),
        code_text: base.fg(th.yellow),
        code_number: base.fg(th.accent2),
        code_keyword: base.fg(th.accent),
        code_added: base.fg(th.green),
        code_removed: base.fg(th.red),
        code_hunk: base.fg(th.accent2),
        heading: base.fg(th.accent).add_modifier(Modifier::BOLD),
        muted: base.fg(th.muted),
        bullet: base.fg(th.accent),
    }
}

fn tool_rows(t: &ToolItem, th: &Theme, spinner: &str, max: usize) -> Vec<text::Row> {
    let base = Style::default().fg(th.subtext).bg(th.bg);
    let (glyph, gstyle) = match t.state {
        ToolState::Proposed => ("○", base.fg(th.muted)),
        ToolState::Running => (spinner, base.fg(th.accent2)),
        ToolState::Done => ("✓", base.fg(th.green)),
        ToolState::Failed => ("✗", base.fg(th.red)),
        ToolState::Declined => ("⊘", base.fg(th.muted)),
    };
    let verb = match (t.name.as_str(), t.state) {
        ("run_command", ToolState::Proposed) => "Run",
        ("run_command", ToolState::Running) => "Running",
        ("run_command", ToolState::Declined) => "Didn't run",
        ("run_command", _) => "Ran",
        ("read_file", ToolState::Running | ToolState::Proposed) => "Reading",
        ("read_file", _) => "Read",
        ("find_files", ToolState::Running | ToolState::Proposed) => "Finding files",
        ("find_files", _) => "Found files",
        ("search_files", ToolState::Running | ToolState::Proposed) => "Searching for",
        ("search_files", _) => "Searched for",
        ("write_file", ToolState::Done) => "Wrote",
        ("write_file", ToolState::Declined) => "Didn't write",
        ("write_file", _) => "Write",
        ("edit_file", ToolState::Done) => "Edited",
        ("edit_file", ToolState::Declined) => "Didn't edit",
        ("edit_file", _) => "Edit",
        ("read_terminal", _) => "Read the terminal",
        ("search_history", ToolState::Running | ToolState::Proposed) => "Searching the history of commands",
        ("search_history", _) => "Searched the history of commands",
        ("use_skill", ToolState::Running | ToolState::Proposed) => "Reading the skill",
        ("use_skill", _) => "Read the skill",
        ("command_status", ToolState::Running) => "Waiting on the command",
        ("command_status", _) => "Checked the command",
        ("send_input", ToolState::Declined) => "Didn't type",
        ("send_input", ToolState::Done) => "Typed",
        ("send_input", _) => "Type",
        // A tool of an MCP server (its name and the server's are in the target).
        (other, state) if other.contains("__") => match state {
            ToolState::Proposed => "Use",
            ToolState::Running => "Using",
            ToolState::Declined => "Didn't use",
            ToolState::Done | ToolState::Failed => "Used",
        },
        (other, _) => other,
    };
    let mut segs: Vec<text::Seg> = vec![(format!("{glyph} "), gstyle), (verb.to_string(), base)];
    if !t.target.is_empty() {
        let shown = t.target.lines().next().unwrap_or("");
        let more = if t.target.lines().count() > 1 { " …" } else { "" };
        segs.push((" ".into(), base));
        segs.push((format!("{}{more}", truncate(shown, max.saturating_mul(3))), base.fg(th.accent2)));
    }
    if let Some(code) = t.exit.filter(|c| *c != 0) {
        segs.push((format!("  exit {code}"), base.fg(th.red)));
    }
    let mut lines = text::plain_rows(&segs, max, 2);
    if !t.summary.is_empty() {
        let segs = vec![("  └ ".to_string(), base.fg(th.muted)), (t.summary.clone(), base.fg(th.muted))];
        lines.extend(text::plain_rows(&segs, max, 4));
    }
    lines
}

/// An item of the conversation as the rows it is drawn in, each with what
/// it takes to get its text back out (for selecting and copying).
fn item_rows(item: &Item, th: &Theme, st: &Styles, spinner: &str, max: usize) -> Vec<text::Row> {
    let base = Style::default().fg(th.text).bg(th.bg);
    match item {
        Item::User(t) => {
            let mut segs: Vec<text::Seg> = vec![("❯ ".to_string(), base.fg(th.accent).add_modifier(Modifier::BOLD))];
            let mut lines = Vec::new();
            for (i, l) in t.lines().enumerate() {
                if i > 0 {
                    segs = vec![("  ".to_string(), base)];
                }
                segs.push((l.to_string(), base.add_modifier(Modifier::BOLD)));
                lines.extend(text::plain_rows(&segs, max, 2));
            }
            // (The mark before it, and the space under the mark, are not the text's.)
            for row in &mut lines {
                row.margin = 2;
            }
            lines
        }
        Item::Assistant(t) => text::markdown_rows(t, st, max),
        Item::Tool(t) => tool_rows(t, th, spinner, max),
        Item::Notice(t) => {
            let muted = Styles { text: st.muted, bold: st.muted.add_modifier(Modifier::BOLD), ..*st };
            text::markdown_rows(t, &muted, max)
        }
        Item::Error(t) => {
            let segs = vec![("✗ ".to_string(), base.fg(th.red).add_modifier(Modifier::BOLD)), (t.clone(), base.fg(th.red))];
            text::plain_rows(&segs, max, 2)
        }
    }
}

/// The rows an item of a tab's conversation is drawn in, at a width: what
/// a selection in the panel is read back from.
pub fn panel_item_rows(s: &Server, tab: &Tab, item: usize, max: usize) -> Vec<text::Row> {
    let st = md_styles(&s.theme);
    tab.agent.items.get(item).map(|item| item_rows(item, &s.theme, &st, SPINNER[0], max)).unwrap_or_default()
}

/// Lay the prompt text out into rows, reporting where the cursor falls.
fn input_rows(text: &str, cursor: usize, max: usize) -> (Vec<String>, usize, usize) {
    let max = max.max(4);
    let mut rows = vec![String::new()];
    let mut w = 0usize;
    let (mut cur_row, mut cur_col) = (0usize, 0usize);
    for (i, c) in text.char_indices() {
        if i == cursor {
            cur_row = rows.len() - 1;
            cur_col = w;
        }
        if c == '\n' {
            rows.push(String::new());
            w = 0;
            continue;
        }
        let cw = c.width().unwrap_or(0);
        if w + cw > max {
            rows.push(String::new());
            w = 0;
            if i == cursor {
                cur_row = rows.len() - 1;
                cur_col = 0;
            }
        }
        rows.last_mut().unwrap().push(c);
        w += cw;
    }
    if cursor >= text.len() {
        cur_row = rows.len() - 1;
        cur_col = w;
        if cur_col >= max {
            rows.push(String::new());
            cur_row += 1;
            cur_col = 0;
        }
    }
    (rows, cur_row, cur_col)
}

fn draw_panel(s: &Server, th: &Theme, area: Rect, buf: &mut Buffer, hits: &mut Vec<(Rect, Hit)>, beside: bool) -> Option<Cursor> {
    let tab = s.tab()?;
    let a: &AgentSession = &tab.agent;
    let base = Style::default().fg(th.text).bg(th.bg);
    fill(buf, area, base);
    hits.push((area, Hit::Panel));
    // (Which rows hold what of the conversation is written down further on,
    // if any of it is drawn.)
    *s.ui.panel_map.borrow_mut() = PanelMap::default();
    let end = area.x + area.width;
    let spinner = SPINNER[s.ui.spinner % SPINNER.len()];

    // Header doubles as the drag handle for resizing.
    let head = Style::default().fg(th.border).bg(th.bg);
    let y0 = area.y;
    for x in area.x..end {
        if let Some(c) = buf.cell_mut((x, y0)) {
            c.set_symbol("─");
            c.set_style(head);
        }
    }
    // Below the shell, the header is what is dragged to resize the panel.
    if !beside {
        hits.push((Rect::new(area.x, y0, area.width, 1), Hit::Divider));
    }
    let focused = tab.focus == Focus::Agent;
    let title_style = if focused { base.fg(th.accent).add_modifier(Modifier::BOLD) } else { base.fg(th.subtext) };
    let mut x = put(buf, area.x + 2, y0, " ✦ Astrum agent ", title_style, end);
    if a.totals.requests > 0 {
        // How full the context is, then the conversation's tokens: in,
        // cached, out and in total. On a narrow panel, the first that fits.
        let n = crate::agent::models::tokens;
        let t = &a.totals;
        // Right after a compaction the size is not known until the next reply.
        let context = if t.context == 0 {
            String::new()
        } else if a.window > 0 {
            format!("{} of {} context · ", n(t.context), n(a.window))
        } else {
            format!("{} context · ", n(t.context))
        };
        let total = format!("{} total", n(t.total()));
        let choices = [
            format!(" {context}{} in · {} cached · {} out · {total} ", n(t.input), n(t.cache_read), n(t.output)),
            format!(" {} in · {} cached · {} out · {total} ", n(t.input), n(t.cache_read), n(t.output)),
            format!(" {} in · {} out · {total} ", n(t.input), n(t.output)),
            format!(" {total} "),
        ];
        let room = end.saturating_sub(6).saturating_sub(x + 1) as usize;
        if let Some(label) = choices.iter().find(|c| width(c) <= room) {
            x = put(buf, x + 1, y0, label, base.fg(th.muted), end.saturating_sub(6));
        }
    }
    let _ = x;
    if area.width > 12 {
        let cx = end - 5;
        let close = if s.ui.hover == Some(Hit::PanelClose) { base.fg(th.red).add_modifier(Modifier::BOLD) } else { base.fg(th.muted) };
        put(buf, cx, y0, " ✕ ", close, end);
        hits.push((Rect::new(cx, y0, 3, 1), Hit::PanelClose));
    }

    let inner_x = area.x + 1;
    let inner_w = area.width.saturating_sub(2);
    let body_top = area.y + 1;
    let body_bottom = area.y + area.height; // exclusive
    if inner_w < 8 || body_bottom <= body_top {
        return None;
    }
    let max = inner_w as usize;
    let mut cursor = None;
    let mut bottom = body_bottom;

    // ---- bottom region: approval card or prompt ---------------------------
    if let (Some(ap), InputMode::Prompt) = (&a.approval, a.mode) {
        let card = Style::default().fg(th.text).bg(th.surface);
        let edge = if ap.warning.is_some() { th.red } else { th.yellow };
        let mut lines: Vec<(Line<'static>, Option<usize>)> = Vec::new();
        lines.push((Line::from(Span::styled(ap.question.clone(), card.add_modifier(Modifier::BOLD))), None));
        if let Some(w) = &ap.warning {
            lines.push((Line::from(Span::styled(w.clone(), card.fg(th.red).add_modifier(Modifier::BOLD))), None));
        }
        // Choices go on one row when they fit, otherwise one per row.
        let one_row_w: usize = ap.choices.iter().map(|(_, l)| width(l) + 9).sum();
        let horizontal = one_row_w <= max.saturating_sub(2);
        let choice_rows = if horizontal { 1 } else { ap.choices.len() };
        let hint = if horizontal { "←→ choose · Enter confirm · Esc decline" } else { "↑↓ choose · Enter confirm · Esc decline" };

        // What it asks about gets as much of the panel as it needs, up to 40
        // rows, and scrolls past that. A command's or a tool's lines are cut
        // into pieces that fit rather than cut short, so that nothing of what
        // is agreed to is out of sight; a diff's are cut short, as a diff is.
        let is_diff = ap.edit.is_some();
        let fixed = lines.len() + choice_rows + 1;
        let wrap_at = max.saturating_sub(3).max(8);
        let is_cmd = ap.call.name == "run_command";
        let mut rows: Vec<(String, Style)> = Vec::new();
        for (i, p) in ap.preview.iter().enumerate() {
            let style = if p.starts_with("+ ") || p == "+" {
                card.fg(th.green)
            } else if p.starts_with("- ") || p == "-" {
                card.fg(th.red)
            } else if p.starts_with("# ") || p.starts_with("  …") || p.starts_with("@@") {
                card.fg(th.muted)
            } else if is_diff {
                card.fg(th.subtext)
            } else {
                card.fg(th.accent2)
            };
            let prefix = if is_cmd && i == 0 { "$ " } else if is_cmd && !p.starts_with("# ") && !p.is_empty() { "  " } else { "" };
            let full = format!("{prefix}{p}");
            if is_diff {
                rows.push((truncate(&full, wrap_at), style));
            } else {
                rows.extend(text::pieces(&full, wrap_at).into_iter().map(|piece| (piece, style)));
            }
        }
        let mut room = (area.height as usize).saturating_sub(fixed + 1).clamp(1, 40);
        let overflow = rows.len() > room;
        if overflow {
            // One row goes to saying how much more there is.
            room = room.saturating_sub(1).max(1);
        }
        let from = ap.scroll.min(rows.len().saturating_sub(room));
        for (piece, style) in rows.iter().skip(from).take(room) {
            lines.push((Line::from(Span::styled(piece.clone(), *style)), None));
        }
        if overflow {
            let below = rows.len() - (from + room).min(rows.len());
            let note = match (is_diff, below > 0) {
                (_, true) => format!("  … {below} more lines · PgDn / wheel to scroll"),
                (true, false) => "  … end of the change · PgUp / wheel to scroll back".to_string(),
                (false, false) => "  … the end · PgUp / wheel to scroll back".to_string(),
            };
            lines.push((Line::from(Span::styled(note, card.fg(th.muted))), None));
        }

        let h = ((lines.len() + choice_rows + 1) as u16).min(bottom - body_top);
        let top = bottom - h;
        fill(buf, Rect::new(area.x, top, area.width, h), card);
        for y in top..bottom {
            put(buf, area.x, y, "▌", card.fg(edge), end);
        }
        let mut y = top;
        for (line, _) in lines.into_iter() {
            if y >= bottom.saturating_sub(choice_rows as u16 + 1) {
                break;
            }
            buf.set_line(inner_x + 1, y, &line, inner_w.saturating_sub(1));
            y += 1;
        }
        let mut cx = inner_x + 1;
        for (i, (choice, label)) in ap.choices.iter().enumerate() {
            if y >= bottom {
                break;
            }
            let selected = i == ap.selected;
            let row = if !selected {
                card
            } else if th.flat {
                card.add_modifier(Modifier::REVERSED | Modifier::BOLD)
            } else {
                card.bg(th.overlay).add_modifier(Modifier::BOLD)
            };
            let start = cx;
            cx = put(buf, cx, y, if selected { " ❯ " } else { "   " }, row.fg(th.accent), end);
            cx = put(buf, cx, y, label, row, end);
            cx = put(buf, cx, y, &format!(" ({}) ", choice.key()), row.fg(th.muted), end);
            if horizontal {
                hits.push((Rect::new(start, y, cx - start, 1), Hit::Choice(i)));
                cx += 1;
            } else {
                hits.push((Rect::new(area.x, y, area.width, 1), Hit::Choice(i)));
                cx = inner_x + 1;
                y += 1;
            }
        }
        if horizontal {
            y += 1;
        }
        if y < bottom {
            put(buf, inner_x + 2, y, hint, card.fg(th.muted), end);
        }
        bottom = top;
    } else {
        let (glyph, gcolor, placeholder) = match a.mode {
            InputMode::EditCommand => ("$ ", th.yellow, "Edit the command · Enter runs it · Esc goes back"),
            InputMode::Guidance => ("↳ ", th.yellow, "What should the agent do instead? · Enter sends · Esc just declines"),
            InputMode::Secret => ("⚿ ", th.yellow, "Paste or type the API key · Enter stores it · Esc cancels"),
            InputMode::Prompt if a.busy => ("❯ ", th.muted, "Working… · type to add to this turn · Esc to stop"),
            InputMode::Prompt => ("❯ ", th.accent, "Ask anything · / for commands · ! runs a shell command · Esc closes"),
        };
        let field = Style::default().fg(th.text).bg(th.surface);
        let text_w = max.saturating_sub(3);
        // A key being entered is drawn as dots.
        let masked;
        let (shown_text, shown_cursor) = if a.mode == InputMode::Secret {
            masked = "•".repeat(a.input.text.chars().count());
            (masked.as_str(), a.input.text[..a.input.cursor].chars().count() * "•".len())
        } else {
            (a.input.text.as_str(), a.input.cursor)
        };
        let (rows, cur_row, cur_col) = input_rows(shown_text, shown_cursor, text_w);
        let shown = rows.len().min(6).min((bottom - body_top) as usize).max(1);
        let first = cur_row.saturating_sub(shown - 1).min(rows.len().saturating_sub(shown));
        let top = bottom - shown as u16;
        fill(buf, Rect::new(area.x, top, area.width, shown as u16), field);
        for (i, row) in rows.iter().skip(first).take(shown).enumerate() {
            let y = top + i as u16;
            if i == 0 && first == 0 {
                put(buf, inner_x, y, glyph, field.fg(gcolor).add_modifier(Modifier::BOLD), end);
            }
            put(buf, inner_x + 2, y, row, field, end - 1);
        }
        if a.input.is_empty() {
            put(buf, inner_x + 2, top, &truncate(placeholder, text_w), field.fg(th.muted), end - 1);
        }
        if cur_row >= first && cur_row < first + shown {
            cursor = Some(Cursor { x: inner_x + 2 + cur_col as u16, y: top + (cur_row - first) as u16, shape: 5 });
        }
        bottom = top;

        // What is attached to the question, with a ✕ to take it off.
        if let Some(attached) = a.attached.as_ref().filter(|_| a.mode == InputMode::Prompt && bottom > body_top + 1) {
            let y = bottom - 1;
            let row = base.fg(th.subtext);
            fill(buf, Rect::new(area.x, y, area.width, 1), base);
            let x = put(buf, inner_x, y, "❏ ", base.fg(th.accent2), end);
            let room = (end.saturating_sub(x + 5)) as usize;
            let x = put(buf, x, y, &truncate(&attached.label, room), row, end);
            let hovered = s.ui.hover == Some(Hit::Unattach);
            let stop = put(buf, x, y, " ✕ ", hover_bg(th, base.fg(th.muted), hovered), end);
            hits.push((Rect::new(x, y, stop - x, 1), Hit::Unattach));
            bottom = y;
        }

        // Slash-command menu sits directly above the prompt.
        let menu = a.slash_matches();
        if !menu.is_empty() && bottom > body_top + 1 {
            let n = menu.len().min((bottom - body_top - 1) as usize);
            let top = bottom - n as u16;
            let sel = a.slash_sel.min(menu.len() - 1);
            // A short panel shows a window of the menu that follows the selection.
            let first = sel.saturating_sub(n - 1);
            for (i, (name, desc)) in menu.iter().enumerate().skip(first).take(n) {
                let y = top + (i - first) as u16;
                let row = if i == sel {
                    if th.flat { base.add_modifier(Modifier::REVERSED) } else { base.bg(th.overlay) }
                } else {
                    base
                };
                fill(buf, Rect::new(area.x, y, area.width, 1), row);
                let x = put(buf, inner_x + 2, y, &format!("{name:<15}"), row.fg(th.accent2).add_modifier(Modifier::BOLD), end);
                put(buf, x, y, &truncate(desc, (end.saturating_sub(x + 1)) as usize), row.fg(th.subtext), end);
                hits.push((Rect::new(area.x, y, area.width, 1), Hit::Slash(i)));
            }
            bottom = top;
        }
    }

    // ---- messages waiting for the agent's next step -------------------------
    if !a.queued.is_empty() && bottom > body_top + 1 {
        let shown = a.queued.len().min(3).min((bottom - body_top - 1) as usize);
        let top = bottom - shown as u16;
        // The most recent ones, oldest first.
        for (i, text) in a.queued.iter().skip(a.queued.len() - shown).enumerate() {
            let y = top + i as u16;
            let hidden = a.queued.len() - shown;
            let note = if i == 0 && hidden > 0 { format!(" (+{hidden} more)") } else { String::new() };
            let hint = if i + 1 == shown { "  · sent at the next step · Backspace to edit" } else { "" };
            let line = text.lines().next().unwrap_or("");
            let x = put(buf, inner_x, y, "◷ ", base.fg(th.yellow), end);
            let room = (end.saturating_sub(x + 1) as usize).saturating_sub(width(hint) + width(&note));
            let x = put(buf, x, y, &truncate(line, room.max(8)), base.fg(th.subtext), end - 1);
            put(buf, x, y, &format!("{note}{hint}"), base.fg(th.muted), end - 1);
        }
        bottom = top;
    }

    // ---- activity line ----------------------------------------------------
    if a.busy && bottom > body_top {
        let y = bottom - 1;
        let secs = a.started.map(|t| t.elapsed().as_secs()).unwrap_or(0);
        let mut x = put(buf, inner_x, y, &format!("{spinner} "), base.fg(th.accent2), end);
        let status = if a.status.is_empty() { "Working" } else { &a.status };
        if a.approval.is_some() {
            x = put(buf, x, y, "Waiting for your answer", base.fg(th.yellow), end);
        } else {
            x = put(buf, x, y, &format!("{status}… {secs}s"), base.fg(th.subtext), end);
            x = put(buf, x, y, " · Esc to stop", base.fg(th.muted), end);
        }
        if matches!(a.wait, Some(crate::server::session::Wait::Command { .. })) && tab.focus == Focus::Agent {
            x = put(buf, x, y, &format!(" · {} to type in the terminal", s.agent_key.label()), base.fg(th.muted), end);
        }
        if !a.thinking_tail.is_empty() && end > x + 12 {
            let tail: String = a.thinking_tail.split_whitespace().collect::<Vec<_>>().join(" ");
            put(buf, x + 2, y, &truncate_left(&tail, (end - x - 4) as usize), base.fg(th.muted).add_modifier(Modifier::ITALIC), end - 1);
        }
        bottom = y;
    }

    // ---- transcript ---------------------------------------------------------
    if bottom <= body_top {
        return cursor;
    }
    let height = (bottom - body_top) as usize;
    if a.items.is_empty() {
        let lines = [
            ("Astrum agent", base.fg(th.accent).add_modifier(Modifier::BOLD)),
            ("Ask about this machine, or have it do something in the terminal above.", base.fg(th.subtext)),
            ("", base),
            ("/model  pick a provider and model      /theme  change colors", base.fg(th.muted)),
            ("Shift+Tab  how much it may do on its own      !cmd  run a shell command", base.fg(th.muted)),
            ("/resume  continue your last conversation      /conversations  browse them", base.fg(th.muted)),
        ];
        let start = body_top + (height.saturating_sub(lines.len()) / 2) as u16;
        for (i, (t, style)) in lines.iter().enumerate() {
            let y = start + i as u16;
            if y < bottom {
                put(buf, inner_x + 1, y, &truncate(t, max.saturating_sub(1)), *style, end - 1);
            }
        }
        return cursor;
    }
    let st = md_styles(th);
    // Build from the newest item backwards, only as far as is visible.
    let want = height + a.scroll;
    let wrap_at = max.saturating_sub(1);
    let mut blocks: Vec<(usize, Vec<text::Row>, bool)> = Vec::new();
    let mut have = 0usize;
    for (number, item) in a.items.iter().enumerate().rev() {
        let rows = item_rows(item, th, &st, spinner, wrap_at);
        have += rows.len() + 1;
        blocks.push((number, rows, matches!(item, Item::Tool(_))));
        if have >= want + 1 {
            break;
        }
    }
    // Each row with the item it is of and its place in it; `None` for the
    // empty rows between items.
    let mut all: Vec<(Line<'static>, Option<PanelRow>)> = Vec::with_capacity(have);
    let mut prev_tool = false;
    for (i, (number, block, is_tool)) in blocks.into_iter().rev().enumerate() {
        // Consecutive tool rows read as one compact list.
        if i > 0 && !(prev_tool && is_tool) {
            all.push((Line::default(), None));
        }
        prev_tool = is_tool;
        all.extend(block.into_iter().enumerate().map(|(row, r)| {
            let at = PanelRow { item: number, row, margin: r.margin as u16, width: r.line.width() as u16, code: r.code };
            (r.line, Some(at))
        }));
    }
    let scroll = a.scroll.min(all.len().saturating_sub(height));
    let end_idx = all.len() - scroll;
    let start_idx = end_idx.saturating_sub(height);
    let visible = &all[start_idx..end_idx];
    // Sit the conversation at the bottom, next to the prompt.
    let y_start = bottom - visible.len() as u16;
    let text_x = inner_x + 1;
    for (i, (line, _)) in visible.iter().enumerate() {
        buf.set_line(text_x, y_start + i as u16, line, inner_w.saturating_sub(1));
    }
    // What is selected in it, by this terminal.
    if let Some((from, to)) = s.ui.panel_sel.as_ref().filter(|sel| sel.tab == tab.id && sel.max == wrap_at).map(|sel| sel.ordered()) {
        for (i, (_, at)) in visible.iter().enumerate() {
            let Some(at) = at else { continue };
            let key = (at.item, at.row);
            if key < (from.item, from.row) || key > (to.item, to.row) || at.width == 0 {
                continue;
            }
            let first = if key == (from.item, from.row) { from.col as u16 } else { 0 }.max(at.margin);
            let last = if key == (to.item, to.row) { to.col as u16 } else { u16::MAX }.min(at.width - 1);
            for col in first..=last.min(inner_w.saturating_sub(2)) {
                if first > last {
                    break;
                }
                if let Some(cell) = buf.cell_mut((text_x + col, y_start + i as u16)) {
                    let style = cell.style();
                    cell.set_style(if th.flat { style.add_modifier(Modifier::REVERSED) } else { style.bg(th.selection).fg(if style.fg == Some(Color::Reset) { th.text } else { style.fg.unwrap_or(th.text) }) });
                }
            }
        }
    }
    *s.ui.panel_map.borrow_mut() = PanelMap { tab: tab.id, x: text_x, y: y_start, max: wrap_at, rows: visible.iter().map(|(_, at)| *at).collect() };
    if scroll > 0 {
        let label = format!(" ↑ scrolled · {scroll} lines below ");
        let w = (width(&label) as u16).min(inner_w);
        put(buf, end - w - 1, body_top, &label, chip_style(th, th.yellow, th.on_accent), end);
    }
    cursor
}

// ---- overlays -----------------------------------------------------------------

fn centered(cols: u16, rows: u16, w: u16, h: u16) -> Rect {
    let w = w.min(cols.saturating_sub(2)).max(10.min(cols));
    let h = h.min(rows.saturating_sub(2)).max(3.min(rows));
    Rect::new((cols - w) / 2, (rows - h) / 2, w, h)
}

fn frame(th: &Theme, area: Rect, title: &str, buf: &mut Buffer) {
    Clear.render(area, buf);
    let style = Style::default().fg(th.text).bg(th.bg);
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(th.accent).bg(th.bg))
        .title(Line::from(Span::styled(format!(" {title} "), style.fg(th.accent).add_modifier(Modifier::BOLD))))
        .style(style)
        .render(area, buf);
}

fn draw_overlay(s: &Server, th: &Theme, buf: &mut Buffer, hits: &mut Vec<(Rect, Hit)>) -> Option<Cursor> {
    let base = Style::default().fg(th.text).bg(th.bg);
    match s.ui.overlay.as_ref()? {
        Overlay::Remote { text } => {
            let area = centered(s.cols, s.rows, 64, 5);
            frame(th, area, "New tab on another machine", buf);
            hits.push((area, Hit::Overlay));
            let end = area.x + area.width - 1;
            put(buf, area.x + 2, area.y + 1, "The machine, as you would name it to ssh:", base.fg(th.muted), end);
            let x = put(buf, area.x + 2, area.y + 2, &truncate_left(text, area.width.saturating_sub(5) as usize), base, end);
            put(buf, area.x + 2, area.y + 3, "Enter opens it · Esc cancels · its shells stay there if the connection drops", base.fg(th.muted), end);
            Some(Cursor { x, y: area.y + 2, shape: 5 })
        }
        Overlay::Port { text, host } => {
            let area = centered(s.cols, s.rows, 64, 5);
            let name = s.far(host).map(|f| f.name()).unwrap_or_else(|| host.clone());
            frame(th, area, &format!("Forward a port from {}", truncate(&name, 30)), buf);
            hits.push((area, Hit::Overlay));
            let end = area.x + area.width - 1;
            put(buf, area.x + 2, area.y + 1, "The port there (3000), or of a machine it reaches (db:5432):", base.fg(th.muted), end);
            let x = put(buf, area.x + 2, area.y + 2, &truncate_left(text, area.width.saturating_sub(5) as usize), base, end);
            put(buf, area.x + 2, area.y + 3, "Enter makes it http://localhost:<port> here · Esc cancels", base.fg(th.muted), end);
            Some(Cursor { x, y: area.y + 2, shape: 5 })
        }
        Overlay::Agents { selected } => {
            draw_agents(s, th, *selected, buf, hits);
            None
        }
        Overlay::Sessions(view) => {
            draw_sessions(s, th, view, buf, hits);
            None
        }
        Overlay::SaveLayout { text, .. } => {
            let area = centered(s.cols, s.rows, 66, 5);
            frame(th, area, "Save this tab as a layout", buf);
            hits.push((area, Hit::Overlay));
            let end = area.x + area.width - 1;
            put(buf, area.x + 2, area.y + 1, "The layout's name (one of that name gains this tab):", base.fg(th.muted), end);
            let x = put(buf, area.x + 2, area.y + 2, &truncate_left(text, area.width.saturating_sub(5) as usize), base, end);
            put(buf, area.x + 2, area.y + 3, "Enter saves its splits, folders and running commands · Esc cancels", base.fg(th.muted), end);
            Some(Cursor { x, y: area.y + 2, shape: 5 })
        }
        Overlay::NewSession { text } => {
            let area = centered(s.cols, s.rows, 66, 5);
            frame(th, area, "New session", buf);
            hits.push((area, Hit::Overlay));
            let end = area.x + area.width - 1;
            put(buf, area.x + 2, area.y + 1, "Its name, and a folder if not this one (api ~/src/api):", base.fg(th.muted), end);
            let x = put(buf, area.x + 2, area.y + 2, &truncate_left(text, area.width.saturating_sub(5) as usize), base, end);
            put(buf, area.x + 2, area.y + 3, "Enter starts it and goes there · Esc cancels", base.fg(th.muted), end);
            Some(Cursor { x, y: area.y + 2, shape: 5 })
        }
        Overlay::Rename { text } => {
            let area = centered(s.cols, s.rows, 46, 3);
            frame(th, area, "Rename tab", buf);
            hits.push((area, Hit::Overlay));
            let x = put(buf, area.x + 2, area.y + 1, &truncate_left(text, area.width.saturating_sub(5) as usize), base, area.x + area.width - 1);
            Some(Cursor { x, y: area.y + 1, shape: 5 })
        }
        Overlay::Help => {
            let p = s.prefix.label();
            let k = s.agent_key.label();
            // The key for an action as the keymap has it, or a dash.
            let key = |action: Action| -> String {
                let label = s.keymap.label(action, &p);
                if label.is_empty() { "—".to_string() } else { label }
            };
            let pair = |a: Action, b: Action| format!("{} / {}", key(a), key(b));
            let rows: Vec<(String, &str)> = vec![
                ("Tabs".into(), ""),
                (key(Action::NewTab), "new tab (or click +)"),
                (key(Action::RemoteTab), "new tab on another machine, over ssh"),
                (pair(Action::NextTab, Action::PrevTab), "next / previous tab (or click a tab)"),
                (format!("{} … {}", key(Action::Tab(0)), key(Action::Tab(8)).rsplit(' ').next().unwrap_or("")), "go to tab"),
                (pair(Action::SplitRight, Action::SplitDown), "split the pane: side by side / one above the other"),
                (format!("{} {} {} {}", key(Action::FocusLeft), short(&key(Action::FocusRight)), short(&key(Action::FocusUp)), short(&key(Action::FocusDown))), "move between panes (or click one)"),
                (format!("{} {} {} {}", key(Action::ResizeLeft), short(&key(Action::ResizeRight)), short(&key(Action::ResizeUp)), short(&key(Action::ResizeDown))), "resize the pane (or drag a divider)"),
                (key(Action::Zoom), "zoom: let one pane fill the tab, and back"),
                (pair(Action::Close, Action::UndoClose), "close the pane or tab (or click ✕) / bring it back"),
                (key(Action::Rename), "rename tab"),
                (pair(Action::MoveTabLeft, Action::MoveTabRight), "move the tab left / right (or drag it)"),
                ("Right-click".into(), "a menu for the tab or pane under the pointer"),
                ("≡ menu".into(), "on the status bar: all of this, to click"),
                (pair(Action::Settings, Action::Anything), "settings / find anything: one list of it all"),
                (key(Action::Detach), "detach: leave everything running, come back with `astrum`"),
                (key(Action::Sessions), "sessions: go to another in this terminal (or click the session's name)"),
                ("".into(), ""),
                ("Agent".into(), ""),
                (k.clone(), "switch between the shell and the agent"),
                (key(Action::AgentPanel), "show or hide the agent panel"),
                ("# question".into(), "at the shell prompt: ask the agent without switching"),
                (pair(Action::Explain, Action::Fix), "explain, or fix, the last command (or click the offer)"),
                (key(Action::Watch), "have the agent watch the command that is running"),
                ("Shift+Tab".into(), "ask first → auto read-only → autopilot"),
                (format!("{}  /model", key(Action::Model)), "choose provider and model"),
                ("/effort".into(), "choose how hard the model thinks (or click ◔)"),
                (format!("{}  /theme", key(Action::Theme)), "choose a color theme"),
                ("Esc".into(), "stop the agent, clear the prompt, or close the panel"),
                ("".into(), ""),
                ("Scrolling and copying".into(), ""),
                ("Mouse wheel".into(), "scroll back through output"),
                ("Shift+PageUp/Down".into(), "page through output"),
                ("Drag".into(), "select text (copies on release); double-click a word"),
                ("Shift+drag".into(), "select inside programs that use the mouse"),
                ("Ctrl+click".into(), "open the link under the pointer (or right-click it)"),
                (pair(Action::Find, Action::History), "find in scrollback / the commands that were run"),
                (key(Action::CopyMode), "copy mode: move with the keys, v select, y copy, q quit"),
                (format!("{p} {p}"), "send the prefix key itself to the shell"),
                ("".into(), ""),
                ("Keys can be changed".into(), ""),
                ("[keys]".into(), "in the config file; `astrum keys` lists every action"),
            ];
            let area = centered(s.cols, s.rows, 76, rows.len() as u16 + 3);
            frame(th, area, "Astrum keys", buf);
            hits.push((area, Hit::Overlay));
            let end = area.x + area.width - 1;
            for (i, (key, what)) in rows.iter().enumerate() {
                let y = area.y + 1 + i as u16;
                if y >= area.y + area.height - 1 {
                    break;
                }
                if what.is_empty() {
                    put(buf, area.x + 2, y, key, base.fg(th.accent).add_modifier(Modifier::BOLD), end);
                } else {
                    put(buf, area.x + 3, y, &format!("{key:<20}"), base.fg(th.accent2), end);
                    put(buf, area.x + 24, y, what, base.fg(th.subtext), end);
                }
            }
            put(buf, area.x + 2, area.y + area.height - 1, " any key to close ", base.fg(th.muted), end);
            None
        }
        Overlay::Picker(p) => draw_picker(s, th, p, buf, hits),
        Overlay::Settings(view) => {
            draw_settings(s, th, view, buf, hits);
            None
        }
        Overlay::Welcome { step } => {
            draw_walkthrough(s, th, *step, buf, hits);
            None
        }
        Overlay::Menu(menu) => {
            draw_menu(s, th, menu, buf, hits);
            None
        }
    }
}

/// The settings screen: headings, and under each its rows, a label on the
/// left and the value on the right. Every row can be clicked.
fn draw_settings(s: &Server, th: &Theme, view: &SettingsView, buf: &mut Buffer, hits: &mut Vec<(Rect, Hit)>) {
    let base = Style::default().fg(th.text).bg(th.bg);
    // The lines of the list: a heading, or a row by its number.
    let mut lines: Vec<(Option<&str>, Option<usize>)> = Vec::new();
    let mut number = 0;
    for (heading, rows) in SECTIONS {
        lines.push((Some(heading), None));
        for _ in rows.iter() {
            lines.push((None, Some(number)));
            number += 1;
        }
    }
    let all = crate::server::settings::rows();
    let area = centered(s.cols, s.rows, 78, lines.len() as u16 + 4);
    frame(th, area, "Settings", buf);
    hits.push((area, Hit::Overlay));
    let end = area.x + area.width - 1;
    // Close, at the top right.
    let close = Rect::new(end.saturating_sub(4), area.y, 3, 1);
    put(buf, close.x, close.y, " ✕ ", hover_bg(th, base.fg(th.muted), s.ui.hover == Some(Hit::SettingsClose)), end);
    hits.push((close, Hit::SettingsClose));

    // As many lines as fit, keeping the chosen row in sight. (In a window
    // too short for them all, the empty line above the note is one more.)
    let short = lines.len() + 4 > area.height as usize;
    let room = area.height.saturating_sub(if short { 3 } else { 4 }) as usize;
    let chosen = lines.iter().position(|(_, row)| *row == Some(view.selected)).unwrap_or(0);
    let first = if chosen >= room { chosen + 1 - room } else { 0 };
    for (i, (heading, row)) in lines.iter().enumerate().skip(first).take(room) {
        let y = area.y + 1 + (i - first) as u16;
        if let Some(heading) = heading {
            put(buf, area.x + 2, y, heading, base.fg(th.accent).add_modifier(Modifier::BOLD), end);
            continue;
        }
        let Some(row) = *row else { continue };
        let setting = all[row];
        let line = Rect::new(area.x + 1, y, area.width.saturating_sub(2), 1);
        let lit = row == view.selected || s.ui.hover == Some(Hit::Setting(row));
        let style = if !lit {
            base
        } else if th.flat {
            base.add_modifier(Modifier::REVERSED)
        } else {
            base.bg(th.overlay)
        };
        fill(buf, line, style);
        put(buf, area.x + 4, y, setting.label(), style, end);
        let value = if setting.opens() { format!("{} ▸", s.setting_value(setting)) } else { s.setting_value(setting) };
        let value = truncate(value.trim(), (area.width as usize).saturating_sub(width(setting.label()) + 10));
        let vx = end.saturating_sub(width(&value) as u16 + 2);
        put(buf, vx, y, &value, style.fg(if th.flat { Color::Reset } else { th.accent2 }), end);
        hits.push((line, Hit::Setting(row)));
    }
    // Where the window is too short for them all: which way there are
    // more, to click (the wheel and the arrow keys go there too).
    for (more, label, y) in [(first > 0, " ▲ more ", area.y), (first + room < lines.len(), " ▼ more ", area.y + area.height - 1)] {
        if more {
            let down = y != area.y;
            let x = end.saturating_sub(width(label) as u16 + if down { 2 } else { 6 });
            let stop = put(buf, x, y, label, hover_bg(th, base.fg(th.accent2), s.ui.hover == Some(Hit::SettingsMore(down))), end);
            hits.push((Rect::new(x, y, stop - x, 1), Hit::SettingsMore(down)));
        }
    }
    let foot = area.y + area.height - 2;
    let note = format!("Click a row to change it · Esc closes · everything else: {}", paths::tildify(&paths::config_file().to_string_lossy()));
    put(buf, area.x + 2, foot, &truncate(&note, area.width.saturating_sub(4) as usize), base.fg(th.muted), end);
}

/// What one card of the walkthrough says: its title and its lines.
fn walkthrough_card(s: &Server, step: usize) -> (&'static str, Vec<String>) {
    let prefix = s.prefix.label();
    let key = |action: Action| s.keymap.label(action, &prefix);
    match step {
        0 => (
            "Welcome to Astrum",
            vec![
                "This is your own shell, with your prompt and your colors.".into(),
                "Astrum adds tabs, keeps everything running when you close".into(),
                "the window, and has an assistant that can work alongside you.".into(),
                String::new(),
                "Nothing here needs keyboard shortcuts: everything can be".into(),
                "clicked. The shortcuts are shown wherever they exist.".into(),
            ],
        ),
        1 => (
            "Tabs and panes",
            vec![
                "Click + in the bar at the top for a new tab, ✕ to close one,".into(),
                "and drag a tab to move it.".into(),
                String::new(),
                "Right-click a tab or the shell for a menu: split the pane,".into(),
                "zoom it, find text, rename. Drag the line between panes to".into(),
                "resize them.".into(),
                String::new(),
                format!("≡ menu at the bottom right lists everything ({} opens it too).", key(Action::Menu)),
            ],
        ),
        2 => (
            "The agent",
            vec![
                format!("Click the SHELL chip at the bottom left, or press {},", s.agent_key.label()),
                "to talk to the agent. It sees your terminal and runs commands".into(),
                "in it, where you can watch. It asks first, unless you tell".into(),
                "it otherwise.".into(),
                String::new(),
                "At the shell prompt, a line starting with # and a space is".into(),
                "a question for the agent: # why did that fail".into(),
            ],
        ),
        _ => (
            "Coming back",
            vec![
                "Close the window whenever you like: your shells keep running.".into(),
                "Run astrum again and you are back where you were. After a".into(),
                "restart of the machine, your tabs and their output return.".into(),
                String::new(),
                format!("Settings are under ≡ menu → Settings ({}).", key(Action::Settings)),
                "They can show this walkthrough again.".into(),
            ],
        ),
    }
}

fn draw_walkthrough(s: &Server, th: &Theme, step: usize, buf: &mut Buffer, hits: &mut Vec<(Rect, Hit)>) {
    let base = Style::default().fg(th.text).bg(th.bg);
    let step = step.min(WALKTHROUGH_STEPS - 1);
    let (title, lines) = walkthrough_card(s, step);
    let area = centered(s.cols, s.rows, 70, 14);
    frame(th, area, title, buf);
    hits.push((area, Hit::Overlay));
    let end = area.x + area.width - 1;
    for (i, line) in lines.iter().enumerate() {
        let y = area.y + 2 + i as u16;
        if y + 3 >= area.y + area.height {
            break;
        }
        put(buf, area.x + 3, y, line, base, end);
    }
    // Along the bottom: where we are, and the buttons.
    let y = area.y + area.height - 2;
    let dots: String = (0..WALKTHROUGH_STEPS).map(|i| if i == step { "● " } else { "○ " }).collect();
    put(buf, area.x + 3, y, dots.trim_end(), base.fg(th.muted), end);
    let last = step + 1 == WALKTHROUGH_STEPS;
    let mut buttons: Vec<(&str, Walk, bool)> = Vec::new();
    if !last {
        buttons.push((" Skip ", Walk::Skip, false));
    }
    if step > 0 {
        buttons.push((" Back ", Walk::Back, false));
    }
    if step == 2 && s.cfg.agent.model.is_empty() {
        buttons.push((" Choose a model ", Walk::Model, false));
    }
    buttons.push((if last { " Done " } else { " Next " }, Walk::Next, true));
    let total: u16 = buttons.iter().map(|(label, _, _)| width(label) as u16 + 1).sum();
    let mut x = end.saturating_sub(total + 1);
    for (label, button, main) in buttons {
        let hovered = s.ui.hover == Some(Hit::Walk(button));
        let style = if main { chip_style(th, th.accent, th.on_accent) } else { hover_bg(th, base.fg(th.accent2), hovered) };
        let start = x;
        x = put(buf, x, y, label, style, end);
        hits.push((Rect::new(start, y, x - start, 1), Hit::Walk(button)));
        x += 1;
    }
}

/// A right-click menu: a small box at the pointer, kept inside the window.
/// Every tab's agent: what each is doing, a click to go there, and a yes
/// for one that asks.
fn draw_agents(s: &Server, th: &Theme, selected: usize, buf: &mut Buffer, hits: &mut Vec<(Rect, Hit)>) {
    use crate::server::session::Ended;
    use crate::server::agents_ops::{Doing, What, ago, headline};
    use crate::signal::{From, Need};
    use std::time::Instant;
    let base = Style::default().fg(th.text).bg(th.bg);
    let rows = s.agent_rows();
    let w = 96.min(s.cols.saturating_sub(2));
    let h = (rows.len() as u16 * 2 + 4).min(s.rows.saturating_sub(2));
    let area = centered(s.cols, s.rows, w, h);
    frame(th, area, "Agents and panes", buf);
    hits.push((area, Hit::Overlay));
    let end = area.x + area.width - 1;
    let spinner = SPINNER[s.ui.spinner % SPINNER.len()];
    // The rows that fit, kept around the one chosen.
    let fit = (area.height.saturating_sub(3) / 2).max(1) as usize;
    let first = selected.min(rows.len().saturating_sub(1)).saturating_sub(fit.saturating_sub(1));
    let mut y = area.y + 1;
    for (at, row) in rows.iter().enumerate().skip(first) {
        if y + 2 >= area.y + area.height {
            break;
        }
        let hit = row.hit();
        let chosen = at == selected || s.ui.hover.as_ref() == Some(&hit);
        let style = if !chosen { base } else if th.flat { base.add_modifier(Modifier::REVERSED) } else { base.bg(th.overlay) };
        let rect = Rect::new(area.x + 1, y, area.width.saturating_sub(2), 2);
        fill(buf, rect, style);
        hits.push((rect, hit));
        let x = put(buf, area.x + 2, y, &format!("{:>2} ", row.idx + 1), style.fg(th.accent), end);
        let x = put(buf, x, y, &format!("{:<18}", truncate(&row.title, 18)), style.add_modifier(Modifier::BOLD), end);
        let secs = |at: Instant| at.elapsed().as_secs();
        // Room on the right for the buttons, where there are any. A yes is
        // offered only for a question whose command the second line shows whole.
        let second_room = end.saturating_sub(area.x + 25) as usize;
        let (glyph, color, headline, mut second, yes_key): (String, Color, String, Vec<String>, Option<u64>) = match &row.what {
            What::Agent { doing, model, tokens, .. } => {
                let (glyph, color, headline, detail): (String, Color, String, String) = match doing {
                    Doing::Nothing => ("·".into(), th.muted, "no conversation".into(), String::new()),
                    Doing::Idle => ("·".into(), th.muted, "ready".into(), String::new()),
                    Doing::Asks { question, first, .. } => ("?".into(), th.yellow, format!("asks: {question}"), first.clone()),
                    Doing::Working { status, on, since } => {
                        let time = since.map(|at| format!(" for {}", ago(secs(at)))).unwrap_or_default();
                        (spinner.into(), th.accent2, format!("{status}{time}"), on.clone())
                    }
                    Doing::Following => (spinner.into(), th.accent2, "following a command it started".into(), String::new()),
                    Doing::Ended { how: Ended::Done, at } => ("✓".into(), th.green, format!("finished {} ago", ago(secs(*at))), String::new()),
                    Doing::Ended { how: Ended::Failed(why), at } => ("✗".into(), th.red, format!("stopped {} ago", ago(secs(*at))), why.clone()),
                    Doing::Ended { how: Ended::Cancelled, at } => ("⊘".into(), th.muted, format!("stopped by you {} ago", ago(secs(*at))), String::new()),
                };
                let yes_key = match doing {
                    Doing::Asks { yes: Some(_), key, first, .. } if width(first) <= second_room => Some(*key),
                    _ => None,
                };
                // The second line: what it is on, the model, what it has spent.
                let mut second = Vec::new();
                if !detail.is_empty() {
                    second.push(detail);
                }
                if !matches!(doing, Doing::Nothing) {
                    if !model.is_empty() {
                        second.push(model.clone());
                    }
                    if *tokens > 0 {
                        second.push(format!("{} tokens", crate::agent::models::tokens(*tokens)));
                    }
                }
                // ("agent at work", not "agent At work": the status is a sentence of its own.)
                let mut chars = headline.chars();
                let headline = chars.next().map(|c| c.to_lowercase().chain(chars).collect::<String>()).unwrap_or_default();
                (glyph, color, format!("agent {headline}"), second, yes_key)
            }
            What::Pane { number, signal, .. } => {
                let (glyph, color) = match signal.need {
                    Need::NeedsYou => ("?", th.yellow),
                    Need::Working => ("●", th.accent2),
                    Need::Done => ("✓", th.green),
                    Need::Failed => ("✗", th.red),
                };
                let pane = number.map(|n| format!("pane {n}: ")).unwrap_or_default();
                let when = match (signal.from, signal.need) {
                    (_, Need::Working) => format!("for {}", ago(secs(signal.at))),
                    _ => format!("{} ago", ago(secs(signal.at))),
                };
                // The second line: what a program said beyond its title, and when.
                let mut second = Vec::new();
                if signal.from == From::Program && !signal.title.is_empty() && !signal.text.is_empty() {
                    second.push(signal.text.clone());
                }
                second.push(when);
                (glyph.into(), color, format!("{pane}{}", headline(signal)), second, None)
            }
        };
        let news = if row.news() { " ●" } else { "" };
        let x = put(buf, x, y, &format!("{glyph} "), style.fg(color).add_modifier(Modifier::BOLD), end);
        let asks_yes = yes_key.is_some();
        let buttons = if asks_yes { "  Yes   Open " } else { " Open " };
        let room = end.saturating_sub(width(buttons) as u16 + 1);
        let x = put(buf, x, y, &truncate(&headline, room.saturating_sub(x) as usize), style.fg(color), room);
        put(buf, x, y, news, style.fg(th.accent), room);
        let mut bx = room;
        if let Some(key) = yes_key {
            let hit = Hit::AgentYes(row.idx, key);
            let hovered = s.ui.hover.as_ref() == Some(&hit);
            let start = bx;
            bx = put(buf, bx, y, " Yes ", hover_bg(th, chip_style(th, th.green, th.on_accent), hovered), end);
            hits.push((Rect::new(start, y, bx - start, 1), hit));
            bx += 2;
        }
        put(buf, bx, y, " Open ", chip_style(th, th.accent, th.on_accent), end);
        second.retain(|piece| !piece.is_empty());
        put(buf, area.x + 2 + 3 + 18 + 2, y + 1, &truncate(&second.join(" · "), second_room), style.fg(th.muted), end);
        y += 2;
    }
    let note = "Click a row to go to it · y answers yes to the one chosen · Enter goes · Esc closes";
    put(buf, area.x + 2, area.y + area.height - 2, &truncate(note, area.width.saturating_sub(4) as usize), base.fg(th.muted), end);
}

fn draw_sessions(s: &Server, th: &Theme, view: &crate::server::sessions_ops::SessionsView, buf: &mut Buffer, hits: &mut Vec<(Rect, Hit)>) {
    use crate::server::sessions_ops::Row;
    let base = Style::default().fg(th.text).bg(th.bg);
    let rows = view.rows.as_deref().unwrap_or(&[]);
    let w = 96.min(s.cols.saturating_sub(2));
    let h = (rows.len().max(1) as u16 + 5).min(s.rows.saturating_sub(2));
    let area = centered(s.cols, s.rows, w, h);
    frame(th, area, "Sessions", buf);
    hits.push((area, Hit::Overlay));
    let end = area.x + area.width - 1;
    if view.rows.is_none() {
        put(buf, area.x + 2, area.y + 1, "Looking for sessions…", base.fg(th.muted), end);
    }
    let fit = area.height.saturating_sub(4) as usize;
    let first = view.selected.saturating_sub(fit.saturating_sub(1));
    let mut y = area.y + 1;
    for (at, row) in rows.iter().enumerate().skip(first).take(fit) {
        let hit = Hit::Session(at);
        let chosen = at == view.selected || s.ui.hover.as_ref() == Some(&hit);
        let style = if !chosen { base } else if th.flat { base.add_modifier(Modifier::REVERSED) } else { base.bg(th.overlay) };
        let rect = Rect::new(area.x + 1, y, area.width.saturating_sub(2), 1);
        fill(buf, rect, style);
        hits.push((rect, hit));
        let asking = matches!(row, Row::Session(f) if view.asking.as_deref() == Some(f.name.as_str()));
        // On the right: a button, or the question.
        let (button, button_hit) = match row {
            _ if asking => (String::new(), None),
            Row::Session(f) if !f.here && f.running => (" Stop ".to_string(), Some(Hit::SessionStop(at))),
            Row::Session(f) if !f.here => (" Forget ".to_string(), Some(Hit::SessionStop(at))),
            _ => (String::new(), None),
        };
        let room = end.saturating_sub(width(&button) as u16 + 1);
        match row {
            Row::Back(name) => {
                let x = put(buf, area.x + 2, y, "← ", style.fg(th.accent), room);
                put(buf, x, y, &format!("Back to {name}"), style.add_modifier(Modifier::BOLD), room);
            }
            Row::New => {
                let x = put(buf, area.x + 2, y, "+ ", style.fg(th.accent2), room);
                put(buf, x, y, "New session…", style.add_modifier(Modifier::BOLD), room);
            }
            Row::Session(f) => {
                let (glyph, color) = if f.here { ("●", th.green) } else if f.running { ("○", th.accent) } else { ("◌", th.muted) };
                let x = put(buf, area.x + 2, y, &format!("{glyph} "), style.fg(color), room);
                let name = if f.here { format!("{} (this one)", f.name) } else { f.name.clone() };
                let x = put(buf, x, y, &format!("{:<22} ", truncate(&name, 22)), style.add_modifier(Modifier::BOLD), room);
                if asking {
                    let question = if f.running { format!("Stop {}? Its shells end; it is saved to come back. ", f.name) } else { format!("Forget {}? What it saved is deleted. ", f.name) };
                    let x = put(buf, x, y, &truncate(&question, room.saturating_sub(x + 14) as usize), style.fg(th.yellow), room);
                    let start = x;
                    let x = put(buf, x, y, " Yes ", hover_bg(th, chip_style(th, th.red, th.on_accent), s.ui.hover == Some(Hit::SessionYes)), end);
                    hits.push((Rect::new(start, y, x - start, 1), Hit::SessionYes));
                    let start = x + 1;
                    let x = put(buf, start, y, " No ", hover_bg(th, chip_style(th, th.accent, th.on_accent), s.ui.hover == Some(Hit::SessionNo)), end);
                    hits.push((Rect::new(start, y, x - start, 1), Hit::SessionNo));
                } else {
                    put(buf, x, y, &truncate(&f.detail(), room.saturating_sub(x) as usize), style.fg(th.muted), room);
                }
            }
        }
        if let Some(button_hit) = button_hit {
            let start = room;
            let hovered = s.ui.hover.as_ref() == Some(&button_hit);
            let x = put(buf, start, y, &button, hover_bg(th, chip_style(th, th.muted, th.on_accent), hovered), end);
            hits.push((Rect::new(start, y, x - start, 1), button_hit));
        }
        y += 1;
    }
    let note = if view.note.is_empty() { "Click one to go there in this terminal · the one you leave keeps running · Esc closes" } else { view.note.as_str() };
    put(buf, area.x + 2, area.y + area.height - 2, &truncate(note, area.width.saturating_sub(4) as usize), base.fg(th.muted), end);
}

fn draw_menu(s: &Server, th: &Theme, menu: &Menu, buf: &mut Buffer, hits: &mut Vec<(Rect, Hit)>) {
    let base = Style::default().fg(th.text).bg(th.bg);
    // A label may carry, after a tab, the key that does the same.
    let parts = |label: &str| -> (String, String) {
        let (name, key) = label.split_once('\t').unwrap_or((label, ""));
        (name.to_string(), key.to_string())
    };
    let label_w = |label: &str| {
        let (name, key) = parts(label);
        width(&name) + if key.is_empty() { 0 } else { width(&key) + 3 }
    };
    let inner = menu.items.iter().map(|(label, _)| label_w(label)).max().unwrap_or(0) as u16 + 4;
    let (w, h) = ((inner + 2).min(s.cols), (menu.items.len() as u16 + 2).min(s.rows));
    let x = menu.at.0.min(s.cols.saturating_sub(w));
    let y = (menu.at.1 + 1).min(s.rows.saturating_sub(h));
    let area = Rect::new(x, y, w, h);
    Clear.render(area, buf);
    Block::bordered().border_type(BorderType::Rounded).border_style(Style::default().fg(th.border).bg(th.bg)).style(base).render(area, buf);
    hits.push((area, Hit::Overlay));
    // In a window too short for the whole menu: as many entries as fit,
    // the chosen one among them, and on the frame which way there are
    // more (to click; the wheel and the arrow keys go there too).
    let (shown, n) = (area.height.saturating_sub(2) as usize, menu.items.len());
    let first = if n > shown { menu.selected.min(n - 1).saturating_sub(shown.saturating_sub(1)).min(n - shown) } else { 0 };
    for (more, label, my) in [(first > 0, " ▲ more ", area.y), (first + shown < n, " ▼ more ", area.y + area.height.saturating_sub(1))] {
        if more && area.width as usize > width(label) + 2 {
            let down = my != area.y;
            let mx = (area.x + area.width).saturating_sub(width(label) as u16 + 2);
            let stop = put(buf, mx, my, label, hover_bg(th, base.fg(th.accent2), s.ui.hover == Some(Hit::MenuMore(down))), area.x + area.width - 1);
            hits.push((Rect::new(mx, my, stop - mx, 1), Hit::MenuMore(down)));
        }
    }
    for (i, (label, _)) in menu.items.iter().enumerate().skip(first).take(shown) {
        let row = Rect::new(area.x + 1, area.y + 1 + (i - first) as u16, area.width.saturating_sub(2), 1);
        let chosen = i == menu.selected || s.ui.hover == Some(Hit::MenuItem(i));
        let style = if !chosen {
            base
        } else if th.flat {
            base.add_modifier(Modifier::REVERSED)
        } else {
            base.bg(th.overlay).add_modifier(Modifier::BOLD)
        };
        fill(buf, row, style);
        let (name, key) = parts(label);
        put(buf, row.x + 1, row.y, &name, style, row.x + row.width);
        if !key.is_empty() {
            let kx = (row.x + row.width).saturating_sub(width(&key) as u16 + 1);
            put(buf, kx, row.y, &key, style.fg(th.muted), row.x + row.width);
        }
        hits.push((row, Hit::MenuItem(i)));
    }
}

fn draw_picker(s: &Server, th: &Theme, p: &Picker, buf: &mut Buffer, hits: &mut Vec<(Rect, Hit)>) -> Option<Cursor> {
    let base = Style::default().fg(th.text).bg(th.bg);
    let visible = p.visible();
    let list_h = (visible.len().max(1) as u16).min(s.rows.saturating_sub(8)).min(16);
    let area = centered(s.cols, s.rows, 68, list_h + 5);
    frame(th, area, &p.title, buf);
    hits.push((area, Hit::Overlay));
    let end = area.x + area.width - 1;
    let inner_w = area.width.saturating_sub(4) as usize;

    // Filter line.
    let y = area.y + 1;
    let x = put(buf, area.x + 2, y, "❯ ", base.fg(th.accent).add_modifier(Modifier::BOLD), end);
    let fx = put(buf, x, y, &p.filter, base, end);
    if p.filter.is_empty() {
        put(buf, x, y, "type to filter", base.fg(th.muted), end);
    }
    for cx in area.x + 1..end {
        if let Some(c) = buf.cell_mut((cx, y + 1)) {
            c.set_symbol("─");
            c.set_style(base.fg(th.border));
        }
    }

    let list_top = y + 2;
    let rows = area.height.saturating_sub(5) as usize;
    if p.loading {
        let sp = SPINNER[s.ui.spinner % SPINNER.len()];
        put(buf, area.x + 3, list_top, &format!("{sp} Loading…"), base.fg(th.subtext), end);
    } else if visible.is_empty() {
        put(buf, area.x + 3, list_top, "Nothing matches.", base.fg(th.muted), end);
    } else {
        let sel = p.selected.min(visible.len() - 1);
        let first = sel.saturating_sub(rows.saturating_sub(1)).min(visible.len().saturating_sub(rows));
        for (row, &idx) in visible.iter().enumerate().skip(first).take(rows) {
            let item = &p.items[idx];
            let y = list_top + (row - first) as u16;
            let selected = row == sel;
            let style = if selected {
                if th.flat { base.add_modifier(Modifier::REVERSED) } else { base.bg(th.overlay).add_modifier(Modifier::BOLD) }
            } else {
                base
            };
            fill(buf, Rect::new(area.x + 1, y, area.width - 2, 1), style);
            put(buf, area.x + 2, y, if selected { "▸ " } else { "  " }, style.fg(th.accent), end);
            let detail_w = width(&item.detail).min(inner_w / 2);
            let label_w = inner_w.saturating_sub(detail_w + 4);
            put(buf, area.x + 4, y, &truncate(&item.label, label_w), style, end);
            if detail_w > 0 && item.detail != item.label {
                let dx = end.saturating_sub(detail_w as u16 + 1);
                put(buf, dx, y, &truncate(&item.detail, detail_w), style.fg(th.muted).remove_modifier(Modifier::BOLD), end);
            }
            hits.push((Rect::new(area.x + 1, y, area.width - 2, 1), Hit::PickerItem(row)));
        }
    }
    put(buf, area.x + 2, area.y + area.height - 2, &truncate(&p.note, inner_w), base.fg(th.muted), end);
    Some(Cursor { x: fx, y, shape: 5 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::buffer::{Cell, CellDiffOption};

    #[test]
    fn a_double_width_character_is_given_its_second_cell() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 8, 3));
        let blue = Style::default().bg(Color::Indexed(4)).add_modifier(Modifier::UNDERLINED);
        // Written the way the panel and the bars write text: the cell
        // after the character is left as nothing at all.
        buf.set_string(0, 0, "a日b", blue);
        // The way a pane writes it: a blank in the same colors after it.
        buf[(0, 1)].set_symbol("語").set_style(blue);
        buf[(1, 1)].set_symbol(" ").set_style(blue);
        // With no room after it, and with something else drawn there.
        buf[(7, 1)].set_symbol("本").set_style(blue);
        buf[(3, 2)].set_symbol("本").set_style(blue);
        buf[(4, 2)].set_symbol("│");
        buf[(6, 2)].set_symbol("本").set_style(blue);
        buf[(7, 2)].set_symbol(" ").set_style(Style::default().bg(Color::Indexed(1)));
        pair_wide_cells(&mut buf);

        for (x, y) in [(2, 0), (1, 1)] {
            let second = &buf[(x, y)];
            assert_eq!((second.symbol(), second.bg, second.modifier, second.diff_option), (" ", Color::Indexed(4), Modifier::UNDERLINED, CellDiffOption::Skip), "at {x},{y}");
        }
        assert_eq!((buf[(1, 0)].symbol(), buf[(0, 1)].symbol(), buf[(3, 0)].symbol()), ("日", "語", "b"));
        // Each of those that cannot be shown is a blank in its own colors,
        // and what was beside it is as it was.
        for (x, y) in [(7, 1), (3, 2), (6, 2)] {
            assert_eq!((buf[(x, y)].symbol(), buf[(x, y)].bg, buf[(x, y)].diff_option), (" ", Color::Indexed(4), CellDiffOption::None), "at {x},{y}");
        }
        assert_eq!((buf[(4, 2)].symbol(), buf[(7, 2)].bg), ("│", Color::Indexed(1)));

        // The point of it: when another double-width character is drawn
        // one cell to the left, the cell the first one's second half was
        // in is sent again, though it is a blank in both frames.
        let mut before = Buffer::empty(Rect::new(0, 0, 6, 1));
        before[(2, 0)].set_symbol("한").set_style(blue);
        before[(3, 0)].set_symbol(" ").set_style(blue);
        let mut after = Buffer::empty(Rect::new(0, 0, 6, 1));
        after[(1, 0)].set_symbol("本");
        pair_wide_cells(&mut before);
        pair_wide_cells(&mut after);
        let sent: Vec<(u16, &str)> = before.diff(&after).into_iter().map(|(x, _, cell)| (x, cell.symbol())).collect();
        assert_eq!(sent, [(1, "本"), (3, " ")]);
        assert_eq!(after[(3, 0)], Cell::EMPTY);
    }
}
