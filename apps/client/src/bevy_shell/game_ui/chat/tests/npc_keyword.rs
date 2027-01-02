//! A click on a keyword of an NPC's answer, over the whole client.
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, actor, scenario, show_actors},
        game_ui::live_client_tests::batch17_script::visible_texts,
    },
    combat_input::PlayCommand,
    play::feature_0007_chat::protocol::bevy_chat_fixture,
};
use bevy::{
    prelude::*,
    text::{ComputedTextBlock, TextLayoutInfo},
    ui::UiGlobalTransform,
};
use oteryn_session::{
    ActorPosition, AppliedDelta, ChatLine, ChatRoomSet, ChatSpeaker, ChatSpeechMode, EntityKind,
    EntityRef, SessionEvent, npc_service,
};

/// The window pixel in the middle of the visible word.
fn word(app: &mut App, word: &str) -> Option<Vec2> {
    let world = app.world_mut();
    let (span, parent) = world
        .query::<(Entity, &TextSpan, &ChildOf)>()
        .iter(world)
        .find_map(|(entity, text, parent)| (text.0 == word).then_some((entity, parent.parent())))?;
    let block = world.get::<ComputedTextBlock>(parent)?;
    let node = world.get::<ComputedNode>(parent)?;
    let run = world
        .get::<TextLayoutInfo>(parent)?
        .run_geometry
        .iter()
        .find(|run| {
            block
                .entities()
                .get(run.section_index as usize)
                .is_some_and(|section| section.entity == span)
        })?;
    let transform = world.get::<UiGlobalTransform>(parent)?;
    Some(transform.transform_point2(node.content_box().min + run.bounds.center()))
}

#[test]
fn clicked_keyword_is_said_to_the_npc_that_offered_it() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let npc = EntityRef {
                identity: [9; 16],
                generation: 2,
            };
            let mut client = Client::new(size, |_, outbox| {
                bevy_chat_fixture(outbox, ChatRoomSet::default(), Vec::new());
                outbox.bevy_npc_dialogue_supported();
                Ok(())
            })?;
            let answer = |sequence| {
                SessionEvent::NpcConversation(AppliedDelta {
                    server_sequence: sequence,
                    base_revision: sequence - 1,
                    new_revision: sequence,
                    value: npc_service::NpcConversation {
                        open: Some((npc, npc_service::NpcConversationState::Open)),
                        lines: vec!["Welcome to my {shop}! Are you looking for a {trade}?".into()],
                    },
                })
            };
            client.outbox.push(vec![answer(1)]);
            let mut previous = None;
            client.wait("the answer laid out", |app| {
                let place = word(app, "trade");
                place.is_some() && std::mem::replace(&mut previous, place) == place
            })?;
            client.drain();
            client.player_click_at(previous.ok_or("the keyword has no place")?)?;
            let said = client.command("NPC talk", |command| match command {
                PlayCommand::NpcTalk(intent) => Some(intent),
                _ => None,
            })?;
            assert_eq!((said.npc_actor, said.text.as_str()), (npc, "trade"));

            // The words of the read-only copy are the NPC's too, with another tab in front.
            client.outbox.push(vec![answer(2)]);
            let link = client.link()?;
            assert!(link.chat_console_mirror());
            link.chat_console_tab(oteryn_client_ui::chat::ConsoleTab::All);
            client.wait("the copy laid out", |app| {
                let place = word(app, "shop");
                place.is_some() && std::mem::replace(&mut previous, place) == place
            })?;
            client.drain();
            client.player_click_at(previous.ok_or("the copied keyword has no place")?)?;
            let said = client.command("NPC talk", |command| match command {
                PlayCommand::NpcTalk(intent) => Some(intent),
                _ => None,
            })?;
            assert_eq!((said.npc_actor, said.text.as_str()), (npc, "shop"));
        }
        Ok(())
    })
}

