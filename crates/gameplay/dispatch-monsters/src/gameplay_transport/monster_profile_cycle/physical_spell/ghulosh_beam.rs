//! Ghulosh reads Map/Item DATA without holding the runtime or spell lane.

use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::creature_auto_attack::ProfileAbilityProposal;
use crate::durability::DurabilityError;
use crate::durability::spell_item_transaction::run_detached_spell_map_read;
use crate::durability::spell_owner_commit::SpellLaneReadFence;
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition, MovementPositionSnapshot,
};
use crate::gameplay_transport::host::{MonsterHost, MonsterOwner};
use crate::gameplay_transport::monster_profile_cycle::physical_spell::{
    apply_damage_spell, source_for,
};
use crate::movement::monster_map::PreparedMonsterMapRead;
use oteryn_gameplay_content::content::creature_attack_geometry::Facing;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::KillSink;
use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::physical_spell::{
    PreparationError, ReferenceParties, SourceShape, area_sight_origin, finish_source_reader,
    source_facing,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub struct BeamPose {
    pub issuer: MovementPositionSnapshot,
    pub target: MovementPositionSnapshot,
    pub target_session: GameSessionId,
    pub facing: Facing,
}

impl BeamPose {
    #[allow(clippy::result_unit_err)]
    pub fn read(
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        proposal: &ProfileAbilityProposal,
    ) -> Result<Self, ()> {
        let issuer = runtime
            .read_actor_position(proposal.issuer)
            .map_err(|_| ())?;
        let target = runtime
            .read_actor_position(proposal.target)
            .map_err(|_| ())?;
        let (target_session, _) = runtime
            .present_player_lease(proposal.target)
            .map_err(|_| ())?;
        let facing =
            source_facing(states, proposal.issuer, issuer.facing(), false).map_err(|_| ())?;
        Ok(Self {
            issuer,
            target,
            target_session,
            facing,
        })
    }

    pub fn current_for(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        proposal: &ProfileAbilityProposal,
    ) -> bool {
        Self::read(runtime, states, proposal).is_ok_and(|current| {
            self.issuer == current.issuer
                && self.target == current.target
                && self.target_session == current.target_session
                && self.facing == current.facing
        })
    }
}

impl<H: MonsterHost> MonsterOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn drain_detached_ghulosh_beam(
        &self,
        lane_fence: &SpellLaneReadFence,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        now: u64,
    ) -> Result<(), ()> {
        #[cfg(any(test, feature = "test-support"))]
        let pause_read;
        let (pending, cursor, proposal, source, pose, origin, tiles, map, scope, generation) = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.try_lock().map_err(|_| ())?;
            let Some(pending) = states.native_profile_pass.pending() else {
                return Ok(());
            };
            let Ok((
                cursor @ oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::retained::Cursor::Proposal(_, oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::retained::Consumer::Physical),
                Some(entry),
            )) = pending.current()
            else {
                return Ok(());
            };
            let proposal = entry.proposal;
            if proposal.ability.key
                != crate::content::bosses::activity_template::library::DEATH_BEAM
                || !self
                    .host
                    .source_profile_pass_can_resume(&runtime, &states, native, now)?
            {
                return Ok(());
            }
            let Some(mut source) = source_for(&runtime, native, &proposal) else {
                return Ok(());
            };
            if proposal.ability != source.ability
                || !states
                    .native_callbacks
                    .qualify_ghulosh_beam(proposal.issuer, &mut source)?
            {
                return Ok(());
            }
            let Ok(pose) = BeamPose::read(&runtime, &states, &proposal) else {
                // A target/pose which has already disappeared is a physical refusal.
                return pending.advance(cursor);
            };
            let from = pose.issuer.position();
            let to = pose.target.position();
            let center = source
                .cast_center(from, to, Some(pose.facing))
                .map_err(|_| ())?;
            let origin = area_sight_origin(from, center).ok_or(())?;
            let mut tiles = BTreeMap::new();
            let mut positions = BTreeSet::new();
            for (x, y, floor) in source
                .target_tiles(from, to, Some(pose.facing))
                .map_err(|_| ())?
            {
                let at = MovementLocalPosition { x, y, floor };
                let cell = crate::content::LogicalCell {
                    x,
                    y,
                    z: i32::from(floor),
                };
                let blocked = match room
                    .movement_cells()
                    .spell_tiles()
                    .lookup(room.movement_cells().scope(), cell)
                {
                    Ok(tile) => {
                        let flags = tile.flags();
                        flags.block_projectile
                            || flags.block_solid
                            || flags.protection_zone
                            || flags.floor_change
                    }
                    Err(crate::content::SpellTileLookupError::Absent) => true,
                    Err(_) => return Err(()),
                };
                tiles.insert((x, y, floor), blocked.then_some(false));
                if !blocked {
                    positions.insert((x, y, floor));
                    let steps =
                        crate::durability::native_world_read::source_sight_steps(origin, at)
                            .map_err(|_| ())?;
                    positions.extend(steps.into_iter().filter_map(|(step, exempt)| {
                        (!exempt).then_some((step.x, step.y, step.floor))
                    }));
                }
            }
            let positions: Vec<_> = positions
                .into_iter()
                .map(|(x, y, floor)| MovementLocalPosition { x, y, floor })
                .collect();
            let map = if positions.is_empty() {
                None
            } else {
                let objects = self.door.try_lock().map_err(|_| ())?;
                Some(
                    PreparedMonsterMapRead::prepare(&runtime, room, &objects, &positions)
                        .ok_or(())?,
                )
            };
            #[cfg(any(test, feature = "test-support"))]
            {
                pause_read = states.native_profile_pass.ghulosh_map_read_pause.clone();
            }
            let binding = runtime.binding();
            (
                pending,
                cursor,
                proposal,
                source,
                pose,
                origin,
                tiles,
                map,
                binding.runtime_scope(),
                binding.scope_generation().get(),
            )
        };
        let source_fingerprint = source.fingerprint;
        let mut context = (
            self, lane_fence, room, native, pending, proposal, pose, tiles, map,
        );
        run_detached_spell_map_read(
            self.root,
            self.character,
            self.holder,
            scope,
            generation,
            &mut context,
            move |observation, context| {
                Box::pin(async move {
                    let (owner, lane_fence, room, native, pending, proposal, pose, tiles, map) =
                        context;
                    #[cfg(any(test, feature = "test-support"))]
                    if map.is_some()
                        && let Some((entered, resume)) = pause_read
                    {
                        entered.notify_one();
                        resume.notified().await;
                    }
                    let read = match map {
                        Some(map) => Some(
                            map.observe(observation)
                                .await
                                .ok_or(DurabilityError::Unavailable)?,
                        ),
                        None => None,
                    };
                    {
                        let permit = owner
                            .spell_lane
                            .try_resume_read(lane_fence)
                            .ok_or(DurabilityError::Unavailable)?;
                        permit.check_scope(scope)?;
                        let mut runtime = owner
                            .runtime
                            .try_lock()
                            .map_err(|_| DurabilityError::Unavailable)?;
                        let mut states = owner
                            .states
                            .spell_states
                            .try_lock()
                            .map_err(|_| DurabilityError::Unavailable)?;
                        let binding = runtime.binding();
                        if binding.runtime_scope() != scope
                            || binding.scope_generation().get() != generation
                            || !pending.batch().current_for(&runtime)
                            || !states
                                .native_profile_pass
                                .pending()
                                .is_some_and(|current| Arc::ptr_eq(&current, pending))
                            || pending
                                .current()
                                .map_err(|_| DurabilityError::Unavailable)?
                                .0
                                != cursor
                            || !owner
                                .host.source_profile_pass_can_resume(&runtime, &states, native, now)
                                .map_err(|_| DurabilityError::Unavailable)?
                            || !pose.current_for(&runtime, &states, proposal)
                        {
                            return Err(DurabilityError::Unavailable);
                        }
                        let Some(mut source) = source_for(&runtime, native, proposal) else {
                            return Err(DurabilityError::Unavailable);
                        };
                        if source.ability != proposal.ability
                            || source.fingerprint != source_fingerprint
                            || !states
                                .native_callbacks
                                .qualify_ghulosh_beam(proposal.issuer, &mut source)
                                .map_err(|_| DurabilityError::Unavailable)?
                        {
                            return Err(DurabilityError::Unavailable);
                        }
                        if let Some(read) = read {
                            let objects = owner
                                .door
                                .try_lock()
                                .map_err(|_| DurabilityError::Unavailable)?;
                            let view = read
                                .into_current_view(&runtime, room, &objects, native)
                                .ok_or(DurabilityError::Unavailable)?;
                            for (&(x, y, floor), allowed) in tiles.iter_mut() {
                                if allowed.is_none() {
                                    let at = MovementLocalPosition { x, y, floor };
                                    *allowed = Some(view.admits(at) && view.sight(origin, at));
                                }
                            }
                        }
                        let mut attack = owner
                            .states
                            .attack
                            .try_lock()
                            .map_err(|_| DurabilityError::Unavailable)?;
                        attack
                            .kills()
                            .bind_kill_notices(&owner.states.server_messages);
                        let stamp = runtime
                            .issue_owner_work()
                            .map_err(|_| DurabilityError::Unavailable)?;
                        let census = runtime
                            .positioned_melee_census()
                            .map_err(|_| DurabilityError::Unavailable)?;
                        match finish_source_reader(
                            &runtime,
                            &states,
                            &mut attack,
                            room,
                            native,
                            SourceShape::Spell(&source),
                            proposal,
                            &ReferenceParties::new(),
                            now,
                            stamp,
                            false,
                            None,
                            pose.issuer.position(),
                            pose.facing,
                            census,
                            std::mem::take(tiles),
                        ) {
                            Ok(mut reader) => apply_damage_spell(
                                &mut runtime,
                                &mut states,
                                &mut attack,
                                room,
                                native,
                                proposal,
                                &source,
                                &mut reader,
                                now,
                                owner.imported_charms,
                                false,
                                Some(&|runtime: &mut ChannelRuntimeV1,
                                       states: &ChannelSpellStates,
                                       attack: &ChannelAttackStates,
                                       actor: ExactActorRef,
                                       lethal: crate::combat::CapturedRewardPrincipal| {
                                    let activity = attack.shared_experience_cells();
                                    owner.host.record_creature_kill(
                                        runtime,
                                        KillSink {
                                            prey: Some(states),
                                            queue: attack.kills(),
                                            rewards: native.reward_table(),
                                            activity: &activity,
                                            charms: Some(owner.imported_charms),
                                        },
                                        actor,
                                        lethal,
                                        now / 1_000,
                                        Some(oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now)),
                                    );
                                }),
                                None,
                            )
                            .map_err(|_| DurabilityError::Unavailable)?,
                            Err(PreparationError::Refused) => {}
                            Err(PreparationError::Unavailable) => {
                                return Err(DurabilityError::Unavailable);
                            }
                        }
                        pending
                            .advance(cursor)
                            .map_err(|_| DurabilityError::Unavailable)?;
                    }
                    Ok(())
                })
            },
        )
        .await
        .map_err(|_| ())
    }
}
