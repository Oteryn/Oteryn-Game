//! The imbuing shrine opened, filled in and clicked over a real session.
use super::super::{super::projection::ItemArtwork, Control, Kind};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::{
        item_facts::pictures_in,
        live_client_tests::{Live, batch36_layout::SCREENS},
        parts::HoverText,
    },
};
use bevy::prelude::*;
use oteryn_session::{
    CharacterInventory, ItemEntry, ItemHandle,
    test_support::wire::{
        DomainSnapshot,
        imbuement::{
            self, AppliedImbuement, CAPABILITY_IMBUE_V1, COMMAND_TYPE_IMBUEMENT, ImbuementAction,
            ImbuementOffer, ImbuementReply, ImbuementRequest, ImbuementResult, ImbuementWindow,
        },
        imbuement_details::{
            AffordabilityReply, CAPABILITY_IMBUEMENT_AFFORDABILITY_V1,
            CAPABILITY_IMBUEMENT_DETAILS_V1, COMMAND_TYPE_IMBUEMENT_AFFORDABILITY,
            COMMAND_TYPE_IMBUEMENT_PROTECTION, IMBUEMENT_PROTECTION_REFUSAL, Material, Quote,
            Reply, encode_query,
        },
        item_view,
    },
};

const SWORD: u64 = 71;
const SCROLL: u64 = 72;
/// The client id of the blank imbuement scroll.
const BLANK_SCROLL: u16 = 51_442;
const STRIKE: u8 = 1;
const VAMPIRISM: u8 = 11;

fn entry(handle: u64, appearance_id: u16) -> TestResult<ItemEntry> {
    Ok(ItemEntry {
        appearance_id,
        handle: handle.try_into()?,
        item_definition_ref: 3280.try_into()?,
        count: 1.try_into()?,
        sub_type: 0,
    })
}

/// The shrine is open; the backpack holds a sword and a blank scroll.
fn open(size: [u32; 2], further: &[u32]) -> TestResult<Live> {
    let inventory = item_view::encode_character_inventory_with_appearances(
        &CharacterInventory {
            main_backpack: Some(entry(70, 0)?),
            entries: vec![entry(SWORD, 0)?, entry(SCROLL, BLANK_SCROLL)?],
            equipment: Vec::new(),
        },
        true,
        true,
    )
    .map_err(|error| format!("{error:?}"))?;
    let corpse = item_view::encode_open_container(&item_view::OpenContainer::default())
        .map_err(|error| format!("{error:?}"))?;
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
    // Item views, moves and worn items; the scroll is known by its appearance.
    let mut capabilities = vec![
        4,
        6,
        12,
        CAPABILITY_IMBUE_V1,
        item_view::CAPABILITY_ITEM_APPEARANCE_V1,
    ];
    capabilities.extend(further);
    capabilities.sort_unstable();
    Live::opened_by(size, "imbuing", &capabilities, &domains)
}

fn press(live: &mut Live, caption: &str) -> TestResult {
    live.client
        .option_press(caption, |app| button_captioned(app, caption))
}

/// The next command is this action with the item.
fn asks(live: &mut Live, kind: u32, item: u64, action: ImbuementAction) -> TestResult<u64> {
    let request = ImbuementRequest {
        item: ItemHandle::new(item).ok_or("the item")?,
        action,
    };
    let payload =
        imbuement::encode_imbuement_request(&request).map_err(|error| format!("{error:?}"))?;
    live.asks_for(&format!("{request:?}"), kind, &payload)
}

/// `dispatch-progression`, `gameplay_transport/imbuement.rs`, answers with this frame; only a
/// query has a window.
fn answers(
    live: &mut Live,
    id: u64,
    result: ImbuementResult,
    window: Option<ImbuementWindow>,
) -> TestResult {
    let reply = ImbuementReply { result, window };
    let payload =
        imbuement::encode_imbuement_reply(&reply).map_err(|error| format!("{error:?}"))?;
    live.server.accept(id, &payload)
}

/// The prices are those of `rulesets/items/imbuements/catalogue.json`.
const fn offer(family: u8, tier: u8) -> ImbuementOffer {
    ImbuementOffer {
        family,
        tier,
        gold: if tier == 1 { 7500 } else { 250_000 },
        requires_premium: tier != 1,
    }
}

const OFFERS: [ImbuementOffer; 3] = [offer(STRIKE, 1), offer(VAMPIRISM, 1), offer(VAMPIRISM, 3)];

/// These imbuements by slot, family and tier, each for the full twenty hours.
fn window(slot_count: u8, applied: &[(u8, u8, u8)]) -> Option<ImbuementWindow> {
    Some(ImbuementWindow {
        slot_count,
        applied: applied
            .iter()
            .map(|(slot, family, tier)| AppliedImbuement {
                slot: *slot,
                family: *family,
                tier: *tier,
                remaining_ms: 72_000_000,
            })
            .collect(),
        offers: OFFERS.to_vec(),
        clear_gold: 15_000,
    })
}

