//! Per-tab agent state: the conversation, its transcript, the prompt editor,
//! pending approvals and commands the agent is waiting on.

use crate::agent::{Msg, ToolCall, ToolReply, Usage};
use crate::pane::Block;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

pub const COMMANDS: &[(&str, &str)] = &[
    ("/model", "choose the AI provider and model"),
    ("/effort", "how hard the model thinks: /effort, or /effort high"),
    ("/theme", "choose a color theme"),
    ("/autonomy", "ask first, auto-run read-only, or autopilot"),
    ("/clear", "start a new conversation"),
    ("/resume", "continue your most recent conversation"),
    ("/conversations", "browse and reopen saved conversations"),
    ("/ran", "the commands that were run, to type one again: /ran, or /ran deploy"),
    ("/here", "work in the shell this pane has reached: over ssh, in a container, after sudo"),
    ("/mcp", "MCP servers: how each is doing, its tools and log; /mcp restart, on, off, key"),
    ("/skills", "the skills there are and where each is; /skills off, on"),
    ("/agents", "every tab's agent, and whatever needs you, at a glance"),
    ("/ssh", "open a tab on another machine (/ssh host): its shells stay there if the connection drops"),
    ("/forward", "use a port of the other machine on this one (/forward 3000), in a tab on another machine"),
    ("/proxy", "use the other machine's network from this one, through a proxy, in a tab on another machine"),
    ("/explain", "explain the last command, or why it failed"),
    ("/fix", "work out why the last command failed and fix it"),
    ("/watch", "follow the command that is running and report when it ends"),
    ("/compact", "summarize the conversation so far to free up context"),
    ("/summary", "show the summary a compacted conversation continues from"),
    ("/usage", "tokens this conversation has used"),
    ("/copy", "copy the last reply to the clipboard"),
    ("/providers", "show configured providers"),
    ("/key", "store a provider's API key in the system's password store"),
    ("/reload", "re-read providers from the config file and password store"),
    ("/rename", "rename this tab"),
    ("/config", "show where the config file lives"),
    ("/settings", "change the common settings by clicking"),
    ("/help", "keys and commands"),
];

/// A small multi-line text editor for the agent prompt.
#[derive(Default)]
pub struct Editor {
    pub text: String,
    /// Byte offset of the cursor, always on a char boundary.
    pub cursor: usize,
}

