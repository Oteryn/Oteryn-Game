//! The monsters of the gameplay transport: whom they see and hit, what they cast on themselves and
//! the turn of the creatures of players.
//!
//! The module tree mirrors `oteryn-gameplay-dispatch`, which drives the turns and settles what they
//! do; what a turn needs from the rest of the transport it asks of [`gameplay_transport::host::MonsterHost`].
//! This crate depends on no other feature and never on `oteryn-gameplay-dispatch`.
#![allow(
    clippy::result_unit_err,
    reason = "moved from the Dispatch crate, where these items were private to it"
)]

pub mod gameplay_transport;

use oteryn_gameplay_combat::ability;
use oteryn_gameplay_combat::combat;
use oteryn_gameplay_combat::creature_area_heal;
use oteryn_gameplay_combat::creature_auto_attack;
use oteryn_gameplay_combat::creature_chain_attack;
use oteryn_gameplay_combat::player_lethal;
use oteryn_gameplay_content::content;
use oteryn_gameplay_domain::domain;
use oteryn_gameplay_durability::durability;
use oteryn_gameplay_encounters::bosses::crystal_deaths::crystal_death_composition;
use oteryn_gameplay_encounters::bosses::native_combat::monster_combat_lane;
use oteryn_gameplay_entities as foundation;
use oteryn_gameplay_monster_ai::ai;
use oteryn_gameplay_monster_ai::ai_monster_melee;
use oteryn_gameplay_monster_ai::ai_think;
use oteryn_gameplay_monster_ai::monster_owner_cycle;
use oteryn_gameplay_monster_ai::monster_summon;
use oteryn_gameplay_social::interaction_chest_use;
use oteryn_gameplay_spell::creature_damage_spell;
use oteryn_gameplay_spell::spell;
use oteryn_gameplay_world::map;
use oteryn_gameplay_world::movement;
use oteryn_gameplay_world::world_runtime;
