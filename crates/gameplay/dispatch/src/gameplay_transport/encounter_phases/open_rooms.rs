//! The starts of fights that no team lever opens: a step, an item on an object or the death
//! of a creature before the boss room (Crystal bigfoot_burden and dangerous_depth).
use super::*;
use crate::gameplay_transport::ComposedFreshAdmission;
#[cfg(test)]
use oteryn_gameplay_quests::quest::world_callbacks::boss_room::interned;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::open_rooms::MAX_OMENS;
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::encounter_phases::open_rooms::{
    place_key, wounded,
};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::encounter_phases::open_rooms::{OpenStart, open_room};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) fn wake_open_rooms(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        cells: &crate::content::NativeEntryMovementCells,
        now_us: u64,
    ) {
        self.quests()
            .wake_open_rooms(runtime, states, cells, now_us);
    }

    pub(in crate::gameplay_transport) fn start_open_fight(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &ChannelSpellStates,
        cells: &crate::content::NativeEntryMovementCells,
        start: &OpenStart<'_>,
    ) -> Result<(), CarrierError> {
        self.quests()
            .start_open_fight(runtime, states, cells, start)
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
