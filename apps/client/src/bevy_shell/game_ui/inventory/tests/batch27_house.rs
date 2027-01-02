//! An item dropped on a tile of a house that does not let the player move items.
use super::batch12_contents::{BACKPACK, cell, join, reads, shown, single, window};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::Live,
};
use oteryn_renderer::TileCoord;
use oteryn_session::{
    item_movement::WorldTilePosition,
    test_support::wire::{
        item_view::{
            COMMAND_TYPE_ITEM_MOVE_INTENT, ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome,
            ItemMoveSelection, encode_item_move_intent_for, encode_item_move_result,
        },
        refusal_detail::{
            CAPABILITY_HOUSE_ITEM_MOVE_REFUSAL_V1, CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail,
            append_refusal_detail,
        },
    },
};

const REFUSALS: [u32; 2] = [
    CAPABILITY_REFUSAL_DETAIL_V1,
    CAPABILITY_HOUSE_ITEM_MOVE_REFUSAL_V1,
];
const ITEM: u64 = 11;
/// Two steps from the player, on a free tile.
const TILE: TileCoord = TileCoord { x: 98, y: 100 };

/// Drops the item on the tile and answers as `item_move.rs` of the dispatch does for a move
/// that the access list of the house (`HouseAccess`) or another rule refuses.
fn drop_and_refuse(live: &mut Live, id: u64, detail: Option<RefusalDetail>) -> TestResult {
    live.client
        .drag_to_tile(("the item", |app| cell(app, ITEM)), TILE)?;
    let intent = encode_item_move_intent_for(
        &ItemMoveIntent {
            source: ITEM.try_into()?,
            destination: ItemMoveDestination::Ground(WorldTilePosition {
                x: TILE.x,
                y: TILE.y,
                floor: 7,
            }),
        },
        ItemMoveSelection {
            equip_drop: true,
            container_tree: true,
            ..Default::default()
        },
    )
    .map_err(|error| format!("{error:?}"))?;
    live.server
        .command(id, COMMAND_TYPE_ITEM_MOVE_INTENT, &intent)?;
    let mut result =
        encode_item_move_result(ItemMoveOutcome::Rejected).map_err(|error| format!("{error:?}"))?;
    append_refusal_detail(&mut result, &REFUSALS, detail);
    live.server.accept(id, &result)
}

#[test]
fn an_item_dropped_in_a_closed_house_stays_and_the_house_is_named() -> TestResult {
    const HOUSE: &str = "You are not invited to move items in this house.";
    const GENERAL: &str = "Sorry, not possible.";
    scenario(|| {
        for size in SIZES {
            let mut live = join(
                size,
                &REFUSALS,
                vec![window(4, BACKPACK, single(&[ITEM])?)?],
            )?;
            live.client
                .wait("the item", |app| shown(app, 4) == [ITEM])?;

            drop_and_refuse(&mut live, 1, Some(RefusalDetail::HouseItemMoveDenied))?;
            live.client
                .wait("the reason of the house", |app| reads(app, HOUSE))?;
            assert!(!reads(&mut live.client.app, GENERAL));
            assert_eq!(shown(&mut live.client.app, 4), [ITEM]);

            // The item is free again, and a refusal without a reason does not name the house.
            drop_and_refuse(&mut live, 2, None)?;
            live.client
                .wait("the general reason", |app| reads(app, GENERAL))?;
            assert!(!reads(&mut live.client.app, HOUSE));
            assert_eq!(shown(&mut live.client.app, 4), [ITEM]);
        }
        Ok(())
    })
}
