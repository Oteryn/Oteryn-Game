//! The starts of fights that no team lever opens: a step, an item on an object or the death
//! of a creature before the boss room (Crystal bigfoot_burden and dangerous_depth).

use crate::foundation::{
    CarrierError, ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition,
};
use crate::gameplay_transport::encounter_phases::bind;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::open_rooms::Hurt;
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::{Fight, opposed_forces};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::boss_room::{BossBegin, BossRoom, interned};
use oteryn_gameplay_quests::quest::world_callbacks::{
    Callback, Encounter, EncounterPhase, Position,
};

/// Look at the wounds since the last tick. The tile of the first creature whose chance hits.
pub fn wounded(
    runtime: &ChannelRuntimeV1,
    encounter: &Encounter,
    (creatures, odds): (&[String], u32),
    known: &mut Vec<Hurt>,
    now_us: u64,
) -> Option<(ExactActorRef, MovementLocalPosition)> {
    known.retain(|hurt| runtime.companion_snapshot(hurt.actor).is_ok());
    let mut hit = None;
    for area in encounter.areas() {
        let (centre, reach) =
            oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::boss_room::centre(
                area,
            );
        let Ok(near) = runtime.positioned_actors_near(centre, reach) else {
            continue;
        };
        for (actor, place, session) in near.iter() {
            let at = place.position();
            if session.is_some() || !oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::boss_room::between(at, area[0], area[1]) {
                continue;
            }
            let Ok(snapshot) = runtime.companion_snapshot(*actor) else {
                continue;
            };
            if !creatures.contains(&snapshot.state.policy.definition_key) {
                continue;
            }
            let Some(hurt) = known.iter_mut().find(|hurt| hurt.actor == *actor) else {
                known.push(Hurt {
                    actor: *actor,
                    health: snapshot.health,
                    spent: false,
                });
                continue;
            };
            let lost = u64::try_from(hurt.health - snapshot.health).unwrap_or(0);
            hurt.health = snapshot.health;
            let roll = oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::grave_danger::mix(now_us ^ actor.actor_local_generation()) % u64::from(odds);
            if hit.is_none() && !hurt.spent && roll < lost {
                hit = Some((*actor, at));
            }
        }
    }
    hit
}

/// The start of one open fight.
pub struct OpenStart<'a> {
    pub callback: &'a Callback,
    pub starter: Option<(ExactActorRef, GameSessionId)>,
    pub death: Option<(&'static str, MovementLocalPosition)>,
    /// The tile of the hurt creature that began it.
    pub at: Option<MovementLocalPosition>,
    pub now_us: u64,
}

/// The room of a row whose fight anybody may join.
pub fn open_room(callback: &Callback) -> Option<(&Encounter, &BossRoom)> {
    let encounter = callback.effects.encounter.as_ref()?;
    match &encounter.phase {
        Some(EncounterPhase::BossRoom(room)) if room.open => Some((encounter, room)),
        _ => None,
    }
}

/// The phase key of a fight that starts without its object: the tile of the row, apart from
/// every placement of the map.
pub fn place_key(at: Position) -> u64 {
    1 << 63 | u64::from(at.x) << 32 | u64::from(at.y) << 16 | u64::from(at.floor.unsigned_abs())
}

/// Bind an open room and hand it to the shared tick. A running fight refuses.
pub fn start_open(
    runtime: &mut ChannelRuntimeV1,
    states: &ChannelSpellStates,
    cells: &crate::content::NativeEntryMovementCells,
    start: &OpenStart<'_>,
) -> Result<(), CarrierError> {
    let (Some((encounter, _)), Some(at)) =
        (open_room(start.callback), start.callback.selector.position)
    else {
        return Err(CarrierError::PlanConflict);
    };
    let key = place_key(at);
    let mut active =
        states
            .encounter_phases
            .reserve(runtime, states, key, encounter, start.now_us)?;
    let mut phase = bind(
        runtime,
        encounter,
        &start.callback.key,
        key,
        &[],
        start.starter.as_slice(),
        Vec::new(),
        None,
        cells.clone(),
        start.now_us,
    )?;
    if let (Fight::BossRoom(fight), Some((creature, at))) = (&mut phase.fight, start.death) {
        fight.begin_with_death(creature, at);
    }
    if let (Fight::BossRoom(fight), Some(at)) = (&mut phase.fight, start.at) {
        fight.begin_at(at);
    }
    active.push(phase);
    Ok(())
}

