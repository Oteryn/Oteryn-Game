//! The right-click menu of the third stash row: quick loot and the Market get that item.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use bevy::input::{ButtonState, keyboard::Key};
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
/// The price hint of a row under the pointer asks for its item by itself (`stash/prices.rs`).
const INSPECT: u64 = 1;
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
        // The price hint reads the average of the item.
        Query::Statistics { definition } => Reply::Statistics(Statistics {
            definition,
            as_of_us: 2_592_000_000_000,
            ..Statistics::default()
        }),
    };
    market_details::encode_reply(&reply).map_err(fault)
}

/// `row_action` in dispatch's `connection/routing/stash.rs` names the item of the row, or
/// refuses. The first choice from the menu is refused; a price hint does not count.
fn serve(kind: u32, payload: &[u8], refused: &mut bool) -> Result<Answer, String> {
    match kind {
        COMMAND_TYPE_STASH_INTENT => page().map(Answer::accept),
        COMMAND_TYPE_STASH_ROW_ACTION if hint(payload) || std::mem::replace(refused, true) => {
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

/// Whether this row action only asks for the item of a price hint.
fn hint(payload: &[u8]) -> bool {
    payload.first() == Some(&8)
        && payload
            .get(1)
            .is_some_and(|code| u64::from(*code) == INSPECT)
}

/// The next choice from a row menu, past the price hints.
fn chosen(played: &mut Played) -> TestResult<Vec<u8>> {
    loop {
        let sent = played.sent(COMMAND_TYPE_STASH_ROW_ACTION)?;
        if !hint(&sent) {
            return Ok(sent);
        }
    }
}

/// The client with the stash open on the three rows.
fn open(size: [u32; 2]) -> TestResult<Played> {
    let inventory =
        item_view::encode_character_inventory(&item_view::CharacterInventory::default())
            .map_err(fault)?;
    let corpse =
        item_view::encode_open_container(&item_view::OpenContainer::default()).map_err(fault)?;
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
    let mut refused = false;
    let mut played = Played::new(size, &CAPABILITIES, &domains, move |kind, payload| {
        serve(kind, payload, &mut refused)
    })?;
    played.client.press_chord("Ctrl+S")?;
    played.reads("mace × 7")?;
    Ok(played)
}

fn third(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Row)>()
        .iter(world)
        .find_map(|(entity, row)| (row.0 == [23; 16]).then_some(entity))
}

/// Waits for the server's answers and scrolls to the third row.
fn at_rest(played: &mut Played) -> TestResult {
    played.client.wait("the stash at rest", |app| {
        Live::play(app).is_some_and(|play| {
            let panel = play.link.stash_panel();
            panel.rows.len() == 3 && !panel.pending
        })
    })?;
    played.client.option_reach("the third row", third)
}

/// Chooses from the menu of the third row and checks the command.
fn choose(played: &mut Played, caption: &str, action: u64) -> TestResult {
    at_rest(played)?;
    played.client.player_right_click("the third row", third)?;
    played.client.choose(caption)?;
    assert_eq!(chosen(played)?, intent(action)?, "{caption}");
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
        for size in SIZES {
            let mut played = open(size)?;

            choose(&mut played, "Add to Loot List", LOOT_ADD)?;
            played.reads("Stash row action refused. Refresh the stash and try again.")?;
            choose(&mut played, "Add to Loot List", LOOT_ADD)?;
            played.reads("Item added to the quick-loot filter")?;
            choose(&mut played, "Remove from Loot List", LOOT_REMOVE)?;
            played.reads("Item removed from the quick-loot filter")?;

            choose(&mut played, "Show in Market", MARKET)?;
            // The Market opens on the book of the item: five for 247 gold each.
            played.texts("the offer of the mace", |texts| {
                texts.iter().any(|text| text == "1235")
            })?;
            let mut asked = vec![played.sent(COMMAND_TYPE_MARKET_DETAILS)?];
            asked.extend(played.unread(COMMAND_TYPE_MARKET_DETAILS));
            asked.retain(|query| {
                !matches!(
                    market_details::decode_query(query),
                    Ok(Query::Catalogue { .. } | Query::Statistics { .. })
                )
            });
            assert_eq!(asked, std::slice::from_ref(&book));
            let mut rest = played.unread(COMMAND_TYPE_STASH_ROW_ACTION);
            rest.retain(|payload| !hint(payload));
            assert!(rest.is_empty(), "{rest:?}");
        }
        Ok(())
    })
}

/// The release of the right button opens the menu and does not withdraw, although the left button
/// presses the row as well.
#[test]
fn a_right_release_beside_a_held_left_button_only_opens_the_row_menu() -> TestResult {
    scenario(|| {
        let mut played = open(SIZES[0])?;
        at_rest(&mut played)?;
        played
            .client
            .hold_left_past_right("the third row", third, true)?;
        let state = played.client.app.world().resource::<State>();
        assert_eq!(state.row_menu, Some([23; 16]));
        assert!(state.amount.is_none(), "the right button withdraws");
        Ok(())
    })
}

/// The menu takes the pointer, so the left button held from before the right click withdraws
/// nothing when it is let go; the menu waits for the choice and Escape closes it alone.
#[test]
fn the_left_release_after_the_row_menu_opened_keeps_the_menu() -> TestResult {
    scenario(|| {
        for right_first in [true, false] {
            let mut played = open(SIZES[0])?;
            at_rest(&mut played)?;
            played
                .client
                .hold_left_past_right("the third row", third, right_first)?;
            for _ in 0..3 {
                played.client.app.update();
            }
            played.client.release_left()?;
            for _ in 0..3 {
                played.client.app.update();
            }
            let state = played.client.app.world().resource::<State>();
            assert_eq!(state.row_menu, Some([23; 16]), "right first: {right_first}");
            assert!(state.amount.is_none(), "right first: {right_first}");
            for state in [ButtonState::Pressed, ButtonState::Released] {
                played.client.key(KeyCode::Escape, Key::Escape, state)?;
            }
            played.client.wait("the closed menu", |app| {
                let state = app.world().resource::<State>();
                state.row_menu.is_none() && state.menu.is_none() && state.panel.is_some()
            })?;
        }
        Ok(())
    })
}
