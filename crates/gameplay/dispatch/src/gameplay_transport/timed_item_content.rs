//! Timed values and paired forms of the admitted native generation; the code is in `oteryn-gameplay-dispatch-core`.
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
use crate::content::{ReferenceTransformKind, native_gameplay::NativeGameplayState};
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
use crate::durability::item_mint::TypedDefinitionRef;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item_content::transform;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item_content::{
    equipped_definition, facts, has_equip_target, supported,
};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "timed_item_content_crystal_parity_tests.rs"]
mod crystal_parity_tests;
