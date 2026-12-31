//! Only exact authored sources can carry base text into custody.
oteryn_gameplay_domain::content_profile!(include_str!("../../../../../content/items/written-pickup.json"),
    item: Key,
    placement: (u64,u64,u64,u64),
);

const PLACEMENT: u64 = (PROFILE.placement.0 << 32)
    | (PROFILE.placement.1 << 16)
    | (PROFILE.placement.2 << 8)
    | PROFILE.placement.3;

/// Match both coordinates and the original definition before materializing writing.
pub fn written_item(placement: u64, item: &str) -> bool {
    match placement {
        super::PARCHMENT_SEAL_PLACEMENT => item == super::PARCHMENT_SEAL_ITEM,
        PLACEMENT => item == PROFILE.item,
        _ => false,
    }
}

#[test]
fn written_pickup_requires_the_original_ordinal_and_definition() {
    assert!(written_item(PLACEMENT, PROFILE.item));
    assert!(!written_item(PLACEMENT ^ 1, PROFILE.item));
    assert!(!written_item(PLACEMENT, super::PARCHMENT_SEAL_ITEM));
    assert!(!written_item(super::PARCHMENT_SEAL_PLACEMENT, PROFILE.item));
}
