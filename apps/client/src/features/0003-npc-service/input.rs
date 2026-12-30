use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink, PlayView,
    feature_0007_chat::view::clock,
    mailbox::{Mailbox, lock},
};
use oteryn_session::{EntityKind, EntityRef};
use tokio::sync::mpsc::UnboundedSender;

/// Says a line to an NPC and shows it in the NPCs tab, as OTClient's `sendMessage` does.
fn talk(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    npc: EntityRef,
    text: &str,
) -> bool {
    let Some(intent) = oteryn_client_ui::npc_dialogue::request(&mut mailbox.dialogue, npc, text)
    else {
        return false;
    };
    let said = intent.text.clone();
    if commands.send(PlayCommand::NpcTalk(intent)).is_err() {
        mailbox.dialogue = Default::default();
        return false;
    }
    mailbox.chat.console.said_to_npc(
        &mailbox.party.own_character_name,
        &said,
        clock::local_seconds(),
    );
    true
}

/// Asking for the trade window that the player closed opens it again; other talk does not, and
/// a farewell closes it.
fn reopen_window(mailbox: &mut Mailbox, said: &str) {
    if said.trim().eq_ignore_ascii_case("bye") {
        mailbox.npc_dialog_dismissed = true;
        return;
    }
    if said.trim().eq_ignore_ascii_case("trade") || !mailbox.npc_shop.open {
        mailbox.npc_dialog_dismissed = false;
    }
}

/// A line written in the NPCs tab: to the NPC the player talks to. `None` while the player
/// talks to nobody; the line is then said aloud, which greets an NPC near the player.
pub(in crate::play) fn composer(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
) -> Option<bool> {
    let console = &mailbox.chat.console;
    if !mailbox.chat.selected
        || !console.can_send()
        || console.current != Some(oteryn_client_ui::chat::ChannelTab::Npc)
        || oteryn_client_ui::chat::inline_text(&mailbox.chat.text)
        || !mailbox.dialogue.open
    {
        return None;
    }
    let npc = mailbox.dialogue.target?;
    let text = mailbox.chat.text.clone();
    // The server answers the lines in order, so a second one does not wait for the first.
    let waiting = std::mem::take(&mut mailbox.dialogue.pending);
    let sent = talk(mailbox, commands, npc, &text);
    if !sent {
        mailbox.dialogue.pending = waiting;
        mailbox.chat.feedback = Some(tr!("The NPC could not complete the request").into());
        return Some(false);
    }
    reopen_window(mailbox, &text);
    mailbox.chat.feedback = None;
    mailbox.chat.console.sent();
    Some(true)
}

impl PlayView {
    pub fn selected_npc(&self) -> Option<EntityRef> {
        self.npc_at(self.scene.target()?.tile)
    }
    pub(crate) fn greet_npc(&self, link: &PlayLink, npc: EntityRef) -> bool {
        let royal = self.entities.iter().any(|entity| {
            entity.entity == npc
                && entity.kind == EntityKind::Npc
                && entity
                    .display_name
                    .as_ref()
                    .and_then(|name| name.as_str().ok())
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
            || !chat
                .console
                .shows_channel(&oteryn_client_ui::chat::ChannelTab::Npc)
            || !dialogue.open
            || dialogue.target != Some(npc)
            || !dialogue.lines.iter().any(|source| source == line)
        {
            return false;
        }
        let sent = talk(&mut mailbox, &self.commands, npc, keyword);
        if sent {
            reopen_window(&mut mailbox, keyword);
        }
        sent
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
        if !talk(&mut mailbox, &self.commands, npc, text) {
            return false;
        }
        if context.is_none() {
            mailbox.npc_dialog_dismissed = false;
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
