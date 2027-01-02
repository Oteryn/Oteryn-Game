//! Core part of `gameplay_transport::world_respawns::secret_chamber_blooms`, moved unchanged from `oteryn-gameplay-dispatch`.

use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

pub struct Bloom {
    callback: String,
    pub pos: Position,
    pub appearance: u16,
    pub fleeting: bool,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecretChamberBloomsContent {
    #[serde(rename = "source")]
    _source: &'static str,
    pub stages: [(&'static str, bool); 3],
}
// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static FLOWERS: std::sync::LazyLock<SecretChamberBloomsContent> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/quests/secret-chamber-blooms.json"
        ))
        .expect("invalid secret chamber blooms content")
    });
// Reuse the authored selectors. Only the display timing is local to this projection.
#[allow(clippy::expect_used)]
pub static BLOOMS: std::sync::LazyLock<[Bloom; 3]> = std::sync::LazyLock::new(|| {
    use oteryn_gameplay_quests::quest::authored_bindings::{Bindings, Trigger};
    let journey: Bindings = serde_json::from_str(include_str!(
        "../../../../../../content/quests/authored-bindings/within_the_tides_journey.json"
    ))
    .expect("invalid journey");
    FLOWERS.stages.map(|(key, fleeting)| {
        let callback = journey
            .quests
            .iter()
            .flat_map(|q| &q.stages)
            .find_map(|stage| match &stage.trigger {
                Trigger::MapUse { callback } if stage.key == key => Some(callback),
                _ => None,
            })
            .expect("missing bloom stage");
        Bloom {
            callback: callback.key.clone(),
            pos: callback.selector.position.expect("bloom position"),
            appearance: callback.selector.appearance.expect("bloom appearance"),
            fleeting,
        }
    })
});
/// Parses the large embedded content of this module before the node serves.
pub fn preload_content() {
    std::sync::LazyLock::force(&FLOWERS);
    std::sync::LazyLock::force(&BLOOMS);
}
#[test]
fn secret_chamber_blooms_content_invariants() {
    assert_eq!(FLOWERS.stages.len(), 3);
    assert!(FLOWERS.stages.windows(2).all(|w| w[0].0 < w[1].0));
    assert_eq!(BLOOMS.len(), 3);
}

pub(in crate::gameplay_transport) fn matches_source(
    callback: &Callback,
    position: Position,
    appearance: u16,
) -> bool {
    BLOOMS.iter().any(|bloom| {
        bloom.callback == callback.key && bloom.pos == position && bloom.appearance == appearance
    })
}
