use std::collections::BTreeSet;

use serde_json::Value;

#[test]
fn admin_action_has_a_unique_registered_id() -> Result<(), Box<dyn std::error::Error>> {
    let registry: Value = serde_json::from_str(include_str!(
        "../../../../docs/contracts/GAME_EVENT_FOUNDATION_REGISTRY.json"
    ))?;
    let events = registry["event_types"]
        .as_array()
        .ok_or("missing event types")?;
    let mut ids = BTreeSet::new();
    for event in events {
        let id = event["id"].as_u64().ok_or("missing numeric event id")?;
        assert!(
            id > 0 && ids.insert(id),
            "invalid or duplicate event id {id}"
        );
    }
    let mut admin_actions = events
        .iter()
        .filter(|event| event["name"] == "ADMIN_ACTION");
    let admin_action = admin_actions.next().ok_or("ADMIN_ACTION is unregistered")?;
    assert!(
        admin_actions.next().is_none(),
        "duplicate ADMIN_ACTION family"
    );
    assert_eq!(admin_action["durability_class"], "DURABLE_AUDIT");
    assert_eq!(
        admin_action["privacy_class_floor"],
        "RESTRICTED_PLAYER_LINKED"
    );
    let profiles = registry["retention_profiles"]
        .as_array()
        .ok_or("missing retention profiles")?;
    let profile = profiles
        .iter()
        .find(|profile| profile["id"] == admin_action["retention_profile_id"])
        .ok_or("ADMIN_ACTION retention profile is unregistered")?;
    assert_eq!(profile["privacy_class"], "RESTRICTED_PLAYER_LINKED");
    Ok(())
}
