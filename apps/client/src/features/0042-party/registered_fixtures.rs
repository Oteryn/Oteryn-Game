use super::*;
#[cfg(bevy_shell)]
use crate::combat_input::PlayCommand;
use crate::play::mailbox::logout::ExchangeReply;
use oteryn_client_runtime::raw_feature::GatedCommandResult;

fn feature_reply(status: CommandStatus, payload: Vec<u8>) -> ExchangeReply {
    ExchangeReply::Feature(GatedCommandResult {
        command_id: 1,
        status,
        server_sequence: 1,
        payload,
    })
}

impl Outbox {
    pub(in crate::play) fn party_result(&self, response: &PartyResponse) {
        let pending = lock(&self.0).party.pending.clone();
        let Some(pending) = pending else {
            return;
        };
        let payload = if pending.kind == COMMAND_TYPE_PARTY_QUERY {
            response.view.as_ref().unwrap_or(&response.operation)
        } else {
            &response.operation
        };
        let reply = if pending.shared_setting().is_some() {
            use oteryn_session::{ChatDisposition, ChatOutcome};
            let disposition = match party::decode_party_result(payload)
                .ok()
                .map(|result| result.disposition)
            {
                Some(party::PartyDisposition::Ok) => ChatDisposition::Ok,
                Some(party::PartyDisposition::NotLeader) => ChatDisposition::NotAllowed,
                Some(party::PartyDisposition::Unavailable) => ChatDisposition::ChatUnavailable,
                _ => ChatDisposition::Rejected,
            };
            ExchangeReply::Chat(ChatOutcome {
                command_id: 1,
                status: response.status,
                disposition,
                wait_seconds: 0,
                result_server_sequence: 1,
            })
        } else {
            feature_reply(response.status, payload.clone())
        };
        let id = self.fixture_hold_party_reply(reply);
        assert!(
            id.is_some(),
            "party fixture must drive a registered attempt"
        );
        let Some(id) = id else { return };
        let (_, child) = self.publish_exchange_reply_and_next(id);
        if let Some(child) = child {
            let status = if response.view.is_some() {
                CommandStatus::Accepted
            } else {
                CommandStatus::Rejected
            };
            let reply = feature_reply(status, response.view.clone().unwrap_or_default());
            assert!(self.fixture_hold_party_reply(reply).is_some());
            self.publish_exchange_reply(child.id);
        }
    }

    #[cfg(bevy_shell)]
    pub(crate) fn bevy_party_selected(&self, selected: bool, chat: bool, name: &str) {
        self.party_initialize(selected, chat);
        lock(&self.0).party.own_character_name = name.to_owned();
    }

    #[cfg(bevy_shell)]
    pub(crate) async fn bevy_party_run<S: oteryn_session::SessionStream + Send>(
        &self,
        session: &mut oteryn_session::Session<S>,
        marker: PlayCommand,
    ) -> Result<(), oteryn_session::SessionError> {
        use oteryn_client_runtime::{party::party::CAPABILITY_PARTY_REVOKE_V1, party_skull};
        use oteryn_session::SessionError;

        {
            let mut mailbox = lock(&self.0);
            session.set_logout_gate(mailbox.logout_gate());
            mailbox.party_icon_enrichment = session.is_selected(CAPABILITY_PARTY_REVOKE_V1)
                && session.is_selected(party_skull::CAPABILITY_PARTY_SKULL_V1);
        }
        let PlayCommand::RegisteredExchange { epoch, serial } = marker else {
            return Err(SessionError::SessionUnusable);
        };
        let mut attempt = self
            .take_ordered_exchange(epoch, serial)
            .ok_or(SessionError::SessionUnusable)?;
        loop {
            let reply = crate::play::session_loop::registered_exchange(session, &attempt).await;
            self.hold_registered_reply(attempt.id, reply)?;
            let (_, child) = self.publish_exchange_reply_and_next(attempt.id);
            let Some(child) = child else {
                return Ok(());
            };
            attempt = child;
        }
    }

    #[cfg(bevy_shell)]
    pub(crate) fn bevy_party_outgoing(&self, invitees: Vec<oteryn_session::EntityRef>) {
        lock(&self.0).party.outgoing_invitations = invitees;
    }

    #[cfg(bevy_shell)]
    pub(crate) fn bevy_party_response(&self, response: &PartyResponse) {
        self.party_result(response);
    }
}
