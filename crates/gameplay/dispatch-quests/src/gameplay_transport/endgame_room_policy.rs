//! Source cooldown admission for the existing, independently qualified activity owner.
use crate::durability::activity_handoff::boss_room::BossRoomDefinition;
use oteryn_gameplay_encounters::bosses::endgame_entry::{Encounter, source_entry_policy};

pub fn matches_source_cooldown(definition: &BossRoomDefinition) -> bool {
    matches(&definition.boss_creature_key, definition.policy.cooldown_ms)
}

pub fn matches(key: &str, cooldown_ms: u64) -> bool {
    let Some(encounter) = Encounter::from_boss_key(key) else {
        return true;
    };
    source_entry_policy(encounter)
        .is_some_and(|policy| policy.retry_seconds.checked_mul(1000) == Some(cooldown_ms))
}
