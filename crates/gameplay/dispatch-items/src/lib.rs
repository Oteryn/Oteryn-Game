//! The items of the gameplay transport: uses, crafting, inspection, containers, chests and timed items.
//!
//! The module tree mirrors `oteryn-gameplay-dispatch`, which re-exports every item at its old
//! path. This crate depends on no other feature and never on `oteryn-gameplay-dispatch`.
#![allow(
    async_fn_in_trait,
    clippy::len_without_is_empty,
    clippy::new_without_default,
    clippy::result_unit_err,
    reason = "moved from the Dispatch crate, where these items were private to it"
)]

pub mod gameplay_transport;

use oteryn_gameplay_combat::combat_pickup;
use oteryn_gameplay_content::content;
use oteryn_gameplay_domain::domain;
use oteryn_gameplay_durability::durability;
use oteryn_gameplay_entities as foundation;
use oteryn_gameplay_node_files::operator_files;
use oteryn_gameplay_social::interaction_chest_use;
use oteryn_gameplay_social::premium;
use oteryn_gameplay_spell::spell;
use oteryn_gameplay_world::map;
use oteryn_gameplay_world::movement;
