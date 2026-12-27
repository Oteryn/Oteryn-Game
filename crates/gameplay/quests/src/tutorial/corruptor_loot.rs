//! Current Newhaven gear identities (Wiki Corruptor revid 1200696).
//! Crystal reward names select the vocation; its older server IDs are not client IDs.

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Corruptor {
    rewards: Vec<(u8, Vec<u32>)>,
}

// Invalid embedded content is a build defect. Never use a partial catalogue.
#[allow(clippy::expect_used)]
static CORRUPTOR: std::sync::LazyLock<Corruptor> = std::sync::LazyLock::new(|| {
    let data: Corruptor = serde_json::from_str(include_str!(
        "../../../../../content/starter/corruptor.json"
    ))
    .expect("invalid corruptor content");
    assert!(
        !data.rewards.is_empty()
            && data
                .rewards
                .iter()
                .all(|(_, items)| !items.is_empty() && !items.contains(&0))
    );
    data
});

#[test]
fn loads_corruptor() {
    std::sync::LazyLock::force(&CORRUPTOR);
}

pub fn corruptor_items(vocation: &str) -> &'static [u32] {
    let hint = super::steps::vocation_hint(vocation);
    CORRUPTOR
        .rewards
        .iter()
        .find_map(|(id, items)| (Some(*id) == hint).then_some(items.as_slice()))
        .unwrap_or_default()
}
