//! Ghulosh's retained physical proposal reads Map/Item DATA outside the runtime lock.
use super::*;
use crate::durability::DurabilityError;
use crate::durability::spell_item_transaction::{
    assert_spell_item_scope_in_transaction, begin_spell_owner_transaction,
};
use crate::foundation::MovementPositionSnapshot;
use crate::movement::monster_map::PreparedMonsterMapRead;
use std::collections::BTreeSet;

struct BeamPose {
    issuer: MovementPositionSnapshot,
    target: MovementPositionSnapshot,
    facing: Facing,
}

impl BeamPose {
    fn read(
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
        let facing =
            source_facing(states, proposal.issuer, issuer.facing(), false).map_err(|_| ())?;
        Ok(Self {
            issuer,
            target,
            facing,
        })
    }

    fn current_for(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        proposal: &ProfileAbilityProposal,
    ) -> bool {
        Self::read(runtime, states, proposal).is_ok_and(|current| {
            self.issuer == current.issuer
                && self.target == current.target
                && self.facing == current.facing
        })
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn drain_detached_ghulosh_beam(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        now: u64,
    ) -> Result<(), ()> {
        #[cfg(test)]
        let pause_read;
        let (pending, cursor, proposal, source, pose, origin, tiles, map, scope, generation) = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.try_lock().map_err(|_| ())?;
            let Some(pending) = states.native_profile_pass.pending() else {
                return Ok(());
            };
            let Ok((
                cursor @ retained::Cursor::Proposal(_, retained::Consumer::Physical),
                Some(entry),
            )) = pending.current()
            else {
                return Ok(());
            };
            let proposal = entry.proposal;
            if proposal.ability.key
                != crate::content::bosses::activity_template::library::DEATH_BEAM
                || !self.source_profile_pass_can_resume(&runtime, &states, native, now)?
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
            #[cfg(test)]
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
        let mut context = (
            self, permit, room, native, pending, proposal, source, pose, tiles, map,
        );
        self.root
            .try_issue_background_semantic_pass()
            .map_err(|_| ())?
            .run_with_context(&mut context, move |holder, deadline, context| {
                Box::pin(async move {
                    let (owner, permit, room, native, pending, proposal, source, pose, tiles, map) =
                        context;
                    let mut tx = begin_spell_owner_transaction(holder, deadline).await?;
                    let authority = assert_spell_item_scope_in_transaction(
                        &mut tx,
                        permit,
                        owner.root,
                        owner.character,
                        owner.holder,
                        scope,
                        generation,
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    #[cfg(test)]
                    if map.is_some()
                        && let Some((entered, resume)) = pause_read
                    {
                        entered.notify_one();
                        resume.notified().await;
                    }
                    let read = match map {
                        Some(map) => Some(
                            map.read(&mut tx, &authority)
                                .await
                                .ok_or(DurabilityError::Unavailable)?,
                        ),
                        None => None,
                    };
                    {
                        let mut runtime = owner.runtime.lock().await;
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
                                .source_profile_pass_can_resume(&runtime, &states, native, now)
                                .map_err(|_| DurabilityError::Unavailable)?
                            || !pose.current_for(&runtime, &states, proposal)
                            || !runtime.matches_live_creature_identity(
                                proposal.issuer,
                                source.creature_key.as_bytes(),
                            )
                            || !states
                                .native_callbacks
                                .qualify_ghulosh_beam(proposal.issuer, source)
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
                            SourceShape::Spell(source),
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
                                source,
                                &mut reader,
                                now,
                                owner.imported_charms,
                                false,
                                true,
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
                    tx.rollback().await?;
                    Ok(())
                })
            })
            .await
            .map_err(|_| ())
    }
}
