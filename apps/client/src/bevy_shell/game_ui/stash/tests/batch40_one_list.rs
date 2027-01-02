//! The stash as one list: the wheel brings the last item, and no page button stands below it.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::batch17_script::{Answer, Played, fault, visible_texts},
};
use bevy::ui_widgets::{Scrollbar, ScrollbarDragState};
use oteryn_session::{
    stash::{self as wire, COMMAND_TYPE_STASH_INTENT, StashOutcome, StashReply, StashRow},
    test_support::wire::{DomainSnapshot, item_view},
};

const CAPABILITIES: [u32; 5] = [4, 6, 37, 62, 591];
/// The server sends 32 rows at a time.
const PAGE: u32 = 32;
const ITEMS: u32 = 420;

fn page(payload: &[u8]) -> Result<Vec<u8>, String> {
    let (intent, _) = wire::decode_stash_query(payload).map_err(fault)?;
    let first = intent.page * PAGE;
    let end = (first + PAGE).min(ITEMS);
    let rows = (first..end)
        .map(|index| {
            let mut handle = [0; 16];
            handle[..4].copy_from_slice(&(index + 1).to_le_bytes());
            StashRow {
                marketable: None,
                handle,
                definition_key: format!("oteryn:item.test.{index}"),
                definition_revision: "r1".into(),
                quantity: 7,
                migration_required: false,
                stack_maximum: None,
            }
        })
        .collect();
    wire::encode_stash_reply(&StashReply {
        outcome: StashOutcome::Opened,
        stowed_quantity: 0,
        transaction: None,
        page: intent.page,
        has_more: end < ITEMS,
        rows,
    })
    .map_err(fault)
}

fn rows(app: &mut App) -> u32 {
    let world = app.world_mut();
    let count = world.query::<&Row>().iter(world).count();
    u32::try_from(count).unwrap_or(u32::MAX)
}

fn list(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<Entity, With<read_on::List>>()
        .iter(world)
        .next()
}

/// The stash as Ctrl+S opens it, with its first page.
fn opened(size: [u32; 2]) -> TestResult<Played> {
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
    let mut played = Played::new(size, &CAPABILITIES, &domains, |kind, payload| {
        if kind == COMMAND_TYPE_STASH_INTENT {
            page(payload).map(Answer::accept)
        } else {
            Ok(Answer::reject(Vec::new()))
        }
    })?;
    played.client.press_chord("Ctrl+S")?;
    played.wait("the first rows", |app| rows(app) >= PAGE)?;
    Ok(played)
}

/// The thumb beside the pictures.
fn thumb(app: &mut App) -> Option<Entity> {
    let list = list(app)?;
    let world = app.world_mut();
    world
        .query::<(&Scrollbar, &Children)>()
        .iter(world)
        .find(|(bar, _)| bar.target == list)
        .and_then(|(_, children)| children.first().copied())
}

#[test]
fn the_wheel_reads_the_whole_stash_without_a_page_button() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size)?;
            for _ in 0..30 {
                for _ in 0..60 {
                    played.client.app.update();
                }
                if rows(&mut played.client.app) == ITEMS {
                    break;
                }
                played.client.wheel_over("the stash", list, -5.)?;
            }
            played.wait("every row", |app| rows(app) == ITEMS)?;
            let texts = visible_texts(&mut played.client.app);
            assert!(
                !texts
                    .iter()
                    .any(|text| text.starts_with("Page ") || text == "Next" || text == "Previous"),
                "{texts:?}"
            );
        }
        Ok(())
    })
}

#[test]
fn the_next_rows_do_not_take_the_scrollbar_from_the_pointer() -> TestResult {
    scenario(|| {
        let mut played = opened(SIZES[0])?;
        let settle = |played: &mut Played| {
            for _ in 0..60 {
                played.client.app.update();
            }
            rows(&mut played.client.app)
        };
        let mut first = settle(&mut played);
        loop {
            let now = settle(&mut played);
            if now == first {
                break;
            }
            first = now;
        }
        assert!(first < ITEMS);
        let (held, place) = played.client.shown("the scrollbar", thumb)?;
        let (_, pictures) = played.client.shown("the stash", list)?;
        let end = Vec2::new(place.center().x, pictures.max.y);
        played.client.hold_drag_to(("the scrollbar", thumb), end)?;
        assert_eq!(settle(&mut played), first);
        let drag = played.client.app.world().get::<ScrollbarDragState>(held);
        assert!(drag.is_some_and(|drag| drag.dragging), "the drag went on");

        played.client.drop_held()?;
        played.wait("the next rows", |app| rows(app) > first)?;
        Ok(())
    })
}
