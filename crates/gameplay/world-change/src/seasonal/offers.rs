//! Calendar predicates shared by the shop window and payment transaction.
use std::sync::LazyLock;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Offers {
    event: String,
    merchants: Vec<String>,
    items: Vec<String>,
}

static OFFERS: LazyLock<Result<Vec<Offers>, serde_json::Error>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/npcs/seasonal-offers.json"
    ))
});

pub fn required_event(
    npc: &str,
    item: &str,
) -> Result<Option<&'static str>, &'static serde_json::Error> {
    Ok(OFFERS
        .as_ref()?
        .iter()
        .find(|group| {
            group.merchants.iter().any(|key| key == npc)
                && group.items.iter().any(|key| key == item)
        })
        .map(|group| group.event.as_str()))
}

#[test]
fn seasonal_offers_have_one_known_window() -> Result<(), &'static serde_json::Error> {
    let mut pairs = std::collections::BTreeSet::new();
    for group in OFFERS.as_ref()? {
        assert!(super::KEYS.contains(&group.event.as_str()));
        for npc in &group.merchants {
            for item in &group.items {
                assert!(pairs.insert((npc, item)));
                assert_eq!(required_event(npc, item)?, Some(group.event.as_str()));
            }
        }
    }
    assert!(!pairs.is_empty());
    Ok(())
}
