use crate::combat_input::PlayCommand;
use crate::play::feature_0007_chat::view::clock;
use crate::play::{
    Outbox, Stepper,
    mailbox::{Mailbox, lock, logout::unsent::Fate},
};
use oteryn_client_ui::chat::NpcSpeaker;
use oteryn_session::{SessionEvent, npc_service};
impl Outbox {
    pub(in crate::play) fn dialogue_initialize<T: Stepper>(&self, session: &T) {
        let mut mailbox = lock(&self.0);
        mailbox.dialogue.selected = session.feature_selected(3);
        mailbox.npc_reply_expected = None;
    }
    pub(in crate::play) async fn dialogue_run<T: Stepper>(
        &self,
        session: &mut T,
        intent: &npc_service::NpcTalkIntent,
    ) -> Result<(), oteryn_session::SessionError> {
        if intent.text.eq_ignore_ascii_case("trade") {
            let greeting = self.npc_shop_greet(session, intent.npc_actor).await?;
            if greeting != oteryn_session::NpcIntentDisposition::Ok {
                lock(&self.0).dialogue_result(greeting);
                return Ok(());
            }
            if self.logout_pending() {
                // Only the greeting was sent.
                lock(&self.0).settle_unsent(PlayCommand::NpcTalk(intent.clone()), Fate::NotSent);
                return Ok(());
            }
        }
        let result = session.npc_talk(intent).await?;
        {
            let mut mailbox = lock(&self.0);
            mailbox.dialogue_result(result);
            mailbox.npc_reply_expected =
                (result == oteryn_session::NpcIntentDisposition::Ok).then_some(intent.npc_actor);
        }
        if intent.text.eq_ignore_ascii_case("trade")
            && result == oteryn_session::NpcIntentDisposition::Ok
        {
            self.npc_shop_balances(session).await?;
        }
        Ok(())
    }
}
impl Mailbox {
    /// Plain talk has no window, so its refusal is a message on the screen.
    fn dialogue_result(&mut self, result: oteryn_session::NpcIntentDisposition) {
        self.dialogue.result(result);
        #[cfg(bevy_shell)]
        if result != oteryn_session::NpcIntentDisposition::Ok
            && (self.npc_dialog_dismissed || !self.npc_shop.open)
            && let Some(feedback) = self.dialogue.feedback.clone()
        {
            self.window_notice(
                crate::play::feature_local_text_messages::view::NoticeKind::System,
                feedback,
            );
        }
    }
    /// The name and the place of the NPC whose answer has arrived.
    fn npc_speaker(&self, npc: Option<oteryn_session::EntityRef>) -> NpcSpeaker {
        let entity = npc.and_then(|npc| {
            self.entities_wire
                .iter()
                .find(|entity| entity.entity == npc)
        });
        NpcSpeaker {
            name: entity
                .and_then(|entity| entity.display_name.as_ref()?.as_str().ok())
                .unwrap_or_default()
                .to_owned(),
            received: clock::local_seconds(),
            position: entity
                .map(|entity| (entity.position.x, entity.position.y, entity.position.floor)),
        }
    }

    pub(in crate::play) fn dialogue_events(&mut self, events: &[SessionEvent]) {
        for event in events {
            if let SessionEvent::NpcConversation(delta) = event {
                let target = delta.value.open.map(|(npc, _)| npc);
                let asked = self.npc_reply_expected.or(self.dialogue.target);
                let fresh_reply = self
                    .npc_reply_expected
                    .take()
                    .is_some_and(|npc| target == Some(npc));
                let continues = self.dialogue.open
                    && !self.dialogue.lines.is_empty()
                    && self.dialogue.target == target;
                if target.is_some() && !self.dialogue.open {
                    // A greeting that was said aloud: a new talk shows its window.
                    self.npc_dialog_dismissed = false;
                }
                self.dialogue.apply(delta.value.clone());
                let speaker = self.npc_speaker(target.or(asked));
                let console = &mut self.chat.console;
                if fresh_reply && !self.dialogue.lines.is_empty() {
                    console.append_npc_reply(&self.dialogue.lines, continues, &speaker);
                } else if continues && !self.dialogue.lines.is_empty() {
                    let mut history = console.npc_lines.clone();
                    // The wire can repeat lines at the start of a conversation snapshot.
                    let lines = &self.dialogue.lines;
                    let overlap = (0..=history.len().min(lines.len()))
                        .rev()
                        .find(|&n| history[history.len() - n..] == lines[..n])
                        .unwrap_or(0);
                    history.extend_from_slice(&lines[overlap..]);
                    let limit =
                        usize::from(console.presentation.limit).max(self.dialogue.lines.len());
                    history.drain(..history.len().saturating_sub(limit));
                    console.sync_npc(&history, &speaker);
                } else {
                    console.sync_npc(&self.dialogue.lines, &speaker);
                }
            }
        }
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl Outbox {
    pub fn bevy_npc_dialogue_supported(&self) {
        lock(&self.0).dialogue.selected = true;
    }
    /// The NPCs and players near the character, as the server last sent them.
    pub fn bevy_nearby(&self, entities: Vec<oteryn_session::WorldSpatialEntity>) {
        lock(&self.0).entities_wire = entities;
    }
    pub fn bevy_npc_dialogue_result(&self, result: oteryn_session::NpcIntentDisposition) {
        lock(&self.0).dialogue_result(result);
    }
}
