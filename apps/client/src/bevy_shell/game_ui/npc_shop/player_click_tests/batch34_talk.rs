//! The conversation as `npc_dialog.lua` shows it.
use super::*;
use bevy::text::{ComputedTextBlock, TextLayoutInfo};

fn spans(app: &App) -> Vec<(Entity, String)> {
    let world = app.world();
    world
        .resource::<State>()
        .widgets
        .and_then(|widgets| world.get::<Children>(widgets.conversation.transcript))
        .into_iter()
        .flatten()
        .filter_map(|child| Some((*child, world.get::<TextSpan>(*child)?.0.clone())))
        .collect()
}

fn read(app: &App) -> String {
    spans(app).into_iter().map(|(_, text)| text).collect()
}

/// The window pixel in the middle of a word of the conversation.
fn word(app: &App, wanted: &str) -> Option<Vec2> {
    let world = app.world();
    let transcript = world.resource::<State>().widgets?.conversation.transcript;
    let (span, _) = spans(app).into_iter().find(|(_, text)| text == wanted)?;
    let block = world.get::<ComputedTextBlock>(transcript)?;
    let node = world.get::<ComputedNode>(transcript)?;
    let run = world
        .get::<TextLayoutInfo>(transcript)?
        .run_geometry
        .iter()
        .find(|run| {
            block
                .entities()
                .get(run.section_index as usize)
                .is_some_and(|section| section.entity == span)
        })?;
    let transform = world.get::<UiGlobalTransform>(transcript)?;
    Some(transform.transform_point2(node.content_box().min + run.bounds.center()))
}

#[test]
fn the_conversation_names_both_sides_and_its_keywords_are_said_by_a_click() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, outbox| {
                outbox.bevy_npc_dialogue_supported();
                show_actors(
                    owner,
                    vec![actor(EntityKind::Npc, NPC, "Norma", [101, 100])],
                )
            })?;
            conversation(&client.outbox, 1, "Hello! Ask me about my {job}.")?;
            // Plain talk has no window; the trade opens it with the conversation in it.
            shop(&client.outbox, &[("Mace", MACE, NpcTradeSide::Buy, 20)])?;
            let mut previous = None;
            client.wait("the greeting laid out", |app| {
                let place = word(app, "job");
                place.is_some() && std::mem::replace(&mut previous, place) == place
            })?;
            let greeting = read(&client.app);
            assert!(
                greeting.ends_with("talking to Norma\nNorma says: Hello! Ask me about my job."),
                "{greeting}"
            );
            {
                use crate::bevy_shell::game_ui::market::tests::window_sizes::{place, texts_fit};
                let app = &mut client.app;
                let keywords = place(app, "npc.keywords")?;
                let input = place(app, "npc.input")?;
                let words = place(app, "npc.words")?;
                for (what, found, wanted) in [
                    ("the buttons' height", keywords.height(), 35.),
                    ("below the buttons", input.min.y - keywords.max.y, 5.),
                    ("the line's height", input.height(), 16.),
                    ("the chat mode", input.max.x - words.max.x, 66.),
                ] {
                    assert!((found - wanted).abs() <= 1., "{what}: {found}");
                }
                texts_fit(app, "npc.input")?;
            }
            client.drain();
            client.player_click_at(previous.ok_or("the keyword has no place")?)?;
            assert_eq!(said_to_npc(&mut client)?, "job");
            conversation(&client.outbox, 2, "I am a bartender.")?;
            client.wait("the answer below the question", |app| {
                let text = read(app);
                text.starts_with(&greeting)
                    && text.contains(": job\n")
                    && text.ends_with("Norma says: I am a bartender.")
            })?;
            client.key(KeyCode::Escape, Key::Escape, ButtonState::Pressed)?;
            client.wait("the closed window", |app| {
                app.world().resource::<State>().widgets.is_none()
            })?;
        }
        Ok(())
    })
}
