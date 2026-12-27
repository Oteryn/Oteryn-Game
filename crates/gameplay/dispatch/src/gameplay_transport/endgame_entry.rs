//! Endgame prerequisites for the shared qualified native activity owner.
//! Crystal 201189f actions/bosses_levers/the_primal_manace.lua:6-12;
//! quests/rotten_blood_quest/movements_blood_entrance.lua:20-32.

use oteryn_gameplay_encounters::bosses::endgame_entry::Encounter;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::endgame_entry::encounter_for_boss_key;

/// Crystal 201189f the_primal_manace.lua:2-4 binds the lever boss to its
/// captured creature. Template and creature aliases must share entry policy.
pub(super) fn canonical_boss_key(key: &str) -> Option<String> {
    // Soul War's source rooms are declared in soul_war.lua rather than the
    // literal lever capture. Reuse the same closed phase identity as entry;
    // the activity owner still requires its independently qualified room.
    let creature = key
        .strip_prefix("oteryn:boss.")
        .map(|suffix| format!("oteryn:creature.{suffix}"));
    if let Some(encounter) = Encounter::from_boss_key(creature.as_deref().unwrap_or(key)) {
        if let Some(canonical) = super::soul_war_entry::is_soul_war(encounter.boss_key()) {
            return Some(canonical.into());
        }
        return encounter
            .boss_key()
            .strip_prefix("oteryn:creature.")
            .map(|suffix| format!("oteryn:boss.{suffix}"));
    }
    let candidates = crate::content::bosses::activity_template::captured_boss_levers().ok()?;
    candidates
        .iter()
        .find(|candidate| {
            candidate.creature_key.as_deref() == Some(key)
                || candidate.boss_key().as_deref() == Some(key)
        })?
        .boss_key()
}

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
