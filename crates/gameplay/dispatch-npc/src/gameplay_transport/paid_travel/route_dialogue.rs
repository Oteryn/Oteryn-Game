//! Destination descriptions precede the actual quoted price.
//! https://tibia.fandom.com/wiki/Buddel/Transcripts#Passage
use super::TravelRoute;
use std::{collections::BTreeMap, sync::LazyLock};

type Descriptions = BTreeMap<&'static str, BTreeMap<&'static str, &'static str>>;

static DESCRIPTIONS: LazyLock<Result<Descriptions, serde_json::Error>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/services/travel/route-dialogue.json"
    ))
});

pub(super) fn confirmation(route: &TravelRoute, price: String) -> String {
    match DESCRIPTIONS
        .as_ref()
        .ok()
        .and_then(|services| services.get(route.service.as_str()))
        .and_then(|ports| ports.get(route.route.key.as_str()))
    {
        Some(description) => format!("{description} {price}"),
        None => price,
    }
}
