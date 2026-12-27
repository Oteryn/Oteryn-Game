//! Physical consumers of fixed source cues; no parallel map or creature store.

use crate::content::QualifiedNativeEntryRoom;
use crate::content::QualifiedPublishedWorldContext;
use crate::durability::DurabilityError;
use crate::durability::monster_turn_facts::FactArea;
use crate::durability::raid_runner::ClaustrophobicNext;
use crate::durability::raid_runner::ClaustrophobicRaidCue;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::gameplay_transport::raid_live::RaidEffectProgress;
use crate::map::boot::BundleCollisionIndexExt;
use crate::movement::monster_map::CurrentMonsterMap;
use oteryn_gameplay_encounter_rules::raid::source_claustrophobic::Position;
use oteryn_gameplay_encounter_rules::raid::source_claustrophobic::Raid;
use oteryn_gameplay_encounter_rules::raid::source_claustrophobic::{Effect, spec};
use oteryn_gameplay_entities::carrier::{NativeRaidSpawnSpec, RaidSpawnIdentity};
use sha2::{Digest, Sha256};

pub fn physical_position(
    context: &QualifiedPublishedWorldContext,
    at: Position,
) -> Option<MovementLocalPosition> {
    context
        .source_frame()
        .physical_position([at.x, at.y, i32::from(at.floor)])
        .map(|(x, y, floor)| MovementLocalPosition { x, y, floor })
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Apply one proven cue. The map decides from its own source: the caller's
    /// transaction, or the facts in memory.
    pub async fn place_claustrophobic_cue(
        &self,
        runtime: &mut ChannelRuntimeV1,
        map: &mut CurrentMonsterMap<'_, '_>,
        room: &QualifiedNativeEntryRoom,
        cue: &ClaustrophobicRaidCue,
        context: &QualifiedPublishedWorldContext,
        bundle: &crate::map::boot::BundleMap,
    ) -> Result<(), DurabilityError> {
        let frame = context.source_frame();
        let physical = |at| physical_position(context, at);
        match cue.event.effect {
            Effect::Warning { at, .. } => {
                let at = physical(at).ok_or(DurabilityError::Unavailable)?;
                map.read(runtime, at).await;
                if !map.validate_transaction(runtime).await {
                    return Err(DurabilityError::Unavailable);
                }
                let at =
                    oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_scene::wire_position(at).ok_or(DurabilityError::Unavailable)?;
                // Crystal encounters.lua204: CONST_ME_TELEPORT.
                bundle.facts.emit_movement_effect(at, 11);
            }
            Effect::Spawn {
                phase,
                entry,
                index: creature_index,
                species,
                at,
            } => {
                let at = physical(at).ok_or(DurabilityError::Unavailable)?;
                let key = species.native_key();
                let policy = runtime
                    .companion_policy(key)
                    .map_err(|_| DurabilityError::Unavailable)?;
                let spawn = NativeRaidSpawnSpec::qualified(
                    key,
                    &policy.definition_revision,
                    runtime.content_pin().server_artifact_digest(),
                    false,
                )
                .map_err(|_| DurabilityError::Unavailable)?;
                let identity = RaidSpawnIdentity {
                    firing_id: cue.identity.firing_id,
                    wave: u16::from(phase),
                    entry,
                    index: creature_index,
                };
                let retained = runtime
                    .raid_creatures(cue.identity.firing_id)
                    .map_err(|_| DurabilityError::Unavailable)?
                    .iter()
                    .any(|r| r.identity == identity);
                let selected = if retained {
                    None
                } else {
                    let mut ordinal = 0u16;
                    let mut hash = Sha256::new();
                    hash.update(bundle.overlay.base().digest());
                    hash.update(cue.event.source_id().to_be_bytes());
                    let random = oteryn_gameplay_encounter_rules::raid::RaidRandom::new(
                        hash.finalize().into(),
                        cue.identity.firing_id,
                    );
                    // Game.createMonster(name,pos) uses default N8/forcefalse.
                    // Existing RaidRandom rejects modulo bias; each shuffle
                    // draw keeps the original source event and draw ordinal.
                    let plan = crate::movement::source_placement::SourcePlacementPlan::prepare(
                        at,
                        false,
                        false,
                        |bound| {
                            let current = ordinal;
                            ordinal = ordinal.saturating_add(1);
                            bound
                                .checked_sub(1)
                                .and_then(|max| u16::try_from(max).ok())
                                .and_then(|max| random.amount(0, current, 0, max).ok())
                                .map(u32::from)
                                .unwrap_or(bound)
                        },
                    )
                    .map_err(|_| DurabilityError::Unavailable)?;
                    for at in plan.candidates() {
                        map.read(runtime, *at).await;
                    }
                    plan.select(
                        |at| {
                            map.source_placement_cell_in_world(runtime, key, at, context)
                                .or_else(|| {
                                    use crate::content::LogicalCell;
                                    use crate::content::SpellTileLookupError;
                                    let cells = room.movement_cells();
                                    let cell = LogicalCell {
                                        x: at.x,
                                        y: at.y,
                                        z: i32::from(at.floor),
                                    };
                                    // A pinned bundle tile with unresolved static items cannot
                                    // admit the birth. Keep searching the donor's neighbours.
                                    // Missing data for an otherwise qualified tile still retries.
                                    if cells.spell_tiles().lookup(cells.scope(), cell)
                                        != Err(SpellTileLookupError::Unknown)
                                    {
                                        return None;
                                    }
                                    Some(crate::movement::source_placement::SourcePlacementCell {
                                        exists: map
                                            .source_tile_exists_in_world(runtime, at, context)?,
                                        query_add: false,
                                        protection_zone: map.protection_zone(runtime, at)?,
                                        teleport: crate::map::floor::is_teleport(cells, cell),
                                    })
                                })
                        },
                        |_, _| Some(true),
                    )
                    .map_err(|_| DurabilityError::Unavailable)?
                };
                if !map.validate_transaction(runtime).await {
                    return Err(DurabilityError::Unavailable);
                }
                let stamp = runtime
                    .issue_owner_work()
                    .map_err(|_| DurabilityError::Unavailable)?;
                runtime
                    .realize_raid_spawn(stamp, identity, &spawn, selected, |current, at| {
                        Some(
                            map.view().matches(current)
                                && map
                                    .source_placement_cell_in_world(current, key, at, context)
                                    .is_some_and(|cell| cell.query_add),
                        )
                    })
                    .map_err(|_| DurabilityError::Unavailable)?;
            }
            Effect::Advance => {}
            Effect::Reset | Effect::KickCurrentPlayers => {
                let record = spec(cue.event.raid());
                let census = runtime
                    .positioned_actor_census()
                    .map_err(|_| DurabilityError::Unavailable)?;
                let mut states = self.states.spell_states.lock().await;
                let exit = physical(record.exit).ok_or(DurabilityError::Unavailable)?;
                if cue.event.effect == Effect::KickCurrentPlayers {
                    map.read(runtime, exit).await;
                }
                if !map.validate_transaction(runtime).await {
                    return Err(DurabilityError::Unavailable);
                }
                for (actor, position, session) in census {
                    let at = position.position();
                    let Some([x, y, z]) = frame.source_position((at.x, at.y, at.floor)) else {
                        continue;
                    };
                    if !record.contains(
                        oteryn_gameplay_encounter_rules::raid::source_claustrophobic::Position {
                            x,
                            y,
                            floor: z as i16,
                        },
                    ) {
                        continue;
                    }
                    if cue.event.effect == Effect::Reset {
                        if runtime.contains_live_creature(actor) {
                            runtime
                                .remove_encounter_actor(actor)
                                .map_err(|_| DurabilityError::Unavailable)?;
                        }
                    } else if let Some(session) = session {
                        if states.has_pending_spell_commit(actor, session) {
                            return Err(DurabilityError::Unavailable);
                        }
                        let next = states
                            .get(runtime, actor, session)
                            .and_then(|p| p.stage_soul_war_torment_icon_removed());
                        map.view()
                            .relocate_source_player(runtime, actor, session, exit)
                            .map_err(|_| DurabilityError::Unavailable)?;
                        if let Some(next) = next
                            && !states.commit(runtime, actor, session, next)
                        {
                            return Err(DurabilityError::Unavailable);
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn drive_claustrophobic_raid(
        &self,
        firing: [u8; 16],
        raid: Raid,
        now_ms: i64,
        progress: &mut RaidEffectProgress,
    ) -> Result<(), ()> {
        let generation = self.runtime.lock().await.binding().scope_generation();
        // One bounded source phase is <=94 cues. A delayed turn drains all
        // already-due warnings before its source-relative Advance callback.
        for _ in 0..128 {
            let cue = match self
                .root
                .next_claustrophobic_raid_cue(
                    self.holder,
                    firing,
                    self.channel_id,
                    generation,
                    now_ms,
                )
                .await
                .map_err(|_| ())?
            {
                ClaustrophobicNext::Due(cue) => cue,
                ClaustrophobicNext::Waits(Some(due)) => {
                    // Its timers are known: no pass before the next one is due.
                    progress.wait(firing, generation, Some(due));
                    return Ok(());
                }
                ClaustrophobicNext::Waits(None) | ClaustrophobicNext::Ended => break,
            };
            if cue.event.raid() != raid {
                return Err(());
            }
            if !progress.source_applied(firing, cue.identity.ordinal) {
                self.apply_claustrophobic_cue(&cue).await?;
                progress.mark_source_applied(firing, cue.identity.ordinal);
            }
            self.root
                .acknowledge_claustrophobic_raid_cue(self.holder, &cue, now_ms)
                .await
                .map_err(|_| ())?;
        }
        if self
            .root
            .claustrophobic_raid_complete(self.holder, firing, self.channel_id, generation)
            .await
            .map_err(|_| ())?
        {
            let mut runtime = self.runtime.lock().await;
            let stamp = runtime.issue_owner_work().map_err(|_| ())?;
            runtime
                .finish_raid_run(stamp, firing, false)
                .map_err(|_| ())?;
            progress.completed_source(firing);
        }
        Ok(())
    }

    #[allow(clippy::result_unit_err)]
    pub async fn apply_claustrophobic_cue(&self, cue: &ClaustrophobicRaidCue) -> Result<(), ()> {
        let room = self.effective_rooms().gate_monster_ai().ok_or(())?;
        let active = self.active_generation.ok_or(())?;
        let native = active.native_gameplay().ok_or(())?;
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            room.movement_cells().index()
        else {
            return Err(());
        };
        let bundle = index.map();
        let record = spec(cue.event.raid());
        // The only Item facts a cue needs are those around its tile.
        let at = match cue.event.effect {
            Effect::Warning { at, .. } | Effect::Spawn { at, .. } => Some(at),
            Effect::KickCurrentPlayers => Some(record.exit),
            Effect::Advance | Effect::Reset => None,
        };
        let areas = {
            let runtime = self.runtime.lock().await;
            let context = active
                .qualify_published_world_context(room, runtime.content_pin())
                .ok_or(())?;
            match at {
                Some(at) => vec![FactArea::around(physical_position(&context, at).ok_or(())?)],
                None => Vec::new(),
            }
        };
        let facts = self.host.area_facts(room, native, &areas).await;
        if facts.is_some()
            && !self
                .root
                .prove_claustrophobic_cue(
                    self.holder,
                    cue,
                    self.world_id,
                    self.reset_epoch,
                    bundle.overlay.base().digest(),
                )
                .await
                .map_err(|_| ())?
        {
            return Err(());
        }
        let permit = self.host.optional_spell_lane_permit().await.ok_or(())?;
        let mut runtime = self.runtime.lock().await;
        if !native.qualifies_soul_war_callbacks(runtime.content_pin().server_artifact_digest()) {
            return Err(());
        }
        let context = active
            .qualify_published_world_context(room, runtime.content_pin())
            .ok_or(())?;
        if let Some(facts) = facts {
            let binding = runtime.binding();
            if binding.channel_id() != Some(cue.identity.channel)
                || binding.scope_generation() != cue.identity.generation
            {
                return Err(());
            }
            let objects = self.door.lock().await;
            let mut map = CurrentMonsterMap::from_facts(&facts, &runtime, room, &objects, native);
            // The proof came just before with no guard held; the acknowledgement
            // that follows proves the owner and this cue again.
            return self
                .place_claustrophobic_cue(&mut runtime, &mut map, room, cue, &context, bundle)
                .await
                .map_err(|_| ());
        }
        let pass = (match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => Ok(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                Err(())
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(&error);
                Err(())
            }
        })?;
        let mut work = (
            self,
            &mut *runtime,
            &permit,
            room,
            native,
            cue,
            &context,
            index,
        );
        pass.run_with_context(&mut work, move |holder, deadline, work| {
            Box::pin(async move {
                use crate::durability::spell_item_transaction::assert_spell_item_scope_in_transaction; use crate::durability::spell_item_transaction::begin_spell_owner_transaction;
                let (owner, runtime, permit, room, native, cue, context, index) = work;
                let mut tx = begin_spell_owner_transaction(holder, deadline).await?;
                let binding = runtime.binding();
                let authority = assert_spell_item_scope_in_transaction(
                    &mut tx,
                    permit,
                    owner.root,
                    owner.character,
                    owner.holder,
                    binding.runtime_scope(),
                    binding.scope_generation().get(),
                )
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
                if !crate::durability::raid_runner::claustrophobic_cue_pending_in_transaction(
                    &mut tx,
                    owner.holder,
                    cue,
                    owner.world_id,
                    owner.reset_epoch,
                    index.map().overlay.base().digest(),
                )
                .await?
                {
                    return Err(DurabilityError::Unavailable);
                }
                let objects = owner.door.lock().await;
                let mut map =
                    CurrentMonsterMap::new(&mut tx, &authority, runtime, room, &objects, native);
                owner
                    .place_claustrophobic_cue(runtime, &mut map, room, cue, context, index.map())
                    .await?;
                drop(map);
                tx.rollback()
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                Ok(())
            })
        })
        .await
        .map_err(|_| ())
    }
}
