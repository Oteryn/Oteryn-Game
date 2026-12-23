use crate::combat_input::PlayCommand;
use crate::play::{
    Outbox, Stepper,
    mailbox::{Mailbox, lock, logout::unsent::Fate},
};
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
                lock(&self.0).dialogue.result(greeting);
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
            mailbox.dialogue.result(result);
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
    pub(in crate::play) fn dialogue_events(&mut self, events: &[SessionEvent]) {
        for event in events {
            if let SessionEvent::NpcConversation(delta) = event {
                let target = delta.value.open.map(|(npc, _)| npc);
                let fresh_reply = self
                    .npc_reply_expected
                    .take()
                    .is_some_and(|npc| target == Some(npc));
                let continues = self.dialogue.open
                    && !self.dialogue.lines.is_empty()
                    && self.dialogue.target == target;
                self.dialogue.apply(delta.value.clone());
                let console = &mut self.chat.console;
                if fresh_reply && !self.dialogue.lines.is_empty() {
                    console.append_npc_reply(&self.dialogue.lines, continues);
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
                    console.sync_npc(&history);
                } else {
                    console.sync_npc(&self.dialogue.lines);
                }
            }
        }
    }
}

#[cfg(all(test, bevy_shell))]
impl Outbox {
    pub(crate) fn bevy_npc_dialogue_supported(&self) {
        lock(&self.0).dialogue.selected = true;
    }
    pub(crate) fn bevy_npc_dialogue_result(&self, result: oteryn_session::NpcIntentDisposition) {
        lock(&self.0).dialogue.result(result);
    }
}
