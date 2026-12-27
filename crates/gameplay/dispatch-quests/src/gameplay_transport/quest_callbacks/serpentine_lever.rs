//! The Crystal action owns the shared scene. The authored opening records personal progress.

pub const SOURCE: &str = "oteryn:quest-callback/serpentine-tower-lever";

pub const JOURNEY: &str = "oteryn:quest-callback/authored-serpentine-tower-lever";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SerpentineOpening {
    pub action: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static SERPENTINE_OPENING: std::sync::LazyLock<SerpentineOpening> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/quests/serpentine-opening.json"
        ))
        .expect("invalid serpentine-opening content")
    });

#[test]
pub fn loads_serpentine_opening() {
    assert!(SERPENTINE_OPENING.action > 0);
}
