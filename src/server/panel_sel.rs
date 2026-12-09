//! Selecting text in the agent's panel with the mouse, and its menu.
//!
//! The panel is drawn from the conversation each frame: Markdown folded to
//! the panel's width, with margins and marks of its own. So what is
//! selected is kept as places in the conversation (an item, a row of it, a
//! cell), not as cells of the window, and what is copied is read back from
//! the text: a line the panel folded is one line again (see
//! `ui::text::text_between`). Each terminal attached has its own selection,
//! as it has its own menus.

use super::{Drag, Focus, Menu, MenuAction, Overlay, PanelPos, PanelRow, PanelSel, Server};
use crate::input;
use crate::server::session::Item;
use crate::ui;
use alacritty_terminal::term::TermMode;
use std::time::{Duration, Instant};

/// What the panel's menu was opened on: the item of the conversation, and
/// the block of code in it, if the pointer was on one.
pub(super) struct OnPanel {
    item: usize,
    code: Option<usize>,
}

impl Server {
    /// The row of the conversation at a row of the window, as last drawn.
    fn panel_row_at(&self, row: u16) -> Option<PanelRow> {
        let map = self.ui.panel_map.borrow();
        if self.tab().map(|t| t.id) != Some(map.tab) || row < map.y {
            return None;
        }
        map.rows.get((row - map.y) as usize).copied().flatten()
    }

    /// The place in the conversation nearest a cell of the window: on the
    /// row itself where it holds text, else on the nearest row that does.
    /// `None` where no conversation is drawn.
    fn panel_pos_at(&self, col: u16, row: u16, nearest: bool) -> Option<PanelPos> {
        let map = self.ui.panel_map.borrow();
        if self.tab().map(|t| t.id) != Some(map.tab) || map.rows.is_empty() {
            return None;
        }
        let wanted = (row.max(map.y) - map.y) as usize;
        if !nearest && (row < map.y || wanted >= map.rows.len()) {
            return None;
        }
        let wanted = wanted.min(map.rows.len() - 1);
        // (An empty row between two items: the row before it, at its end.)
        let (index, at) = match map.rows[wanted] {
            Some(at) => (wanted, at),
            None => {
                let before = map.rows[..wanted].iter().rposition(|r| r.is_some());
                let after = map.rows[wanted..].iter().position(|r| r.is_some()).map(|i| i + wanted);
                let index = before.or(after)?;
                (index, map.rows[index]?)
            }
        };
        let last = at.width.saturating_sub(1);
        let cell = if index < wanted {
            last
        } else if index > wanted {
            at.margin
        } else {
            col.saturating_sub(map.x).clamp(at.margin.min(last), last)
        };
        Some(PanelPos { item: at.item, row: at.row, col: cell as usize })
    }

    /// The left button went down in the agent's panel: on the conversation
    /// it begins a selection. A second press in the same place takes the
    /// word, a third the row.
    pub(super) fn panel_press(&mut self, col: u16, row: u16) {
        let Some(at) = self.panel_pos_at(col, row, false) else { return };
        let now = Instant::now();
        let clicks = match self.ui.last_click {
            Some((t, c, r, n)) if now.duration_since(t) < Duration::from_millis(400) && c == col && r == row => n % 3 + 1,
            _ => 1,
        };
        self.ui.last_click = Some((now, col, row, clicks));
        let (tab, max) = {
            let map = self.ui.panel_map.borrow();
            (map.tab, map.max)
        };
        let rows = self.tab().map(|t| ui::panel_item_rows(self, t, at.item, max)).unwrap_or_default();
        let Some(drawn) = rows.get(at.row) else { return };
        let anchor = match clicks {
            2 => match ui::text::word_at(drawn, at.col) {
                Some((first, last)) => (PanelPos { col: first, ..at }, PanelPos { col: last, ..at }),
                None => (at, at),
            },
            3 => (PanelPos { col: drawn.margin, ..at }, PanelPos { col: drawn.line.width().saturating_sub(1), ..at }),
            _ => (at, at),
        };
        self.ui.panel_sel = Some(PanelSel { tab, max, anchor, head: if clicks > 1 { anchor.1 } else { at } });
        self.ui.drag = Some(Drag::PanelSelect);
        self.dirty = true;
    }

