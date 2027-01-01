//! The docked imbuement tracker over a real session: the hour mark changes its colour band.
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::{
        live_client_tests::{
            Live,
            batch23_answers::{join, text_where, toolbar},
        },
        parts::probe,
    },
    local_art::{Art, LocalArt, tests::write},
};
use bevy::prelude::*;
use oteryn_session::{
    ItemEntry,
    inspection::{
        COMMAND_TYPE_INSPECTION, InspectedItem, Reply, Request, encode_reply, encode_request,
    },
    test_support::wire::{DomainSnapshot, item_view},
};
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

const HELMET: u32 = 42;
const IMBUEMENTS: Art = Art::new("images/imbuing/imbuement-icons.png", 5248, 64);

/// What `gameplay_transport/inspection.rs` of dispatch-items writes for a worn item with one
/// imbuement of this many minutes.
fn inspected(minutes: u32) -> Option<Vec<u8>> {
    encode_reply(&Reply {
        status: 1,
        items: vec![InspectedItem {
            slot: 0,
            definition_ref: HELMET,
            count: 1,
            tier: 0,
            name: "helmet".into(),
            attributes: vec![(
                "Imbuement Slot 1".into(),
                format!(
                    "Basic Void (mana leech), lasts {:02}:{:02}h while fighting.",
                    minutes / 60,
                    minutes % 60
                ),
            )],
        }],
        requests: Vec::new(),
        catalogue: None,
    })
    .ok()
}

/// The colour of the shown text that reads as one of these.
fn colour(app: &mut App, readings: &[&str]) -> Option<Srgba> {
    let entity = text_where(app, |text| readings.contains(&text))?;
    Some(app.world().get::<TextColor>(entity)?.0.to_srgba())
}

#[test]
fn an_imbuement_that_falls_under_an_hour_changes_its_colour_band() -> TestResult {
    scenario(|| {
        assert!(inspected(61).is_some(), "the inspection does not encode");
        let pictures = tempfile::tempdir()?;
        write(pictures.path(), IMBUEMENTS)?;
        for size in SIZES {
            let helmet = ItemEntry {
                appearance_id: 266,
                handle: 7.try_into()?,
                item_definition_ref: HELMET.try_into()?,
                count: 1.try_into()?,
                sub_type: 0,
            };
            let inventory = item_view::encode_character_inventory_with_appearances(
                &item_view::CharacterInventory {
                    main_backpack: None,
                    entries: Vec::new(),
                    equipment: vec![item_view::EquippedItem {
                        slot: item_view::EquipmentSlot::Head,
                        item: helmet,
                    }],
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
            let left = Arc::new(AtomicU32::new(61));
            let served = Arc::clone(&left);
            // Item views, moves, worn items, inspection and item appearances.
            let mut live = join(
                size,
                &[4, 6, 12, 132, 499],
                &domains,
                "tibia.imbuement_tracker",
            )?
            .answered(move |kind, _| {
                (kind == COMMAND_TYPE_INSPECTION)
                    .then(|| inspected(served.load(Ordering::Relaxed)))
                    .flatten()
            });
            live.client
                .app
                .insert_resource(LocalArt::at(pictures.path()));
            live.client.click("the imbuement tracker button", |app| {
                toolbar(app, "tibia.imbuement_tracker")
            })?;
            let over = ["1h01"];
            live.until("the time over an hour", |app| colour(app, &over).is_some())?;
            live.client.scroll_sidebar_to("the imbuement time", |app| {
                text_where(app, |text| over.contains(&text))
            })?;
            let yellow = colour(&mut live.client.app, &over).ok_or("the time vanished")?;
            assert!(
                yellow.red > 0.9 && yellow.green > 0.8 && yellow.blue < 0.5,
                "61 minutes are yellow, not {yellow:?}"
            );

            live.until("the picture of Basic Void", |app| {
                probe::cells(app, IMBUEMENTS).contains(&probe::cell(49, 64))
            })?;

            left.store(59, Ordering::Relaxed);
            live.until("the time under an hour", |app| {
                colour(app, &["59m"]).is_some()
            })?;
            assert!(colour(&mut live.client.app, &over).is_none());
            let red = colour(&mut live.client.app, &["59m"]).ok_or("the time vanished")?;
            assert!(
                red.red > 0.9 && red.green < 0.5 && red.blue < 0.5,
                "59 minutes are red, not {red:?}"
            );

            let query = encode_request(Request::Item(helmet.handle))
                .map_err(|error| format!("{error:?}"))?;
            let sent = live.sent(COMMAND_TYPE_INSPECTION);
            assert!(
                sent.len() >= 2 && sent.iter().all(|payload| *payload == query),
                "{sent:?}"
            );
            keeps_its_place(&mut live.client.app)?;
        }
        Ok(())
    })
}

/// Draws the tracker again below another window of the sidebar: it does not jump to the top.
fn keeps_its_place(app: &mut App) -> TestResult {
    let window = |app: &mut App| {
        let world = app.world_mut();
        let found = (world.query::<(Entity, &Name, &ChildOf)>())
            .iter(world)
            .find(|(_, name, _)| name.as_str() == "imbuement_tracker.window")
            .map(|(entity, _, parent)| (entity, parent.parent()))?;
        let windows = world.get::<Children>(found.1)?;
        let place = windows.iter().position(|window| window == found.0)?;
        Some((found.0, found.1, place))
    };
    let (_, pane, _) = window(app).ok_or("the docked tracker")?;
    let above = app.world_mut().spawn(Node::default()).id();
    app.world_mut()
        .entity_mut(pane)
        .insert_children(0, &[above]);
    let (old, _, place) = window(app).ok_or("the docked tracker")?;
    assert!(place > 0);
    let play = Live::play(app).ok_or("play")?;
    play.link.imbue_tracker_toggle_group(0);
    app.update();
    let (new, _, again) = match window(app) {
        Some(found) => found,
        None => {
            let world = app.world_mut();
            let names = (world.query::<(Entity, &Name, Option<&ChildOf>)>())
                .iter(world)
                .filter(|(_, name, _)| name.as_str().starts_with("imbuement_tracker"))
                .map(|(entity, name, parent)| format!("{entity} {name} {parent:?}"))
                .collect::<Vec<_>>();
            let children = world.get::<Children>(pane).map(|all| all.to_vec());
            let open = Live::play(app).map(|play| play.link.imbue_panel().tracker_open);
            return Err(format!("old {old} pane {pane} {children:?} {names:?} {open:?}").into());
        }
    };
    assert_ne!(old, new, "the window was drawn again");
    assert_eq!(again, place);
    Ok(())
}
