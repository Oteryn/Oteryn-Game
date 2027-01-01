#[cfg(test)]
use super::{AtelierState, initial_occurrence, initialize_gems};

pub(super) fn is_elemental_resistance(id: u16) -> bool {
    // gems.json lists single elemental resistances and positive two-element combinations.
    matches!(id, 1..=6 | 9..=14)
}

#[cfg(test)]
#[test]
fn atelier_initialization_grants_elemental_resistance_gems() -> Result<(), super::DurabilityError> {
    let mut state = AtelierState {
        vocation: "sorcerer".to_owned(),
        ..AtelierState::default()
    };
    let character = [41; 16];
    initialize_gems(
        &mut state,
        &character,
        initial_occurrence(&character),
        &[0; 32],
    )?;
    assert_eq!(state.gems.len(), 8);
    for gem in state.gems.values() {
        assert!(
            gem.mods.iter().all(|id| matches!(id, 1..=6 | 9..=14)),
            "starter gem has a non-elemental-resistance modifier: {:?}",
            gem.mods
        );
    }
    Ok(())
}
