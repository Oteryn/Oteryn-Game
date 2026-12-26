//! Qualified pre-Prey, pre-HP-cap direct-spell leech inputs. No client fields,
//! random re-rolls, or new persistence surface; the cast retains these on retry.

#[cfg(test)]
pub(in crate::gameplay_transport) use crate::spell::delayed_execution::SpellLeechTarget as Target;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::item_spell_augments::leech_projection::{owner_damage_amount, owner_damage_basis};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::item_spell_augments::leech_projection::{capture};
