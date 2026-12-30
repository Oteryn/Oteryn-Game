use super::{
    RewardParticipation,
    reward_chest::{FrozenBossContribution, reward_chest_eligibility},
    reward_eligibility_for_boss,
};

#[test]
fn party_reward_does_not_lower_the_ordinary_loot_threshold() {
    let boss = "oteryn:creature.brokul";
    let census = [50000, 1, 0]
        .into_iter()
        .enumerate()
        .map(|(n, damage_dealt)| FrozenBossContribution {
            character: [n as u8 + 1; 16],
            contribution: RewardParticipation {
                damage_dealt,
                damage_received: 0,
                healing_others: 0,
            },
        })
        .collect::<Vec<_>>();
    let scores = census.iter().map(|c| c.contribution).collect::<Vec<_>>();
    assert_eq!(
        reward_eligibility_for_boss(boss, &scores),
        [true, false, false]
    );
    assert_eq!(
        reward_chest_eligibility("oteryn:creature.other", &census),
        [true, false, false]
    );
    assert_eq!(reward_chest_eligibility(boss, &census), [true; 3]);
}
