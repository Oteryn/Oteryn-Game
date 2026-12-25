//! Podzilla adapter for the shared timed encounter interaction owner.
use super::world_callbacks::{EncounterPhase, Position};

pub const QUEST: &str = "oteryn:quest.authored.podzilla_quest";
pub const TRACK: &str = "oteryn:quest-progress/podzilla/journey";
pub const ROOTS: &str = "oteryn:quest-callback/podzilla/roots-entry";
pub const COIN_TOSS: &str = "oteryn:quest-callback/podzilla/coin-toss-entry";
pub const ROOTKRAKEN: &str = "oteryn:quest-callback/podzilla/rootkraken-entry";
pub const ROOTKRAKEN_ACTOR: &str = "oteryn:creature.the_rootkraken";
pub const MARROW: &str = "oteryn:creature.doctor_marrow";

pub fn room(phase: &EncounterPhase) -> Option<(i64, Position)> {
    let (stage, x, y, floor) = match phase {
        EncounterPhase::PodzillaRoots => (6, 33847, 32060, -8),
        EncounterPhase::PodzillaCoinToss => (12, 33847, 31987, -10),
        EncounterPhase::PodzillaRootkraken => (13, 33854, 31983, -11),
        _ => return None,
    };
    Some((stage, Position { x, y, floor }))
}

pub const fn entry(phase: &EncounterPhase) -> &'static str {
    match phase {
        EncounterPhase::PodzillaRoots => ROOTS,
        EncounterPhase::PodzillaCoinToss => COIN_TOSS,
        EncounterPhase::PodzillaRootkraken => ROOTKRAKEN,
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest::{loader::load_embedded_quest_state, native_kills, reward_callbacks};

    #[test]
    fn podzilla_journey_registers_the_anchored_rooms_and_boss_conditioned_claim()
    -> Result<(), String> {
        let loaded =
            load_embedded_quest_state("podzilla-rules").map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let acceptance = reward_callbacks::offered_for(catalogue)?
            .into_iter()
            .find(|row| row.key == "oteryn:quest-reward/podzilla/accept")
            .ok_or("missing Gunther acceptance")?;
        assert_eq!(acceptance.topic, 1);
        assert_eq!(acceptance.storage[0].track, TRACK);
        let journal = super::super::log::loader::load_embedded_quest_log(&loaded)?;
        assert!(
            journal
                .content
                .active()
                .quests()
                .iter()
                .any(|q| q.key == QUEST && q.shown_in_quest_log)
        );
        let callbacks = catalogue
            .authored_world_callbacks()
            .ok_or("world callbacks")?;
        for phase in [
            EncounterPhase::PodzillaRoots,
            EncounterPhase::PodzillaCoinToss,
            EncounterPhase::PodzillaRootkraken,
        ] {
            let callback = callbacks
                .iter()
                .find(|callback| callback.key == entry(&phase))
                .ok_or("room entry")?;
            let encounter = callback.effects.encounter.as_ref().ok_or("room roster")?;
            assert_eq!(encounter.phase, Some(phase));
            assert_eq!(encounter.minimum_level, 300);
            assert!(!encounter.monsters.is_empty());
        }
        let death = native_kills::counter_for(
            catalogue,
            "oteryn:quest-transition/native-kills/podzilla-rootkraken",
        )
        .ok_or("Rootkraken death owner")?;
        assert_eq!(death.creature, ROOTKRAKEN_ACTOR);
        assert_eq!(death.encounter_source, Some(ROOTKRAKEN));
        let claim = reward_callbacks::offered_for(catalogue)?
            .into_iter()
            .find(|callback| callback.key == "oteryn:quest-reward/podzilla/leader")
            .ok_or("Rootwalker claim")?;
        let boss_cleared = death.gate_value + 1;
        assert!(claim.completes);
        assert_eq!(
            (claim.storage[0].track.as_str(), claim.storage[0].minimum),
            (TRACK, boss_cleared)
        );
        let outfit = claim.outfit.ok_or("Rootwalker outfit")?;
        assert_eq!(
            (outfit.outfit.as_str(), outfit.addons),
            ("oteryn:outfit.rootwalker", 0)
        );
        Ok(())
    }
}
