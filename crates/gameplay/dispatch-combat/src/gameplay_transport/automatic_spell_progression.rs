//! News 8675 automatic spell acquisition through the native dispatch owner.

use crate::spell::{SpellBook, Vocation};
use std::collections::BTreeSet;

/// The exact catalogue slice acquired at this progression point. `learning_required` preserves
/// explicitly excluded spells rather than turning this compatibility projection into a grant.
pub fn eligible_spell_keys(book: &SpellBook, level: u32, vocation: Vocation) -> BTreeSet<String> {
    book.spells
        .iter()
        .filter(|spell| {
            !spell.learning_required && spell.level <= level && spell.vocations.contains(&vocation)
        })
        .map(|spell| spell.key.clone())
        .collect()
}
