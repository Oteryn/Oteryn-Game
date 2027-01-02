//! Heart of Destruction crackler room (Crystal heart_of_destruction cracklers scripts):
//! the active pad set rotates, a fully occupied set polarizes the cracklers, and the
//! source death rule of the polarized creature credits the room once.
#[cfg(test)]
#[allow(unused_imports)]
use super::stage::Cue;
#[cfg(test)]
use super::*;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_quests::quest::world_callbacks::CracklerVortex;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::crackler_vortex::{CHARGED, active_set, death_number};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::crackler_vortex::CracklerRoom;

#[cfg(test)]
mod tests {
    use super::super::stage::fixture::{
        Room, arena, at, damage, health, is, spawn, spot, walk_player,
    };
    use super::*;

    const BASE: &str = "oteryn:creature.crackler";
    const CHARGEDFORM: &str = "oteryn:creature.depolarized_crackler";
    const SECOND: u64 = 1_000_000;

    fn plan() -> Result<CracklerVortex, CarrierError> {
        serde_json::from_value(serde_json::json!({
            "exit": {"x": 90, "y": 90, "floor": -13}, "limit_ms": 900_000,
            "minimum_players": 2, "rotation_ms": 10_000,
            "pad_active_item": 23471, "pad_idle_item": 23051,
            "pad_sets": [
                [{"x": 110, "y": 110, "floor": -13}, {"x": 112, "y": 110, "floor": -13}],
                [{"x": 110, "y": 112, "floor": -13}, {"x": 112, "y": 112, "floor": -13}]],
            "polarized_creature": CHARGEDFORM, "kills": 1,
            "transition": "oteryn:quest-transition/test/charges"
        }))
        .map_err(|_| CarrierError::PlanConflict)
    }

    #[test]
    fn a_stepped_full_set_polarizes_and_the_rotation_reverts_it() -> Result<(), CarrierError> {
        let (mut runtime, party) = arena(
            &[(BASE, 15_000), (CHARGEDFORM, 15_000)],
            &[at(110, 110), at(111, 110)],
        )?;
        let crackler = spawn(&mut runtime, BASE, at(120, 120))?;
        let mut room = CracklerRoom::bind(&mut runtime, &[crackler], &party, &plan()?, 0)?;
        let stage = Room::default();
        let mut feedback = Vec::new();
        damage(&mut runtime, crackler, 15_000, 1)?;
        assert_eq!(
            health(&runtime, crackler),
            15_000,
            "immune while unpolarized"
        );
        assert!(stage.run(|s| room.advance(&mut runtime, s, SECOND, &mut feedback))?);
        assert!(room.cues.contains(&Cue::Ground {
            at: spot(110, 110),
            appearance: 23471
        }));
        assert!(is(&runtime, crackler, BASE), "one pad is free");
        walk_player(&mut runtime, party[1].0, at(112, 110))?;
        assert!(stage.run(|s| room.advance(&mut runtime, s, 2 * SECOND, &mut feedback))?);
        assert!(is(&runtime, crackler, CHARGEDFORM));
        damage(&mut runtime, crackler, 5_000, 2)?;
        assert_eq!(health(&runtime, crackler), 10_000);
        room.cues.clear();
        assert!(stage.run(|s| room.advance(&mut runtime, s, 10 * SECOND, &mut feedback))?);
        assert!(is(&runtime, crackler, BASE));
        assert_eq!(health(&runtime, crackler), 10_000, "health is kept");
        assert!(room.cues.contains(&Cue::Ground {
            at: spot(110, 110),
            appearance: 23051
        }));
        Ok(())
    }

    #[test]
    fn only_the_needed_death_credits_and_a_wipe_restores_the_pads() -> Result<(), CarrierError> {
        let (mut runtime, party) = arena(
            &[(BASE, 15_000), (CHARGEDFORM, 15_000)],
            &[at(105, 105), at(106, 105)],
        )?;
        let crackler = spawn(&mut runtime, BASE, at(120, 120))?;
        let mut room = CracklerRoom::bind(&mut runtime, &[crackler], &party, &plan()?, 0)?;
        assert!(room.withheld_transition(crackler, BASE).is_some());
        assert!(room.withheld_transition(crackler, CHARGEDFORM).is_none());
        let stage = Room::default();
        let mut feedback = Vec::new();
        assert!(stage.run(|s| room.advance(&mut runtime, s, SECOND, &mut feedback))?);
        assert!(feedback.contains(&(party[0].1, CHARGED)));
        stage.dead.borrow_mut().extend(party.iter().map(|p| p.0));
        room.cues.clear();
        assert!(!stage.run(|s| room.advance(&mut runtime, s, 2 * SECOND, &mut feedback))?);
        assert!(!runtime.contains_live_creature(crackler));
        assert_eq!(
            room.cues,
            vec![
                Cue::Ground {
                    at: spot(110, 110),
                    appearance: 23051
                },
                Cue::Ground {
                    at: spot(112, 110),
                    appearance: 23051
                }
            ]
        );
        Ok(())
    }

    #[test]
    fn a_timeout_ejects_the_players_and_too_few_players_never_start() -> Result<(), CarrierError> {
        let (mut runtime, party) = arena(
            &[(BASE, 15_000), (CHARGEDFORM, 15_000)],
            &[at(105, 105), at(106, 105)],
        )?;
        let crackler = spawn(&mut runtime, BASE, at(120, 120))?;
        assert!(CracklerRoom::bind(&mut runtime, &[crackler], &party[..1], &plan()?, 0).is_err());
        let mut room = CracklerRoom::bind(&mut runtime, &[crackler], &party, &plan()?, 0)?;
        let stage = Room::default();
        let mut feedback = Vec::new();
        assert!(!stage.run(|s| room.advance(&mut runtime, s, 900 * SECOND, &mut feedback))?);
        assert_eq!(stage.ejected.borrow().len(), 2);
        Ok(())
    }

    #[test]
    fn a_recaptured_death_keeps_its_number() {
        let mut deaths = Vec::new();
        for actor in 0..10_u8 {
            assert_eq!(death_number(&mut deaths, actor), usize::from(actor) + 1);
        }
        assert_eq!(death_number(&mut deaths, 3), 4);
        assert_eq!(active_set(40_000_000, 10_000, 4), 0);
    }
}
