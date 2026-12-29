//! The Loot List menu on an item of a creature's loot, with the player's mouse.
use super::super::{Control, Kind, loot_menu::LootItem};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::{
        cyclopedia_navigation::{Destination, Subject, SubjectButton},
        live_client_tests::batch17_script::{Answer, Played, fault},
    },
};
use bevy::prelude::*;
use oteryn_client_runtime::charm_progression::{
    COMMAND_TYPE_CHARM_PROGRESSION, CharmProgressionOutcome, CharmProgressionReply,
    catalogue::{Card, Page, encode_page, quick_loot},
    charm::CharmView,
    encode_charm_progression_reply,
};
use oteryn_client_ui::quick_loot as loot;
use oteryn_session::test_support::wire::DomainSnapshot;
use std::num::NonZeroU32;

const TOAD: u16 = 9;
const LEG: NonZeroU32 = NonZeroU32::MIN.saturating_add(41);
const LOOT: &str = "Health: 20\r\nLoot (base content chances, before session modifiers):\r\nGold coin: 1-2, 10000 ppm\r\nToad leg: 1-1, 100 ppm\r\n";

fn page(detail: &str) -> Page {
    Page {
        next: None,
        categories: vec!["Amphibic".into()],
        cards: vec![Card {
            race: TOAD,
            name: "Toad".into(),
            category: "Amphibic".into(),
            detail: detail.into(),
            ..Card::default()
        }],
    }
}

fn answer(kind: u32, payload: &[u8]) -> Result<Answer, String> {
    let reply = match (kind, payload) {
        (COMMAND_TYPE_CHARM_PROGRESSION, [255, 4, ..]) => quick_loot::Page {
            catalogue: page(LOOT),
            references: vec![None, Some(LEG)],
        }
        .encode(),
        (COMMAND_TYPE_CHARM_PROGRESSION, [255, ..]) => encode_page(&page("")),
        (COMMAND_TYPE_CHARM_PROGRESSION, [254, ..]) => encode_page(&Page::default()),
        (COMMAND_TYPE_CHARM_PROGRESSION, _) => {
            return encode_charm_progression_reply(&CharmProgressionReply {
                outcome: CharmProgressionOutcome::Query,
                fee_gold: 0,
                bestiary: Vec::new(),
                charms: CharmView {
                    charms: Vec::new(),
                    charm_points_available: 0,
                    minor_charm_echoes_available: 0,
                    assignment_slot_limit: Some(NonZeroU32::MIN),
                },
            })
            .map(Answer::accept)
            .map_err(fault);
        }
        (loot::COMMAND_TYPE_QUICK_LOOT, _) => {
            return loot::encode_quick_loot_result(&loot::QuickLootResult {
                items: Vec::new(),
                committed_corpse_count: None,
            })
            .map(Answer::accept)
            .map_err(fault);
        }
        _ => return Ok(Answer::reject(Vec::new())),
    };
    reply.map(Answer::accept).map_err(fault)
}

fn leg(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &LootItem)>()
        .iter(world)
        .find_map(|(entity, item)| (item.definition == LEG.get()).then_some(entity))
}

fn request(action: loot::QuickLootAction) -> Result<Vec<u8>, String> {
    loot::encode_quick_loot_request(&loot::QuickLootRequest {
        action,
        corpse: None,
        category: None,
        recipient: None,
        recipient_id: None,
        fallback_to_main: false,
        filter_mode: Some(loot::QuickLootFilterMode::Accept),
        filter_definition_ref: Some(LEG.get()),
    })
    .map_err(fault)
}

#[test]
fn a_click_on_a_loot_item_adds_it_to_the_loot_list_and_takes_it_out() -> TestResult {
    scenario(|| {
        // The Accept list is in use and holds another item.
        let filters = [0x08, 2, 0x1a, 1, 43];
        let mut played = Played::new(
            SIZES[1],
            &[
                4,
                6,
                67,
                98,
                199,
                609,
                loot::CAPABILITY_QUICK_LOOT_FILTER_SNAPSHOT_V1,
            ],
            &[DomainSnapshot {
                domain_id: loot::STATE_DOMAIN_QUICK_LOOT,
                revision: 1,
                snapshot_type: loot::SNAPSHOT_TYPE_QUICK_LOOT_FILTERS_V1,
                payload: &filters,
            }],
            answer,
        )?;
        played.open("cyclopedia")?;
        played.client.click("Bestiary", |app| {
            let world = app.world_mut();
            world
                .query::<(Entity, &SubjectButton)>()
                .iter(world)
                .find_map(|(entity, button)| {
                    (button.from == Subject::Character
                        && button.to == Destination::Open(Subject::Bestiary))
                    .then_some(entity)
                })
        })?;
        played.client.option_press("the tile of the toad", |app| {
            let world = app.world_mut();
            world
                .query::<(Entity, &Control)>()
                .iter(world)
                .find_map(|(entity, control)| {
                    (control.kind == Kind::Select(TOAD)).then_some(entity)
                })
        })?;
        for (entry, action) in [
            ("Add to Loot List", loot::QuickLootAction::FilterAdd),
            ("Remove from Loot List", loot::QuickLootAction::FilterRemove),
        ] {
            played.client.option_reach("the toad leg", leg)?;
            played.client.player_right_click("the toad leg", leg)?;
            assert_eq!(played.client.menu_rows(), [entry]);
            played.client.choose(entry)?;
            assert_eq!(
                played.sent(loot::COMMAND_TYPE_QUICK_LOOT)?,
                request(action)?
            );
            played.wait("the answer", |app| {
                let owner = app
                    .world()
                    .non_send::<crate::bevy_shell::owner::HostOwner>();
                owner
                    .play
                    .as_ref()
                    .is_some_and(|play| play.link.quick_loot_panel().pending.is_none())
            })?;
        }
        Ok(())
    })
}
