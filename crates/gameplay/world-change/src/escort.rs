//! Saved-day NPC relocation and exclusive player-bound escorts.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EscortState {
    Available,
    Following([u8; 16]),
    Returned,
}

impl EscortState {
    pub fn claim(&mut self, character: [u8; 16]) -> bool {
        if *self != Self::Available {
            return false;
        }
        *self = Self::Following(character);
        true
    }

    pub fn return_by(&mut self, character: [u8; 16]) -> bool {
        if *self != Self::Following(character) {
            return false;
        }
        *self = Self::Returned;
        true
    }

    pub fn settles_next_save(self) -> bool {
        self == Self::Returned
    }
}

struct EscortFacts {
    noodles_change: &'static str,
    noodles_npc: &'static str,
    king: &'static str,
    dog_lady: &'static str,
    palace: (u16, u16, i8),
    settlement: (u16, u16, i8),
    roaming: [(u16, u16, i8); 13],
    noodles_permille: u16,
}
const ESCORT: EscortFacts = {
    let mut r = crate::daily::Facts::new(include_str!(
        "../../../../content/encounters/world-changes/noodles.json"
    ));
    r.start();
    r.field("noodles_change");
    let noodles_change = r.text();
    r.field("noodles_npc");
    let noodles_npc = r.text();
    r.field("king");
    let king = r.text();
    r.field("dog_lady");
    let dog_lady = r.text();
    r.field("palace");
    let palace = r.position();
    r.field("settlement");
    let settlement = r.position();
    r.field("roaming");
    let roaming = r.positions();
    r.field("noodles_permille");
    let noodles_permille = r.number();
    r.finish();
    EscortFacts {
        noodles_change,
        noodles_npc,
        king,
        dog_lady,
        palace,
        settlement,
        roaming,
        noodles_permille,
    }
};

pub const NOODLES_CHANGE: &str = ESCORT.noodles_change;
pub const NOODLES_NPC: &str = ESCORT.noodles_npc;
pub const KING: &str = ESCORT.king;
pub const DOG_LADY: &str = ESCORT.dog_lady;
pub const PALACE: (u16, u16, i8) = ESCORT.palace;
pub const SETTLEMENT: (u16, u16, i8) = ESCORT.settlement;

// WORLDCHG-Q.md records the documented Thais-area roaming anchors.
pub const ROAMING: [(u16, u16, i8); 13] = ESCORT.roaming;
pub const NOODLES_PERMILLE: u16 = ESCORT.noodles_permille;

pub fn pick_anchor(draw: u64, location: u64, permille: u16) -> Option<u8> {
    (((u128::from(draw) * 1000) >> 64) < u128::from(permille))
        .then(|| ((u128::from(location) * ROAMING.len() as u128) >> 64) as u8)
}

#[cfg(test)]
#[test]
fn escort_catalogue_invariants() {
    assert_eq!(
        ESCORT
            .roaming
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        13
    );
    assert_ne!(PALACE, SETTLEMENT);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worldchg_escort_draw_has_the_authored_frequency_and_separate_location() {
        let inactive = ((u128::from(NOODLES_PERMILLE) << 64).div_ceil(1000)) as u64;
        assert_eq!(pick_anchor(inactive - 1, 0, NOODLES_PERMILLE), Some(0));
        assert_eq!(
            pick_anchor(inactive - 1, u64::MAX, NOODLES_PERMILLE),
            Some((ROAMING.len() - 1) as u8)
        );
        assert_eq!(pick_anchor(inactive, 0, NOODLES_PERMILLE), None);
    }

    #[test]
    fn worldchg_escort_requires_the_claimant_and_settles_only_after_save() {
        let mut state = EscortState::Available;
        assert!(!state.return_by([1; 16]));
        assert!(state.claim([1; 16]));
        assert!(!state.claim([2; 16]));
        assert!(!state.return_by([2; 16]));
        assert!(state.return_by([1; 16]));
        assert!(!state.return_by([1; 16]));
        assert!(state.settles_next_save());
    }
}
