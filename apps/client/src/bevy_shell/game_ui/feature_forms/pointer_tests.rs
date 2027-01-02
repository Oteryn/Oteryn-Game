//! The form windows' own buttons under a real pointer in the whole client. Fields are typed
//! through the shared `set` helper; every button is clicked where the player sees it.
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, scenario};

/// The whole client with the forms' capabilities admitted.
fn client(size: [u32; 2]) -> Result<Client, Box<dyn std::error::Error>> {
    Client::new(size, |_, outbox| {
        outbox.bevy_feature_form_capabilities();
        outbox.bevy_training_selected();
        Ok(())
    })
}

/// Clicks the form button `index` with the pointer.
fn point(client: &mut Client, name: &str, index: usize) -> TestResult {
    client.click(name, |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &Control)>()
            .iter(world)
            .find_map(|(entity, control)| (control.action == Some(index)).then_some(entity))
    })
}

#[test]
fn guild_kick_and_join_clicks_queue_their_intents() -> TestResult {
    use oteryn_client_runtime::guild::{GuildCommand, guild::GuildIntent};
    scenario(|| {
        for size in SIZES {
            let mut client = client(size)?;
            client.press_own_key("0040-guild-open")?;
            client.app.update();
            assert!(form_open(&client.app, "Guild")?);
            client.outbox.bevy_guild_listed();
            for (name, index, row, wanted) in [
                (
                    "Kick",
                    6,
                    "1",
                    GuildIntent::Kick {
                        guild: [1; 16],
                        character: [2; 16],
                    },
                ),
                ("Join", 4, "3", GuildIntent::Join { guild: [4; 16] }),
            ] {
                set(&mut client.app, 2, row);
                client.drain();
                point(&mut client, name, index)?;
                let sent = client.command(name, |command| match command {
                    PlayCommand::Guild(GuildCommand::Intent(intent)) => Some(intent),
                    _ => None,
                })?;
                assert_eq!(sent, wanted);
                client.outbox.bevy_guild_answered();
            }
        }
        Ok(())
    })
}

#[test]
fn training_status_and_stop_clicks_queue_their_requests() -> TestResult {
    use oteryn_session::property_services::{
        exercise_payload,
        loop_training::{CAPABILITY_TRAINING_V1, COMMAND_TYPE_EXERCISE_TRAINING, ExerciseIntent},
    };
    scenario(|| {
        for size in SIZES {
            for (name, index, wanted) in [
                ("Status", 2, ExerciseIntent::Status),
                ("Stop", 3, ExerciseIntent::Stop),
            ] {
                let mut client = client(size)?;
                client.link()?.training_open();
                let outbox = client.outbox.clone();
                point(&mut client, name, index)?;
                let sent = client.command(name, |marker| outbox.fixture_feature_command(marker))?;
                assert_eq!(
                    (sent.capability, sent.kind, sent.payload),
                    (
                        CAPABILITY_TRAINING_V1,
                        COMMAND_TYPE_EXERCISE_TRAINING,
                        exercise_payload(wanted)
                    )
                );
            }
        }
        Ok(())
    })
}

#[test]
fn hireling_clicks_review_and_confirm_the_purchase() -> TestResult {
    use oteryn_client_runtime::cui3::store;
    scenario(|| {
        for size in SIZES {
            let mut client = client(size)?;
            press(&mut client.app, 11, ctrl_shift())?;
            assert!(form_open(&client.app, "Hireling management")?);
            client.outbox.bevy_hireling_configuration_priced();
            set(&mut client.app, 0, "1");
            point(&mut client, "Select", 0)?;
            set(&mut client.app, 6, "Bella");
            point(&mut client, "the first configuration offer", 5)?;
            while let Ok(command) = client.commands.try_recv() {
                assert!(
                    !matches!(command, PlayCommand::ServerMechanic(_)),
                    "bought before the confirmation"
                );
            }
            point(&mut client, "Confirm", 11)?;
            let payload = client.command("hireling purchase", |command| match command {
                PlayCommand::ServerMechanic(command) => Some(command.payload),
                _ => None,
            })?;
            let (quote, _) = store::decode_purchase_request_with_hireling(&payload)
                .map_err(|error| format!("{error:?}"))?;
            assert_eq!(quote.offer_key, "store:hireling:25438");
        }
        Ok(())
    })
}

#[test]
fn exiva_permission_and_add_clicks_queue_their_requests() -> TestResult {
    use oteryn_protocol_oteryn::exiva::PlayerList;
    scenario(|| {
        for size in SIZES {
            let mut client = client(size)?;
            open_key(
                &mut client.app,
                crate::play::PlayLink::exiva_input,
                8,
                ctrl(),
            )?;
            let list = accepted(
                PlayerList {
                    modes: 2,
                    players: vec![([3; 16], "Al".into())],
                }
                .encode()
                .ok_or("list")?,
            );
            client.outbox.bevy_exiva_result(&list);
            client.drain();
            set(&mut client.app, 2, "3");
            point(&mut client, "Apply", 3)?;
            let exiva = |command| match command {
                PlayCommand::Exiva(payload) => Some(payload),
                _ => None,
            };
            assert_eq!(client.command("exiva permission", exiva)?, vec![0, 3]);
            client.outbox.bevy_exiva_result(&list);
            set(&mut client.app, 0, "Bob");
            point(&mut client, "Add name", 1)?;
            assert_eq!(client.command("exiva add", exiva)?, b"\x06Bob".to_vec());
        }
        Ok(())
    })
}
