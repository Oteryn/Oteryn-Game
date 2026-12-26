//! Saved-day NPC relocation and exclusive player-bound escorts.

type Key = &'static str;
crate::content_constants! {
    "../../../../content/encounters/world-changes/noodles.json",
    noodles_change: Key,
    noodles_npc: Key,
    king: Key,
    dog_lady: Key,
    noodles_permille: u16,
}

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

pub const NOODLES_CHANGE: &str = FACTS.noodles_change;
pub const NOODLES_NPC: &str = FACTS.noodles_npc;
pub const KING: &str = FACTS.king;
pub const DOG_LADY: &str = FACTS.dog_lady;
pub const PALACE: (u16, u16, i8) = (32315, 32178, 6);
pub const SETTLEMENT: (u16, u16, i8) = (32311, 32174, 6);

// WORLDCHG-Q.md records the documented Thais-area roaming anchors.
pub const ROAMING: [(u16, u16, i8); 13] = [
    (32313, 32171, 7),
    (32314, 32184, 7),
    (32284, 32165, 7),
    (32224, 32116, 7),
    (32237, 32070, 7),
    (32221, 32030, 7),
    (32362, 32326, 7),
    (32287, 32402, 7),
    (32402, 32386, 7),
    (32429, 32391, 7),
    (32361, 32360, 7),
    (32458, 32326, 7),
    (32487, 32241, 7),
];
pub const NOODLES_PERMILLE: u16 = FACTS.noodles_permille;

pub fn pick_anchor(draw: u64, location: u64, permille: u16) -> Option<u8> {
    (((u128::from(draw) * 1000) >> 64) < u128::from(permille))
        .then(|| ((u128::from(location) * ROAMING.len() as u128) >> 64) as u8)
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
