//! The window of the talk and of the trade: its place, its parts and what they answer.
use super::*;
use crate::bevy_shell::game_ui::{
    live_client_tests::batch36_layout::SCREENS, viewport::WorldViewport,
};

fn norma(size: [u32; 2], greeting: &str) -> TestResult<Client> {
    let client = Client::new(size, |owner, outbox| {
        outbox.bevy_npc_dialogue_supported();
        show_actors(
            owner,
            vec![actor(EntityKind::Npc, NPC, "Norma", [101, 100])],
        )
    })?;
    conversation(&client.outbox, 1, greeting)?;
    Ok(client)
}

fn sign(app: &mut App, wanted: &str) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &conversation::Control)>()
        .iter(world)
        .find_map(|(entity, control)| {
            matches!(&control.kind, conversation::Kind::Keyword(word) if word == wanted)
                .then_some(entity)
        })
}

/// The words of the row of pictures, from the left.
fn signs(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    let mut words: Vec<_> = world
        .query::<(&conversation::Control, &UiGlobalTransform)>()
        .iter(world)
        .filter_map(|(control, place)| match &control.kind {
            conversation::Kind::Keyword(word) => Some((place.translation.x, word.clone())),
            _ => None,
        })
        .collect();
    words.sort_by(|(a, _), (b, _)| a.total_cmp(b));
    words.into_iter().map(|(_, word)| word).collect()
}

fn closed(app: &mut App) -> bool {
    app.world().resource::<State>().widgets.is_none()
}

#[test]
fn the_window_stands_in_the_corner_of_the_map_and_grows_for_the_trade() -> TestResult {
    scenario(|| {
        for size in SCREENS {
            let mut client = norma(size, "Hello! Ask me for a {trade}.")?;
            let talk = client.measures("npc-shop.dialog", 397., 394.)?;
            let map = client.app.world().resource::<WorldViewport>().origin;
            let corner = map.as_vec2() + Vec2::new(0., 8.);
            assert!((talk.min - corner).abs().max_element() <= 1., "{talk:?}");
            let name = named(&mut client.app, "npc-shop.name").ok_or("name")?;
            assert_eq!(
                client.app.world().get::<Text>(name).map(|text| &*text.0),
                Some("Norma")
            );
            let list = client.part("npc-shop.talk")?;
            assert!((list.min.y - talk.min.y - 29.).abs() <= 1., "{list:?}");
            assert!((list.width() - 365.).abs() <= 1., "{list:?}");
            client.texts_fit("npc-shop.dialog")?;

            shop(&client.outbox, &SALES)?;
            client.shown("the goods", |app| named(app, "npc-shop.trade"))?;
            let trade = client.measures("npc-shop.dialog", 597., 394.)?;
            assert!(
                (trade.min - talk.min).abs().max_element() <= 1.,
                "{trade:?}"
            );
            let column = client.part("npc-shop.trade")?;
            assert!((column.width() - 177.).abs() <= 1., "{column:?}");
            let same = client.part("npc-shop.talk")?;
            assert!((same.width() - 365.).abs() <= 1., "{same:?}");
            assert!(client.part("npc-shop.goods")?.height() >= 60.);
            client.texts_fit("npc-shop.dialog")?;
        }
        Ok(())
    })
}

#[test]
fn the_row_of_pictures_follows_the_services_and_a_click_says_the_word() -> TestResult {
    scenario(|| {
        for size in SCREENS {
            let mut client = norma(size, "Hello! Ask me about my {job}.")?;
            client.wait("the words that every NPC knows", |app| {
                signs(app) == ["yes", "no", "bye"]
            })?;
            conversation(&client.outbox, 2, "I can {deposit} your gold.")?;
            client.wait("the words of a banker", |app| {
                signs(app) == ["yes", "no", "bye", "withdraw", "deposit all", "balance"]
            })?;
            conversation(&client.outbox, 3, "Do you want that?")?;
            client.wait("the last question", |app| {
                let state = app.world().resource::<State>();
                state.conversation.lines() == ["Do you want that?"] && signs(app).len() == 6
            })?;
            client.drain();
            client.click("yes", |app| sign(app, "yes"))?;
            assert_eq!(said_to_npc(&mut client)?, "yes");
        }
        Ok(())
    })
}

#[test]
fn bye_closes_the_window_and_the_answer_does_not_open_it() -> TestResult {
    scenario(|| {
        for size in SCREENS {
            let mut client = norma(size, "Hello! Ask me about my {job}.")?;
            client.drain();
            client.click("bye", |app| sign(app, "bye"))?;
            assert_eq!(said_to_npc(&mut client)?, "bye");
            client.wait("the closed window", closed)?;
            client.outbox.push(vec![SessionEvent::NpcConversation(delta(
                2,
                NpcConversation {
                    open: None,
                    lines: vec!["Come back soon.".to_owned()],
                },
            ))]);
            for _ in 0..3 {
                client.app.update();
            }
            assert!(closed(&mut client.app));
            // The NPC hears a greeting that was said aloud and answers in the window again.
            conversation(&client.outbox, 3, "Hello again!")?;
            client.wait("the new talk", |app| !closed(app))?;
        }
        Ok(())
    })
}

#[test]
fn the_hint_of_the_text_field_goes_with_the_first_letter() -> TestResult {
    scenario(|| {
        let mut client = norma(SCREENS[1], "Hello! Ask me about my {job}.")?;
        let shown = |app: &mut App| {
            let world = app.world_mut();
            world
                .query::<(&Text, &Node)>()
                .iter(world)
                .any(|(text, node)| text.0 == "Type a message…" && node.display == Display::Flex)
        };
        client.wait("the hint", shown)?;
        client.click("the text field", |app| {
            let widgets = app.world().resource::<State>().widgets?;
            Some(widgets.conversation.message)
        })?;
        client.type_text(&[(KeyCode::KeyJ, "j")])?;
        client.wait("no hint", |app| !shown(app))
    })
}

#[test]
fn a_right_click_on_a_line_copies_its_words_or_its_name() -> TestResult {
    scenario(|| {
        for size in SCREENS {
            let mut client = norma(size, "Hello! Ask me about my {job}.")?;
            let mut previous = None;
            client.wait("the greeting laid out", |app| {
                let place = batch34_talk::word(app, "job");
                place.is_some() && std::mem::replace(&mut previous, place) == place
            })?;
            client.player_right_click_at(previous.ok_or("no place")?)?;
            client.wait("the menu of the line", |app| {
                let world = app.world_mut();
                let mut entries = world.query::<&conversation::Copied>();
                let mut words: Vec<_> = entries.iter(world).map(|copied| &*copied.0).collect();
                words.sort_unstable();
                words == ["Norma", "Norma says: Hello! Ask me about my job."]
            })?;
            assert_eq!(client.menu_rows(), ["Copy Message", "Copy Name"]);
            client.key(KeyCode::Escape, Key::Escape, ButtonState::Pressed)?;
            client.key(KeyCode::Escape, Key::Escape, ButtonState::Released)?;
            client.wait("Escape closes the menu alone", |app| {
                let world = app.world_mut();
                world.query::<&conversation::Copied>().iter(world).count() == 0 && !closed(app)
            })?;
        }
        Ok(())
    })
}
