//! The quests, encounters, bosses and raids of the gameplay transport.
//!
//! The module tree mirrors `oteryn-gameplay-dispatch`, which re-exports every item at its old
//! path. This crate depends on no other feature and never on `oteryn-gameplay-dispatch`.
#![allow(
    clippy::new_without_default,
    clippy::result_unit_err,
    reason = "moved from the Dispatch crate, where these items were private to it"
)]

pub mod gameplay_transport;

use oteryn_gameplay_combat::combat;
use oteryn_gameplay_combat::player_lethal;
use oteryn_gameplay_content::content;
use oteryn_gameplay_domain::domain;
use oteryn_gameplay_durability::durability;
use oteryn_gameplay_encounters::bosses::crystal_deaths::crystal_death_composition;
use oteryn_gameplay_encounters::bosses::herald_of_fire::crystal_herald_quest;
use oteryn_gameplay_encounters::bosses::native_combat::monster_combat_lane;
use oteryn_gameplay_entities as foundation;
use oteryn_gameplay_monster_ai::ai_think;
use oteryn_gameplay_monster_ai::monster_owner_cycle;
use oteryn_gameplay_node_files::operator_files;
use oteryn_gameplay_social::interaction_chest_use;
use oteryn_gameplay_spell::spell;
use oteryn_gameplay_world::map;
use oteryn_gameplay_world::movement;
use oteryn_gameplay_world::world_clock;