impl Editor {
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
    pub fn clear(&mut self) {
        self.text.clear();
        self.cursor = 0;
    }
    pub fn set(&mut self, text: &str) {
        self.text = text.to_string();
        self.cursor = self.text.len();
    }
    pub fn take(&mut self) -> String {
        self.cursor = 0;
        std::mem::take(&mut self.text)
    }
    pub fn insert(&mut self, s: &str) {
        self.text.insert_str(self.cursor, s);
        self.cursor += s.len();
    }
    fn prev_boundary(&self) -> usize {
        self.text[..self.cursor].char_indices().next_back().map(|(i, _)| i).unwrap_or(0)
    }
    fn next_boundary(&self) -> usize {
        self.text[self.cursor..].chars().next().map(|c| self.cursor + c.len_utf8()).unwrap_or(self.text.len())
    }
    pub fn left(&mut self) {
        self.cursor = self.prev_boundary();
    }
    pub fn right(&mut self) {
        self.cursor = self.next_boundary();
    }
    pub fn backspace(&mut self) {
        let p = self.prev_boundary();
        self.text.drain(p..self.cursor);
        self.cursor = p;
    }
    pub fn delete(&mut self) {
        let n = self.next_boundary();
        self.text.drain(self.cursor..n);
    }
    fn line_start(&self) -> usize {
        self.text[..self.cursor].rfind('\n').map(|i| i + 1).unwrap_or(0)
    }
    fn line_end(&self) -> usize {
        self.text[self.cursor..].find('\n').map(|i| self.cursor + i).unwrap_or(self.text.len())
    }
    pub fn home(&mut self) {
        self.cursor = self.line_start();
    }
    pub fn end(&mut self) {
        self.cursor = self.line_end();
    }
    fn word_left_pos(&self) -> usize {
        let before = &self.text[..self.cursor];
        let trimmed = before.trim_end_matches(|c: char| !c.is_alphanumeric());
        trimmed.char_indices().rev().find(|(_, c)| !c.is_alphanumeric()).map(|(i, c)| i + c.len_utf8()).unwrap_or(0)
    }
    fn word_right_pos(&self) -> usize {
        let after = &self.text[self.cursor..];
        let skipped = after.len() - after.trim_start_matches(|c: char| !c.is_alphanumeric()).len();
        let rest = &after[skipped..];
        let word = rest.find(|c: char| !c.is_alphanumeric()).unwrap_or(rest.len());
        self.cursor + skipped + word
    }
    pub fn word_left(&mut self) {
        self.cursor = self.word_left_pos();
    }
    pub fn word_right(&mut self) {
        self.cursor = self.word_right_pos();
    }
    pub fn kill_word(&mut self) {
        let p = self.word_left_pos();
        self.text.drain(p..self.cursor);
        self.cursor = p;
    }
    pub fn kill_to_start(&mut self) {
        let p = self.line_start();
        self.text.drain(p..self.cursor);
        self.cursor = p;
    }
    pub fn kill_to_end(&mut self) {
        let e = self.line_end();
        self.text.drain(self.cursor..e);
    }
    /// Move one line up or down, keeping the column. False if there is no
    /// such line (the caller then falls back to history navigation).
    pub fn vertical(&mut self, down: bool) -> bool {
        let start = self.line_start();
        let col = self.text[start..self.cursor].chars().count();
        let target_start = if down {
            let end = self.line_end();
            if end >= self.text.len() {
                return false;
            }
            end + 1
        } else {
            if start == 0 {
                return false;
            }
            self.text[..start - 1].rfind('\n').map(|i| i + 1).unwrap_or(0)
        };
        let line = self.text[target_start..].split('\n').next().unwrap_or("");
        let offset: usize = line.chars().take(col).map(char::len_utf8).sum();
        self.cursor = target_start + offset;
        true
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolState {
    Proposed,
    Running,
    Done,
    Failed,
    Declined,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ToolItem {
    pub id: String,
    pub name: String,
    /// What the tool acts on: the command line, a path, the text typed.
    pub target: String,
    pub state: ToolState,
    pub exit: Option<i32>,
    /// Short result shown under the row (e.g. an error, or subshell output).
    pub summary: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Item {
    User(String),
    Assistant(String),
    Tool(ToolItem),
    Notice(String),
    Error(String),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Choice {
    Yes,
    Always,
    Edit,
    /// Go through a file change one hunk at a time.
    Review,
    /// Leave this hunk out.
    Skip,
    No,
}

impl Choice {
    pub fn key(self) -> char {
        match self {
            Choice::Yes => 'y',
            Choice::Always => 'a',
            Choice::Edit => 'e',
            Choice::Review => 'r',
            Choice::Skip => 's',
            Choice::No => 'n',
        }
    }
}

pub struct Approval {
    pub call: ToolCall,
    pub reply: oneshot::Sender<ToolReply>,
    pub question: String,
    /// Why this needs a confirmation even on autopilot.
    pub warning: Option<String>,
    pub preview: Vec<String>,
    pub choices: Vec<(Choice, &'static str)>,
    pub selected: usize,
    /// Lines of the preview scrolled past.
    pub scroll: usize,
    /// Keys are not taken as an answer before this moment: set when the
    /// question appeared while the user was in the middle of typing, and
    /// moved on by every key that arrives before it.
    pub guard_until: Option<Instant>,
    /// Set when this is a file change shown as a diff.
    pub edit: Option<EditReview>,
}

/// How long a question that appeared in the middle of typing takes no key
/// as its answer.
pub const ANSWER_GUARD: Duration = Duration::from_millis(1200);
/// How long the typing has to have stopped, after that, before a key is an
/// answer: longer than the gap between two keys of someone still typing.
pub const ANSWER_PAUSE: Duration = Duration::from_millis(1000);

impl Approval {
    /// Whether what it asks about may be more than its card shows at once:
    /// then the wheel and PgUp / PgDn move through it.
    pub fn scrolls(&self) -> bool {
        self.edit.is_some() || self.preview.len() > 8 || self.preview.iter().any(|l| l.chars().count() > 60)
    }

    /// The furthest it can be scrolled: at least as many rows as its lines,
    /// cut to fit a narrow panel, can take. (The card stops at the end.)
    pub fn scroll_limit(&self) -> usize {
        self.preview.iter().map(|l| 1 + l.chars().count() / 30).sum::<usize>().saturating_sub(1)
    }

    /// Whether a key arriving now belongs to typing that was under way when
    /// the question appeared, and so is not an answer to it. Such a key
    /// keeps the question waiting for a pause: someone who types on for
    /// several seconds without looking up answers nothing by it.
    pub fn still_typing(&mut self, now: Instant) -> bool {
        still_typing(&mut self.guard_until, now)
    }
}

fn still_typing(guard_until: &mut Option<Instant>, now: Instant) -> bool {
    match guard_until {
        Some(until) if now < *until => {
            *until = (*until).max(now + ANSWER_PAUSE);
            true
        }
        _ => false,
    }
}

/// A file change under review: its hunks, and how far a one-at-a-time
/// review has got.
pub struct EditReview {
    pub path: String,
    pub hunks: Vec<Vec<String>>,
    /// The verdict on each hunk looked at so far, once the user has chosen
    /// to go through them one at a time.
    pub decided: Option<Vec<bool>>,
}

/// Something the agent turn is blocked on that the server loop resolves.
pub enum Wait {
    /// A command typed into the terminal (or an earlier one being polled).
    Command {
        reply: oneshot::Sender<ToolReply>,
        deadline: Instant,
        call_id: String,
        started: bool,
        note: String,
        timeout: u64,
        /// The command stopped in a pager, which was closed for it: what the
        /// pager's first screen showed.
        paged: Option<String>,
    },
    /// A short pause after typing into a running program, before reporting
    /// what the screen shows.
    Snapshot { reply: oneshot::Sender<ToolReply>, at: Instant, call_id: String },
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum InputMode {
    Prompt,
    /// Editing a proposed command before running it.
    EditCommand,
    /// Typing what the agent should do instead of the declined action.
    Guidance,
    /// Typing an API key to store (`/key`): shown as dots, kept out of the
    /// conversation and the prompt history.
    Secret,
}

pub struct AgentSession {
    pub visible: bool,
    pub items: Vec<Item>,
    pub history: Vec<Msg>,
    pub input: Editor,
    pub mode: InputMode,
    pub busy: bool,
    pub streaming: bool,
    pub status: String,
    pub thinking_tail: String,
    pub started: Option<Instant>,
    pub approval: Option<Approval>,
    pub wait: Option<Wait>,
    /// A command the agent started that outlived its wait and is still running.
    pub detached: bool,
    pub last_finished: Option<Block>,
    pub task: Option<JoinHandle<()>>,
    pub turn: u64,
    /// Lines scrolled up from the bottom of the transcript.
    pub scroll: usize,
    pub totals: Totals,
    /// The context window of the model the current turn runs on.
    pub window: u64,
    /// That model, as (provider, model).
    pub turn_model: (String, String),
    pub prompts: Vec<String>,
    /// The skills there are, as `/name` and what each is for, for the slash menu.
    pub skills: Vec<(String, String)>,
    pub prompt_idx: Option<usize>,
    pub draft: String,
    pub slash_sel: usize,
    /// "Stop asking for this session" was chosen on an approval card.
    pub session_auto: bool,
    /// Where this conversation is saved, once it has something worth saving.
    pub saved: Option<Saved>,
    /// A failed save was already reported; don't repeat it on every step.
    pub save_failed: bool,
    /// The rules files the user has been told are in effect.
    pub rules: Vec<String>,
    /// The turn in progress only compacts (`/compact`); the model is not
    /// being shown anything new.
    pub compacting: bool,
    /// Messages typed while the agent was working, waiting for its next step.
    pub queued: Vec<String>,
    /// Those of them with something attached (see `QueuedWith`).
    pub queued_with: Vec<QueuedWith>,
    /// The command running in the terminal was started by the agent, so it
    /// is the agent's to interrupt or to rescue from a pager. Not so for one
    /// the user started and the agent is only waiting on.
    pub own_command: bool,
    /// When the user last typed into the prompt.
    pub last_typed: Option<Instant>,
    /// The provider whose key is being typed in `InputMode::Secret`.
    pub secret_for: String,
    /// Processor time the running command's job had used when the agent
    /// last looked: (process group, seconds, when).
    pub cpu_seen: Option<(i32, f64, Instant)>,
    /// How the last turn ended, and when.
    pub ended: Option<(Instant, Ended)>,
    /// Something happened here (a question, an end) while the tab was not
    /// in front; it is marked on the tab until it is.
    pub unseen: bool,
    /// When the question now waiting appeared: the list of agents takes no
    /// yes for it until it has been there a moment.
    pub asked_at: Option<Instant>,
    /// This turn was asked for from the git chip's "Draft a commit
    /// message": a `git commit` in it is always asked about first.
    pub commit_asked: bool,
    /// What was attached to the question being typed, if anything was.
    pub attached: Option<Attached>,
}

/// Text from the terminal that goes with the next question (see
/// `server::save`).
#[derive(Clone, Debug)]
pub struct Attached {
    /// What it is, in a few words, as shown above the prompt.
    pub label: String,
    pub text: String,
}

impl Attached {
    /// With another after it: both go with the question.
    pub fn and(self, more: Attached) -> Attached {
        Attached { label: format!("{} · {}", self.label, more.label), text: format!("{}\n\n{}", self.text, more.text) }
    }
}

/// A waiting message that has something attached: as it is shown while it
/// waits and in the conversation afterwards, as the model is sent it, and
/// the two parts it was made from (to take it back to the prompt).
#[derive(Clone, Debug)]
pub struct QueuedWith {
    pub shown: String,
    pub sent: String,
    pub typed: String,
    pub attached: Attached,
}

impl AgentSession {
    /// What a waiting message is sent as: with what was attached to it,
    /// where something was.
    pub fn queued_sent(&mut self, shown: &str) -> String {
        match self.queued_with.iter().position(|q| q.shown == shown) {
            Some(i) => self.queued_with.remove(i).sent,
            None => shown.to_string(),
        }
    }

    /// A waiting message comes back to the prompt: what was typed, with
    /// what was attached to it back above the prompt.
    pub fn queued_back(&mut self, shown: String) -> String {
        match self.queued_with.iter().rposition(|q| q.shown == shown) {
            Some(i) => {
                let q = self.queued_with.remove(i);
                self.attached = Some(match self.attached.take() {
                    Some(first) => first.and(q.attached),
                    None => q.attached,
                });
                q.typed
            }
            None => shown,
        }
    }
}

/// How a turn of the agent ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Ended {
    Done,
    Failed(String),
    Cancelled,
}

/// Running token totals for one conversation.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Totals {
    /// Prompt tokens of the latest request: how full the context is.
    pub context: u64,
    /// Prompt tokens over every request, including those read from cache.
    pub input: u64,
    /// The part of `input` the provider served from its prompt cache.
    pub cache_read: u64,
    /// The part of `input` the provider wrote to it.
    pub cache_write: u64,
    pub output: u64,
    pub requests: u64,
}

impl Totals {
    pub fn add(&mut self, u: &Usage) {
        self.input += u.input;
        self.cache_read += u.cache_read;
        self.cache_write += u.cache_write;
        self.output += u.output;
        self.requests += 1;
    }

    pub fn total(&self) -> u64 {
        self.input + self.output
    }
}

/// The identity of a conversation on disk.
#[derive(Clone)]
pub struct Saved {
    pub id: String,
    pub created: u64,
}

impl AgentSession {
    pub fn new() -> Self {
        Self {
            visible: false,
            items: Vec::new(),
            history: Vec::new(),
            input: Editor::default(),
            mode: InputMode::Prompt,
            busy: false,
            streaming: false,
            status: String::new(),
            thinking_tail: String::new(),
            started: None,
            approval: None,
            wait: None,
            detached: false,
            last_finished: None,
            task: None,
            turn: 0,
            scroll: 0,
            totals: Totals::default(),
            window: 0,
            turn_model: Default::default(),
            prompts: Vec::new(),
            skills: Vec::new(),
            prompt_idx: None,
            draft: String::new(),
            slash_sel: 0,
            session_auto: false,
            saved: None,
            save_failed: false,
            rules: Vec::new(),
            compacting: false,
            queued: Vec::new(),
            queued_with: Vec::new(),
            own_command: false,
            last_typed: None,
            secret_for: String::new(),
            cpu_seen: None,
            ended: None,
            unseen: false,
            asked_at: None,
            commit_asked: false,
            attached: None,
        }
    }

    /// Abandon a key that was being typed for `/key`. Whenever key entry
    /// ends other than by storing the key, what was typed must go with it:
    /// left in the prompt it would be shown, and could be sent, as text.
    pub fn leave_secret(&mut self) {
        if self.mode == InputMode::Secret {
            self.input.clear();
            self.secret_for.clear();
            self.mode = InputMode::Prompt;
        }
    }

    pub fn tool_mut(&mut self, id: &str) -> Option<&mut ToolItem> {
        self.items.iter_mut().rev().find_map(|i| match i {
            Item::Tool(t) if t.id == id => Some(t),
            _ => None,
        })
    }

    /// Slash commands matching what is being typed, if the menu should show.
    pub fn slash_matches(&self) -> Vec<(String, String)> {
        if self.mode != InputMode::Prompt || self.approval.is_some() {
            return Vec::new();
        }
        let t = &self.input.text;
        if !t.starts_with('/') || t.contains(char::is_whitespace) {
            return Vec::new();
        }
        let mut found: Vec<(String, String)> = COMMANDS.iter().filter(|(name, _)| name.starts_with(t.as_str())).map(|(n, d)| (n.to_string(), d.to_string())).collect();
        // Then the skills, under their own names (a command of the same name comes first).
        for (name, what) in &self.skills {
            if name.starts_with(t.as_str()) && !COMMANDS.iter().any(|(c, _)| c == name) {
                found.push((name.clone(), format!("skill: {what}")));
            }
        }
        found
    }

    /// Every assistant tool call must be answered before the next request;
    /// after a cancellation, answer the ones left hanging.
    pub fn repair_history(&mut self) {
        self.repair_history_with("Cancelled by the user before it completed.");
    }

    pub fn repair_history_with(&mut self, why: &str) {
        let Some(pos) = self.history.iter().rposition(|m| matches!(m, Msg::Assistant { .. })) else { return };
        let Msg::Assistant { calls, .. } = &self.history[pos] else { return };
        let answered: Vec<&str> = self.history[pos + 1..]
            .iter()
            .filter_map(|m| match m {
                Msg::ToolResult { id, .. } => Some(id.as_str()),
                _ => None,
            })
            .collect();
        let missing: Vec<Msg> = calls
            .iter()
            .filter(|c| !answered.contains(&c.id.as_str()))
            .map(|c| Msg::ToolResult {
                id: c.id.clone(),
                name: c.name.clone(),
                content: why.into(),
                is_error: true,
            })
            .collect();
        self.history.extend(missing);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_basics() {
        let mut e = Editor::default();
        e.insert("hello wörld");
        e.word_left();
        assert_eq!(&e.text[e.cursor..], "wörld");
        e.kill_word();
        assert_eq!(e.text, "wörld");
        e.end();
        e.backspace();
        assert_eq!(e.text, "wörl");
        e.insert("\nsecond line");
        assert!(e.vertical(false));
        assert_eq!(e.cursor, 5);
        assert!(!e.vertical(false));
        assert!(e.vertical(true));
        e.kill_to_start();
        assert_eq!(e.text, "wörl\nnd line");
    }

    #[test]
    fn history_repair() {
        let mut a = AgentSession::new();
        a.history.push(Msg::User("x".into()));
        a.history.push(Msg::Assistant {
            text: String::new(),
            calls: vec![
                ToolCall { id: "1".into(), name: "run_command".into(), args: serde_json::json!({}) },
                ToolCall { id: "2".into(), name: "run_command".into(), args: serde_json::json!({}) },
            ],
            native: None,
        });
        a.history.push(Msg::ToolResult { id: "1".into(), name: "run_command".into(), content: "ok".into(), is_error: false });
        a.repair_history();
        assert_eq!(a.history.len(), 4);
        assert!(matches!(&a.history[3], Msg::ToolResult { id, is_error: true, .. } if id == "2"));
    }
    #[test]
    fn typing_that_runs_on_keeps_a_question_from_being_answered() {
        let start = Instant::now();
        let ms = Duration::from_millis;
        // A question that appeared with nobody typing takes the first key.
        assert!(!still_typing(&mut None, start));
        // One that appeared mid-typing does not, for as long as keys keep coming.
        let mut guard = Some(start + ANSWER_GUARD);
        let mut now = start;
        for _ in 0..100 {
            now += ms(150);
            assert!(still_typing(&mut guard, now), "a key {:?} in was taken as an answer", now - start);
        }
        // Well past the first guard, a key just short of a full pause is still typing...
        now += ANSWER_PAUSE - ms(1);
        assert!(still_typing(&mut guard, now));
        // ...and one after a pause is an answer.
        now += ANSWER_PAUSE;
        assert!(!still_typing(&mut guard, now));
        // A key early in the first guard does not shorten it.
        let mut guard = Some(start + ANSWER_GUARD);
        assert!(still_typing(&mut guard, start + ms(10)));
        assert_eq!(guard, Some(start + ANSWER_GUARD));
    }
}
