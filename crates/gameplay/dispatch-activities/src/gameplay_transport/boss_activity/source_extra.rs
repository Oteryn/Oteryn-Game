//! The shared native owner reads the source onUseExtra prefix from a fenced
//! roster and revalidates it before applying effects.

use crate::durability::activity_handoff::ActivityRefusal;
use crate::durability::activity_handoff::boss_room::{
    BossRoomDefinition, QualifiedBossPadExtra, QualifiedBossPadPrefix, SourceBossLeverExtra,
};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use crate::gameplay_transport::host::{ActivitiesHost, ActivitiesOwner};

impl<'a, H: ActivitiesHost<'a>> ActivitiesOwner<'_, 'a, '_, '_, H> {
    /// Repeat the whole pad census after qualification. A player joining an
    /// empty pad (or overlapping an occupied pad) changes the authorized roster.
    pub fn source_pad_roster_current(
        runtime: &ChannelRuntimeV1,
        definition: &BossRoomDefinition,
        participants: &[crate::durability::activity_handoff::ActivityParticipant],
    ) -> bool {
        let Ok(census) = runtime.positioned_actor_census() else {
            return false;
        };
        let mut count = 0;
        for (_, position, session) in census {
            let Some(session) = session else { continue };
            let position = position.position();
            let cell = (position.x, position.y, position.floor);
            if !definition
                .lever_positions
                .iter()
                .any(|pad| (pad.x, pad.y, pad.floor) == cell)
            {
                continue;
            }
            if !participants.iter().any(|p| {
                let expected = p.source_position.cell;
                p.source.game_session_id == session
                    && (expected.x, expected.y, expected.floor) == cell
            }) {
                return false;
            }
            count += 1;
        }
        count == participants.len()
    }

    pub fn current_source_extra_actor(
        &self,
        runtime: &ChannelRuntimeV1,
        pad: &QualifiedBossPadExtra,
    ) -> Option<ExactActorRef> {
        let fence = pad.source();
        let position = pad.position();
        let admitted = self.activity_runtimes.connection(fence.game_session_id)?;
        let actor = admitted.runtime_actor?;
        let pin = runtime.content_pin();
        let lease = runtime
            .bound_attacker_lease(actor, fence.game_session_id)
            .ok()?;
        if lease.character_id().as_bytes() != fence.character_id.as_bytes()
            || lease.generation() != fence.character_lease_generation
            || admitted.item_fence != Some(fence)
            || admitted.continuity.connection_generation != fence.connection_generation.get()
            || runtime.binding().runtime_scope() != fence.runtime_scope
            || runtime.binding().scope_generation() != fence.scope_ownership_generation
            || position.world_id != runtime.binding().world_id()
            || position.coordinate_frame_digest != pin.frame_binding_digest()
            || position.map_revision_digest != pin.map_revision_digest()
            || position.server_artifact_digest != pin.server_artifact_digest()
            || runtime
                .player_control_facts(actor, fence.game_session_id)
                .ok()?
                .control_loss
                .is_some()
        {
            return None;
        }
        let at = runtime.read_actor_position(actor).ok()?.position();
        ((at.x, at.y, at.floor) == (position.cell.x, position.cell.y, position.cell.floor))
            .then_some(actor)
    }

    #[allow(clippy::result_unit_err)]
    pub async fn apply_source_pad_prefix(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
        destination: &ChannelRuntimeV1,
        destination_states: &mut oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
        prefix: &QualifiedBossPadPrefix,
    ) -> Result<Option<ActivityRefusal>, ()> {
        let active = self.active_generation.ok_or(())?;
        let native = active.native_gameplay().ok_or(())?;
        let room = self.effective_rooms().gate_field_step_ingress().ok_or(())?;
        let pin = runtime.content_pin();
        if native.source_digest() != pin.server_artifact_digest()
            || room.compiled().server_digest() != pin.server_artifact_digest()
            || room.frame_binding().digest() != pin.frame_binding_digest()
            || room.map_revision_digest() != pin.map_revision_digest()
        {
            return Err(());
        }
        // Refuse a stale physical/connection proof before publishing any extra.
        for pad in prefix.pads() {
            let actor = self.current_source_extra_actor(runtime, pad).ok_or(())?;
            if states.is_dead(actor)
                || states.has_pending_spell_commit(actor, pad.source().game_session_id)
            {
                return Err(());
            }
        }
        if let Some(first) = prefix.pads().first()
            && first.kind() == SourceBossLeverExtra::Hatred
        {
            let connection = self
                .activity_runtimes
                .connection(first.command().game_session_id())
                .ok_or(())?;
            destination_states
                .soul_war_callbacks
                .apply_hatred_source_prefix(
                    runtime,
                    states,
                    destination,
                    native,
                    prefix,
                    connection.continuity.connection_generation,
                )?;
            return Ok(prefix.refusal());
        }
        for pad in prefix.pads() {
            match pad.kind() {
                SourceBossLeverExtra::Hatred => return Err(()),
                SourceBossLeverExtra::Outburst => {
                    states
                        .native_callbacks
                        .apply_outburst_pad_extra(runtime, active, room, native, pad)
                        .await?
                }
            }
        }
        Ok(prefix.refusal())
    }
}
