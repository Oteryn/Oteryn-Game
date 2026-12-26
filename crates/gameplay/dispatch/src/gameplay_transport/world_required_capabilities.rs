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

pub use oteryn_gameplay_dispatch_core::gameplay_transport::world_required_capabilities::{
    AuthenticatedSessionCapabilities, BootCapabilityError, BoundRequiredCapabilities,
    MANDATORY_FLOOR_NAMES, MAX_DECLARED_REQUIRED_CAPABILITIES, RequiredCapabilities,
    SessionCapabilityError, validate_declared,
};

/// Shared by boot and the session offer; neither reads the registry's descriptive
/// `offered` flag as a substitute for the real bundle/Item offer gate. WEATHER-1: capability 26
/// is part of the offer only while the shipped weather data is bound (fail closed).
pub fn offered_for_scope(
    bundle: bool,
    active: Option<&crate::content::ActiveGeneration>,
) -> &'static [OfferedCapability] {
    offered_for_scope_with(bundle, active, crate::world_weather::shipped().is_some())
}

/// [`offered_for_scope`] with the weather binding given: without a bound source the set has no
/// capability 26, so a boot that requires 26 fails closed (`Unoffered(26)`) instead of
/// publishing readiness for sessions that can never receive it.
/// Likewise, capability 286 requires native gameplay to bind creature display names.
pub fn offered_for_scope_with(
    bundle: bool,
    active: Option<&crate::content::ActiveGeneration>,
    weather_bound: bool,
) -> &'static [OfferedCapability] {
    let base = if bundle {
        if super::timed_item_content::supported(active) {
            super::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES
        } else {
            super::capabilities::BUNDLE_WORLD_UNTIMED_OFFERED_CAPABILITIES
        }
    } else {
        super::item_ref_admission::offered_capabilities(active)
    };
    let base = if weather_bound {
        base
    } else {
        without_weather(base)
    };
    if active
        .and_then(crate::content::ActiveGeneration::native_gameplay)
        .is_some()
    {
        base
    } else {
        without_native_offers(base)
    }
}

/// Bind the SAME observation-only native map presentation offer used by fresh
/// negotiation. The BOOT caller supplies its actual post-Bundle room and pin;
/// cached descriptor slices retain no source or runtime authority.
pub fn with_native_map_presentation_offer(
    base: &'static [OfferedCapability],
    active: Option<&crate::content::ActiveGeneration>,
    room: Option<&crate::content::QualifiedNativeEntryRoom>,
    pin: &crate::foundation::ChannelContentPin,
) -> &'static [OfferedCapability] {
    if !matches!((active,room),(Some(active),Some(room))
        if super::native_cue_offer::source_available(active,room,pin))
    {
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
    let set: Set = Box::leak(super::native_cue_offer::offered(base, true).into_boxed_slice());
    cache.push((base, set));
    set
}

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

/// Filter native-only capabilities once per offer set.
fn without_native_offers(base: &'static [OfferedCapability]) -> &'static [OfferedCapability] {
    type Cached = (&'static [OfferedCapability], &'static [OfferedCapability]);
    static CACHE: std::sync::Mutex<Vec<Cached>> = std::sync::Mutex::new(Vec::new());
    let mut cache = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, set)) = cache.iter().find(|(key, _)| *key == base) {
        return set;
    }
    let set: &'static [OfferedCapability] = Box::leak(
        base.iter()
            .copied()
            .filter(|row| {
                !matches!(
                    row.id,
                    oteryn_protocol_oteryn::entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2
                        | oteryn_protocol_oteryn::actor_spell_v2::CAPABILITY_ACTOR_SPELL_PARAMETERS_V2
                        | oteryn_protocol_oteryn::actor_spell::CAPABILITY_SPELL_SELF_ORIGIN_V1
                        | oteryn_protocol_oteryn::house_wrap::CAPABILITY_HOUSE_WRAP_CATALOGUE_HANDLES_V1
                )
            })
            .collect::<Vec<_>>()
            .into_boxed_slice(),
    );
    cache.push((base, set));
    set
}

/// `base` without capability 26 as a `'static` slice, built once per distinct base set.
fn without_weather(base: &'static [OfferedCapability]) -> &'static [OfferedCapability] {
    type Cached = (&'static [OfferedCapability], &'static [OfferedCapability]);
    static CACHE: std::sync::Mutex<Vec<Cached>> = std::sync::Mutex::new(Vec::new());
    let mut cache = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, set)) = cache.iter().find(|(key, _)| *key == base) {
        return set;
    }
    let set: &'static [OfferedCapability] =
        Box::leak(super::capabilities::with_weather_offer(base, false).into_boxed_slice());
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
