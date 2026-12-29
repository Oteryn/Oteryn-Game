//! A click on a keyword of an NPC's answer, over the whole client.
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, scenario},
    combat_input::PlayCommand,
    play::feature_0007_chat::protocol::bevy_chat_fixture,
};
use bevy::{
    prelude::*,
    text::{ComputedTextBlock, TextLayoutInfo},
    ui::UiGlobalTransform,
};
use oteryn_session::{AppliedDelta, ChatRoomSet, EntityRef, SessionEvent, npc_service};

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
