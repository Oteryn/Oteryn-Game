//! Item use facts from `content/items/`: cooldowns, foods, fluids, ground splashes and the
//! promotion scroll's texts.

use crate::content::ReferencePotionRestore;

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../../content/items/use-cooldowns.json"),
    potion_cooldown_ms: u64,
    food_cooldown_ms: u64,
    world_action_ms: u64,
    world_use_with_seconds: u64,
    wheel_action_ms: u64,
);
pub(in super::super) const WORLD_ACTION_MS: u64 = PROFILE.world_action_ms;
pub(in super::super) const WORLD_USE_WITH_SECONDS: u64 = PROFILE.world_use_with_seconds;
pub(in super::super) const WHEEL_ACTION_MS: u64 = PROFILE.wheel_action_ms;
pub(super) const POTION_COOLDOWN_MS: u64 = PROFILE.potion_cooldown_ms;
pub(super) const FOOD_COOLDOWN_MS: u64 = PROFILE.food_cooldown_ms;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PromotionScrollText {
    pub(super) used: String,
    pub(super) success: String,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub(super) static PROMOTION_SCROLL: std::sync::LazyLock<PromotionScrollText> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/items/promotion-scroll.json"
        ))
        .expect("invalid embedded items/promotion-scroll.json")
    });

#[cfg(test)]
#[test]
fn loads_promotion_scroll() {
    assert!(!PROMOTION_SCROLL.used.is_empty() && !PROMOTION_SCROLL.success.is_empty());
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct GroundFields {
    #[serde(rename = "bare")]
    _bare: serde::de::IgnoredAny,
    #[serde(rename = "tool")]
    _tool: serde::de::IgnoredAny,
    pub(super) splash_id: u32,
    pub(super) splash_ms: u64,
    #[serde(rename = "transform")]
    _transform: serde::de::IgnoredAny,
    #[serde(rename = "transform_ms")]
    _transform_ms: serde::de::IgnoredAny,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub(super) static GROUND_FIELDS: std::sync::LazyLock<GroundFields> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/items/ground-fields.json"
        ))
        .expect("invalid embedded items/ground-fields.json")
    });

#[cfg(test)]
#[test]
fn loads_ground_fields() {
    assert!(GROUND_FIELDS.splash_id > 0 && GROUND_FIELDS.splash_ms > 0);
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FoodActions {
    pub(super) units: std::collections::HashMap<String, u16>,
    pub(super) empty_speech: String,
    pub(super) speech: String,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub(super) static FOODS: std::sync::LazyLock<FoodActions> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/items/food-actions.json"
    ))
    .expect("invalid embedded items/food-actions.json")
});

#[cfg(test)]
#[test]
fn loads_foods() {
    assert!(
        !FOODS.units.is_empty()
            && FOODS
                .units
                .values()
                .all(|units| units.checked_mul(12).is_some())
    );
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FluidActions {
    pub(super) sources: Vec<(u32, u32, u8)>,
    pub(super) dawnport_town: u32,
    pub(super) drunk: Vec<u8>,
    pub(super) drunk_ms: u32,
    pub(super) poison: u8,
    pub(super) poison_interval_ms: u32,
    pub(super) poison_max: u32,
    pub(super) poison_min: u32,
    pub(super) poison_initial: u32,
    pub(super) poison_threshold: u32,
    pub(super) dawnport_reserve: u32,
    pub(super) restores: Vec<(u8, ReferencePotionRestore)>,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub(super) static FLUIDS: std::sync::LazyLock<FluidActions> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/items/fluid-actions.json"
    ))
    .expect("invalid embedded items/fluid-actions.json")
});

#[cfg(test)]
#[test]
fn loads_fluids() {
    assert!(
        !FLUIDS.sources.is_empty()
            && FLUIDS.sources.iter().all(|(lo, hi, _)| lo <= hi)
            && FLUIDS
                .restores
                .iter()
                .all(|(_, r)| r.min > 0 && r.min <= r.max)
    );
}
