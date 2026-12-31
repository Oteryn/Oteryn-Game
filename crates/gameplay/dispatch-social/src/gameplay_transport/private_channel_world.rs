//! S04b private channels extend the existing World relay and durable session owners.
//! Runtime state is only negotiated bindings and last shown metadata; egress uses the shared bound.
use crate::chat::ChatText;
use crate::domain::premium::PremiumStatus;
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::private_channel::{ChannelMember, ChannelView, JoinedChannel, MemberView};
use crate::durability::{
    DurabilityError, item_transfer::CurrentCharacterItemFence, private_channel::Prepared,
};
use crate::foundation::{ChannelRuntimeV1, GameSessionId};
use crate::gameplay_transport::host::AdmittedSession;
use crate::gameplay_transport::host::{SocialHost, SocialOwner};
use oteryn_protocol_oteryn::chat::private_channel::{
    CAPABILITY_CHAT_PRIVATE_CHANNEL_V1, ChatChannelList, PrivateChannelIntent,
};
use oteryn_protocol_oteryn::chat::private_channel_extended::{
    CAPABILITY_CHAT_CHANNEL_PARTICIPANTS_V1, CAPABILITY_CHAT_JOINED_CHANNELS_V1,
};
use oteryn_protocol_oteryn::chat::{ChatDisposition, ChatIntentResult, ChatLine};

pub use oteryn_gameplay_dispatch_core::gameplay_transport::private_channel_world::ExtendedChannelList;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::private_channel_world::PrivateChannelRuntime;

#[path = "private_channel_members.rs"]
mod members;
#[path = "private_channel_send.rs"]
mod send;

fn qualified(
    admitted: &AdmittedSession,
    runtime: &ChannelRuntimeV1,
) -> Option<CurrentCharacterItemFence> {
    let fence = admitted.item_fence?;
    let actor = admitted.runtime_actor?;
    let binding = runtime.binding();
    if runtime.owner_fence().is_err()
        || !runtime
            .player_control_facts(actor, admitted.game_session_id)
            .is_ok_and(|facts| facts.control_loss.is_none())
        || fence.game_session_id != admitted.game_session_id
        || fence.connection_generation.get() != admitted.continuity.connection_generation
        || admitted.world_id != binding.world_id()
        || binding.channel_id() != Some(admitted.channel_id)
        || fence.runtime_scope != binding.runtime_scope()
        || fence.scope_ownership_generation != binding.scope_generation()
    {
        return None;
    }
    Some(fence)
}
fn result(disposition: ChatDisposition) -> ChatIntentResult {
    ChatIntentResult {
        disposition,
        wait_seconds: 0,
    }
}

impl<H: SocialHost> SocialOwner<'_, '_, '_, '_, H> {
    pub async fn private_channel_admit(&self, admitted: AdmittedSession, selected: bool) {
        let selected = selected
            && admitted
                .continuity
                .selected_capabilities
                .contains(CAPABILITY_CHAT_PRIVATE_CHANNEL_V1);
        let fence = {
            let runtime = self.runtime.lock().await;
            qualified(&admitted, &runtime)
        };
        let Some(fence) = fence else {
            return;
        };
        let Some(reservation) = self.host.chat().private_world.begin(admitted) else {
            return;
        };
        let mut joined = None;
        if matches!(
            self.root
                .private_channel_admit(self.character, self.holder, fence, selected)
                .await,
            Ok(true)
        ) && selected
            && let Ok(Some(view)) = self
                .root
                .read_private_channel_list(self.character, self.holder, fence)
                .await
        {
            let current = {
                let runtime = self.runtime.lock().await;
                qualified(&admitted, &runtime)
            };
            if current == Some(fence) {
                joined = Some(view.joined);
            }
        }
        self.host
            .chat()
            .private_world
            .finish(admitted.game_session_id, reservation, joined);
    }

    async fn private_channel_refresh_interest(
        &self,
        admitted: AdmittedSession,
        fence: CurrentCharacterItemFence,
        retry: &crate::gameplay_transport::host::AdmissionRetryBudget<'_>,
    ) {
        if let Ok(view) = retry
            .retry_command_guard(async || {
                self.root
                    .read_private_channel_list(self.character, self.holder, fence)
                    .await
            })
            .await
        {
            let joined = view.map(|view| view.joined).unwrap_or_default();
            self.host.chat().private_world.remember(&admitted, joined);
        }
    }

