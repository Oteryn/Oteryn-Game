//! The movement of a character in the gameplay transport: walks, pushes, ladders and the effects
//! of entered tiles.
//!
//! The module tree mirrors `oteryn-gameplay-dispatch`, which registers the commands and implements
//! `MovementHost`. This crate depends on no other feature and never on `oteryn-gameplay-dispatch`.
#![allow(
    clippy::result_unit_err,
    reason = "moved from the Dispatch crate, where these items were private to it"
)]

pub mod gameplay_transport;

use oteryn_gameplay_combat::player_lethal;
use oteryn_gameplay_content::content;
use oteryn_gameplay_domain::domain;
use oteryn_gameplay_durability::durability;
use oteryn_gameplay_entities as foundation;
use oteryn_gameplay_node_files::operator_files;
use oteryn_gameplay_social::interaction_chest_use;
use oteryn_gameplay_spell::spell;
use oteryn_gameplay_world::map;
use oteryn_gameplay_world::movement;
