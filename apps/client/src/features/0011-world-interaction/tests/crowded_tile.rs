//! Ten things and a creature on one tile: a click reaches the thing the server means, also after
//! the server took one of them away.
use super::super::use_receipts::served_view::{self, BUNDLE, Served, actor, on_large_stack};
use super::*;
use oteryn_input_actions::Modifier;

const PARCEL: u16 = 3503;

/// The ground and a parcel for each of `ordinals`.
fn things(ordinals: impl IntoIterator<Item = u8>) -> Vec<(u8, u16)> {
    std::iter::once((0, 101))
        .chain(ordinals.into_iter().map(|ordinal| (ordinal, PARCEL)))
        .collect()
}

/// The player uses what is on top or selected; returns which thing the server is told to use.
fn used(served: &mut Served, view: &mut PlayView, link: &PlayLink) -> Result<u8, Error> {
    let spot = TileCoord::new(SPOT.x, SPOT.y);
    assert!(view.modifier_click(spot, link, Modifier::Control));
    let reply = encode_use_result(UseDisposition::Committed).map_err(debug)?;
    let sent = served.answer(COMMAND_TYPE_USE_INTENT, &reply)?;
    for ordinal in 0..10_u8 {
        let mut placement = BUNDLE.to_vec();
        placement.extend((0x0065_0064_0700_u64 | u64::from(ordinal)).to_be_bytes());
        let intent = encode_item_use_intent(&UseIntent {
            target: UseTarget::WorldObject(WorldObjectTarget {
                placement,
                expected_revision: 1,
            }),
            use_with: None,
            use_with_map_item: None,
            use_with_position: None,
        })
        .map_err(debug)?;
        if sent == intent {
            // No menu opens while the server works on the use.
            served.tick_until("the use", view, link, |view| {
                view.world_context(spot, link).is_some()
            })?;
            return Ok(ordinal);
        }
    }
    Err(format!("the player used something else: {sent:?}").into())
}

/// The server replaces the tile; returns once the thing `gone` is not on it any more.
fn take_away(
    served: &mut Served,
    view: &mut PlayView,
    link: &PlayLink,
    gone: u8,
    left: Vec<(u8, u16)>,
) -> Result<(), Error> {
    served.send_map(OWN, 7, vec![served_view::tile(SPOT, &left)])?;
    served.tick_until("the smaller stack", view, link, |view| {
        !view.ground_items.iter().any(|target| {
            matches!(target.item, Some(GroundItem::Map { item, .. })
                if matches!(item.origin, MapOrigin::BaseOrdinal { ordinal, .. } if ordinal == gone))
        })
    })
}

#[test]
fn a_crowded_tile_keeps_its_order_when_a_thing_leaves() -> Result<(), Error> {
    fn scenario() -> Result<(), Error> {
        let spot = TileCoord::new(SPOT.x, SPOT.y);
        let stack = served_view::tile(SPOT, &things(1..=9));
        let (mut served, mut view, link) = Served::join(vec![stack], 7)?;
        let rat = actor(5, spatial::EntityKind::Creature, SPOT, 100);
        served.send_actors(OWN, vec![rat], Vec::new())?;
        let creature_on_top = |view: &PlayView| {
            view.world_context(spot, &link)
                .is_some_and(|menu| menu.target == Target::Creature(rat.entity))
        };
        served.tick_until("the creature", &mut view, &link, creature_on_top)?;
        assert_eq!(used(&mut served, &mut view, &link)?, 9, "the top of ten");

        take_away(&mut served, &mut view, &link, 9, things(1..=8))?;
        assert_eq!(used(&mut served, &mut view, &link)?, 8, "without the top");

        let left = things((1..=8).filter(|ordinal| *ordinal != 4));
        take_away(&mut served, &mut view, &link, 4, left)?;
        // Each cycling click selects the next thing below, and the last one leads to the top.
        for expected in [8, 7, 6, 5, 3, 2, 1, 8] {
            assert!(view.modifier_click(spot, &link, Modifier::Super));
            assert_eq!(used(&mut served, &mut view, &link)?, expected);
            assert!(creature_on_top(&view), "the creature stands on the stack");
        }
        Ok(())
    }
    on_large_stack(scenario)
}
