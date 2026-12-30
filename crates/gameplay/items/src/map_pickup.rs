//! Pure map-authored item pickup eligibility.

mod written;
pub use written::written_item;

oteryn_gameplay_domain::content_profile!(include_str!("../../../../content/items/parchment-seal.json"),
    parchment_seal_item: Key,
    placement: (u64,u64,u64,u64),
);

#[test]
fn loads_parchment_seal() -> Result<(), serde_json::Error> {
    let json: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../content/items/parchment-seal.json"
    ))?;
    assert_eq!(
        json,
        serde_json::json!({
            "parchment_seal_item": PROFILE.parchment_seal_item,
            "placement": PROFILE.placement,
        })
    );
    Ok(())
}

// Crystal 201189f8, parchment_room/parchment.lua. The retained B3 seal is ordinal 2.
pub const PARCHMENT_SEAL_PLACEMENT: u64 = (PROFILE.placement.0 << 32)
    | (PROFILE.placement.1 << 16)
    | (PROFILE.placement.2 << 8)
    | PROFILE.placement.3;
pub const PARCHMENT_SEAL_ITEM: &str = PROFILE.parchment_seal_item;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PushableItems<'a> {
    #[serde(borrow)]
    counts: [(&'a str, u32); 2],
}

// Invalid embedded content is a build defect. Never use a partial catalogue.
#[allow(clippy::expect_used)]
static PUSHABLE_ITEMS: std::sync::LazyLock<PushableItems<'static>> =
    std::sync::LazyLock::new(|| {
        let data: PushableItems =
            serde_json::from_str(include_str!("../../../../content/items/ground-push.json"))
                .expect("invalid ground-push content");
        assert!(data.counts[0].0 != data.counts[1].0);
        data
    });

#[test]
fn loads_pushable_items() {
    std::sync::LazyLock::force(&PUSHABLE_ITEMS);
}

/// Why an entry stays in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ineligible {
    /// The ordinal names no top-level entry of the tile.
    NotTopLevel,
    /// The entry's item is not pickupable.
    NotPickupable,
    House,
    Action,
    Unique,
    Door,
    Depot,
    Teleport,
    /// The bundle dropped the entry's zero-destination teleport (ADR-0021 §4.5).
    DroppedTeleport,
    /// The entry holds items one level deeper.
    Contents,
    Text,
    Description,
    Charges,
    /// The entry's count is zero or above the stack quantity maximum.
    Quantity,
}

/// Decoded top-level bundle entry facts, with Content pickupability supplied by the owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PickupFacts {
    pub pickupable: bool,
    pub house: bool,
    pub action: bool,
    pub unique: bool,
    pub door: bool,
    pub depot: bool,
    pub teleport: bool,
    pub dropped_teleport: bool,
    pub contents: bool,
    pub text: bool,
    pub description: bool,
    pub charges: bool,
    pub quantity: u32,
}

/// Whether a top-level entry's decoded facts permit pickup of its whole quantity.
pub fn eligibility(facts: PickupFacts) -> Result<(), Ineligible> {
    let refused = [
        (!facts.pickupable, Ineligible::NotPickupable),
        (facts.house, Ineligible::House),
        (facts.action, Ineligible::Action),
        (facts.unique, Ineligible::Unique),
        (facts.door, Ineligible::Door),
        (facts.depot, Ineligible::Depot),
        (facts.teleport, Ineligible::Teleport),
        (facts.dropped_teleport, Ineligible::DroppedTeleport),
        (facts.contents, Ineligible::Contents),
        (facts.text, Ineligible::Text),
        (facts.description, Ineligible::Description),
        (facts.charges, Ineligible::Charges),
    ];
    if let Some((_, reason)) = refused.into_iter().find(|(refused, _)| *refused) {
        return Err(reason);
    }
    if !(1..=crate::item_transfer::GAMEITEM01_STACK_QUANTITY_MAX).contains(&facts.quantity) {
        return Err(Ineligible::Quantity);
    }
    Ok(())
}

/// Empty Ground-only props use the ordinary source-binding refusals.
/// The amphora encodes an empty fluid subtype as zero. The barrel is one unit.
pub fn flat_ground_push_quantity(key: &str, facts: PickupFacts) -> Result<u32, Ineligible> {
    let source_count = PUSHABLE_ITEMS
        .counts
        .iter()
        .find_map(|&(item, n)| (item == key).then_some(n))
        .ok_or(Ineligible::NotPickupable)?;
    if facts.quantity != source_count {
        return Err(Ineligible::Quantity);
    }
    eligibility(PickupFacts {
        pickupable: true,
        quantity: 1,
        ..facts
    })?;
    Ok(1)
}

/// A map source is materialized whole; a partial or different requested count is unsupported.
pub fn whole_quantity_requested(quantity: u32, requested: Option<u32>) -> bool {
    (1..=crate::item_transfer::GAMEITEM01_STACK_QUANTITY_MAX).contains(&quantity)
        && requested.is_none_or(|count| count == quantity)
}

#[cfg(test)]
mod amphora_tests {
    use super::*;
    #[test]
    fn empty_amphora_push_preserves_bindings_and_refuses_filled_sources() {
        let empty = PickupFacts {
            pickupable: false,
            house: false,
            action: false,
            unique: false,
            door: false,
            depot: false,
            teleport: false,
            dropped_teleport: false,
            contents: false,
            text: false,
            description: false,
            charges: false,
            quantity: 0,
        };
        let key = "oteryn:item.tibia.i2904";
        assert_eq!(eligibility(empty), Err(Ineligible::NotPickupable));
        assert_eq!(flat_ground_push_quantity(key, empty), Ok(1));
        assert_eq!(
            flat_ground_push_quantity(
                "oteryn:item.tibia.i2523",
                PickupFacts {
                    quantity: 1,
                    ..empty
                }
            ),
            Ok(1),
        );
        assert_eq!(
            flat_ground_push_quantity("oteryn:item.tibia.i2471", empty),
            Err(Ineligible::NotPickupable)
        );
        assert_eq!(
            flat_ground_push_quantity(
                key,
                PickupFacts {
                    quantity: 1,
                    ..empty
                }
            ),
            Err(Ineligible::Quantity)
        );
        assert_eq!(
            flat_ground_push_quantity(
                key,
                PickupFacts {
                    house: true,
                    ..empty
                }
            ),
            Err(Ineligible::House)
        );
        assert_eq!(
            flat_ground_push_quantity(
                key,
                PickupFacts {
                    action: true,
                    ..empty
                }
            ),
            Err(Ineligible::Action)
        );
        assert_eq!(
            flat_ground_push_quantity(
                key,
                PickupFacts {
                    contents: true,
                    ..empty
                }
            ),
            Err(Ineligible::Contents)
        );
    }
}

#[cfg(test)]
mod quantity_tests {
    use super::whole_quantity_requested;
    #[test]
    fn map_source_refuses_different_requested_counts_before_materialization() {
        assert!(whole_quantity_requested(1, None));
        assert!(whole_quantity_requested(1, Some(1)));
        assert!(whole_quantity_requested(7, Some(7)));
        assert!(
            !whole_quantity_requested(1, Some(2)),
            "a request for two must not silently move one"
        );
        assert!(
            !whole_quantity_requested(7, Some(3)),
            "a partial request must not silently move the whole source"
        );
        assert!(!whole_quantity_requested(7, Some(0)));
        assert!(!whole_quantity_requested(0, None));
        assert!(!whole_quantity_requested(101, None));
    }
}
