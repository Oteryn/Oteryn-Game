//! Player eligibility for explicit and position-resolved legacy rune USE.
use crate::spell::{Carrier, SpellDefinition};

pub(in crate::gameplay_transport) fn allows(
    spell: &SpellDefinition,
    target_is_caster: bool,
) -> bool {
    match spell.carrier {
        Carrier::Rune {
            item: 3152 | 3160, ..
        } => target_is_caster,
        Carrier::Rune {
            item: 3153 | 3165, ..
        } => true,
        _ => false,
    }
}
