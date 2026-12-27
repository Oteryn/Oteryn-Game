//! The spells and the combat of players in the gameplay transport.
//!
//! The module tree mirrors `oteryn-gameplay-dispatch`, which re-exports every module at its old
//! path. This crate depends on no other feature and never on `oteryn-gameplay-dispatch`.
#![allow(
    clippy::result_unit_err,
    reason = "moved from the Dispatch crate, where these items were private to it"
)]

pub mod gameplay_transport;

use oteryn_gameplay_combat::ability;
use oteryn_gameplay_combat::combat;
use oteryn_gameplay_combat::combat_attack;
use oteryn_gameplay_combat::player_lethal;
use oteryn_gameplay_content::content;
use oteryn_gameplay_domain::domain;
use oteryn_gameplay_durability::durability;
use oteryn_gameplay_encounters::bosses::native_combat::monster_combat_lane;
use oteryn_gameplay_entities as foundation;
use oteryn_gameplay_monster_ai::ai_think;
use oteryn_gameplay_node_files::operator_files;
use oteryn_gameplay_progression::wheel_gem_data;
use oteryn_gameplay_social::premium;
use oteryn_gameplay_spell::spell;
use oteryn_gameplay_weather as world_weather;
use oteryn_gameplay_world::map;
use oteryn_gameplay_world::movement;
use oteryn_gameplay_world::world_runtime;
