//! Transient raid announcements use the existing Channel session owner and
//! selected server-message domain. A durable step is acknowledged only after
//! one atomic publication to the currently connected recipient snapshot.
#[cfg(test)]
use super::ChannelPlayerLimit;
use super::ComposedFreshAdmission;
use super::connection::{AdmittedSession, FreshAdmissionAuthority};
use crate::durability::raid_runner::{CommittedRaidAction, CommittedRaidStep, RaidStepIdentity};
#[cfg(test)]
use crate::foundation::{ChannelRuntimeV1, GameSessionId, RuntimeScopeRefV1};
use crate::map::boot::BundleCollisionIndexExt;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_encounter_rules::raid::MAX_ANNOUNCEMENTS;
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
#[cfg(test)]
use oteryn_protocol_oteryn::zones_nologout::ServerNotification;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::zones_nologout::{
    CAPABILITY_BOSS_DEFEATED_V1, CAPABILITY_ZONES_NOLOGOUT_V1, PartyLootNotice,
    ServerMessageCategory,
};

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::raid_notices::{
    MAX_LOOT_REPORTS, MAX_RECEIPTS,
};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::raid_notices::{
    ServerMessageHub, selected,
};
pub use oteryn_gameplay_dispatch_quests::gameplay_transport::raid_notices::{
    ChannelBroadcastRefusal, ChannelMessages, ChannelNotice,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn acknowledge_raid_notice(&self, identity: RaidStepIdentity) -> Result<(), ()> {
        if identity.channel != self.channel_id {
            return Err(());
        }
        self.states.server_messages.acknowledge(identity)
    }

    pub(super) fn acknowledge_raid_notice_end(&self, identity: RaidStepIdentity) -> Result<(), ()> {
        if identity.channel != self.channel_id {
            return Err(());
        }
        self.states.server_messages.acknowledge_end(identity)
    }

    pub(super) async fn broadcast_raid_notice(&self, step: &CommittedRaidStep) -> Result<(), ()> {
        let CommittedRaidAction::Announcement { text, advance } = &step.action else {
            return Err(());
        };
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            self.movement_cells().index()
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

/// One guard spans the physical transport, including scope handoffs. Dropping
/// it removes its current recipient even during control-loss grace or a
/// cancelled handoff write. A resumed connection has a different root, so an
/// older connection's drop cannot erase it.
pub(super) struct ServerMessageConnection<'a, A: FreshAdmissionAuthority> {
    authority: &'a A,
    admitted: AdmittedSession,
}

impl<'a, A: FreshAdmissionAuthority> ServerMessageConnection<'a, A> {
    pub(super) fn join(authority: &'a A, admitted: AdmittedSession) -> Option<Self> {
        authority.server_messages_joined(admitted).then_some(Self {
            authority,
            admitted,
        })
    }
}

impl<A: FreshAdmissionAuthority> Drop for ServerMessageConnection<'_, A> {
    fn drop(&mut self) {
        self.authority.server_messages_left(self.admitted);
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "raid_notices_tests.rs"]
mod tests;
