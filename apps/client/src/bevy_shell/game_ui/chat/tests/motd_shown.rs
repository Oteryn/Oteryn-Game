//! The guild's message of the day on the laid-out chat console of the whole client.
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, scenario},
    play::feature_0007_chat::protocol::{bevy_chat_fixture, edit_chat_fixture},
};
use bevy::{prelude::*, text::EditableText};
use oteryn_session::{ChatRoomSet, GuildRoomState};

#[test]
fn guild_message_of_the_day_is_a_visible_console_line() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, outbox| {
                bevy_chat_fixture(outbox, ChatRoomSet::default(), Vec::new());
                let link = &owner.play.as_ref().ok_or("play")?.link;
                edit_chat_fixture(link, |chat| {
                    oteryn_client_ui::chat_guild_room::replace_state(
                        chat,
                        true,
                        GuildRoomState::Member {
                            guild_id: [1; 16],
                            rank: 1,
                            motd: "Hail".into(),
                        },
                    );
                });
                Ok(())
            })?;
            assert!(client.link()?.open_guild_chat());
            // With the guild window, opening the room asks the server, and its answer shows the line.
            edit_chat_fixture(
                client.link()?,
                oteryn_client_ui::chat_guild_room::show_motd_notice,
            );
            let shown = client.shown("the message of the day", |app| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &EditableText)>()
                    .iter(world)
                    .find_map(|(entity, text)| {
                        text.value()
                            .to_string()
                            .contains("Message of the Day: Hail")
                            .then_some(entity)
                    })
            });
            if let Err(error) = shown {
                let world = client.app.world_mut();
                let texts: Vec<_> = world
                    .query::<&EditableText>()
                    .iter(world)
                    .map(|text| text.value().to_string())
                    .collect();
                let panel = client.link()?.chat_panel();
                return Err(format!(
                    "{error}; texts {texts:?}; notice {:?}; current {:?}; channels {:?}",
                    panel.guild_motd_notice, panel.console.current, panel.console.channels
                )
                .into());
            }
        }
        Ok(())
    })
}