    /// The pointer moved with the button held: the selection reaches to
    /// where it is now. Past the top or bottom of the conversation, the
    /// conversation scrolls.
    pub(super) fn panel_drag(&mut self, col: u16, row: u16) {
        let (top, shown) = {
            let map = self.ui.panel_map.borrow();
            (map.y, map.rows.len() as u16)
        };
        if let Some(tab) = self.tab_mut() {
            if row < top {
                tab.agent.scroll += 1;
            } else if row >= top + shown {
                tab.agent.scroll = tab.agent.scroll.saturating_sub(1);
            }
        }
        let Some(at) = self.panel_pos_at(col, row, true) else { return };
        if let Some(sel) = &mut self.ui.panel_sel {
            sel.head = at;
        }
        self.dirty = true;
    }

    /// The button came up: what is selected is copied, where text is
    /// copied as soon as it is selected. A click that selected nothing
    /// leaves nothing selected.
    pub(super) fn panel_release(&mut self) {
        let Some(sel) = &self.ui.panel_sel else { return };
        if sel.anchor.0 == sel.anchor.1 && sel.head == sel.anchor.0 {
            self.ui.panel_sel = None;
            return;
        }
        if !self.cfg.copy_on_select {
            return;
        }
        if let Some(text) = self.panel_selected() {
            let n = text.chars().count();
            self.copy_to_clipboard(text);
            self.toast(format!("Copied {n} character{}", if n == 1 { "" } else { "s" }));
        }
    }

    /// The text that is selected in the panel, if any is.
    pub(super) fn panel_selected(&self) -> Option<String> {
        let sel = self.ui.panel_sel.as_ref()?;
        let tab = self.tab().filter(|t| t.id == sel.tab)?;
        let (from, to) = sel.ordered();
        let mut rows = Vec::new();
        for item in from.item..=to.item.min(tab.agent.items.len().checked_sub(1)?) {
            let mut of_item = ui::panel_item_rows(self, tab, item, sel.max);
            if item == to.item {
                of_item.truncate(to.row + 1);
            }
            if item == from.item {
                of_item.drain(..from.row.min(of_item.len()));
            }
            // (An item begins a line of its own, whatever its first row says.)
            if let Some(first) = of_item.first_mut().filter(|_| !rows.is_empty()) {
                first.joins = ui::text::Joins::New;
            }
            rows.extend(of_item);
        }
        let text = ui::text::text_between(&rows, from.col, to.col);
        (!text.trim().is_empty()).then_some(text)
    }

    /// The right-click menu of the agent's panel.
    pub(super) fn open_panel_menu(&mut self, at: (u16, u16)) {
        let on = self.panel_row_at(at.1);
        let mut items = Vec::new();
        if self.panel_selected().is_some() {
            items.push(("Copy the selection".to_string(), MenuAction::PanelCopy));
        }
        let Some(tab) = self.tab() else { return };
        if let Some(on) = on {
            let prompt = tab.panes.focused().at_prompt() && self.cover_of(tab.panes.focused()).is_none();
            if on.code.is_some() {
                items.push(("Copy this code".to_string(), MenuAction::PanelCopyCode));
                if prompt {
                    items.push(("Type it at the prompt".to_string(), MenuAction::PanelTypeCode));
                }
            }
            match tab.agent.items.get(on.item) {
                Some(Item::Assistant(_)) => items.push(("Copy this reply".to_string(), MenuAction::PanelCopyItem)),
                Some(Item::User(_)) => items.push(("Copy this message".to_string(), MenuAction::PanelCopyItem)),
                Some(Item::Tool(t)) if t.name == "run_command" && !t.target.is_empty() => {
                    items.push(("Copy this command".to_string(), MenuAction::PanelCopyItem));
                    if prompt {
                        items.push(("Type it at the prompt".to_string(), MenuAction::PanelTypeCode));
                    }
                }
                Some(Item::Notice(_) | Item::Error(_)) => items.push(("Copy this note".to_string(), MenuAction::PanelCopyItem)),
                _ => {}
            }
        }
        if items.is_empty() {
            return;
        }
        // (The menu is for where the pointer is: the keyboard goes there too.)
        if let Some(tab) = self.tab_mut() {
            tab.focus = Focus::Agent;
        }
        self.ui.menu_panel = on.map(|on| OnPanel { item: on.item, code: on.code });
        self.ui.overlay = Some(Overlay::Menu(Menu { at, items, selected: 0 }));
        self.dirty = true;
    }

