//! The console options for messages and lines, and the scrolled history, over the whole client.
use super::super::*;
use super::{
    batch9_channels::{open, ready, shows},
    batch9_server_log::{self, look, party_loot},
};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::Live,
};
use commands::Tab;
use oteryn_client_ui::chat::ChannelTab;
use oteryn_session::test_support::wire::{
    DomainSnapshot,
    chat::{self, ChatLine, ChatSpeaker, ChatSpeechMode, line_extended},
    world_spatial::ActorPosition,
    zones_nologout::{self, STATE_DOMAIN_SERVER_MESSAGES, ServerMessage},
};
use std::{num::NonZeroU64, ops::RangeInclusive};

const SERVER_LOG: Tab = Tab::Channel(ChannelTab::ServerLog);
const LOOT: Tab = Tab::Channel(ChannelTab::Loot);
const STATUS: &str = "Your depot is full.";
const EVENT: &str = "You advanced from level 8 to level 9.";
const OWN_LOOT: &str = "Loot of a rat: 3 gold coins, a cheese.";
const PARTY_LOOT: &str = "Loot of a dragon: a dragon ham, 60 gold coins.";
const LOOKED: &str = "You see Ally (Level 100). He is an elite knight.";
const WARNING: &str = "Orcs are attacking the town!";
/// The page and name of each option, and the only texts it hides from the console. In
/// OTClient's `MessageTypes` loot and look texts belong to `showInfoMessagesInConsole` and a
/// warning to no option; its `displayMessage` keeps party loot in the console when only the
/// text on the screen is off.
const FILTERED: [(&str, &str, &[&str]); 4] = [
    ("Console", "console.status", &[STATUS]),
    ("Console", "console.events", &[EVENT]),
    (
        "Console",
        "console.information",
        &[OWN_LOOT, PARTY_LOOT, LOOKED],
    ),
    ("GameWindow", "game_window.loot", &[]),
];

