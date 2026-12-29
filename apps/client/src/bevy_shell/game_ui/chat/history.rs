//! The lines the player sent, for Shift+Up and Shift+Down: OTClient's `messageHistory`.
use super::*;
use bevy::app::AppExit;
use std::path::Path;

/// `MAX_HISTORY` of OTClient's console.lua.
pub(super) const MAX_HISTORY: usize = 500;

#[derive(Default)]
pub(super) struct SentHistory {
    pub(super) lines: std::collections::VecDeque<String>,
    cursor: Option<usize>,
    draft: String,
    /// The lines of the earlier runs of the client were read.
    loaded: bool,
}
impl SentHistory {
    pub(super) fn sent(&mut self, value: String) {
        if self.lines.back() != Some(&value) {
            if self.lines.len() == MAX_HISTORY {
                self.lines.pop_front();
            }
            self.lines.push_back(value);
        }
        self.leave();
    }
    /// Stops browsing and forgets the draft kept meanwhile; the sent lines stay.
    pub(super) fn leave(&mut self) {
        self.cursor = None;
        self.draft.clear();
    }
    pub(super) fn navigate(&mut self, older: bool, text: &mut EditableText) {
        if self.lines.is_empty() {
            return;
        }
        if older {
            let index = match self.cursor {
                Some(index) => index.saturating_sub(1),
                None => {
                    self.draft = text.value().to_string();
                    self.lines.len() - 1
                }
            };
            self.cursor = Some(index);
            if let Some(value) = self.lines.get(index) {
                set_text(text, value);
            }
        } else if let Some(index) = self.cursor {
            if let Some(value) = self.lines.get(index + 1) {
                self.cursor = Some(index + 1);
                set_text(text, value);
            } else {
                self.cursor = None;
                set_text(text, &self.draft);
            }
        }
    }

    /// Reads the lines of the earlier runs once.
    pub(super) fn load(&mut self, path: Option<&Path>) {
        if std::mem::replace(&mut self.loaded, true) {
            return;
        }
        let saved: Vec<String> = path
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        for line in saved {
            self.sent(line);
        }
    }

    pub(super) fn save(&self, path: Option<&Path>) {
        let Some(path) = path.filter(|_| self.loaded) else {
            return;
        };
        let saved = serde_json::to_vec(&self.lines)
            .map_err(std::io::Error::other)
            .and_then(|bytes| std::fs::write(path, bytes));
        if let Err(error) = saved {
            warn!("the sent chat lines were not saved: {error}");
        }
    }
}

pub(super) fn save_at_exit(
    mut exits: MessageReader<AppExit>,
    owner: NonSend<HostOwner>,
    state: Res<ChatState>,
) {
    if exits.read().next().is_some() {
        state
            .history
            .save(owner.settings.sent_lines_path().as_deref());
    }
}
