//! Endgame prerequisites for the shared qualified native activity owner.
//! Crystal 201189f actions/bosses_levers/the_primal_manace.lua:6-12;
//! quests/rotten_blood_quest/movements_blood_entrance.lua:20-32.

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_encounters::bosses::endgame_entry::Encounter;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::endgame_entry::encounter_for_boss_key;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::endgame_entry::canonical_boss_key;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    #[test]
    fn canonical_endgame_aliases_retain_their_entry_policy() -> Result<(), String> {
        for key in [
            "oteryn:creature.goshnar_s_spite",
            "oteryn:creature.goshnar_s_megalomania_green",
            "oteryn:creature.the_primal_menace",
            "oteryn:creature.bakragore",
        ] {
            let canonical = super::canonical_boss_key(key).ok_or("canonical boss")?;
            if key.contains("megalomania") {
                assert_eq!(canonical, "oteryn:boss.goshnar_s_megalomania");
            }
            assert_eq!(
                super::encounter_for_boss_key(&canonical),
                super::Encounter::from_boss_key(key),
                "canonical aliases must not bypass the prerequisite gate: {key}"
            );
        }
        Ok(())
    }
}