    pub async fn private_channel_command(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        intent: &PrivateChannelIntent,
    ) -> Option<ChatIntentResult> {
        if !admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_CHAT_PRIVATE_CHANNEL_V1)
            || !self.host.chat().private_world.matches(&admitted)
        {
            return Some(result(ChatDisposition::Rejected));
        }
        let fence = {
            let runtime = self.runtime.lock().await;
            qualified(&admitted, &runtime)
        };
        let Some(fence) = fence else {
            return Some(result(ChatDisposition::Rejected));
        };
        // Replay before any current Premium gate, mute, spam token or new relay publication.
        let retry = crate::gameplay_transport::host::AdmissionRetryBudget::for_foreground_command(
            self.root,
        )
        .ok()?;
        let prepared = match retry
            .retry_command_guard(async || {
                self.root
                    .prepare_private_channel(
                        self.character,
                        self.holder,
                        fence,
                        command_id,
                        intent.clone(),
                    )
                    .await
            })
            .await
        {
            Ok(Prepared::Replayed(reply)) => {
                if reply.disposition == ChatDisposition::Ok {
                    self.private_channel_refresh_interest(admitted, fence, &retry)
                        .await;
                }
                return Some(reply);
            }
            Ok(Prepared::Fresh(write)) => write,
            Err(_) => return None,
        };
        let refuse = async |reply| {
            retry
                .retry_command_guard(async || prepared.refuse(reply).await)
                .await
                .ok()
        };
        let sealed = if let PrivateChannelIntent::Say { text, .. } = intent {
            let Ok(text) = ChatText::parse(text) else {
                return refuse(result(ChatDisposition::Rejected)).await;
            };
            if let Some(wait_seconds) = self
                .host
                .private_channel_mute_wait(admitted.game_session_id)
                .await
            {
                return refuse(ChatIntentResult {
                    disposition: ChatDisposition::Muted,
                    wait_seconds,
                })
                .await;
            }
            if let Some(publication) = prepared.publication.as_ref() {
                match send::seal(
                    self.host.chat(),
                    admitted.game_session_id,
                    publication,
                    text,
                ) {
                    Ok(sealed) => Some(sealed),
                    Err(refusal) => return refuse(refusal).await,
                }
            } else {
                None
            }
        } else {
            None
        };
        let reply = if matches!(intent, PrivateChannelIntent::Create) {
            self.with_premium_gate(prepared.account, move |status, tx| {
                Box::pin(async move { prepared.commit(status, tx, sealed.as_ref()).await })
            })
            .await
            .ok()
            .and_then(std::result::Result::ok)
        } else {
            retry
                .retry_command_guard(async || {
                    prepared
                        .commit(PremiumStatus::NotCurrent, None, sealed.as_ref())
                        .await
                })
                .await
                .ok()
        };
        if reply.is_some_and(|reply| reply.disposition == ChatDisposition::Ok)
            && matches!(
                intent,
                PrivateChannelIntent::Create
                    | PrivateChannelIntent::Join { .. }
                    | PrivateChannelIntent::Leave { .. }
            )
        {
            self.private_channel_refresh_interest(admitted, fence, &retry)
                .await;
        }
        // Membership operations and explicit queries request a fresh list. Invitations
        // and exclusions use the next durable diff rather than forcing an unchanged list.
        if matches!(
            intent,
            PrivateChannelIntent::Create
                | PrivateChannelIntent::Join { .. }
                | PrivateChannelIntent::Leave { .. }
                | PrivateChannelIntent::List
        ) {
            self.host
                .chat()
                .private_world
                .force_list(admitted.game_session_id);
        }
        reply
    }

    /// The fence of a session whose capability-80 negotiation is ready, admitting it again on
    /// the refresh cadence while the root's sole holder was busy at snapshot admission.
    async fn private_channel_listing_fence(
        &self,
        admitted: AdmittedSession,
    ) -> Option<CurrentCharacterItemFence> {
        if !admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_CHAT_PRIVATE_CHANNEL_V1)
        {
            return None;
        }
        // Snapshot admission can find the root's sole holder busy. Retry on the existing
        // refresh cadence so that transient unavailability cannot suppress the initial list
        // for the entire connection. Admission still re-proves the complete current fence.
        if !self
            .host
            .chat()
            .private_world
            .negotiated(admitted.game_session_id)
        {
            self.private_channel_admit(admitted, true).await;
        }
        if !self
            .host
            .chat()
            .private_world
            .negotiated(admitted.game_session_id)
            || !self.host.chat().private_world.matches(&admitted)
        {
            return None;
        }
        let runtime = self.runtime.lock().await;
        qualified(&admitted, &runtime)
    }

    pub async fn private_channel_list(&self, admitted: AdmittedSession) -> Option<ChatChannelList> {
        let fence = self.private_channel_listing_fence(admitted).await?;
        let mut view = self
            .root
            .read_private_channel_list(self.character, self.holder, fence)
            .await
            .ok()??;
        view.list.public_rooms = self.host.chat().public_room_list(admitted.game_session_id);
        self.host.chat().private_world.list(&admitted, view)
    }

    /// Capabilities 494 and 495: the list with its extension, and the member notices, from one
    /// durable read of the list and the members of every channel the session is in.
    pub async fn private_channel_list_extended(
        &self,
        admitted: AdmittedSession,
    ) -> ExtendedChannelList {
        let selected = &admitted.continuity.selected_capabilities;
        let joined_selected = selected.contains(CAPABILITY_CHAT_JOINED_CHANNELS_V1);
        let participants_selected = selected.contains(CAPABILITY_CHAT_CHANNEL_PARTICIPANTS_V1);
        if !joined_selected && !participants_selected {
            return (None, Vec::new());
        }
        let Some(fence) = self.private_channel_listing_fence(admitted).await else {
            return (None, Vec::new());
        };
        let probe = self.host.chat().private_world.probe(&admitted);
        let Ok(Some(mut read)) = self
            .root
            .read_private_channel_members(self.character, self.holder, fence, probe)
            .await
        else {
            return (None, Vec::new());
        };
        read.view.list.public_rooms = self.host.chat().public_room_list(admitted.game_session_id);
        self.host
            .chat()
            .private_world
            .list_extended(&admitted, read, joined_selected, participants_selected)
            .unwrap_or_default()
    }

    pub async fn private_channel_accept(
        &self,
        admitted: AdmittedSession,
        candidate: &ChatLine,
        destination: crate::chat::egress::PrivateChannelChatDestination,
    ) -> Result<Option<ChatLine>, DurabilityError> {
        if !self.host.chat().private_world.matches(&admitted) {
            return Ok(None);
        }
        let fence = {
            let runtime = self.runtime.lock().await;
            qualified(&admitted, &runtime)
        };
        let mut taken = false;
        let accepted = if let Some(fence) = fence {
            self.root
                .with_private_channel_custody(
                    self.character,
                    self.holder,
                    fence,
                    (
                        destination.channel_id,
                        destination.epoch,
                        destination.sent_at_micros,
                    ),
                    |allowed| {
                        let line = self.host.chat().accept_private_channel_line(
                            &admitted,
                            candidate,
                            destination,
                            allowed,
                        );
                        taken = line.is_some();
                        line
                    },
                )
                .await
        } else {
            Ok(None)
        };
        match accepted {
            Ok(Some(line)) => Ok(Some(line)),
            // The pass failed after the line was taken, and nobody has seen it.
            Err(error) if taken => {
                self.host.chat().put_back_line(admitted.game_session_id);
                Err(error)
            }
            // A busy holder has not reached the custody callback. Let the next
            // cadence prove membership and the current session again.
            Err(error) if error.is_holder_unavailable() => Err(error),
            _ => {
                self.host.chat().accept_private_channel_line(
                    &admitted,
                    candidate,
                    destination,
                    false,
                );
                Ok(None)
            }
        }
    }
}

#[cfg(test)]
#[path = "private_channel_world_tests.rs"]
mod tests;
