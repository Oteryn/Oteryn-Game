//! Transient raid announcements use the existing Channel session owner and
//! selected server-message domain. A durable step is acknowledged only after
//! one atomic publication to the currently connected recipient snapshot.

use crate::durability::raid_runner::{CommittedRaidAction, CommittedRaidStep, RaidStepIdentity};
use crate::foundation::{
    ChannelRuntimeV1, GameSessionId, RuntimeScopeRefV1, ScopeOwnershipGeneration,
};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleCollisionIndexExt;
#[cfg(any(test, feature = "test-support"))]
use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::SelectedCapabilities;
use oteryn_gameplay_dispatch_core::gameplay_transport::player_limit::ChannelPlayerLimit;
use oteryn_gameplay_dispatch_core::gameplay_transport::raid_notices::ServerMessageHub;
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
#[cfg(any(test, feature = "test-support"))]
use oteryn_protocol_oteryn::zones_nologout::ServerNotification;
use std::sync::Arc;

/// Local outcomes at the Channel notification boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelBroadcastRefusal {
    Busy,
    StaleScope,
    PublicationRefused,
}

/// One operator publication for the live recipients of a Channel. Its ID is
/// stable for every delivery of the operation that owns it.
#[derive(Clone, Copy)]
pub struct ChannelNotice<'a> {
    pub scope: RuntimeScopeRefV1,
    pub generation: ScopeOwnershipGeneration,
    pub publication_id: [u8; 16],
    /// The exact session and connection generation, or every live recipient.
    pub target: Option<(GameSessionId, u64)>,
    pub text: &'a str,
}

/// The notification owner of one Channel, for effects that hold their own
/// durable fences and receipt.
#[derive(Clone, Default)]
pub struct ChannelMessages(pub Arc<ServerMessageHub>);

impl ChannelMessages {
    pub fn hub(&self) -> Arc<ServerMessageHub> {
        Arc::clone(&self.0)
    }

    /// The hub of the served Channel, sized for its players.
    pub fn hub_for_players(&self, players: ChannelPlayerLimit) -> Arc<ServerMessageHub> {
        self.0.limit_players(players);
        self.hub()
    }

    // Both ADM wrappers share this publication namespace. In-game staff
    // operation IDs retain their existing namespace and receipt lifecycle.
    pub fn key(publication_id: [u8; 16]) -> String {
        format!(
            "node-broadcast:{:032x}",
            u128::from_be_bytes(publication_id)
        )
    }

    /// Count the connections that this publication reaches. A publication that
    /// this owner retains answers with the count it reached.
    pub fn recipients(&self, notice: &ChannelNotice<'_>) -> Result<u32, ChannelBroadcastRefusal> {
        let state = self
            .0
            .state
            .lock()
            .map_err(|_| ChannelBroadcastRefusal::PublicationRefused)?;
        if let Some(published) = state.staff_published.get(&Self::key(notice.publication_id)) {
            return Ok(published.recipients);
        }
        let recipients = match notice.target {
            Some((session, generation)) => usize::from(
                state
                    .recipients
                    .get(&session)
                    .is_some_and(|current| current.connection_generation == generation),
            ),
            None => state.recipients.len(),
        };
        u32::try_from(recipients).map_err(|_| ChannelBroadcastRefusal::PublicationRefused)
    }

    /// Enqueue to this live Channel while the caller holds its durable effect
    /// fence. Never wait for the runtime under the caller's transaction. A
    /// recipient set other than `recipients` publishes nothing.
    pub fn publish(
        &self,
        runtime: &tokio::sync::Mutex<ChannelRuntimeV1>,
        notice: &ChannelNotice<'_>,
        recipients: u32,
    ) -> Result<(), ChannelBroadcastRefusal> {
        let runtime = runtime
            .try_lock()
            .map_err(|_| ChannelBroadcastRefusal::Busy)?;
        let binding = runtime.binding();
        if notice.scope.channel_id().is_none()
            || binding.runtime_scope() != notice.scope
            || binding.scope_generation() != notice.generation
            || runtime.owner_fence().is_err()
        {
            return Err(ChannelBroadcastRefusal::StaleScope);
        }
        self.0
            .staff_publish_to(
                &Self::key(notice.publication_id),
                notice.target.map(|(session, _)| session),
                notice.text,
                Some((notice.target.map(|(_, generation)| generation), recipients)),
            )
            .map_err(|()| ChannelBroadcastRefusal::PublicationRefused)
    }

    /// Release a publication whose durable receipt is committed. The receipt
    /// suppresses every later delivery of the operation.
    pub fn forget(&self, publication_id: [u8; 16]) {
        self.0.staff_forget(&Self::key(publication_id));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn join_for_test(&self, session: GameSessionId, generation: u64) -> bool {
        self.0
            .join_selected(session, generation, &SelectedCapabilities::NONE)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn take_for_test(
        &self,
        session: GameSessionId,
        generation: u64,
    ) -> Option<ServerNotification> {
        self.0.take_notification(session, generation)
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub fn acknowledge_raid_notice(&self, identity: RaidStepIdentity) -> Result<(), ()> {
        if identity.channel != self.channel_id {
            return Err(());
        }
        self.states.server_messages.acknowledge(identity)
    }

    #[allow(clippy::result_unit_err)]
    pub fn acknowledge_raid_notice_end(&self, identity: RaidStepIdentity) -> Result<(), ()> {
        if identity.channel != self.channel_id {
            return Err(());
        }
        self.states.server_messages.acknowledge_end(identity)
    }

    #[allow(clippy::result_unit_err)]
    pub async fn broadcast_raid_notice(&self, step: &CommittedRaidStep) -> Result<(), ()> {
        let CommittedRaidAction::Announcement { text, advance } = &step.action else {
            return Err(());
        };
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            self.host.movement_cells().index()
        else {
            return Err(());
        };
        let message = if *advance {
            ServerMessage::Advance(text.clone())
        } else {
            ServerMessage::Warning(text.clone())
        };
        // The effect is proven with no guard held. Its publication is idempotent
        // by step, and the acknowledgement that follows proves the owner again.
        let pending = self
            .root
            .prove_raid_effect(
                self.holder,
                step,
                self.world_id,
                self.reset_epoch,
                index.map().overlay.base().digest(),
            )
            .await
            .map_err(|_| ())?
            .is_some();
        let runtime = self.runtime.lock().await;
        runtime.owner_fence().map_err(|_| ())?;
        let binding = runtime.binding();
        if binding.world_id() != self.world_id
            || binding.channel_id() != Some(self.channel_id)
            || step.identity.channel != self.channel_id
            || binding.scope_generation() != step.identity.generation
        {
            return Err(());
        }
        if pending {
            self.states
                .server_messages
                .publish(step.identity, message)
                .map_err(|_| ())?;
        }
        Ok(())
    }
}
