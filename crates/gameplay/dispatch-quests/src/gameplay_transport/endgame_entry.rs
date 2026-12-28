//! Endgame prerequisites for the shared qualified native activity owner.
//! Crystal 201189f actions/bosses_levers/the_primal_manace.lua:6-12;
//! quests/rotten_blood_quest/movements_blood_entrance.lua:20-32.

use oteryn_gameplay_encounters::bosses::endgame_entry::Encounter;
use oteryn_protocol_oteryn::boss_encounter::soul_war_room_key as is_soul_war;

/// Crystal 201189f the_primal_manace.lua:2-4 binds the lever boss to its
/// captured creature. Template and creature aliases must share entry policy.
pub fn canonical_boss_key(key: &str) -> Option<String> {
    // Soul War's source rooms are declared in soul_war.lua rather than the
    // literal lever capture. Reuse the same closed phase identity as entry;
    // the activity owner still requires its independently qualified room.
    let creature = key
        .strip_prefix("oteryn:boss.")
        .map(|suffix| format!("oteryn:creature.{suffix}"));
    if let Some(encounter) = Encounter::from_boss_key(creature.as_deref().unwrap_or(key)) {
        if let Some(canonical) = is_soul_war(encounter.boss_key()) {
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
