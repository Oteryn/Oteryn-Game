//! The NPC dialogues, shops, banks, travel and hirelings of the gameplay transport.
//!
//! The module tree mirrors `oteryn-gameplay-dispatch`, which registers the commands and implements
//! `NpcHost`. This crate depends on no other feature and never on `oteryn-gameplay-dispatch`.
#![allow(
    clippy::result_unit_err,
    reason = "moved from the Dispatch crate, where these items were private to it"
)]

pub mod gameplay_transport;
mod r4_entries;

use oteryn_gameplay_content::content;
use oteryn_gameplay_domain::domain;
use oteryn_gameplay_durability::durability;
use oteryn_gameplay_entities as foundation;
use oteryn_gameplay_monster_ai::ai_think;
use oteryn_gameplay_social::chat;
use oteryn_gameplay_social::interaction_chest_use;
use oteryn_gameplay_spell::spell;
use oteryn_gameplay_world::map;
use oteryn_gameplay_world::world_clock;
