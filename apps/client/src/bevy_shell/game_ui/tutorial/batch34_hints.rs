//! The hints of the server: each opens its picture, closes, and stays listed in the Compendium.
use super::Choice;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::batch17_script::{Answer, Played, fault},
};
use bevy::prelude::*;
use oteryn_client_character::bevy_shell::game_ui::tutorial::popup::TutorialPicture;
use oteryn_session::{
    test_support::wire::{
        DomainSnapshot,
        tutorial_notices::{
            CAPABILITY_TUTORIAL_NOTICES_V1, STATE_DOMAIN_TUTORIAL_NOTICES,
            TUTORIAL_NOTICES_SNAPSHOT, TutorialNotice, encode_tutorial_notice,
        },
    },
    tutorial_vocation::{
        CAPABILITY_TUTORIAL_VOCATION_V1, COMMAND_TYPE_TUTORIAL_VOCATION, Observation,
    },
};

const KNIGHT: &str = "Knight tutorial: approach a creature and attack with your melee weapon.";
const PALADIN: &str = "Paladin tutorial: equip your distance weapon and attack a creature.";
const SNAPSHOT: DomainSnapshot<'static> = DomainSnapshot {
    domain_id: STATE_DOMAIN_TUTORIAL_NOTICES,
    revision: 0,
    snapshot_type: 1,
    payload: TUTORIAL_NOTICES_SNAPSHOT,
};

/// The delta `emit_notice` of `crates/gameplay/dispatch` sends for a hint of the tutorial rules.
fn hint(played: &mut Played, revision: u64, id: u8) -> TestResult {
    let notice = encode_tutorial_notice(&TutorialNotice::Hint(id)).map_err(fault)?;
    played.push(STATE_DOMAIN_TUTORIAL_NOTICES, revision, 1, notice)
}

/// Waits until exactly this picture is on the screen, and all of its window inside it.
fn picture(played: &mut Played, size: [u32; 2], file: &str) -> TestResult {
    played.wait(file, |app| {
        let world = app.world_mut();
        let shown: Vec<_> = world
            .query::<(&TutorialPicture, &ComputedNode, &UiGlobalTransform)>()
            .iter(world)
            .collect();
        let [(picture, node, at)] = shown.as_slice() else {
            return false;
        };
        let half = node.size() / 2.;
        let end = Vec2::new(size[0] as f32, size[1] as f32);
        picture.0.file == file
            && half.cmpgt(Vec2::ZERO).all()
            && (at.translation - half).cmpge(Vec2::ZERO).all()
            && (at.translation + half).cmple(end).all()
    })
}

fn no_picture(played: &mut Played) -> TestResult {
    played.wait("no tutorial picture", |app| {
        let world = app.world_mut();
        world.query::<&TutorialPicture>().iter(world).count() == 0
    })
}

/// Waits until this is the only text of a hint without a picture.
fn step(played: &mut Played, text: Option<&str>) -> TestResult {
    played.texts("the tutorial box", |texts| {
        texts
            .iter()
            .filter(|text| text.starts_with("Tutorial — Step"))
            .map(String::as_str)
            .eq(text)
    })
}

fn compendium(texts: &[String]) -> Option<&String> {
    texts
        .iter()
        .find(|text| text.contains("Tutorial and server save (Ctrl+Shift+N)"))
}

#[test]
fn a_closed_hint_does_not_return_and_the_compendium_keeps_its_text() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = Played::new(
                size,
                &[6, CAPABILITY_TUTORIAL_NOTICES_V1],
                &[SNAPSHOT],
                |_, _| Ok(Answer::reject(Vec::new())),
            )?;
            hint(&mut played, 0, 3)?;
            picture(
                &mut played,
                size,
                "images/tutorial/hint_03_vocationknight.png",
            )?;
            // The test folder has no pictures: the words stand in their place.
            played.reads(KNIGHT)?;
            played.press("Ok")?;
            no_picture(&mut played)?;

            // The next hint shows alone: the closed one does not return with it.
            hint(&mut played, 1, 4)?;
            picture(
                &mut played,
                size,
                "images/tutorial/hint_04_vocationpaladin.png",
            )?;
            played.press("Ok")?;
            no_picture(&mut played)?;

            played.client.press_chord("CTRL+SHIFT+N")?;
            for caption in ["Useful Info", "Notices"] {
                played
                    .client
                    .click(caption, |app| button_captioned(app, caption))?;
            }
            played.texts("both hints in the Compendium", |texts| {
                let once = |hint| texts.iter().filter(|text| text.contains(hint)).count() == 1;
                compendium(texts).is_some() && once(KNIGHT) && once(PALADIN)
            })?;
            played
                .client
                .click("Close", |app| button_captioned(app, "Close"))?;
            played.texts("the closed Compendium", |texts| compendium(texts).is_none())?;
            no_picture(&mut played)?;

            // A hint that this client does not know keeps its words.
            hint(&mut played, 2, 40)?;
            step(
                &mut played,
                Some("Tutorial — Step 3 of 3\n\nTutorial hint 40: follow the tutorial path."),
            )?;
            no_picture(&mut played)?;
            played.press("Close")?;
            step(&mut played, None)?;
        }
        Ok(())
    })
}

#[test]
fn the_welcome_window_comes_before_the_vocation_cards() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let offer = Observation {
                offered: true,
                chosen: 0,
            };
            let offer = offer.encode().ok_or("offer")?;
            let mut played = Played::new(
                size,
                &[
                    6,
                    CAPABILITY_TUTORIAL_NOTICES_V1,
                    CAPABILITY_TUTORIAL_VOCATION_V1,
                ],
                &[SNAPSHOT],
                move |kind, _| {
                    Ok(if kind == COMMAND_TYPE_TUTORIAL_VOCATION {
                        Answer::accept(offer.clone())
                    } else {
                        Answer::reject(Vec::new())
                    })
                },
            )?;
            let cards = |app: &mut App| {
                let world = app.world_mut();
                world.query::<&Choice>().iter(world).count()
            };
            hint(&mut played, 0, 2)?;
            picture(
                &mut played,
                size,
                "images/tutorial/backdrop_popup_welcometotibia.png",
            )?;
            played.wait("no card behind the welcome", |app| cards(app) == 0)?;
            played.press("Journey On")?;
            no_picture(&mut played)?;
            played.wait("the five cards", |app| cards(app) == 5)?;
        }
        Ok(())
    })
}
