use crate::play::{PlayLink, PlayView, mailbox::lock};
impl PlayView {
    /// The name a visible actor shows.
    #[cfg(bevy_shell)]
    pub(crate) fn actor_name(&self, identity: [u8; 16]) -> Option<&str> {
        self.entities
            .iter()
            .find(|entity| entity.entity.identity == identity)?
            .display_name
            .as_ref()?
            .as_str()
            .ok()
            .filter(|name| !name.is_empty())
    }
}
#[cfg(bevy_shell)]
impl PlayLink {
    /// The lines of both sides that came after the first `seen` ones, and how many came in all.
    pub(crate) fn npc_talk_after(&self, seen: u64) -> (u64, Vec<oteryn_client_ui::chat::NpcEntry>) {
        let mailbox = lock(&self.mailbox);
        let console = &mailbox.chat.console;
        let fresh = usize::try_from(console.npc_entries.wrapping_sub(seen)).unwrap_or(usize::MAX);
        let old = console.npc_log.len().saturating_sub(fresh);
        (console.npc_entries, console.npc_log[old..].to_vec())
    }
}
impl PlayLink {
    pub fn npc_dialogue_panel(&self) -> oteryn_client_ui::npc_dialogue::DialoguePanel {
        lock(&self.mailbox).dialogue.clone()
    }
}

impl PlayLink {
    pub fn npc_dialogue_is_visible(&self) -> bool {
        let mailbox = lock(&self.mailbox);
        !mailbox.npc_dialog_dismissed && mailbox.dialogue.selected && mailbox.dialogue.visible()
    }
    /// Dismisses the shared presentation without changing canonical data or pending requests.
    pub fn npc_dialogue_close(&self) {
        lock(&self.mailbox).npc_dialog_dismissed = true;
    }
}