    /// What an item of the conversation says, as it was written: a reply
    /// as the model wrote it, a command whole.
    fn panel_item_text(&self, on: &OnPanel, code: bool) -> Option<String> {
        let item = self.tab()?.agent.items.get(on.item)?;
        match (item, on.code.filter(|_| code)) {
            (Item::Assistant(t) | Item::Notice(t), Some(block)) => ui::text::code_block(t, block),
            (_, Some(_)) => None,
            (Item::User(t) | Item::Assistant(t) | Item::Notice(t) | Item::Error(t), None) => Some(t.clone()),
            (Item::Tool(t), None) => Some(t.target.clone()),
        }
    }

    pub(super) fn panel_menu_action(&mut self, action: MenuAction) {
        let on = self.ui.menu_panel.take();
        let copied = |s: &mut Server, text: Option<String>, what: &str| {
            if let Some(text) = text.filter(|t| !t.is_empty()) {
                s.copy_to_clipboard(text);
                s.toast(format!("Copied {what}"));
            }
        };
        match action {
            MenuAction::PanelCopy => {
                let text = self.panel_selected();
                copied(self, text, "the selection");
            }
            MenuAction::PanelCopyItem => {
                let text = on.as_ref().and_then(|on| self.panel_item_text(on, false));
                copied(self, text, "it");
            }
            MenuAction::PanelCopyCode => {
                let text = on.as_ref().and_then(|on| self.panel_item_text(on, true));
                copied(self, text, "the code");
            }
            MenuAction::PanelTypeCode => {
                if let Some(text) = on.as_ref().and_then(|on| self.panel_item_text(on, on.code.is_some())) {
                    self.type_at_prompt(&text);
                }
            }
            _ => {}
        }
    }

    /// Type text at the prompt of the pane the keyboard was last in,
    /// without running it: the keyboard goes to the shell, for it to be
    /// read, changed and run by whoever asked. Where that cannot be done
    /// without running it (several lines, in a shell that takes each line
    /// as it comes), it is put on the clipboard and said so.
    pub(super) fn type_at_prompt(&mut self, text: &str) {
        let text = text.trim_end_matches(['\n', '\r']).to_string();
        let Some(tab) = self.tab_mut() else { return };
        let pane = tab.panes.focused_mut();
        if text.is_empty() {
            return;
        }
        let whole = pane.mode().contains(TermMode::BRACKETED_PASTE) || !text.contains('\n');
        if !pane.at_prompt() || !whole {
            self.copy_to_clipboard(text);
            self.toast("Copied it: the shell is not at a prompt that takes it without running it");
            return;
        }
        pane.leave_copy();
        pane.scroll_to_bottom();
        pane.note_paste(&text);
        let bytes = input::encode_paste(&text, pane.mode());
        pane.write(bytes);
        tab.focus = Focus::Shell;
        tab.agent.last_typed = Some(Instant::now());
        self.dirty = true;
    }
}
