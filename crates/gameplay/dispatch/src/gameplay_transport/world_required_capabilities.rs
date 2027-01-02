//! ADMIT0 §3–4 capability sets bound to the booted Channel generation (D1081–D1084).
//! The build registry and actual scope offer determine the floor; configuration and
//! clients cannot weaken it. Authentication and independently current authority stay
//! with the admission owners. An immutable boot result is never current authority.

use super::capabilities::OfferedCapability;
#[cfg(test)]
use super::capabilities::SelectedCapabilities;
#[cfg(test)]
use oteryn_protocol_oteryn::MAX_CAPABILITY_COUNT;

#[cfg(test)]
use crate::foundation::RuntimeScopeRefV1;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::world_required_capabilities::{
    RegistryCapability, build_floor, build_registry, closure,
};

#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::world_required_capabilities::without_native_offers;
pub use oteryn_gameplay_dispatch_combat::gameplay_transport::world_required_capabilities::{
    offered_for_scope, offered_for_scope_with, with_native_map_presentation_offer,
};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::world_required_capabilities::{
    AuthenticatedSessionCapabilities, BootCapabilityError, BoundRequiredCapabilities,
    MANDATORY_FLOOR_NAMES, MAX_DECLARED_REQUIRED_CAPABILITIES, RequiredCapabilities,
    SessionCapabilityError, validate_declared,
};

/// Bind the same qualified Cyclopedia offers as fresh negotiation. Cache only
/// immutable offer lists, never the result of the per-Channel source check.
pub fn with_cyclopedia_offer(
    base: &'static [OfferedCapability],
    active: Option<&crate::content::ActiveGeneration>,
    cells: &crate::content::NativeEntryMovementCells,
) -> &'static [OfferedCapability] {
    if super::cyclopedia::content::admit_world(active, cells).is_none() {
        return base;
    }
    type Set = &'static [OfferedCapability];
    static CACHE: std::sync::Mutex<Vec<(Set, Set)>> = std::sync::Mutex::new(Vec::new());
    let mut cache = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, set)) = cache.iter().find(|(key, _)| *key == base) {
        return set;
    }
    let set: Set = Box::leak(super::cyclopedia::offered(base, true).into_boxed_slice());
    cache.push((base, set));
    set
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "world_required_capabilities_tests.rs"]
mod tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod activity_binding_tests {
    use super::*;

    fn debug(error: impl std::fmt::Debug) -> String {
        format!("{error:?}")
    }

    fn uuid_v7(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        // Runtime wire identifiers require the UUIDv7 version and RFC variant.
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        bytes
    }

    #[test]
    fn activity_requirements_keep_selection_and_bind_exact_scope_generation_and_policy()
    -> Result<(), String> {
        let world = crate::foundation::WorldId::decode(&uuid_v7(42)).map_err(debug)?;
        let channel = crate::foundation::ChannelId::decode(&uuid_v7(43)).map_err(debug)?;
        let origin = RuntimeScopeRefV1::channel(world, channel);
        let offered = offered_for_scope(false, None);
        let bound =
            BoundRequiredCapabilities::for_channel_boot(&[], origin, 1, "policy-1", offered)
                .map_err(debug)?;
        let scope = RuntimeScopeRefV1::Instance {
            world_id: world,
            instance_id: uuid_v7(44),
        };
        let activity = bound
            .for_activity_runtime(scope, 7, "policy-1")
            .map_err(debug)?;
        assert_eq!(activity.effective(), bound.effective());
        assert!(activity.matches_current(scope, 7, "policy-1"));
        assert!(!activity.matches_current(origin, 7, "policy-1"));
        assert!(!activity.matches_current(scope, 8, "policy-1"));
        assert!(
            bound
                .for_activity_runtime(scope, 7, "changed-policy")
                .is_err()
        );
        assert!(bound.for_activity_runtime(origin, 7, "policy-1").is_err());
        let mut supported: Vec<_> = offered.iter().map(|node| node.id).collect();
        supported.sort_unstable();
        let selected =
            SelectedCapabilities::select(offered, &supported).ok_or("offered selection")?;
        let authenticated = activity
            .authenticate_resume_support(&supported, selected)
            .map_err(debug)?;
        assert_eq!(authenticated.selected(), selected);
        assert!(authenticated.revalidate(scope, 7, "policy-1").is_ok());
        assert!(authenticated.revalidate(origin, 7, "policy-1").is_err());
        Ok(())
    }
}