fn console(size: [u32; 2]) -> TestResult<Live> {
    let rooms = chat::encode_chat_rooms(chat::ChatRoomSet::default());
    let mut live = Live::new(
        size,
        &[
            6,
            chat::CAPABILITY_CHAT_V1,
            zones_nologout::CAPABILITY_ZONES_NOLOGOUT_V1,
            line_extended::CAPABILITY_CHAT_LINE_SEQUENCE_V1,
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
    )?;
    ready(&mut live)?;
    Ok(live)
}

fn send(live: &mut Live, base: u64, message: &ServerMessage) -> TestResult {
    let payload =
        zones_nologout::encode_server_message(message).map_err(|error| format!("{error:?}"))?;
    live.server
        .push(STATE_DOMAIN_SERVER_MESSAGES, base, 1, &payload)
}

#[test]
fn each_console_option_hides_its_own_messages_only() -> TestResult {
    scenario(|| {
        for size in SIZES {
            for (page, option, hidden) in FILTERED {
                let mut live = batch9_server_log::console(size)?;
                live.client.change_options(page, &[option])?;

                look(&mut live, LOOKED).map_err(|error| format!("{option} off: {error}"))?;
                party_loot(&mut live, 0, PARTY_LOOT)?;
                // No option hides the warning, so its line proves that the others arrived.
                for (base, message) in (1..).zip([
                    ServerMessage::StatusText(STATUS.into()),
                    ServerMessage::Advance(EVENT.into()),
                    ServerMessage::StatusText(OWN_LOOT.into()),
                    ServerMessage::Warning(WARNING.into()),
                ]) {
                    send(&mut live, base, &message)?;
                }

                for (tab, listed) in [
                    (&SERVER_LOG, &[STATUS, EVENT, LOOKED, WARNING][..]),
                    (&LOOT, &[OWN_LOOT, PARTY_LOOT][..]),
                ] {
                    open(&mut live, tab)?;
                    live.client
                        .wait(&format!("{tab:?} with {option} off"), |app| {
                            [STATUS, EVENT, LOOKED, WARNING, OWN_LOOT, PARTY_LOOT]
                                .into_iter()
                                .all(|text| {
                                    let expected =
                                        listed.contains(&text) && !hidden.contains(&text);
                                    shows(app, text) == expected
                                })
                        })?;
                }
            }
        }
        Ok(())
    })
}

/// "Ally" says these numbered lines.
fn speak(live: &mut Live, numbers: RangeInclusive<u64>) -> TestResult {
    let mut identity = [2; 16];
    identity[6] = 0x70;
    identity[8] = 0x80;
    for number in numbers {
        let mut line = chat::encode_chat_line(&ChatLine::Local {
            speaker: ChatSpeaker {
                identity,
                generation: NonZeroU64::new(7).ok_or("generation")?,
            },
            speaker_name: "Ally".into(),
            mode: ChatSpeechMode::Say,
            text: format!("line {number}"),
            position: ActorPosition {
                x: 101,
                y: 100,
                floor: 7,
            },
        })
        .map_err(|error| format!("{error:?}"))?;
        line_extended::append_line_sequence(&mut line, number)
            .map_err(|error| format!("{error:?}"))?;
        live.server.push(
            chat::STATE_DOMAIN_CHAT,
            number - 1,
            chat::DELTA_TYPE_CHAT_LINE_V1,
            &line,
        )?;
    }
    Ok(())
}

fn limit_lines(live: &mut Live, limit: u16) {
    live.client
        .app
        .world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .console
        .line_limit = limit;
}

/// Waits until the console holds exactly these numbered lines.
fn holds(live: &mut Live, numbers: RangeInclusive<u64>) -> TestResult {
    let expected: Vec<u64> = numbers.collect();
    let mut held: Vec<u64> = Vec::new();
    let result = live.client.wait("the kept lines", |app| {
        let world = app.world();
        held = world
            .resource::<ChatState>()
            .row_entities
            .iter()
            .filter_map(|row| {
                let text = world.get::<EditableText>(*row)?.value().to_string();
                text.trim_end().rsplit_once("line ")?.1.parse().ok()
            })
            .collect();
        held == expected
    });
    result.map_err(|error| format!("{error}: the console holds {held:?}").into())
}

fn history(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<Entity, With<HistoryScroll>>()
        .iter(world)
        .next()
}

/// How far the drawn history is from its first line, and from its last one.
fn view(app: &mut App) -> Option<(f32, f32)> {
    let history = history(app)?;
    let node = app.world().get::<ComputedNode>(history)?;
    let above = node.scroll_position.y;
    Some((above, node.content_size().y - node.size().y - above))
}

/// OTClient's `consoleMaxLines` drops the oldest lines, and a new line moves the view only
/// while the last line is in it.
#[test]
fn a_history_scrolled_back_stays_there_and_keeps_the_line_limit() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = console(size)?;
            limit_lines(&mut live, 40);
            speak(&mut live, 1..=30)?;
            holds(&mut live, 1..=30)?;
            live.client.wait("the last line in view", |app| {
                view(app).is_some_and(|(above, below)| above > 0. && below <= 3.)
            })?;

            for _ in 0..4 {
                live.client.wheel_over("the history", history, 1.)?;
            }
            let mut back = None;
            let scrolled = live.client.wait("a history scrolled back", |app| {
                back = view(app);
                back.is_some_and(|(_, below)| below > 10.)
            });
            if let Err(error) = scrolled {
                return Err(format!("{error}: above and below {back:?}").into());
            }
            let (above, _) = back.ok_or("history")?;

            // The first new line is below the limit; the others push the oldest lines out.
            for (sent, held) in [(31..=31, 1..=31), (32..=50, 11..=50)] {
                speak(&mut live, sent.clone())?;
                holds(&mut live, held)?;
                for _ in 0..5 {
                    live.client.app.update();
                    let now = view(&mut live.client.app).ok_or("history")?;
                    assert!(
                        (now.0 - above).abs() <= 1. && now.1 > 10.,
                        "the lines {sent:?} moved the view from {above} to {now:?}"
                    );
                }
            }
        }
        Ok(())
    })
}

#[test]
fn the_first_wheel_notch_after_a_new_line_scrolls_the_history_back() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = console(size)?;
            speak(&mut live, 1..=30)?;
            holds(&mut live, 1..=30)?;
            live.client.wait("the last line in view", |app| {
                view(app).is_some_and(|(above, below)| above > 0. && below <= 3.)
            })?;
            live.client.wheel_over("the history", history, 1.)?;
            let mut back = None;
            let scrolled = live.client.wait("the history scrolled back", |app| {
                back = view(app);
                back.is_some_and(|(_, below)| below > 3.)
            });
            if let Err(error) = scrolled {
                return Err(format!("{error}: above and below {back:?}").into());
            }
        }
        Ok(())
    })
}

/// OTClient's `consoleMaxLines` holds for every tab.
#[test]
fn the_server_log_keeps_the_line_limit() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = console(size)?;
            limit_lines(&mut live, 40);
            open(&mut live, &SERVER_LOG)?;
            for (base, number) in (0..).zip(1..=50) {
                send(
                    &mut live,
                    base,
                    &ServerMessage::StatusText(format!("line {number}")),
                )?;
            }
            holds(&mut live, 11..=50)?;
        }
        Ok(())
    })
}
