//! A personal quest drop belongs to the whole admitted group. Ordinary
//! contribution rules still decide who can obtain the rest of the loot.
use std::sync::LazyLock;

#[derive(serde::Deserialize)]
pub struct PartyReward {
    pub boss: &'static str,
    pub item: &'static str,
    pub maximum_players: usize,
}

#[allow(
    clippy::expect_used,
    reason = "invalid embedded party reward content is a build defect"
)]
static REWARD: LazyLock<PartyReward> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/bosses/r4_secret_library.json"
    ))
    .expect("validated party reward data")
});

pub fn for_boss(key: &str) -> Option<&'static PartyReward> {
    (key == REWARD.boss).then_some(&*REWARD)
}
