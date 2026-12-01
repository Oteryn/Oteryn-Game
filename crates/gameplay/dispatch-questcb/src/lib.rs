//! Quest callback selection, admission checks, and native map projections.

pub mod admission;
pub mod amphoras;
pub mod clear_area;
pub mod conditional_cells;
pub mod effects;
pub mod execution;
pub mod ground_stack;
pub mod monsters;
pub mod personal_trial;
pub mod rotten_flame;
mod scene;
mod selection;
pub mod soul_war_reward;
pub mod timed_passages;

pub use selection::{
    CallbackPortals, ORCHID, bounds_contain, callback_source_entry, callbacks, captured_merchant,
    changes_carried_items, local, matches, native, room_contains, shared_added_source,
    step_command, superseded_chest, tile, unique_eligible, unique_eligible_at,
    world_requirements_match,
};

use oteryn_gameplay_durability::durability;
use oteryn_gameplay_entities as foundation;
use oteryn_gameplay_entities::ChannelRuntimeV1;
use oteryn_gameplay_quests::quest::world_callbacks::{self, Callback};
use oteryn_gameplay_world::map::{self, boot::BundleMap, view::placement_key};
use oteryn_protocol_oteryn::world_object::UseDisposition;

use oteryn_gameplay_content::content;

#[cfg(test)]
mod elemental_tests;
#[cfg(test)]
mod tests;
