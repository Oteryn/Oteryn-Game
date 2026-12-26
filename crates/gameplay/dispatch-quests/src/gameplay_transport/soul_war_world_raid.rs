//! Physical consumers of fixed source cues; no parallel map or creature store.

use crate::content::QualifiedNativeEntryRoom;
use crate::content::QualifiedPublishedWorldContext;
use crate::durability::DurabilityError;
use crate::durability::raid_runner::ClaustrophobicRaidCue;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleCollisionIndexExt;
use crate::movement::monster_map::CurrentMonsterMap;
use oteryn_gameplay_encounter_rules::raid::source_claustrophobic::Position;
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
