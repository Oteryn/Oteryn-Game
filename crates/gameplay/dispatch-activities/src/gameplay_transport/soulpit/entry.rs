//! Part of `gameplay_transport::soulpit::entry`, moved unchanged from `oteryn-gameplay-dispatch`.

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Obelisk<'a> {
    pub inactive: &'a str,
    pub active: &'a str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static OBELISK: std::sync::LazyLock<Obelisk<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/encounters/soulpit-obelisk.json"
    ))
    .expect("invalid soulpit-obelisk content")
});

#[test]
pub fn loads_obelisk() {
    assert!(OBELISK.inactive != OBELISK.active);
}
