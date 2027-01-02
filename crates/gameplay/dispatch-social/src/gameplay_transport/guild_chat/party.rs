//! Party uses the existing World relay and the Party owner's durable membership.
use super::*;
use crate::chat::{ChatText, relay::RelayDestination};
use crate::gameplay_transport::host::{SocialHost, SocialOwner};
use oteryn_protocol_oteryn::{chat::ChatLine, chat::party_room::CAPABILITY_CHAT_PARTY_ROOM_V1};

impl<H: SocialHost> SocialOwner<'_, '_, '_, '_, H> {
    pub async fn party_chat_send(
        &self,
        admitted: AdmittedSession,
        text: String,
    ) -> ChatIntentResult {
        if !self.host.chat().party.matches(&admitted)
            || !admitted
                .continuity
                .selected_capabilities
                .contains(CAPABILITY_CHAT_PARTY_ROOM_V1)
        {
            return result(ChatDisposition::Rejected);
        }
        if let Some(wait_seconds) = self.host.staff_mute_wait(admitted.game_session_id).await {
            return ChatIntentResult {
                disposition: ChatDisposition::Muted,
                wait_seconds,
            };
        }
        if let Some(refused) = self.host.chat().pre_gate_relay(
            admitted.game_session_id,
            None,
            &text,
            self.host.owner_now(),
        ) {
            if refused.disposition == ChatDisposition::Muted {
                self.host.persist_chat_mute(admitted.game_session_id).await;
            }
            return refused;
        }
        let Ok(text) = ChatText::parse(&text) else {
            return result(ChatDisposition::Rejected);
        };
        let Some(relay) = self.host.chat().relay() else {
            return result(ChatDisposition::ChatUnavailable);
        };
        let accepted = retry_custody(self.root, "party_chat_send", || async {
            let runtime = self.runtime.lock().await;
            let Some(fence) = qualified_chat_fence(&admitted, &runtime) else {
                return Ok(Err(ChatDisposition::Rejected));
            };
            custody_answer(
                self.root
                    .with_party_chat_custody(
                        self.character,
                        self.holder,
                        fence,
                        None,
                        |party, name| party.map(|party_id| (party_id, name)),
                    )
                    .await,
            )
        })
        .await;
        let (party_id, name) = match accepted {
            Ok(data) => data,
            Err(refused) => return result(refused),
        };
        match relay
            .send(RelayDestination::Party { party_id }, name, text)
            .await
        {
            Ok(()) => result(ChatDisposition::Ok),
            Err(disposition) => result(disposition),
        }
    }

    pub(super) async fn party_chat_accept(
        &self,
        admitted: AdmittedSession,
        candidate: &ChatLine,
        destination: crate::chat::egress::PartyChatDestination,
    ) -> Result<Option<ChatLine>, LineKept> {
        let mut taken = false;
        let accepted = if self.host.chat().party.matches(&admitted)
            && admitted
                .continuity
                .selected_capabilities
                .contains(CAPABILITY_CHAT_PARTY_ROOM_V1)
        {
            let runtime = self.runtime.lock().await;
            if let Some(fence) = qualified_chat_fence(&admitted, &runtime) {
                match self
                    .root
                    .with_party_chat_custody(
                        self.character,
                        self.holder,
                        fence,
                        Some(destination.sent_at_micros),
                        |party, _| {
                            let line = self.host.chat().accept_party_line(
                                &admitted,
                                candidate,
                                destination,
                                party == Some(destination.party_id),
                            );
                            taken = line.is_some();
                            line
                        },
                    )
                    .await
                {
                    Ok(accepted) => accepted,
                    // The pass failed after the line was taken, and nobody has seen it.
                    Err(_) if taken => {
                        self.host.chat().put_back_line(admitted.game_session_id);
                        return Err(LineKept);
                    }
                    Err(error) if custody_is_transient(&error) => return Err(LineKept),
                    Err(_) => None,
                }
            } else {
                None
            }
        } else {
            None
        };
        if accepted.is_none() {
            self.host
                .chat()
                .accept_party_line(&admitted, candidate, destination, false);
        }
        Ok(accepted)
    }
}
