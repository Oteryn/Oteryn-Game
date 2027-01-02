//! The options for loot and private messages on the screen, over the whole client.
use super::super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::Live,
};
use oteryn_session::test_support::wire::{
    DomainSnapshot,
    chat::{self, ChatLine, line_extended},
    zones_nologout::{self, STATE_DOMAIN_SERVER_MESSAGES},
};

const STATUS: &str = "Your depot is full.";
const LOOT: &str = "Loot of a rat: 3 gold coins, a cheese.";

fn in_game(size: [u32; 2]) -> TestResult<Live> {
    let rooms = chat::encode_chat_rooms(chat::ChatRoomSet::default());
    Live::new(
        size,
        &[
            6,
            chat::CAPABILITY_CHAT_V1,
            zones_nologout::CAPABILITY_ZONES_NOLOGOUT_V1,
            line_extended::CAPABILITY_CHAT_PRIVATE_ECHO_V1,
            line_extended::CAPABILITY_CHAT_LINE_SEQUENCE_V1,
            chat::CAPABILITY_CHAT_SYSTEM_MESSAGE_V1,
        ],
        &[
            DomainSnapshot {
                domain_id: chat::STATE_DOMAIN_CHAT,
                revision: 0,
                snapshot_type: chat::SNAPSHOT_TYPE_CHAT_V1,
                payload: &rooms,
            },
            DomainSnapshot {
                domain_id: STATE_DOMAIN_SERVER_MESSAGES,
                revision: 0,
                snapshot_type: 1,
                payload: zones_nologout::SERVER_MESSAGES_EMPTY_SNAPSHOT,
            },
        ],
    )
}

fn status(live: &mut Live, base: u64, text: &str) -> TestResult {
    let payload = zones_nologout::encode_server_message(&ServerMessage::StatusText(text.into()))
        .map_err(|error| format!("{error:?}"))?;
    live.server
        .push(STATE_DOMAIN_SERVER_MESSAGES, base, 1, &payload)
}

fn psst(live: &mut Live) -> TestResult {
    let mut line = chat::encode_chat_line(&ChatLine::Private {
        speaker_name: "Ally".into(),
        text: "psst".into(),
    })
    .map_err(|error| format!("{error:?}"))?;
    line_extended::append_line_sequence(&mut line, 1).map_err(|error| format!("{error:?}"))?;
    live.server.push(
        chat::STATE_DOMAIN_CHAT,
        0,
        chat::DELTA_TYPE_CHAT_LINE_V1,
        &line,
    )
}

fn text(app: &mut App, area: Area) -> String {
    let world = app.world_mut();
    world
        .query::<(&ScreenArea, &Text)>()
        .iter(world)
        .find_map(|(slot, text)| (slot.0 == area).then(|| text.0.clone()))
        .unwrap_or_default()
}

#[test]
fn loot_and_private_messages_leave_the_screen_with_their_own_option_only() -> TestResult {
    scenario(|| {
        for size in SIZES {
            for option in ["game_window.loot", "game_window.private_messages"] {
                let mut live = in_game(size)?;
                live.client.change_options("GameWindow", &[option])?;

                psst(&mut live)?;
                status(&mut live, 0, LOOT)?;
                // The status text comes last, so it proves that the others arrived.
                status(&mut live, 1, STATUS)?;
                let expected = if option == "game_window.loot" {
                    ("Ally: psst", "")
                } else {
                    ("", LOOT)
                };
                let mut seen = Default::default();
                let shown = live.client.wait(option, |app| {
                    seen = [Area::Private, Area::Loot, Area::Bottom].map(|area| text(app, area));
                    let [private, loot, bottom] = &seen;
                    bottom == STATUS && (private.as_str(), loot.as_str()) == expected
                });
                if let Err(error) = shown {
                    return Err(format!("{error}: the screen shows {seen:?}").into());
                }
                // The hidden text does not follow a few frames later.
                for _ in 0..5 {
                    live.client.app.update();
                    for (area, expected) in [(Area::Private, expected.0), (Area::Loot, expected.1)]
                    {
                        assert_eq!(text(&mut live.client.app, area), expected, "{option}");
                    }
                }
            }
        }
        Ok(())
    })
}

/// The server cuts a long report after a comma; only the first part names the creature.
#[test]
fn a_loot_report_in_parts_stays_in_the_loot_text_and_leaves_with_its_option() -> TestResult {
    const PARTS: [&str; 2] = ["Loot of a demon: 11 gold coins,", "an ice rapier."];
    scenario(|| {
        for shown in [true, false] {
            let mut live = in_game(SIZES[0])?;
            if !shown {
                live.client
                    .change_options("GameWindow", &["game_window.loot"])?;
            }
            status(&mut live, 0, PARTS[0])?;
            status(&mut live, 1, PARTS[1])?;
            status(&mut live, 2, STATUS)?;
            live.client
                .wait("the status text", |app| text(app, Area::Bottom) == STATUS)?;
            let expected = if shown {
                PARTS.join(" ")
            } else {
                String::new()
            };
            live.client
                .wait("the loot text", |app| text(app, Area::Loot) == expected)?;
        }
        Ok(())
    })
}

/// The boosted lines of a login stand with the event messages, as OTClient's `centerWhite`, and
/// leave the screen with their own option.
#[test]
fn a_boosted_line_stands_in_the_centre_and_leaves_with_its_option() -> TestResult {
    const BOOSTED: &str = "Today's boosted creature: Rat.";
    scenario(|| {
        for shown in [true, false] {
            let mut live = in_game(SIZES[0])?;
            if !shown {
                live.client
                    .change_options("GameWindow", &["game_window.boosted_messages"])?;
            }
            let mut line = chat::encode_chat_line(&ChatLine::System {
                text: BOOSTED.into(),
            })
            .map_err(|error| format!("{error:?}"))?;
            line_extended::append_line_sequence(&mut line, 1)
                .map_err(|error| format!("{error:?}"))?;
            live.server.push(
                chat::STATE_DOMAIN_CHAT,
                0,
                chat::DELTA_TYPE_CHAT_LINE_V1,
                &line,
            )?;
            status(&mut live, 0, STATUS)?;
            live.client
                .wait("the status text", |app| text(app, Area::Bottom) == STATUS)?;
            let expected = if shown { BOOSTED } else { "" };
            assert_eq!(text(&mut live.client.app, Area::Top), expected);
        }
        Ok(())
    })
}