fn said(speaker: u8, name: &str, text: &str) -> ChatLine {
    ChatLine::Local {
        speaker: ChatSpeaker {
            identity: [speaker; 16],
            generation: std::num::NonZeroU64::MIN,
        },
        speaker_name: name.into(),
        mode: ChatSpeechMode::Say,
        text: text.into(),
        position: ActorPosition {
            x: 101,
            y: 100,
            floor: 7,
        },
    }
}

/// The local chat and its read-only copy show what an NPC says aloud without the braces and
/// with the keyword in the highlight colour; a player's braces stay. The lines keep that look
/// when the NPC leaves the view.
#[test]
fn a_keyword_that_an_npc_says_aloud_is_highlighted_without_its_braces() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let one = |identity| EntityRef {
                identity: [identity; 16],
                generation: 1,
            };
            let mut client = Client::new(size, |owner, outbox| {
                bevy_chat_fixture(
                    outbox,
                    ChatRoomSet::default(),
                    vec![
                        said(5, "Zella", "Ask about the {lantern} if you can."),
                        said(6, "Ally", "I sell a {torch} here."),
                    ],
                );
                show_actors(
                    owner,
                    vec![
                        actor(EntityKind::Npc, one(5), "Zella", [101, 100]),
                        actor(EntityKind::Player, one(6), "Ally", [102, 100]),
                    ],
                )
            })?;
            client.wait("the keyword laid out", |app| word(app, "lantern").is_some())?;
            assert!(client.link()?.chat_console_mirror());
            for gone in [false, true] {
                if gone {
                    let mut owner = client
                        .app
                        .world_mut()
                        .non_send_mut::<crate::bevy_shell::owner::HostOwner>();
                    show_actors(&mut owner, Vec::new())?;
                    client
                        .link()?
                        .chat_console_tab(oteryn_client_ui::chat::ConsoleTab::Private);
                    client.wait("the empty private tab", |app| keywords(app).len() == 1)?;
                    client
                        .link()?
                        .chat_console_tab(oteryn_client_ui::chat::ConsoleTab::All);
                }
                client.wait("the log and its copy", |app| keywords(app).len() == 2)?;
                for (keyword, color) in keywords(&mut client.app) {
                    assert_eq!(
                        (keyword.as_str(), color),
                        ("lantern", Color::srgb_u8(32, 160, 255))
                    );
                }
                let world = client.app.world_mut();
                let spans: Vec<_> = world
                    .query::<&TextSpan>()
                    .iter(world)
                    .map(|span| span.0.clone())
                    .collect();
                assert!(
                    spans
                        .iter()
                        .any(|text| text.ends_with("Zella: Ask about the ")),
                    "{spans:?}"
                );
                assert!(!spans.iter().any(|text| text.contains('{')), "{spans:?}");
                // Said to everybody near: speech yellow, not the blue of an answer to the player.
                for (span, colour) in world.query::<(&TextSpan, &TextColor)>().iter(world) {
                    if span.0.ends_with("Zella: Ask about the ") {
                        assert_eq!(colour.0, Color::srgb_u8(240, 240, 0));
                    }
                }
                let rows = client.link()?.chat_panel();
                assert_eq!(rows.lines.len(), 2);
            }
            let texts = visible_texts(&mut client.app);
            assert!(
                !texts.iter().any(|text| text.contains("{lantern}")),
                "{texts:?}"
            );
            let world = client.app.world_mut();
            assert!(
                world
                    .query::<&bevy::text::EditableText>()
                    .iter(world)
                    .any(|row| row.value().to_string().contains("I sell a {torch} here.")),
                "the words of a player are not changed"
            );
        }
        Ok(())
    })
}

/// The words of the log in the highlight colour.
fn keywords(app: &mut App) -> Vec<(String, Color)> {
    let world = app.world_mut();
    world
        .query::<(&TextSpan, &TextColor)>()
        .iter(world)
        .filter(|(span, _)| span.0 == "lantern")
        .map(|(span, color)| (span.0.clone(), color.0))
        .collect()
}