/// The button of the item in the open list; its caption does not matter.
fn listed(app: &mut App, item: u64) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find_map(|(entity, control)| match control.kind {
            Kind::Item(found) => (ItemHandle::new(item) == Some(found)).then_some(entity),
            _ => None,
        })
}

/// Clicks the item in the list, where the other item must be missing.
fn pick(live: &mut Live, item: u64, other: u64) -> TestResult {
    live.client
        .wait("the list of items", |app| listed(app, item).is_some())?;
    assert!(
        listed(&mut live.client.app, other).is_none(),
        "{other} beside {item}"
    );
    let shown = listed(&mut live.client.app, item).ok_or("the item in the list")?;
    assert_eq!(pictures_in(&live.client.app, shown).len(), 1, "its picture");
    live.client
        .option_press("the item", |app| listed(app, item))
}

/// Picks the sword, whose first slot holds a Strike.
fn pick_sword(live: &mut Live) -> TestResult {
    press(live, "Pick Item")?;
    pick(live, SWORD, SCROLL)?;
    let id = asks(live, COMMAND_TYPE_IMBUEMENT, SWORD, ImbuementAction::Query)?;
    answers(live, id, ImbuementResult::Ok, window(3, &[(0, STRIKE, 1)]))?;
    live.shows("Slot 1: family Strike, tier 1, 72000 seconds left")
}

#[test]
fn vampirism_goes_into_slot_two_for_its_price_and_is_cleared_again() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = open(size, &[])?;
            pick_sword(&mut live)?;
            // The first slot is chosen and occupied: its imbuement, its time and Clear alone.
            live.shows("Clear Imbuement \"Strike\"")?;
            live.shows("Basic Strike")?;
            live.shows("20h 0min")?;
            assert!(button_captioned(&mut live.client.app, "Imbue").is_none());
            press(&mut live, "Slot 2: empty")?;
            // An empty slot opens on the first level.
            live.shows("Vampirism — tier 1")?;
            press(&mut live, "Powerful")?;
            press(
                &mut live,
                "Vampirism — tier 3 — 250000 gold (premium required)",
            )?;
            live.shows("Apply total: 250000 gold + required materials (premium required)")?;
            for result in [ImbuementResult::InsufficientFunds, ImbuementResult::Ok] {
                press(&mut live, "Imbue")?;
                live.shows(
                    "Apply Vampirism tier 3 to the selected item, slot 2? This consumes the \
                     required materials and 250000 gold.",
                )?;
                press(&mut live, "Confirm imbuing")?;
                let apply = ImbuementAction::Apply {
                    slot: 1,
                    imbuement: 2,
                };
                let id = asks(&mut live, COMMAND_TYPE_IMBUEMENT, SWORD, apply)?;
                answers(&mut live, id, result, None)?;
                if result == ImbuementResult::InsufficientFunds {
                    live.shows("Insufficient funds")?;
                }
            }

            // The new slots are asked for without a click.
            let id = asks(
                &mut live,
                COMMAND_TYPE_IMBUEMENT,
                SWORD,
                ImbuementAction::Query,
            )?;
            let filled = window(3, &[(0, STRIKE, 1), (1, VAMPIRISM, 3)]);
            answers(&mut live, id, ImbuementResult::Ok, filled)?;
            live.shows("Imbuement operation succeeded.")?;
            let slot = "Slot 2: family Vampirism, tier 3, 72000 seconds left";
            live.shows(&format!("> {slot}"))?;
            press(&mut live, "Clear slot…")?;
            live.shows(&format!("Clear {slot} for 15000 gold?"))?;
            press(&mut live, "Confirm clear")?;
            let id = asks(
                &mut live,
                COMMAND_TYPE_IMBUEMENT,
                SWORD,
                ImbuementAction::Clear { slot: 1 },
            )?;
            answers(&mut live, id, ImbuementResult::Ok, None)?;
            let id = asks(
                &mut live,
                COMMAND_TYPE_IMBUEMENT,
                SWORD,
                ImbuementAction::Query,
            )?;
            let cleared = window(3, &[(0, STRIKE, 1)]);
            answers(&mut live, id, ImbuementResult::Ok, cleared)?;
            live.shows("Imbuement operation succeeded.")?;
            live.shows("Slot 2: empty")?;
        }
        Ok(())
    })
}

#[test]
fn a_blank_scroll_is_inscribed_with_the_chosen_imbuement() -> TestResult {
    scenario(|| {
        let mut live = open(SIZES[0], &[])?;
        press(&mut live, "Imbue Scroll")?;
        pick(&mut live, SCROLL, SWORD)?;
        let id = asks(
            &mut live,
            COMMAND_TYPE_IMBUEMENT,
            SCROLL,
            ImbuementAction::Query,
        )?;
        answers(&mut live, id, ImbuementResult::Ok, window(1, &[]))?;
        press(&mut live, "Powerful")?;
        press(
            &mut live,
            "Vampirism — tier 3 — 250000 gold (premium required)",
        )?;
        press(&mut live, "Inscribe")?;
        live.shows(
            "Inscribe Vampirism tier 3 onto the blank imbuement scroll? This consumes the blank \
             scroll, required materials and 250000 gold.",
        )?;
        press(&mut live, "Confirm inscription")?;
        let id = asks(
            &mut live,
            COMMAND_TYPE_IMBUEMENT,
            SCROLL,
            ImbuementAction::Apply {
                slot: 0,
                imbuement: 2,
            },
        )?;
        answers(&mut live, id, ImbuementResult::Ok, None)?;
        live.shows("Imbuement scroll created.")
    })
}

