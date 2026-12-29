use crate::play::{
    PlayLink, PlayView,
    mailbox::{Mailbox, lock},
};
use oteryn_session::{EntityKind, EntityRef};
impl PlayView {
    pub fn selected_npc(&self) -> Option<EntityRef> {
        self.npc_at(self.scene.target()?.tile)
    }
    pub(crate) fn greet_npc(&self, link: &PlayLink, npc: EntityRef) -> bool {
        let royal = self.entities.iter().any(|entity| {
            entity.entity == npc
                && entity.kind == EntityKind::Npc
                && entity.display_name.as_ref().and_then(|name| name.as_str().ok())
                    == Some("King Tibianus")
        });
        link.npc_dialogue_submit(npc, if royal { "Hail King!" } else { "hi" })
    }

    /// The NPC standing on the tile of the current floor.
    pub fn npc_at(&self, tile: oteryn_renderer::TileCoord) -> Option<EntityRef> {
        self.entities
            .iter()
            .rev()
            .find(|e| {
                matches!(
                    e.kind,
                    EntityKind::Npc | EntityKind::Creature | EntityKind::Player
                ) && e.position.floor == self.floor
                    && e.position.x == tile.x
                    && e.position.y == tile.y
            })
            .or_else(|| {
                let leaving = self.creature_leaving(tile)?;
                self.entities.iter().find(|e| e.entity == leaving)
            })
            .filter(|e| e.kind == EntityKind::Npc)
            .map(|e| e.entity)
    }
}
impl PlayLink {
    pub fn talk_to_npc(&self, npc: EntityRef, text: &str) {
        self.npc_dialogue_submit(npc, text);
    }
    /// Returns whether the retained NPC owner enqueued this exact talk request.
    pub fn npc_dialogue_submit(&self, npc: EntityRef, text: &str) -> bool {
        self.npc_dialogue_enqueue(npc, text, None)
    }
    /// A displayed reply must still address the same actor and server conversation atomically.
    pub fn npc_dialogue_reply(&self, npc: EntityRef, lines: &[String], text: &str) -> bool {
        self.npc_dialogue_enqueue(npc, text, Some(lines))
    }
    #[cfg(bevy_shell)]
    pub(crate) fn npc_chat_keyword(
        &self,
        scope: u64,
        npc: EntityRef,
        line: &str,
        keyword: &str,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let chat = &mailbox.chat;
        let dialogue = &mailbox.dialogue;
        if chat.scope != scope
            || chat.console.current != Some(oteryn_client_ui::chat::ChannelTab::Npc)
            || !dialogue.open
            || dialogue.target != Some(npc)
            || !dialogue.lines.iter().any(|source| source == line)
        {
            return false;
        }
        self.enqueue_npc_talk(&mut mailbox, npc, keyword)
    }

    fn npc_dialogue_enqueue(&self, npc: EntityRef, text: &str, context: Option<&[String]>) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if context.is_some_and(|lines| {
            mailbox.npc_dialog_dismissed
                || !mailbox.dialogue.open
                || mailbox.dialogue.target != Some(npc)
                || mailbox.dialogue.lines.as_slice() != lines
        }) {
            return false;
        }
        if !self.enqueue_npc_talk(&mut mailbox, npc, text) {
            return false;
        }
        if context.is_none() {
            mailbox.npc_dialog_dismissed = false;
        }
        true
    }

    fn enqueue_npc_talk(&self, mailbox: &mut Mailbox, npc: EntityRef, text: &str) -> bool {
        let Some(intent) =
            oteryn_client_ui::npc_dialogue::request(&mut mailbox.dialogue, npc, text)
        else {
            return false;
        };
        if self
            .commands
            .send(crate::combat_input::PlayCommand::NpcTalk(intent))
            .is_err()
        {
            mailbox.dialogue = Default::default();
            return false;
        }
        true
    }
    pub fn npc_dialogue_input(
        &self,
        events: &[oteryn_input_actions::NormalizedInputEvent],
        view: &PlayView,
    ) -> bool {
        if !oteryn_client_ui::npc_dialogue::open_key(events) {
            return false;
        }
        if let Some(npc) = view.selected_npc() {
            view.greet_npc(self, npc);
        }
        true
    }
}

#[cfg(test)]
impl PlayLink {
    pub(in crate::play) fn npc_context_target(
        &self,
        events: &[oteryn_input_actions::NormalizedInputEvent],
        view: &PlayView,
    ) -> Option<EntityRef> {
        use oteryn_input_actions::{ButtonState, MouseButton, NormalizedInputEvent as Event};
        if !lock(&self.mailbox).dialogue.selected {
            return None;
        }
        let mut target = None;
        for event in events {
            match event {
                Event::PointerMoved { position, .. } => {
                    lock(&self.mailbox).dialogue_pointer =
                        Some((f64::from(position.x().get()), f64::from(position.y().get())));
                }
                Event::FocusChanged { focused: false } | Event::DeviceLost => {
                    lock(&self.mailbox).dialogue_pointer = None;
                    target = None;
                }
                _ => {}
            }
            if matches!(
                event,
                Event::MouseButton {
                    button: MouseButton::SECONDARY,
                    state: ButtonState::Pressed,
                    ..
                }
            ) {
                let pointer = lock(&self.mailbox).dialogue_pointer;
                if let Some((x, y)) = pointer
                    && let Some(tile) = view.click_tile(x, y)
                    && let Some(npc) = view.npc_at(tile)
                {
                    target = Some(npc);
                }
            }
        }
        target
    }
}
