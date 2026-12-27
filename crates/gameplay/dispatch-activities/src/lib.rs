//! The activities of the gameplay transport: native activities, the Soulpit, arenas and boss activities.
//!
//! The module tree mirrors `oteryn-gameplay-dispatch`, which re-exports every item at its old
//! path. This crate depends on no other feature and never on `oteryn-gameplay-dispatch`.
#![allow(
    clippy::len_without_is_empty,
    clippy::new_without_default,
    clippy::result_unit_err,
    reason = "moved from the Dispatch crate, where these items were private to it"
)]

pub mod gameplay_transport;

use oteryn_gameplay_content::content;
use oteryn_gameplay_domain::domain;
use oteryn_gameplay_durability::durability;
use oteryn_gameplay_entities as foundation;
use oteryn_gameplay_monster_ai::ai_think;
use oteryn_gameplay_world::map;
use oteryn_gameplay_world::movement;
use oteryn_gameplay_world::world_runtime;
