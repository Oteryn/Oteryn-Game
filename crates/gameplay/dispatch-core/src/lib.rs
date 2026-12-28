//! State, values and refusals shared by the gameplay features and the connection router.
//!
//! The module tree mirrors `oteryn-gameplay-dispatch`, which re-exports every item at its old
//! path. This crate depends on no feature and never on `oteryn-gameplay-dispatch`.
#![allow(
    clippy::len_without_is_empty,
    clippy::new_without_default,
    clippy::result_unit_err,
    reason = "moved from the Dispatch crate, where these items were private to it"
)]

pub mod gameplay_transport;

use oteryn_gameplay_admission_evidence as admission_evidence;
use oteryn_gameplay_combat::ability;
use oteryn_gameplay_combat::combat;
use oteryn_gameplay_combat::combat_attack;
use oteryn_gameplay_combat::creature_area_heal;
use oteryn_gameplay_combat::creature_auto_attack;
use oteryn_gameplay_combat::creature_chain_attack;
use oteryn_gameplay_combat::player_lethal;
use oteryn_gameplay_content::content;
use oteryn_gameplay_domain::domain;
use oteryn_gameplay_durability::durability;
use oteryn_gameplay_encounters::bosses::crystal_deaths::crystal_death_composition;
use oteryn_gameplay_encounters::bosses::native_combat::monster_combat_lane;
use oteryn_gameplay_encounters::bosses::source_callbacks::source_callback_cast;
use oteryn_gameplay_encounters::bosses::source_callbacks::source_callback_spawn;
use oteryn_gameplay_encounters::bosses::threshold_heals::source_threshold_heal;
use oteryn_gameplay_entities as foundation;
use oteryn_gameplay_monster_ai::ai_monster_melee;
use oteryn_gameplay_monster_ai::ai_think;
use oteryn_gameplay_monster_ai::monster_owner_cycle;
use oteryn_gameplay_monster_ai::monster_summon;
use oteryn_gameplay_native_admission_source as native_admission_source;
use oteryn_gameplay_node_files::operator_files;
use oteryn_gameplay_social::achievement_catalogue;
use oteryn_gameplay_social::chat;
use oteryn_gameplay_social::interaction_chest_use;
use oteryn_gameplay_social::premium;
use oteryn_gameplay_spell::creature_damage_spell;
use oteryn_gameplay_spell::spell;
use oteryn_gameplay_world::map;
use oteryn_gameplay_world::movement;
use oteryn_gameplay_world::world_clock;
use oteryn_gameplay_world::world_runtime;
