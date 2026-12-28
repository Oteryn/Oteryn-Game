//! S04a presence: World hints are advisory; only current fenced SQL truth is disclosed.
use crate::chat::{ChatText, relay::RelayDestination};
use crate::domain::character_name::CharacterName;
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::vip_presence::VipPresenceRow;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::host::AdmittedSession;
use crate::gameplay_transport::host::{SocialHost, SocialOwner};
use oteryn_protocol_oteryn::CharacterId;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::vip_presence::PresenceBatch;
use oteryn_protocol_oteryn::vip_presence::{self as wire, Status};
use std::time::Duration;
use tokio::time::Instant;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::vip_presence::CONFIRM;
use oteryn_gameplay_dispatch_core::gameplay_transport::vip_presence::Refresh;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::vip_presence::VipPresenceRuntime;

// Leave time for several 250 ms refresh ticks and the authoritative SQL read.
const RENEWAL_LEAD: Duration = Duration::from_secs(1);

impl<H: SocialHost> SocialOwner<'_, '_, '_, '_, H> {
    /// Called after committed login/terminal logout, including sessions without CHAT.
    /// The caller supplies the CharacterId from the admission or canonical terminal row.
    /// A login carries the committed session for the watcher’s authoritative recheck.
    pub async fn vip_presence_publish_target(
        &self,
        target: CharacterId,
        online_session: Option<GameSessionId>,
    ) {
        let Some(relay) = self.host.chat().relay() else {
            return;
        };
        let evidence = online_session
            .map(|session| crate::gameplay_transport::host::canonical_uuid(session.as_bytes()));
        let (Ok(name), Ok(text)) = (
            CharacterName::parse("Game"),
            ChatText::parse(evidence.as_deref().unwrap_or("presence")),
        ) else {
            return;
        };
        // No durable gameplay result depends on a best-effort relay send; the existing relay
        // bound and replay window apply and the indexed correction read recovers lost hints.
        let _ = relay
            .send(
                RelayDestination::Presence {
                    target,
                    online: online_session.is_some(),
                },
                name,
                text,
            )
            .await;
    }

    pub async fn refresh_vip_presence(&self, admitted: AdmittedSession) -> Option<Vec<u8>> {
        let selected = admitted.continuity.selected_capabilities;
        if !selected.contains(wire::CAPABILITY_VIP_PRESENCE_V1)
            || !selected.contains(oteryn_protocol_oteryn::vip::CAPABILITY_VIP_V1)
            || !selected.contains(oteryn_protocol_oteryn::chat::CAPABILITY_CHAT_V1)
        {
            return None;
        }
        let (Some(actor), Some(fence)) = (admitted.runtime_actor, admitted.item_fence) else {
            return None;
        };
        if fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
            || fence.runtime_scope
                != crate::foundation::RuntimeScopeRefV1::channel(
                    admitted.world_id,
                    admitted.channel_id,
                )
            || self
                .runtime
                .lock()
                .await
                .player_control_facts(actor, admitted.game_session_id)
                .is_err()
        {
            return None;
        }
        let ready = self.host.chat().relay().is_some_and(
            oteryn_gameplay_dispatch_core::gameplay_transport::chat_relay::ChatRelay::is_ready,
        );
        let social =
            selected.contains(oteryn_protocol_oteryn::channel_switch::CAPABILITY_SOCIAL_CHANNEL_V1);
        let refresh = self.host.chat().vip.begin(
            admitted.game_session_id,
            admitted.continuity.connection_generation,
            ready,
            Instant::now() + RENEWAL_LEAD,
        )?;
        let (batch, channel_moves) = match refresh {
            Refresh::Send(batch) => (batch, Vec::new()),
            Refresh::Read(plan) => {
                let rows = self
                    .root
                    .read_current_vip_presence(self.character, self.holder, fence)
                    .await
                    .ok();
                // A listener lost during the database read grants no ONLINE confirmation.
                let rows = self
                    .host
                    .chat()
                    .relay()
                    .is_some_and(oteryn_gameplay_dispatch_core::gameplay_transport::chat_relay::ChatRelay::is_ready)
                    .then_some(rows)
                    .flatten();
                // chsw: the target's Channel is negotiated by capability 513.
                let rows = rows.map(|mut rows| {
                    if !social {
                        rows.iter_mut().for_each(|row| row.channel = None);
                    }
                    rows
                });
                self.host.chat().vip.complete(
                    admitted.game_session_id,
                    plan,
                    rows,
                    Instant::now(),
                )?
            }
        };
        // Social Channel clients render the announcement bit as their own notice.
        for entry in batch
            .entries
            .iter()
            .filter(|entry| !social && entry.announce && !channel_moves.contains(&entry.entry))
        {
            let verb = if entry.status == Status::Online {
                "in"
            } else {
                "out"
            };
            self.host.chat().push_party_spell_feedback(
                admitted.game_session_id,
                &format!("{} has logged {verb}.", entry.name),
            );
        }
        wire::encode(&batch).ok()
    }
}

#[cfg(test)]
#[path = "vip_presence_tests.rs"]
mod tests;
