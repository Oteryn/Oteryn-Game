//! The NPCs tab: what the player and the NPCs said to each other, in arrival order.
use super::{ChannelTab, Console};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpcEntry {
    /// Empty when the name is not known.
    pub speaker: String,
    pub text: String,
    /// The player's own line.
    pub own: bool,
    pub received: u64,
    /// Where the NPC stood.
    pub position: Option<(i32, i32, i16)>,
}

/// Who answers the player, and when.
#[derive(Debug, Clone, Default)]
pub struct NpcSpeaker {
    pub name: String,
    pub received: u64,
    pub position: Option<(i32, i32, i16)>,
}

impl Console {
    /// Record lines from a fresh talk command, including lines identical to earlier replies.
    pub fn append_npc_reply(&mut self, lines: &[String], continues: bool, speaker: &NpcSpeaker) {
        if !continues {
            self.npc_lines.clear();
        }
        self.npc_lines.extend_from_slice(lines);
        let limit = usize::from(self.presentation.limit).max(lines.len());
        self.npc_lines
            .drain(..self.npc_lines.len().saturating_sub(limit));
        self.npc_spoke(lines, speaker);
    }

    /// Keep the latest conversation: an empty update after the conversation closed keeps the
    /// last reply, a new conversation replaces it. The tab keeps the lines of both.
    pub fn sync_npc(&mut self, lines: &[String], speaker: &NpcSpeaker) {
        if !lines.is_empty() {
            let overlap = (0..=self.npc_lines.len().min(lines.len()))
                .rev()
                .find(|n| self.npc_lines[self.npc_lines.len() - n..] == lines[..*n])
                .unwrap_or(0);
            self.npc_lines = lines.to_vec();
            self.npc_spoke(&lines[overlap..], speaker);
        }
    }

    fn npc_spoke(&mut self, lines: &[String], speaker: &NpcSpeaker) {
        self.npc_serial = self.npc_serial.saturating_add(lines.len() as u64);
        for text in lines {
            self.npc_entry(NpcEntry {
                speaker: speaker.name.clone(),
                text: text.clone(),
                own: false,
                received: speaker.received,
                position: speaker.position,
            });
        }
    }

    /// The player's own line to an NPC.
    pub fn said_to_npc(&mut self, name: &str, text: &str, received: u64) {
        self.npc_entry(NpcEntry {
            speaker: name.to_owned(),
            text: text.to_owned(),
            own: true,
            received,
            position: None,
        });
    }

    /// Every line of the conversation opens and selects the tab, as OTClient's
    /// `addPrivateText` does for `npcChat`.
    fn npc_entry(&mut self, entry: NpcEntry) {
        self.npc_log.push(entry);
        self.npc_entries = self.npc_entries.wrapping_add(1);
        let limit = usize::from(self.presentation.limit).max(1);
        self.npc_log
            .drain(..self.npc_log.len().saturating_sub(limit));
        self.open_channel(ChannelTab::Npc);
    }
}
