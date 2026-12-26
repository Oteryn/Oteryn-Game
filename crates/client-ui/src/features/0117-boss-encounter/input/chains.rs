//! Source entry identities, not client-side quest eligibility or completion state.
use super::BossEncounterPanel;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndgameChain {
    SoulWar,
    RottenBlood,
}

// Soul War entries (purple Megalomania), Rotten Blood entries, then flag labels in wire order.
type Chains = ([&'static str; 6], [&'static str; 5], [&'static str; 4]);
static CHAINS: std::sync::LazyLock<Chains> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/encounters/bosses/endgame-chains.json"
    )))
    .unwrap_or_else(|error| unreachable!("Invalid endgame chains: {error}"))
});

pub(super) fn defeated_labels() -> &'static [&'static str] {
    &CHAINS.2
}

impl EndgameChain {
    fn bosses(self) -> &'static [&'static str] {
        match self {
            Self::SoulWar => &CHAINS.0,
            Self::RottenBlood => &CHAINS.1,
        }
    }
}

#[test]
fn endgame_chains_load() {
    for chain in [EndgameChain::SoulWar, EndgameChain::RottenBlood] {
        assert!(
            chain
                .bosses()
                .iter()
                .all(|key| key.starts_with("oteryn:creature."))
        );
    }
    assert!(defeated_labels().iter().all(|name| !name.is_empty()));
}

/// Choose a boss to submit with Enter. Selection never sends a command or skips
/// server prerequisites; cycling is useful when revisiting a previous encounter.
pub fn select_next_boss(panel: &mut BossEncounterPanel, chain: EndgameChain) -> bool {
    if !panel.selected || panel.pending {
        return false;
    }
    let bosses = chain.bosses();
    let next = bosses
        .iter()
        .position(|key| *key == panel.fields[0])
        .map_or(0, |index| (index + 1) % bosses.len());
    panel.fields[0] = bosses[next].into();
    panel.feedback = Some(tr!(
        "Boss selected. Enter requests access; the server checks quest progress and returns you after the encounter."
    ));
    true
}
