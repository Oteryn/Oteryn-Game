//! MINING-1: only the non-quest shiny-stone rule in Canary's pinned `onUsePick`.
//! There is no generic ore mining table. A pick stays intact; one shiny stone
//! becomes exactly one item. The owner supplies a retained, occurrence-bound draw.

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../content/items/mining-tools.json"),
    pick: Key,
    shiny_stone: Key,
);

#[test]
fn loads_mining_tools() -> Result<(), serde_json::Error> {
    let json: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/items/mining-tools.json"
    ))?;
    assert_eq!(
        json,
        serde_json::json!({
            "pick": PROFILE.pick,
            "shiny_stone": PROFILE.shiny_stone,
        })
    );
    Ok(())
}

pub const PICK: &str = PROFILE.pick;
pub const SHINY_STONE: &str = PROFILE.shiny_stone;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Refining<'a> {
    #[serde(borrow)]
    drops: [(u8, &'a str); 4],
}

// Invalid embedded content is a build defect. Never use a partial catalogue.
#[allow(clippy::expect_used)]
static REFINING: std::sync::LazyLock<Refining<'static>> = std::sync::LazyLock::new(|| {
    let data: Refining = serde_json::from_str(include_str!(
        "../../../../../content/items/shiny-stone.json"
    ))
    .expect("invalid shiny-stone content");
    assert!(data.drops.windows(2).all(|w| w[0].0 < w[1].0) && data.drops[3].0 == 100);
    data
});

#[test]
fn loads_refining() {
    std::sync::LazyLock::force(&REFINING);
}

/// Pinned Canary 52550d5e, register_actions.lua, shiny stone refining branch.
/// Reject out-of-domain draws rather than biasing or silently clamping them.
pub fn refined_item(tool: &str, target: &str, percentile: u8) -> Option<&'static str> {
    if tool != PICK || target != SHINY_STONE {
        return None;
    }
    if percentile == 0 {
        return None;
    }
    REFINING
        .drops
        .iter()
        .find_map(|&(limit, key)| (percentile <= limit).then_some(key))
}

#[cfg(test)]
mod tests;
