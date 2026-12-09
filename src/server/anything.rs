//! Find anything: one list of what there is to do and to go to, narrowed
//! as you type. Everything in it can be reached some other way (the menu,
//! the tab bar, the settings, a slash command); this is for when the name
//! is known and the place is not.
//!
//! In it: what the keys do, the session's tabs, the layouts, the settings
//! (choosing one opens the settings at its row), the themes, and the
//! conversations that are saved.

use super::settings::{self, SettingsView};
use super::{layouts, store, Overlay, PickItem, Picker, PickerKind, Server, OFFERED};
use crate::keys::{Action, ACTIONS};
use crate::theme;

/// How many saved conversations are offered (the latest).
const CONVERSATIONS: usize = 40;

impl Server {
    pub fn open_anything(&mut self) {
        let prefix = self.prefix.label();
        let mut items = Vec::new();
        let mut add = |label: String, detail: String, value: String| items.push(PickItem { label, detail, value });

        // What the keys do, under the names the menu has for them.
        for &(name, action, what) in ACTIONS {
            // (Not what is only a key: places among tabs and panes, pages,
            // steps of a divider. Nor this list, nor the menu it is in.)
            let key_only = matches!(
                action,
                Action::Tab(_) | Action::FocusLeft | Action::FocusRight | Action::FocusUp | Action::FocusDown | Action::ResizeLeft | Action::ResizeRight | Action::ResizeUp | Action::ResizeDown | Action::PageUp | Action::PageDown | Action::Menu | Action::Anything | Action::RunAgain
            );
            if key_only {
                continue;
            }
            let label = match OFFERED.iter().find(|(a, _, _)| *a == action) {
                Some((_, _, menu)) => menu.to_string(),
                None => {
                    let mut chars = what.chars();
                    chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default()
                }
            };
            let key = self.keymap.label(action, &prefix);
            add(label, if key.is_empty() { "do".into() } else { key }, format!("action:{name}"));
        }
        for (i, tab) in self.tabs.iter().enumerate() {
            let title = crate::ui::tab_title(tab, self.cfg.tab_title);
            let here = if i == self.active { " (this one)" } else { "" };
            add(format!("Go to tab {}: {title}{here}", i + 1), "tab".into(), format!("tab:{}", tab.id));
        }
        for name in layouts::names() {
            add(format!("Open layout: {name}"), "layout".into(), format!("layout:{name}"));
        }
        for (row, setting) in settings::rows().into_iter().enumerate() {
            let value = self.setting_value(setting);
            add(format!("Setting: {}", setting.label()), if value.is_empty() { "setting".into() } else { value }, format!("setting:{row}"));
        }
        for t in &self.themes {
            let now = if t.name == self.theme.name { "theme (in use)" } else { "theme" };
            add(format!("Theme: {}", t.label), now.into(), format!("theme:{}", t.name));
        }
        let now = store::now();
        for meta in store::list().into_iter().take(CONVERSATIONS) {
            let title = if meta.title.is_empty() { "(no prompt)".to_string() } else { meta.title };
            add(format!("Conversation: {title}"), store::ago(meta.updated, now), format!("conversation:{}", meta.id));
        }
        self.ui.overlay = Some(Overlay::Picker(Picker {
            kind: PickerKind::Anything,
            title: "Find anything".into(),
            items,
            filter: String::new(),
            selected: 0,
            loading: false,
            note: "Type what you are after · Enter or a click does it · Esc closes".into(),
            original_theme: None,
            pending_delete: None,
        }));
        self.dirty = true;
    }

    /// What was chosen in the list is done.
    pub(super) fn anything_picked(&mut self, value: &str) {
        let Some((kind, what)) = value.split_once(':') else { return };
        match kind {
            "action" => {
                if let Some(action) = Action::named(what) {
                    self.act(action);
                }
            }
            "tab" => {
                if let Some(idx) = what.parse().ok().and_then(|id| self.tab_index(id)) {
                    self.select_tab(idx);
                }
            }
            "layout" => self.layout_picked(what),
            "setting" => {
                let selected = what.parse().unwrap_or(0).min(settings::rows().len().saturating_sub(1));
                self.ui.overlay = Some(Overlay::Settings(SettingsView { selected }));
            }
            "theme" => {
                if let Some(t) = theme::find(&self.themes, what) {
                    self.set_theme(t);
                }
            }
            "conversation" => {
                let _ = self.load_conversation(self.active, what);
            }
            _ => {}
        }
        self.dirty = true;
    }
}
