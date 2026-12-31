//! The console as OTClient prints it: one list in arrival order, and the tabs' notices.
use super::super::*;
use super::{
    batch9_channels::{line, local, open, ready, shows, speech},
    batch9_server_log::{console, look, status},
};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::Live,
};
use commands::Tab;
use oteryn_client_ui::chat::ChannelTab;
use oteryn_session::test_support::wire::{
    DomainSnapshot,
    chat::{self, ChatRoomSet, ChatSpeechMode, line_extended},
    zones_nologout::{self, STATE_DOMAIN_SERVER_MESSAGES},
};

const SERVER_LOG: Tab = Tab::Channel(ChannelTab::ServerLog);

fn lines(app: &App) -> Vec<String> {
    let world = app.world();
    world
        .resource::<ChatState>()
        .row_entities
        .iter()
        .filter_map(|row| Some(world.get::<EditableText>(*row)?.value().to_string()))
        .collect()
}

fn position(app: &App, text: &str) -> Option<usize> {
    lines(app).iter().position(|line| line.contains(text))
}

fn talking(size: [u32; 2]) -> TestResult<Live> {
    let rooms = chat::encode_chat_rooms(ChatRoomSet::default());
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

/// `displayMessage` writes to the Server Log tab, and to Local Chat only without that tab;
/// closing the tab in front selects Local Chat.
#[test]
fn notices_are_in_the_server_log_or_between_the_words_of_local_chat() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = talking(size)?;
            line(&mut live, 1, &speech(ChatSpeechMode::Say, "first words")?)?;
            live.client
                .wait("the first words", |app| shows(app, "first words"))?;
            status(&mut live, 0, "Your depot is full.")?;
            live.client.wait("the text in the Server Log", |app| {
                Live::play(app).is_some_and(|play| {
                    play.link
                        .chat_panel()
                        .console
                        .tab_unread(Some(&ChannelTab::ServerLog))
                })
            })?;
            line(&mut live, 2, &speech(ChatSpeechMode::Say, "second words")?)?;
            live.client
                .wait("the second words", |app| shows(app, "second words"))?;
            assert!(!shows(&live.client.app, "Your depot is full."));

            open(&mut live, &SERVER_LOG)?;
            live.client
                .wait("the notice", |app| shows(app, "Your depot is full."))?;
            assert!(!shows(&live.client.app, "first words"));
            live.client.press_chord("CTRL+E")?;
            live.client.wait("Local Chat with all three", |app| {
                let places = ["first words", "Your depot is full.", "second words"]
                    .map(|text| position(app, text));
                places.iter().all(Option::is_some) && places.is_sorted()
            })?;
            let tab = super::batch9_channels::tab(&mut live.client.app, &local()).ok_or("tab")?;
            assert!(
                live.client
                    .app
                    .world()
                    .get::<bevy::ui::Checked>(tab)
                    .is_some()
            );
        }
        Ok(())
    })
}

/// `MessageSettings.look` is green; other notices of the Server Log are white.
#[test]
fn a_look_text_is_green_in_the_server_log() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = console(size)?;
            status(&mut live, 0, "Your depot is full.")?;
            look(&mut live, "You see Ally (Level 100).")?;
            open(&mut live, &SERVER_LOG)?;
            live.client.wait("both texts", |app| {
                shows(app, "Your depot is full.") && shows(app, "You see Ally")
            })?;
            let world = live.client.app.world();
            let color = |text: &str| {
                world
                    .resource::<ChatState>()
                    .row_entities
                    .iter()
                    .find(|row| {
                        world
                            .get::<EditableText>(**row)
                            .is_some_and(|line| line.value().to_string().contains(text))
                    })
                    .and_then(|row| world.get::<TextColor>(*row))
                    .map(|color| color.0)
            };
            assert_eq!(color("You see Ally"), Some(Color::srgb_u8(0, 240, 0)));
            assert_eq!(color("Your depot"), Some(Color::srgb_u8(240, 240, 240)));
        }
        Ok(())
    })
}

/// The client's own answer is a passing text above the input (`displayFailureMessage`).
#[test]
fn an_unsent_line_is_explained_for_four_seconds_and_not_in_the_log() -> TestResult {
    const ANSWER: &str = "You are exhausted.";
    fn overlay(app: &mut App) -> Option<(String, Display)> {
        let world = app.world_mut();
        world
            .query_filtered::<(&Text, &Node), With<widgets::ComposerFeedback>>()
            .iter(world)
            .next()
            .map(|(text, node)| (text.0.clone(), node.display))
    }
    scenario(|| {
        let mut live = talking(SIZES[0])?;
        {
            let play = Live::play(&live.client.app).ok_or("play")?;
            crate::play::feature_0007_chat::protocol::edit_chat_fixture(&play.link, |panel| {
                panel.feedback = Some(ANSWER.into());
                panel.console.filters.information = false;
            });
        }
        // The Information filter of the console keeps it away.
        for _ in 0..3 {
            live.client.app.update();
        }
        assert_eq!(
            overlay(&mut live.client.app),
            Some((String::new(), Display::None))
        );
        {
            let play = Live::play(&live.client.app).ok_or("play")?;
            crate::play::feature_0007_chat::protocol::edit_chat_fixture(&play.link, |panel| {
                panel.console.filters.information = true;
            });
        }
        live.client.wait("the answer above the input", |app| {
            overlay(app) == Some((ANSWER.into(), Display::Flex))
        })?;
        assert!(!shows(&live.client.app, ANSWER));
        live.client.wait("the answer to pass", |app| {
            overlay(app).is_some_and(|(_, display)| display == Display::None)
        })?;
        {
            let play = Live::play(&live.client.app).ok_or("play")?;
            crate::play::feature_0007_chat::protocol::edit_chat_fixture(&play.link, |panel| {
                panel.console.refusals += 1;
            });
        }
        live.client.wait("the same answer to the next line", |app| {
            overlay(app) == Some((ANSWER.into(), Display::Flex))
        })
    })
}
