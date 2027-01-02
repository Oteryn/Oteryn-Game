//! Which furniture a decoration kit may hold.
use crate::domain::hireling::catalogue::DECORATION_KIT_ITEM_ID;

pub fn native_wrap_eligible(id: u32) -> bool {
    #[derive(serde::Deserialize)]
    struct Eligibility {
        wrap_eligible: Vec<u32>,
    }
    static SOURCE: std::sync::OnceLock<Option<Eligibility>> = std::sync::OnceLock::new();
    SOURCE
        .get_or_init(|| {
            serde_json::from_str(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../tools/content-schema/native-gameplay/house-decoration-actions.json"
            )))
            .ok()
        })
        .as_ref()
        .is_some_and(|source| source.wrap_eligible.binary_search(&id).is_ok())
}

/// Whether the decoration kit of a Store purchase may hold this item.
pub fn wrappable_furniture(production_key: &str) -> bool {
    production_key
        .strip_prefix("oteryn:item.tibia.i")
        .and_then(|id| id.parse::<u32>().ok())
        .is_some_and(|id| id != DECORATION_KIT_ITEM_ID && native_wrap_eligible(id))
}
