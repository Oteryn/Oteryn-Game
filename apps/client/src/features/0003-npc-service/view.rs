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
    /// The NPC lines that arrived after the first `seen` ones, and how many arrived in all.
    pub(crate) fn npc_replies_after(&self, seen: u64) -> (u64, Vec<String>) {
        let mailbox = lock(&self.mailbox);
        let (serial, lines) = mailbox.chat.console.npc_replies();
        let new = usize::try_from(serial.saturating_sub(seen)).unwrap_or(usize::MAX);
        let kept = lines[lines.len().saturating_sub(new)..].to_vec();
        (serial, kept)
    }
    pub(crate) fn own_actor(&self) -> Option<[u8; 16]> {
        lock(&self.mailbox).own_actor_identity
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
