//! The vocation the player picks in the tutorial, on a real session.
use super::{
    Choice,
    starter::{StartingItems, starting_items},
};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::Live,
    owner::HostOwner,
};
use bevy::prelude::*;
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
                "You start with:",
            ] {
                live.shows(told)?;
            }
            // Each card draws its items inside the window.
            live.client.wait("the starting items on screen", |app| {
                let world = app.world_mut();
                let mut rows =
                    world.query::<(&StartingItems, &Children, &ComputedNode, &UiGlobalTransform)>();
                let drawn = rows.iter(world).filter(|(card, children, node, place)| {
                    let half = node.size() / 2.;
                    // The first child is the label.
                    children.len() == starting_items(card.0).len() + 1
                        && node.size().x > 0.
                        && place.translation.x + half.x <= size[0] as f32
                        && place.translation.y + half.y <= size[1] as f32
                });
                drawn.count() == 5
            })?;

            // Another card first: a change of mind sends nothing either.
            for card in ["Select Druid", "Select Knight"] {
                live.client.click(card, |app| button_captioned(app, card))?;
            }
            live.client.click("Confirm Knight", |app| {
                button_captioned(app, "Confirm Knight")
            })?;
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
        for card in ["Select Knight", "Confirm Knight"] {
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
