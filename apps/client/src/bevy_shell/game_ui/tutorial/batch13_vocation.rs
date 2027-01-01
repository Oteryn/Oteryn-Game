//! The vocation the player picks in the tutorial, on a real session.
use super::Choice;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::Live,
    owner::HostOwner,
};
use bevy::prelude::*;
use oteryn_client_character::bevy_shell::game_ui::tutorial::cards::{Card, Gear, example_gear};
use oteryn_session::{
    test_support::wire::{
        DomainSnapshot,
        tutorial_notices::{self, CAPABILITY_TUTORIAL_NOTICES_V1},
    },
    tutorial_vocation::{
        CAPABILITY_TUTORIAL_VOCATION_V1, COMMAND_TYPE_TUTORIAL_VOCATION, Observation,
    },
};

/// The world and the choice of a vocation, which needs the tutorial's notices.
const CAPABILITIES: [u32; 3] = [
    6,
    CAPABILITY_TUTORIAL_NOTICES_V1,
    CAPABILITY_TUTORIAL_VOCATION_V1,
];
/// The knight's card is the first one.
const KNIGHT: u8 = 1;

fn cards(app: &mut App) -> usize {
    let world = app.world_mut();
    world.query::<&Choice>().iter(world).count()
}

/// Whether all five cards stand in one row inside the screen.
fn one_row(app: &mut App, [width, height]: [u32; 2]) -> bool {
    let world = app.world_mut();
    let screen = Vec2::new(width as f32, height as f32);
    let mut cards: Vec<_> = world
        .query::<(&Card, &ComputedNode, &UiGlobalTransform)>()
        .iter(world)
        .map(|(card, node, at)| (card.0, at.translation - node.size() / 2., node.size()))
        .collect();
    cards.sort_unstable_by_key(|card| card.0);
    let inside = cards.iter().all(|(_, at, size)| {
        size.cmpgt(Vec2::ZERO).all()
            && at.cmpge(Vec2::ZERO).all()
            && (at + size).cmple(screen).all()
    });
    let row = cards
        .windows(2)
        .all(|pair| pair[0].1.y == pair[1].1.y && pair[0].1.x < pair[1].1.x);
    cards.len() == 5 && inside && row
}

/// The vocations whose card has all six example items.
fn gear(app: &mut App) -> Vec<u8> {
    let world = app.world_mut();
    let mut shown: Vec<_> = world
        .query::<(&Gear, &Children)>()
        .iter(world)
        .filter(|(gear, items)| items.len() == example_gear(gear.0).len())
        .map(|(gear, _)| gear.0)
        .collect();
    shown.sort_unstable();
    shown
}

#[test]
fn a_vocation_is_chosen_only_after_the_player_confirms_it() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = Live::new(
                size,
                &CAPABILITIES,
                &[DomainSnapshot {
                    domain_id: tutorial_notices::STATE_DOMAIN_TUTORIAL_NOTICES,
                    revision: 0,
                    snapshot_type: 1,
                    payload: tutorial_notices::TUTORIAL_NOTICES_SNAPSHOT,
                }],
            )?;
            live.server
                .command(1, COMMAND_TYPE_TUTORIAL_VOCATION, &[])?;
            let offer = Observation {
                offered: true,
                chosen: 0,
            };
            live.server.accept(1, &offer.encode().ok_or("offer")?)?;
            live.client.wait("the five cards", |app| cards(app) == 5)?;

            for told in [
                "Resilient Melee Fighter",
                "Sword, Axe and Club",
                "Ice, Earth and Healing Magic",
            ] {
                live.shows(told)?;
            }
            // The five cards stand beside each other on the screen, in their full size.
            live.client
                .wait("the row of cards", |app| one_row(app, size))?;
            assert_eq!(gear(&mut live.client.app), [1, 2, 3, 4, 5]);
            // The sheet of a card rests below it and comes up under the pointer.
            live.client
                .reach("the druid", |app| button_captioned(app, "Select Druid"))?;
            live.client.wait("the druid's examples", |app| {
                let world = app.world_mut();
                let mut sheets = world.query::<(&Name, &Node)>();
                let up = sheets.iter(world).filter(|(name, node)| {
                    name.as_str() == "tutorial.card.sheet" && node.top == px(132.)
                });
                up.count() == 1
            })?;

            // Another card first: a change of mind sends nothing either.
            for card in ["Select Druid", "Select Knight"] {
                live.client.click(card, |app| button_captioned(app, card))?;
            }
            // Only the last card asks to confirm.
            live.client
                .click("Confirm", |app| button_captioned(app, "Confirm"))?;
            // The second command of the session: no choice went out before the confirmation.
            live.server
                .command(2, COMMAND_TYPE_TUTORIAL_VOCATION, &[KNIGHT])?;
            let chosen = Observation {
                offered: false,
                chosen: KNIGHT,
            };
            live.server.accept(2, &chosen.encode().ok_or("choice")?)?;
            live.client.wait("the cards gone", |app| cards(app) == 0)?;
        }
        Ok(())
    })
}

#[test]
fn a_refused_vocation_leaves_the_hotkey_preset_of_the_player() -> TestResult {
    scenario(|| {
        let mut live = Live::new(
            SIZES[0],
            &CAPABILITIES,
            &[DomainSnapshot {
                domain_id: tutorial_notices::STATE_DOMAIN_TUTORIAL_NOTICES,
                revision: 0,
                snapshot_type: 1,
                payload: tutorial_notices::TUTORIAL_NOTICES_SNAPSHOT,
            }],
        )?;
        {
            let world = live.client.app.world_mut();
            let mut owner = world.non_send_mut::<HostOwner>();
            let hotkeys = &mut owner.settings.preferences;
            hotkeys.add_hotkey_profile("Knight")?;
            hotkeys.select_hotkey_profile("Default")?;
        }
        let preset = |live: &Live| {
            let owner = live.client.app.world().non_send::<HostOwner>();
            owner.settings.preferences.hotkey_contexts.selected.clone()
        };
        live.server
            .command(1, COMMAND_TYPE_TUTORIAL_VOCATION, &[])?;
        let offer = Observation {
            offered: true,
            chosen: 0,
        };
        live.server.accept(1, &offer.encode().ok_or("offer")?)?;
        live.client.wait("the five cards", |app| cards(app) == 5)?;
        for card in ["Select Knight", "Confirm"] {
            live.client.click(card, |app| button_captioned(app, card))?;
        }
        live.server
            .command(2, COMMAND_TYPE_TUTORIAL_VOCATION, &[KNIGHT])?;
        live.server.refuse(2, &[])?;
        live.shows("The server refused the vocation choice")?;
        assert_eq!(preset(&live), "Default");
        Ok(())
    })
}