/// The quote of an offer; its recipe is one of the materials of the catalogue.
fn quote(offer: &ImbuementOffer) -> Quote {
    Quote {
        family: offer.family,
        tier: offer.tier,
        gold: offer.gold,
        requires_premium: offer.requires_premium,
        recipe_available: true,
        success_percent: 100,
        materials: vec![Material {
            definition_key: "oteryn:item.tibia.i9685".into(),
            quantity: 25,
        }],
    }
}

#[test]
fn protection_is_asked_for_slot_two_and_its_refusal_shown() -> TestResult {
    scenario(|| {
        let mut live = open(
            SIZES[0],
            &[
                CAPABILITY_IMBUEMENT_DETAILS_V1,
                CAPABILITY_IMBUEMENT_AFFORDABILITY_V1,
            ],
        )?;
        pick_sword(&mut live)?;
        let item = ItemHandle::new(SWORD).ok_or("the item")?;
        let id = live.asks_for(
            "the materials and the gold",
            COMMAND_TYPE_IMBUEMENT_AFFORDABILITY,
            &encode_query(item),
        )?;
        // `gameplay_transport/imbuement_details.rs` compares the gold of the Character.
        let details = Reply {
            item,
            quotes: OFFERS.iter().map(quote).collect(),
        };
        let reply = AffordabilityReply::from_funds(details, 10_000)
            .encode()
            .map_err(|error| format!("{error:?}"))?;
        live.server.accept(id, &reply)?;
        press(&mut live, "Slot 2: empty")?;
        live.shows("Vampirism — tier 1 — 7500 gold — 100% success — Gold cost covered")?;
        press(&mut live, "Powerful")?;
        press(
            &mut live,
            "Vampirism — tier 3 — 250000 gold — 100% success — Insufficient gold (premium required)",
        )?;
        live.client.wait("the name of the teeth", |app| {
            let world = app.world_mut();
            world
                .query::<&HoverText>()
                .iter(world)
                .any(|text| text.0 == "25 × Vampire Teeth")
        })?;
        live.client.wait("the picture of the teeth", |app| {
            let world = app.world_mut();
            world
                .query::<&ItemArtwork>()
                .iter(world)
                .any(|artwork| artwork.key.0 == 9685)
        })?;
        press(&mut live, "Request protection")?;
        let id = asks(
            &mut live,
            COMMAND_TYPE_IMBUEMENT_PROTECTION,
            SWORD,
            ImbuementAction::Apply {
                slot: 1,
                imbuement: 2,
            },
        )?;
        // `routing/imbuement_details.rs` refuses every such request with this text.
        live.server
            .refuse(id, IMBUEMENT_PROTECTION_REFUSAL.as_bytes())?;
        live.shows("Sorry, not possible.")
    })
}

#[test]
fn the_shrine_window_has_the_sizes_of_the_original() -> TestResult {
    scenario(|| {
        for size in SCREENS {
            let mut live = open(size, &[])?;
            live.measures("imbuing.window", 740., 392.)?;
            live.measures("itemOrScrollPanel", 708., 93.)?;
            pick_sword(&mut live)?;
            let window = live.measures("imbuing.window", 740., 506.)?;
            let item = live.measures("itemOrScrollPanel", 708., 95.)?;
            live.measures("clearImbuementPanel", 708., 161.)?;
            live.texts_fit("imbuing.window")?;
            press(&mut live, "Slot 2: empty")?;
            let quality = live.measures("qualityAndImbuementPanel", 708., 161.)?;
            let action = live.measures("imbuementReqPanel", 708., 143.)?;
            for (upper, lower) in [(item, quality), (quality, action)] {
                assert!((lower.min.y - upper.max.y - 10.).abs() <= 1., "{size:?}");
            }
            assert!((item.min.y - window.min.y - 29.).abs() <= 1., "{size:?}");
            let gold = live.measures("gold", 104., 20.)?;
            assert!((window.max.y - gold.max.y - 16.).abs() <= 1., "{size:?}");
            for (caption, wide, high) in [
                ("> Basic", 144., 37.),
                ("Powerful", 144., 37.),
                ("Imbue", 128., 66.),
                ("Clear slot…", 128., 66.),
                ("Close", 43., 20.),
            ] {
                let button = live
                    .client
                    .shown(caption, |app| button_captioned(app, caption))?
                    .1;
                assert!(
                    (button.size() - Vec2::new(wide, high)).abs().max_element() <= 1.,
                    "{size:?} {caption} {button:?}"
                );
            }
            live.texts_fit("imbuing.window")?;
        }
        Ok(())
    })
}
