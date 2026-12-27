//! The starts of fights that no team lever opens: a step, an item on an object or the death
//! of a creature before the boss room (Crystal bigfoot_burden and dangerous_depth).
use super::*;
use crate::gameplay_transport::ComposedFreshAdmission;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt as _;
use oteryn_gameplay_quests::quest::world_callbacks::{
    Callback, Position,
    boss_room::{BossBegin, BossRoom, interned},
};
use std::{collections::BTreeMap, sync::OnceLock};

/// Deaths kept between two ticks; the first one of a place is enough to start its fight.
const MAX_OMENS: usize = 64;

/// The deaths that a row waits for.
#[derive(Default, Debug)]
pub(super) struct Omens {
    watched: OnceLock<Vec<&'static str>>,
    seen: Mutex<Vec<(&'static str, MovementLocalPosition)>>,
    hurt: Mutex<BTreeMap<u64, Vec<Hurt>>>,
}

/// A creature whose wounds may begin a fight.
#[derive(Debug)]
struct Hurt {
    actor: ExactActorRef,
    health: i64,
    /// It began the fight once and never will again.
    spent: bool,
}

/// Look at the wounds since the last tick. The tile of the first creature whose chance hits.
fn wounded(
    runtime: &ChannelRuntimeV1,
    encounter: &Encounter,
    (creatures, odds): (&[String], u32),
    known: &mut Vec<Hurt>,
    now_us: u64,
) -> Option<(ExactActorRef, MovementLocalPosition)> {
    known.retain(|hurt| runtime.companion_snapshot(hurt.actor).is_ok());
    let mut hit = None;
    for area in encounter.areas() {
        let (centre, reach) = boss_room::centre(area);
        let Ok(near) = runtime.positioned_actors_near(centre, reach) else {
            continue;
        };
        for (actor, place, session) in near.iter() {
            let at = place.position();
            if session.is_some() || !boss_room::between(at, area[0], area[1]) {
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
            let roll = grave_danger::mix(now_us ^ actor.actor_local_generation()) % u64::from(odds);
            if hit.is_none() && !hurt.spent && roll < lost {
                hit = Some((*actor, at));
            }
        }
    }
    hit
}

/// The start of one open fight.
pub(in crate::gameplay_transport) struct OpenStart<'a> {
    pub(in crate::gameplay_transport) callback: &'a Callback,
    pub(in crate::gameplay_transport) starter: Option<(ExactActorRef, GameSessionId)>,
    pub(in crate::gameplay_transport) death: Option<(&'static str, MovementLocalPosition)>,
    /// The tile of the hurt creature that began it.
    pub(in crate::gameplay_transport) at: Option<MovementLocalPosition>,
    pub(in crate::gameplay_transport) now_us: u64,
}

/// The room of a row whose fight anybody may join.
pub(in crate::gameplay_transport) fn open_room(
    callback: &Callback,
) -> Option<(&Encounter, &BossRoom)> {
    let encounter = callback.effects.encounter.as_ref()?;
    match &encounter.phase {
        Some(EncounterPhase::BossRoom(room)) if room.open => Some((encounter, room)),
        _ => None,
    }
}

/// The phase key of a fight that starts without its object: the tile of the row, apart from
/// every placement of the map.
fn place_key(at: Position) -> u64 {
    1 << 63 | u64::from(at.x) << 32 | u64::from(at.y) << 16 | u64::from(at.floor.unsigned_abs())
}

/// Bind an open room and hand it to the shared tick. A running fight refuses.
pub(in crate::gameplay_transport) fn start_open(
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

impl Registry {
    /// See every committed death. A summon leaves no corpse of its own, so the fight that
    /// it joined learns of it here.
    pub(in crate::gameplay_transport) fn note_death(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        now_us: u64,
    ) {
        let Ok(snapshot) = runtime.companion_snapshot_including_dead(actor) else {
            return;
        };
        let watched = self.omens.watched.get().and_then(|names| {
            names
                .iter()
                .find(|name| **name == snapshot.state.policy.definition_key)
        });
        if let Some(name) = watched
            && let Ok(mut seen) = self.omens.seen.lock()
            && seen.len() < MAX_OMENS
        {
            seen.push((*name, snapshot.position));
        }
        if snapshot.state.master.is_none() {
            return;
        }
        let Ok(mut active) = self.active.lock() else {
            return;
        };
        for phase in active.iter_mut() {
            if let Fight::BossRoom(fight) = &mut phase.fight
                && fight.contains(actor)
            {
                fight.projected_death(actor, snapshot.position, now_us);
                return;
            }
        }
    }

    fn runs(&self, key: u64) -> bool {
        self.active
            .lock()
            .map_or(true, |active| active.iter().any(|phase| phase.key == key))
    }
}

/// Whether a living player stands on this tile while it holds the object.
fn stepped(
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
    }) && stage::drive(states, encounter, cells, |stage| {
        Ok((stage.mirror)(at, [item; 4]).is_some())
    })
    .unwrap_or(false)
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Start the open fights whose step, wound or death happened since the last tick. The look
    /// costs one pass over the rows, and one small area for each row that waits for a step or a
    /// wound.
    pub(in crate::gameplay_transport) fn wake_open_rooms(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        cells: &crate::content::NativeEntryMovementCells,
        now_us: u64,
    ) {
        let registry = &states.encounter_phases;
        let rows = self.callback_content();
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
                        .find(|(name, at)| name == creature && boss_room::between(*at, *min, *max));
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
                crate::gameplay_transport::operator_event(&format!(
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
    pub(in crate::gameplay_transport) fn start_open_fight(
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

#[cfg(test)]
mod tests {
    use super::super::stage::fixture::{arena, at, spawn, spot};
    use super::*;

    #[test]
    fn a_watched_death_is_kept_and_others_are_not() -> Result<(), CarrierError> {
        let (parasite, rat) = ("oteryn:creature.parasite", "oteryn:creature.rat");
        let (mut runtime, _) = arena(&[(parasite, 1), (rat, 20)], &[at(100, 100)])?;
        let first = spawn(&mut runtime, parasite, at(105, 105))?;
        let other = spawn(&mut runtime, rat, at(106, 105))?;
        let registry = Registry::default();
        registry.note_death(&runtime, first, 1);
        let seen = || {
            let seen = registry.omens.seen.lock();
            seen.map(|seen| seen.clone()).unwrap_or_default()
        };
        assert!(seen().is_empty(), "no row waits for a death");
        registry
            .omens
            .watched
            .set(vec![interned(parasite)])
            .map_err(|_| CarrierError::PlanConflict)?;
        registry.note_death(&runtime, other, 2);
        registry.note_death(&runtime, first, 3);
        assert_eq!(seen(), [(parasite, at(105, 105))]);
        for _ in 0..2 * MAX_OMENS {
            registry.note_death(&runtime, first, 4);
        }
        assert_eq!(seen().len(), MAX_OMENS, "a tick is never flooded");
        Ok(())
    }

    #[test]
    fn a_wound_is_seen_once_and_only_inside_the_room() -> Result<(), CarrierError> {
        use super::super::stage::fixture::damage;
        let (gaffir, rat) = ("oteryn:creature.gaffir", "oteryn:creature.rat");
        let (mut runtime, _) = arena(&[(gaffir, 5_000), (rat, 500)], &[at(100, 100)])?;
        let inside = spawn(&mut runtime, gaffir, at(105, 105))?;
        let outside = spawn(&mut runtime, gaffir, at(140, 105))?;
        let other = spawn(&mut runtime, rat, at(106, 105))?;
        let encounter: Encounter = serde_json::from_value(serde_json::json!({
            "minimum_level": 1, "players": [], "monsters": [],
            "room_min": spot(100, 100), "room_max": spot(112, 130)}))
        .map_err(|_| CarrierError::PlanConflict)?;
        let names = [gaffir.to_owned()];
        let mut known = Vec::new();
        // One point of a wound out of one always hits, so this names every wound.
        let mut look =
            |runtime: &ChannelRuntimeV1| wounded(runtime, &encounter, (&names, 1), &mut known, 1);
        assert_eq!(look(&runtime), None);
        assert_eq!(look(&runtime), None, "nobody was hurt");
        for (tag, actor) in (1..).zip([outside, other]) {
            damage(&mut runtime, actor, 10, tag)?;
        }
        assert_eq!(look(&runtime), None);
        damage(&mut runtime, inside, 10, 3)?;
        assert_eq!(look(&runtime), Some((inside, at(105, 105))));
        assert_eq!(look(&runtime), None, "the same wound counts once");
        assert_eq!(known.len(), 1);
        known[0].spent = true;
        damage(&mut runtime, inside, 10, 4)?;
        assert_eq!(
            wounded(&runtime, &encounter, (&names, 1), &mut known, 1),
            None,
            "it called the monster before"
        );
        Ok(())
    }

    #[test]
    fn a_place_names_one_fight() {
        let keys = [spot(100, 200), spot(200, 100), spot(100, 201)].map(place_key);
        assert!(
            keys.iter().all(|key| key >> 63 == 1),
            "no placement of the map"
        );
        assert!(keys[0] != keys[1] && keys[0] != keys[2] && keys[1] != keys[2]);
        let registry = Registry::default();
        assert!(!registry.runs(keys[0]));
    }
}
