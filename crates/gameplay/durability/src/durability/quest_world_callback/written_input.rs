//! Only explicitly paired reward sources can supply written NPC inputs.
use std::sync::LazyLock;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct HandIn {
    transition: String,
    item: String,
    source: String,
}

#[allow(clippy::expect_used)]
static RULES: LazyLock<Vec<HandIn>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/interactions/written-hand-ins.json"
    ))
    .expect("invalid written hand-in data")
});

pub(super) fn source(transition: &str, input: &super::Input) -> Option<&'static str> {
    RULES
        .iter()
        .find(|r| r.transition == transition && input.before["definition_production_key"] == r.item)
        .map(|r| r.source.as_str())
}
