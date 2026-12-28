//! The Store services Platform does not sell yet, as authored content.
use super::StoreService;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct UnsoldServices {
    pub(super) services: std::collections::BTreeMap<String, StoreService>,
}

// Malformed embedded content is a build defect.
#[allow(clippy::expect_used)]
pub(super) static UNSOLD_SERVICES: std::sync::LazyLock<UnsoldServices> =
    std::sync::LazyLock::new(|| {
        let catalogue: UnsoldServices = serde_json::from_str(include_str!(
            "../../../../../../content/services/unsold-store-services.json"
        ))
        .expect("invalid embedded unsold-store-services");
        assert!(catalogue.services.values().all(|service| matches!(
            service,
            StoreService::TempleTeleport
                | StoreService::InstantRewardAccess { .. }
                | StoreService::MainCharacterChange
                | StoreService::Blessings { .. }
        ) && service.matches_price(1)));
        catalogue
    });

#[test]
fn loads_unsold_store_services() {
    assert!(!UNSOLD_SERVICES.services.is_empty());
}
