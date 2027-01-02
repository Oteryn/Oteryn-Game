//! What the server refuses is a line on the game map, never a step of the tutorial.
use super::super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::Live,
};
use oteryn_renderer::TileCoord;
use oteryn_session::test_support::wire::{
    DomainSnapshot,
    target_move::{self, TargetMoveIntent},
    tutorial_notices::{self, TutorialNotice},
    world_spatial::ActorPosition,
};

const NO_WAY: &str = "There is no way.";
/// The server's answer to a spell in a protection zone (`composed_admission/spells.rs`).
const PROTECTED: &str = "This action is not permitted in a protection zone.";

fn message(app: &mut App, area: Area) -> Option<(String, Color)> {
    let world = app.world_mut();
    world
        .query::<(&ScreenArea, &Text, &TextColor)>()
        .iter(world)
        .find_map(|(slot, text, colour)| (slot.0 == area).then(|| (text.0.clone(), colour.0)))
}

/// OTClient's `textmessage.lua` shows a failure message white at the bottom of the game map.
#[test]
fn a_click_on_an_unreachable_tile_shows_no_way_at_the_bottom() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = Live::new(
                size,
                &[
                    6,
                    tutorial_notices::CAPABILITY_TUTORIAL_NOTICES_V1,
                    target_move::CAPABILITY_TARGET_MOVE_V1,
                ],
                &[DomainSnapshot {
                    domain_id: tutorial_notices::STATE_DOMAIN_TUTORIAL_NOTICES,
                    revision: 0,
                    snapshot_type: 1,
                    payload: tutorial_notices::TUTORIAL_NOTICES_SNAPSHOT,
                }],
            )?;
            let point = live.client.tile_pixel(TileCoord::new(98, 100))?;
            live.client.click_world(point)?;
            live.client.app.update();
            let walk =
                target_move::encode_target_move_intent(TargetMoveIntent::Walk(ActorPosition {
                    x: 98,
                    y: 100,
                    floor: 7,
                }))
                .map_err(|error| format!("{error:?}"))?;
            live.server
                .command(1, target_move::COMMAND_TYPE_TARGET_MOVE_INTENT, &walk)?;
            // The server's answer to a goal without a path, then the text of it.
            live.server.accept(1, &[8, 2])?;
            let notice = tutorial_notices::encode_tutorial_notice(&TutorialNotice::StatusText(
                NO_WAY.into(),
            ))
            .map_err(|error| format!("{error:?}"))?;
            live.server.push(
                tutorial_notices::STATE_DOMAIN_TUTORIAL_NOTICES,
                0,
                1,
                &notice,
            )?;
            live.client.wait("the refusal on the game map", |app| {
                message(app, Area::Bottom).is_some_and(|(text, _)| text == NO_WAY)
            })?;
            assert_eq!(
                message(&mut live.client.app, Area::Bottom).map(|(_, colour)| colour),
                Some(Color::srgb_u8(240, 240, 240))
            );
            let world = live.client.app.world_mut();
            let tutorial = world
                .query::<&Text>()
                .iter(world)
                .any(|text| text.0.starts_with("Tutorial"));
            assert!(!tutorial, "a refused walk is a tutorial step");

            let notice = tutorial_notices::encode_tutorial_notice(&TutorialNotice::StatusText(
                PROTECTED.into(),
            ))
            .map_err(|error| format!("{error:?}"))?;
            live.server.push(
                tutorial_notices::STATE_DOMAIN_TUTORIAL_NOTICES,
                1,
                1,
                &notice,
            )?;
            live.client
                .wait("the refused spell on the game map", |app| {
                    message(app, Area::Bottom).is_some_and(|(text, _)| text == PROTECTED)
                })?;
            let world = live.client.app.world_mut();
            let tutorial = world
                .query::<&Text>()
                .iter(world)
                .any(|text| text.0.starts_with("Tutorial"));
            assert!(!tutorial, "a refused spell is a tutorial step");
        }
        Ok(())
    })
}
