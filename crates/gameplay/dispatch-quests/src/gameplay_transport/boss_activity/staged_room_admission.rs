//! Admission policy shared by Crystal 201189f8's two staged levers.
//! See actions/bosses_levers/{magma_bubble,timira_the_many-headed}.lua:2-11,
//! data/libs/functions/boss_lever.lua:63-70 and config.lua.dist:658-659.

use crate::durability::activity_handoff::boss_room::BossRoomDefinition;

pub fn matches_source_policy(definition: &BossRoomDefinition) -> bool {
    let Some(&(_, expected_creature)) = LEVERS
        .bosses
        .iter()
        .find(|&&(boss, _)| definition.boss_key == boss)
    else {
        return !LEVERS
            .bosses
            .iter()
            .any(|&(_, creature)| definition.boss_creature_key == creature);
    };
    let policy = &definition.policy;
    definition.boss_creature_key == expected_creature
        && policy.minimum_level == LEVERS.minimum_level
        && policy.minimum_players == LEVERS.minimum_players
        && policy.maximum_players == LEVERS.maximum_players
        && definition.lever_positions.len() == LEVERS.maximum_players
        && policy.cooldown_ms == LEVERS.cooldown_ms
        && policy.time_limit_ms == LEVERS.time_limit_ms
        && definition.after_kill_ms == LEVERS.after_kill_ms
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LeversContent {
    #[serde(borrow)]
    pub bosses: [(&'static str, &'static str); 2],
    pub minimum_level: u32,
    pub minimum_players: usize,
    pub maximum_players: usize,
    pub cooldown_ms: u64,
    pub time_limit_ms: u64,
    pub after_kill_ms: u64,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static LEVERS: std::sync::LazyLock<LeversContent> = std::sync::LazyLock::new(|| {
    let content: LeversContent = serde_json::from_str(include_str!(
        "../../../../../../content/encounters/staged-levers.json"
    ))
    .expect("invalid encounters/staged-levers content");
    assert!(
        content.minimum_players > 0
            && content.minimum_players <= content.maximum_players
            && content.time_limit_ms > 0
            && content.cooldown_ms > 0
            && content.after_kill_ms > 0
    );
    content
});

#[test]
pub fn load_levers_content() {
    assert_ne!(LEVERS.bosses[0], LEVERS.bosses[1]);
}
