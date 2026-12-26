//! Actor-census-scoped hit jobs. One slot per authored objective; no allocation after damage.

pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_hits::queue::{
    DamageTarget, Snapshot,
};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_hits::queue::{
    damage_effects, direct_damage_target,
};
