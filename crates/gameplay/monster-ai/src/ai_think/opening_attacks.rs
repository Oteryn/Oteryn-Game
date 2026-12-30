//! Delayed attacks that arm on the first native combat tick.
//! The source interval still controls subsequent attempts.
use std::sync::LazyLock;

#[allow(
    clippy::expect_used,
    reason = "invalid embedded content is a build defect"
)]
static OPENING: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/opening-attacks.json"
    ))
    .expect("invalid opening attacks")
});

pub(super) fn contains(ability: &str) -> bool {
    OPENING.contains(&ability)
}

#[test]
fn opening_attacks_load() {
    assert!(!OPENING.is_empty());
    assert!(OPENING.iter().all(|key| key.starts_with("oteryn:ability.")));
}
