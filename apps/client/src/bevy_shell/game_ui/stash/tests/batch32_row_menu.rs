//! The right-click menu of the third stash row: quick loot and the Market get that item.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use oteryn_session::{
    market::MarketRow,
    market_details::{self, COMMAND_TYPE_MARKET_DETAILS, Query, Reply, Statistics, encode_query},
    stash::{
        self as wire, COMMAND_TYPE_STASH_INTENT, COMMAND_TYPE_STASH_ROW_ACTION, StashOutcome,
        StashReply, StashRow,
    },
    test_support::wire::{DomainSnapshot, item_view},
};

/// Item views, item moves, the depot, the stash, the Market, quick loot and the row actions.
const CAPABILITIES: [u32; 7] = [4, 6, 37, 62, 63, 98, 591];
const MACE: u32 = 3286;
const MARKET: u64 = 2;
const LOOT_ADD: u64 = 3;
const LOOT_REMOVE: u64 = 4;

/// `browse` of `dispatch-items` (`gameplay_transport/stash.rs`).
fn page() -> Result<Vec<u8>, String> {
    let rows = [
        ("oteryn:item.charged.might_ring", 21),
        ("oteryn:item.weapon.club.battle_hammer", 22),
        ("oteryn:item.weapon.club.mace", 23),
    ]
    .map(|(name, handle)| StashRow {
        handle: [handle; 16],
        definition_key: name.into(),
        definition_revision: "r1".into(),
        quantity: 7,
        migration_required: false,
        stack_maximum: None,
    })
    .to_vec();
    wire::encode_stash_reply(&StashReply {
        outcome: StashOutcome::Opened,
        stowed_quantity: 0,
        transaction: None,
        page: 0,
        has_more: false,
        rows,
    })
    .map_err(fault)
}

/// `gameplay_transport/market/reply.rs` of dispatch-core: a sell offer of five maces.
fn market(payload: &[u8]) -> Result<Vec<u8>, String> {
    let reply = match market_details::decode_query(payload).map_err(fault)? {
        Query::Book { definition, page } => {
            let mut offer = [1; 16];
            offer[6] = 0x70;
            offer[8] = 0x80;
            Reply::Book {
                definition,
                page,
                rows: vec![MarketRow {
                    offer,
                    definition,
                    side: 2,
                    amount: 5,
                    price: 247,
                    state: 1,
                    anonymous: true,
                }],
                has_next: false,
                statistics: Statistics {
                    definition,
                    as_of_us: 2_592_000_000_000,
                    ..Statistics::default()
                },
            }
        }
        Query::Catalogue { page, .. } => Reply::Catalogue {
            items: Vec::new(),
            categories: Vec::new(),
            page,
            has_next: false,
        },
        other @ Query::Statistics { .. } => return Err(format!("{other:?}")),
    };
    market_details::encode_reply(&reply).map_err(fault)
}

/// `row_action` in dispatch's `connection/routing/stash.rs` names the item of the row, or
/// refuses. The first row action is refused.
fn serve(kind: u32, payload: &[u8], refused: &mut bool) -> Result<Answer, String> {
    match kind {
        COMMAND_TYPE_STASH_INTENT => page().map(Answer::accept),
        COMMAND_TYPE_STASH_ROW_ACTION if std::mem::replace(refused, true) => {
            let mace = std::num::NonZeroU32::new(MACE).ok_or("mace")?;
            Ok(Answer::accept(wire::encode_stash_row_result(mace)))
        }
        COMMAND_TYPE_MARKET_DETAILS => market(payload).map(Answer::accept),
        _ => Ok(Answer::reject(Vec::new())),
    }
}

/// The action and the 16 bytes of the third row, written out.
fn intent(action: u64) -> TestResult<Vec<u8>> {
    let mut bytes = vec![8, u8::try_from(action)?, 18, 16];
    bytes.extend([23; 16]);
    Ok(bytes)
}

/// Chooses from the menu of the third row and checks the command.
fn choose(played: &mut Played, caption: &str, action: u64) -> TestResult {
    let third = |app: &mut App| {
        let world = app.world_mut();
        world
            .query::<(Entity, &Row)>()
            .iter(world)
            .find_map(|(entity, row)| (row.0 == [23; 16]).then_some(entity))
    };
    played.client.wait("the stash at rest", |app| {
        Live::play(app).is_some_and(|play| {
            let panel = play.link.stash_panel();
            panel.rows.len() == 3 && !panel.pending
        })
    })?;
    played.client.option_reach("the third row", third)?;
    played.client.player_right_click("the third row", third)?;
    played.press(caption)?;
    assert_eq!(
        played.sent(COMMAND_TYPE_STASH_ROW_ACTION)?,
        intent(action)?,
        "{caption}"
    );
    Ok(())
}

#[test]
fn the_menu_of_the_third_row_names_that_item_to_quick_loot_and_the_market() -> TestResult {
    scenario(|| {
        let book = encode_query(&Query::Book {
            definition: MACE,
            page: 0,
        })
        .map_err(fault)?;
        let inventory =
            item_view::encode_character_inventory(&item_view::CharacterInventory::default())
                .map_err(fault)?;
        let corpse = item_view::encode_open_container(&item_view::OpenContainer::default())
            .map_err(fault)?;
        let domains = [
            (item_view::STATE_DOMAIN_CHARACTER_INVENTORY, &inventory),
            (item_view::STATE_DOMAIN_OPEN_CONTAINER, &corpse),
        ]
        .map(|(domain_id, payload)| DomainSnapshot {
            domain_id,
            revision: 1,
            snapshot_type: 1,
            payload,
        });
        for size in SIZES {
            let mut refused = false;
            let mut played = Played::new(size, &CAPABILITIES, &domains, move |kind, payload| {
                serve(kind, payload, &mut refused)
            })?;
            played.client.press_chord("Ctrl+S")?;
            played.reads("oteryn:item.weapon.club.mace (r1) × 7")?;

            choose(&mut played, "Loot add", LOOT_ADD)?;
            played.reads("Stash row action refused. Refresh the stash and try again.")?;
            choose(&mut played, "Loot add", LOOT_ADD)?;
            played.reads("Item added to the quick-loot filter")?;
            choose(&mut played, "Loot remove", LOOT_REMOVE)?;
            played.reads("Item removed from the quick-loot filter")?;

            choose(&mut played, "Market", MARKET)?;
            // The Market opens on the book of the item: five for 247 gold each.
            played.texts("the offer of the mace", |texts| {
                texts.iter().any(|text| text == "1235")
            })?;
            let mut asked = vec![played.sent(COMMAND_TYPE_MARKET_DETAILS)?];
            asked.extend(played.unread(COMMAND_TYPE_MARKET_DETAILS));
            asked.retain(|query| {
                !matches!(
                    market_details::decode_query(query),
                    Ok(Query::Catalogue { .. })
                )
            });
            assert_eq!(asked, std::slice::from_ref(&book));
            assert!(played.unread(COMMAND_TYPE_STASH_ROW_ACTION).is_empty());
        }
        Ok(())
    })
}
