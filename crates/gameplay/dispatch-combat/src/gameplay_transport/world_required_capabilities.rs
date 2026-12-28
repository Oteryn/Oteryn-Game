//! ADMIT0 §3–4 capability sets bound to the booted Channel generation (D1081–D1084).
//! The build registry and actual scope offer determine the floor; configuration and
//! clients cannot weaken it. Authentication and independently current authority stay
//! with the admission owners. An immutable boot result is never current authority.

use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::OfferedCapability;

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
        if oteryn_gameplay_dispatch_core::gameplay_transport::timed_item_content::supported(active)
        {
            oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES
        } else {
            oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::BUNDLE_WORLD_UNTIMED_OFFERED_CAPABILITIES
        }
    } else {
        oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::offered_capabilities(
            active,
        )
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
        if oteryn_gameplay_dispatch_core::gameplay_transport::native_cue_offer::source_available(active,room,pin))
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
    let set: Set = Box::leak(
        oteryn_gameplay_dispatch_core::gameplay_transport::native_cue_offer::offered(base, true)
            .into_boxed_slice(),
    );
    cache.push((base, set));
    set
}

/// Filter native-only capabilities once per offer set.
pub fn without_native_offers(base: &'static [OfferedCapability]) -> &'static [OfferedCapability] {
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
pub fn without_weather(base: &'static [OfferedCapability]) -> &'static [OfferedCapability] {
    type Cached = (&'static [OfferedCapability], &'static [OfferedCapability]);
    static CACHE: std::sync::Mutex<Vec<Cached>> = std::sync::Mutex::new(Vec::new());
    let mut cache = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, set)) = cache.iter().find(|(key, _)| *key == base) {
        return set;
    }
    let set: &'static [OfferedCapability] = Box::leak(
        oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::with_weather_offer(
            base, false,
        )
        .into_boxed_slice(),
    );
    cache.push((base, set));
    set
}
