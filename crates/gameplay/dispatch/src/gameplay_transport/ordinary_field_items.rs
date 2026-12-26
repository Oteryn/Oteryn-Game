//! Actual ordinary create_item effects share the original caster-cost SQL receipt.
//! Exact active Item source bindings select definitions, replaceable old fields,
//! and every duration/transform stage. No detached item map is introduced.
use super::*;
#[cfg(test)]
use crate::durability::spell_item_transaction::SpellItemError;
#[cfg(test)]
use oteryn_gameplay_spell_rules::dispatch_plans::ordinary_field_items as field_rules;

#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::ordinary_field_items::{check_caster_binding, check_present_caster, select_safe_field};
pub use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::ordinary_field_items::{select_source_field_id};
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::ordinary_field_items::append_creations;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "ordinary_field_items_tests.rs"]
mod tests;