/// Whether a living player stands on this tile while it holds the object.
pub fn stepped(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    (encounter, cells): (&Encounter, &crate::content::NativeEntryMovementCells),
    (at, item): (Position, u16),
) -> bool {
    let tile = opposed_forces::local(at);
    runtime.positioned_actors_near(tile, 1).is_ok_and(|near| {
        near.iter().any(|(actor, place, session)| {
            session.is_some() && place.position() == tile && !states.is_dead(*actor)
        })
    }) && oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::stage::drive(
        states,
        encounter,
        cells,
        |stage| Ok((stage.mirror)(at, [item; 4]).is_some()),
    )
    .unwrap_or(false)
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Start the open fights whose step, wound or death happened since the last tick. The look
    /// costs one pass over the rows, and one small area for each row that waits for a step or a
    /// wound.
    pub fn wake_open_rooms(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        cells: &crate::content::NativeEntryMovementCells,
        now_us: u64,
    ) {
        let registry = &states.encounter_phases;
        let rows = self.host.callback_content();
        registry.omens.watched.get_or_init(|| {
            rows.iter()
                .filter_map(open_room)
                .filter_map(|(_, room)| match &room.begins {
                    BossBegin::Death { creature, .. } => Some(interned(creature)),
                    _ => None,
                })
                .collect()
        });
        let seen = registry
            .omens
            .seen
            .lock()
            .map(|mut seen| std::mem::take(&mut *seen))
            .unwrap_or_default();
        for callback in rows {
            let (Some((encounter, room)), Some(at)) =
                (open_room(callback), callback.selector.position)
            else {
                continue;
            };
            // Wounds are read during the fight too, so old ones never count after it.
            let wound = match &room.begins {
                BossBegin::Harm { creatures, odds } => {
                    let Ok(mut hurt) = registry.omens.hurt.lock() else {
                        continue;
                    };
                    let known = hurt.entry(place_key(at)).or_default();
                    match wounded(runtime, encounter, (creatures, *odds), known, now_us) {
                        Some(wound) => Some(wound),
                        None => continue,
                    }
                }
                _ => None,
            };
            if matches!(room.begins, BossBegin::Use | BossBegin::Tool)
                || registry.runs(place_key(at))
            {
                continue;
            }
            let death = match &room.begins {
                BossBegin::Step { at, item } => {
                    if !stepped(runtime, states, (encounter, cells), (*at, *item)) {
                        continue;
                    }
                    None
                }
                BossBegin::Death { creature, min, max } => {
                    let omen = seen
                        .iter()
                        .find(|(name, at)| name == creature && oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::boss_room::between(*at, *min, *max));
                    let Some(omen) = omen else { continue };
                    Some(*omen)
                }
                BossBegin::Harm { .. } => None,
                BossBegin::Use | BossBegin::Tool => continue,
            };
            let start = OpenStart {
                callback,
                starter: None,
                death,
                at: wound.map(|(_, at)| at),
                now_us,
            };
            if let Err(error) = self.start_open_fight(runtime, states, cells, &start) {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                    "open_encounter_refused source={} reason={error:?}",
                    callback.key
                ));
            } else if let Some((actor, _)) = wound
                && let Ok(mut hurt) = registry.omens.hurt.lock()
                && let Some(known) = hurt.get_mut(&place_key(at))
                && let Some(entry) = known.iter_mut().find(|entry| entry.actor == actor)
            {
                entry.spent = true;
            }
        }
    }

    /// [`start_open`] with the creature profiles of the running content.
    pub fn start_open_fight(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        cells: &crate::content::NativeEntryMovementCells,
        start: &OpenStart<'_>,
    ) -> Result<(), CarrierError> {
        self.active_generation
            .and_then(|active| active.native_gameplay())
            .and_then(|native| native.install_companion_policies(runtime).ok())
            .ok_or(CarrierError::ContentPinWorldMismatch)?;
        start_open(runtime, states, cells, start)
    }
}
