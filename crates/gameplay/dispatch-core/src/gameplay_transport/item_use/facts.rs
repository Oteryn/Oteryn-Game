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
pub const WORLD_ACTION_MS: u64 = PROFILE.world_action_ms;
pub const WORLD_USE_WITH_SECONDS: u64 = PROFILE.world_use_with_seconds;
pub const WHEEL_ACTION_MS: u64 = PROFILE.wheel_action_ms;
pub const POTION_COOLDOWN_MS: u64 = PROFILE.potion_cooldown_ms;
pub const FOOD_COOLDOWN_MS: u64 = PROFILE.food_cooldown_ms;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromotionScrollText {
    pub used: String,
    pub success: String,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static PROMOTION_SCROLL: std::sync::LazyLock<PromotionScrollText> =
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
pub struct GroundFields {
    #[serde(rename = "bare")]
    _bare: serde::de::IgnoredAny,
    #[serde(rename = "tool")]
    _tool: serde::de::IgnoredAny,
    pub splash_id: u32,
    pub splash_ms: u64,
    #[serde(rename = "transform")]
    _transform: serde::de::IgnoredAny,
    #[serde(rename = "transform_ms")]
    _transform_ms: serde::de::IgnoredAny,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static GROUND_FIELDS: std::sync::LazyLock<GroundFields> =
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
pub struct FoodActions {
    pub units: std::collections::HashMap<String, u16>,
    pub empty_speech: String,
    pub speech: String,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static FOODS: std::sync::LazyLock<FoodActions> = std::sync::LazyLock::new(|| {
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
pub struct FluidActions {
    pub sources: Vec<(u32, u32, u8)>,
    pub dawnport_town: u32,
    pub drunk: Vec<u8>,
    pub drunk_ms: u32,
    pub poison: u8,
    pub poison_interval_ms: u32,
    pub poison_max: u32,
    pub poison_min: u32,
    pub poison_initial: u32,
    pub poison_threshold: u32,
    pub dawnport_reserve: u32,
    pub restores: Vec<(u8, ReferencePotionRestore)>,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static FLUIDS: std::sync::LazyLock<FluidActions> = std::sync::LazyLock::new(|| {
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
