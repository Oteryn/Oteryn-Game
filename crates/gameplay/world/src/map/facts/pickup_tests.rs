//! MAP-PICKUP-1: the boot-time pickup decision stays separate from the view normalization.

#![allow(clippy::expect_used)]

use super::*;
use crate::map::boot::tests as fixture;

#[test]
fn parchment_pickup_admits_only_the_exact_inscribed_seal() -> Result<(), String> {
    use oteryn_gameplay_items::map_pickup::{PARCHMENT_SEAL_ITEM, PARCHMENT_SEAL_PLACEMENT};

    let (bytes, _) = fixture::bundle_with_item_ids(("item:box", 0), (PARCHMENT_SEAL_ITEM, 1));
    let bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(|error| format!("{error:?}"))?;
    let mut sector = bundle.sectors.first().ok_or("sector")?.clone();
    let mut tile = sector
        .tiles
        .iter()
        .find(|tile| tile.x == 7)
        .ok_or("seal template tile")?
        .clone();
    let (source, ordinal) = view::placement_of(PARCHMENT_SEAL_PLACEMENT).ok_or("seal placement")?;
    sector.floor = source.floor;
    tile.x = source.x;
    tile.y = source.y;
    let mut seal = tile.items.get(1).ok_or("seal template item")?.clone();
    seal.attrs = Attrs {
        action: Some(104),
        text: Some("The Parchment Room seal".into()),
        ..Attrs::default()
    };
    tile.items.push(seal);
    let mut nearby = tile.clone();
    nearby.x += 1;
    sector.tiles = vec![tile, nearby];

    let items = |key: &str| {
        fixture::items(if key == PARCHMENT_SEAL_ITEM {
            "item:coin"
        } else {
            key
        })
    };
    let mut facts =
        BundleFacts::palette(&bundle.manifest, items).map_err(|error| format!("{error:?}"))?;
    facts.push(&bundle.manifest, &sector, &mut BTreeSet::new());
    facts.finish();

    let admitted = facts
        .pickup_entry(source, ordinal, 1)
        .map_err(|error| format!("seal refused: {error:?}"))?;
    assert_eq!(
        (admitted.placement_key, admitted.quantity),
        (PARCHMENT_SEAL_PLACEMENT, 1)
    );
    assert_eq!(
        facts.base_text(admitted.placement_key),
        Some("The Parchment Room seal")
    );
    assert!(
        !facts
            .base_entry(source, ordinal, 1)
            .ok_or("seal view")?
            .bound
    );
    let adjacent = TilePos {
        x: source.x + 1,
        ..source
    };
    assert_eq!(
        facts.pickup_entry(adjacent, ordinal, 1),
        Err(pickup::Ineligible::Action)
    );
    assert!(
        facts
            .base_entry(adjacent, ordinal, 1)
            .ok_or("adjacent view")?
            .bound
    );
    Ok(())
}

#[test]
fn map_pickup_preserves_wrapper_refusals_and_original_view_normalization() {
    use oteryn_world_bundle::sector::Item;
    let (bytes, _) = fixture::bundle();
    let bundle = oteryn_world_bundle::bundle::read(&bytes).expect("bundle");
    let mut sector = bundle.sectors[0].clone();
    let source = sector
        .tiles
        .iter()
        .find(|tile| tile.x == 7)
        .expect("coin tile")
        .clone();
    let ordinal = 1;
    let palette = source.items[1].palette;
    let pos = TilePos {
        x: source.x,
        y: source.y,
        floor: sector.floor,
    };
    let cases: Vec<(Attrs, u32, Option<pickup::Ineligible>)> = vec![
        (Attrs::default(), 0, None),
        (
            Attrs {
                count: Some(7),
                ..Attrs::default()
            },
            0,
            None,
        ),
        (
            Attrs {
                count: Some(0),
                ..Attrs::default()
            },
            0,
            Some(pickup::Ineligible::Quantity),
        ),
        (
            Attrs {
                count: Some(101),
                ..Attrs::default()
            },
            0,
            Some(pickup::Ineligible::Quantity),
        ),
        (
            Attrs {
                charges: Some(0),
                ..Attrs::default()
            },
            0,
            Some(pickup::Ineligible::Charges),
        ),
        (
            Attrs {
                charges: Some(3),
                ..Attrs::default()
            },
            0,
            Some(pickup::Ineligible::Charges),
        ),
        (
            Attrs {
                action: Some(1),
                ..Attrs::default()
            },
            0,
            Some(pickup::Ineligible::Action),
        ),
        (
            Attrs {
                unique: Some(1),
                ..Attrs::default()
            },
            0,
            Some(pickup::Ineligible::Unique),
        ),
        (
            Attrs {
                door: Some(1),
                ..Attrs::default()
            },
            0,
            Some(pickup::Ineligible::Door),
        ),
        (
            Attrs {
                depot: Some(1),
                ..Attrs::default()
            },
            0,
            Some(pickup::Ineligible::Depot),
        ),
        (
            Attrs {
                teleport: Some((1, 1, 7)),
                ..Attrs::default()
            },
            0,
            Some(pickup::Ineligible::Teleport),
        ),
        (
            Attrs {
                text: Some("text".into()),
                ..Attrs::default()
            },
            0,
            Some(pickup::Ineligible::Text),
        ),
        (
            Attrs {
                description: Some("description".into()),
                ..Attrs::default()
            },
            0,
            Some(pickup::Ineligible::Description),
        ),
        (Attrs::default(), 1, Some(pickup::Ineligible::House)),
    ];
    for (attrs, house, refusal) in cases {
        let mut tile = source.clone();
        tile.house = house;
        tile.items[1].attrs = attrs.clone();
        for contents in [false, true] {
            let mut tile = tile.clone();
            if contents {
                tile.items.push(Item {
                    palette,
                    depth: 1,
                    attrs: Attrs::default(),
                });
            }
            for dropped in [false, true] {
                let mut manifest = bundle.manifest.clone();
                if dropped {
                    manifest
                        .dropped_teleports
                        .push(placement_key(pos, ordinal).expect("key"));
                }
                sector.tiles = vec![tile.clone()];
                let mut facts = BundleFacts::palette(&manifest, fixture::items).expect("facts");
                facts.push(&manifest, &sector, &mut BTreeSet::new());
                facts.finish();
                let wire = facts.base_entry(pos, ordinal, 1).expect("wire");
                assert_eq!(
                    wire.count,
                    attrs
                        .count
                        .filter(|count| (1..=100).contains(count))
                        .unwrap_or(1) as u32
                );
                assert_eq!(wire.sub_type, u32::from(attrs.charges.unwrap_or(0)));
                assert_eq!(wire.bound, dropped || bound(&attrs));
                let exact = pickup::eligibility(
                    &tile,
                    sector.floor,
                    ordinal,
                    true,
                    &manifest.dropped_teleports,
                );
                assert_eq!(facts.pickup_entry(pos, ordinal, 1), exact);
                if !contents && !dropped {
                    assert_eq!(exact.err(), refusal);
                }
            }
        }
    }
}
