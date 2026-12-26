//! L3 rules: item stacking, capacity, transfer and placement, loot rolls, pickup/reach, corpses, examine text.

pub mod concoctions;
pub mod depot;
pub mod drome_cube;
pub mod elemental_soil;
pub mod equipment_effects;
pub mod event_items;
pub mod event_planting;
pub mod fishing;
pub mod floor_assembly;
pub mod forge;
pub mod hotkey_search;
pub mod imbuement;
#[cfg(test)]
mod imbuement_table_equality;
pub mod item_capacity;
pub mod item_cosmetics;
pub mod item_craft;
pub mod item_timed_repair;
pub mod item_transfer;
pub mod item_weight_lookup;
pub mod look;
pub mod loot_plan;
pub mod mail;
pub mod mining;
pub mod novelty_items;
pub mod pickup;
pub mod quick_loot;
pub mod reward_bag;
pub mod rust_lottery;
pub mod secret_agent;
pub mod stacking;
pub mod starter_grant;
pub mod talisman;

pub mod corpse_open;
pub mod item_ref_admission;
pub mod map_pickup;
pub mod native_map_items_abi;
pub mod native_world_items;
pub mod reach;
pub mod remaining_consumables;

#[cfg(test)]
mod stacking_property_tests;

#[cfg(test)]
mod item_capacity_property_tests;

#[cfg(test)]
mod equipment_effects_property_tests;
