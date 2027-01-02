//! The end of a real session as the player sees it, in the whole client: a lost connection and
//! the change of the character.
use super::*;
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, scenario},
        login::{AlertText, LoginControl},
    },
    character_selection::SelectionAction,
    native_entry::test_support::{Stack, channel_node::CHANNEL_B},
    play::{CustomAction, UtilityAction},
};
use bevy::prelude::{App, Entity, Text, With};
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_renderer::TileCoord;
use oteryn_session::{read_frame, test_support::wire, write_frame};
use std::{
    sync::{Arc, mpsc::Receiver},
    time::Duration,
};
use tokio::{io::DuplexStream, runtime::Runtime, task::JoinHandle};

/// Without this capability the client cannot send a logout and the session ends.
const LOGOUT: u32 = wire::logout::CAPABILITY_LOGOUT_V1;

/// The server's end of the player's session. The session runs only inside `block_on`.
struct Server {
    runtime: Runtime,
    peer: DuplexStream,
    session: JoinHandle<()>,
}

/// The client playing through a real session; the server sets the player at (101, 200).
fn playing(
    size: [u32; 2],
    prepare: impl FnOnce(&mut HostOwner) -> TestResult,
) -> TestResult<(Client, Server)> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let (link, peer, session) = runtime.block_on(async {
        crate::play::PlayLink::fixture_start_wire(&[6, LOGOUT])
            .await
            .map_err(|error| error.to_string())
    })?;
    link.use_shared_frontend();
    let mut view = PlayView::new(TileCoord::new(101, 200), 7, &[])?;
    view.use_shared_frontend();
    let client = Client::new(size, |owner, _| {
        owner.play = Some(ActivePlay { view, link });
        prepare(owner)
    })?;
    let server = Server {
        runtime,
        peer,
        session,
    };
    Ok((client, server))
}

fn owner(client: &Client) -> &HostOwner {
    client.app.world().non_send::<HostOwner>()
}

fn connection_message(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<(Entity, &Text), With<AlertText>>()
        .iter(world)
        .find(|(_, text)| text.0.to_ascii_lowercase().contains("connection"))
        .map(|(entity, _)| entity)
}

fn confirm_message(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &LoginControl)>()
        .iter(world)
        .find(|(_, control)| matches!(control, LoginControl::DismissAlert))
        .map(|(entity, _)| entity)
}

#[test]
fn a_lost_connection_shows_a_message_and_ends_the_input_on_the_old_map() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let (mut client, server) = playing(size, |owner| {
                owner.settings.preferences.miscellaneous.stay_logged_in = false;
                Ok(())
            })?;
            let ground = client.tile_pixel(TileCoord::new(103, 201))?;
            client.click_world(ground)?;
            assert_eq!(owner(&client).phase, Phase::Playing);

            let Server {
                runtime,
                peer,
                session,
            } = server;
            drop(peer);
            runtime.block_on(session)?;
            client.shown("the message", connection_message)?;
            assert_eq!(owner(&client).phase, Phase::Offline);
            assert!(owner(&client).play.is_none(), "the old session is gone");
            assert!(owner(&client).login.visible);
            assert!(
                client.click_world(ground).is_err(),
                "the old map still takes clicks under the message"
            );
            client.click("OK", confirm_message)?;
            client.wait("the closed message", |app| {
                app.world()
                    .non_send::<HostOwner>()
                    .login
                    .form
                    .alert()
                    .is_none()
            })?;
            assert!(
                client.click_world(ground).is_err(),
                "the old map still takes clicks"
            );
        }
        Ok(())
    })
}

/// The key that changes the character has no default; the player gives it Ctrl+Shift+F9.
fn change_character_key(owner: &mut HostOwner) -> TestResult {
    let mut preferences = owner.settings.preferences.clone();
    preferences.assign_custom_hotkey(
        "CTRL+SHIFT+F9",
        CustomAction::Utility {
            action: UtilityAction::ChangeCharacter,
        },
    )?;
    owner.settings.apply(preferences);
    Ok(())
}

/// The window backend's key event has no public constructor, so the press enters where the
/// client hands its normalized form on.
fn press_change_character(client: &mut Client) -> TestResult {
    let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
    for state in [ButtonState::Pressed, ButtonState::Released] {
        owner.route_input(
            &[NormalizedInputEvent::Key {
                code: KeyCode::new(66)?,
                state,
                modifiers: Modifiers::one(Modifier::Control).with(Modifier::Shift),
                repeat: false,
            }],
            false,
        );
    }
    Ok(())
}

/// A signed-in account whose character list reports when it opens.
fn account(
    stack: &Stack,
    folder: &std::path::Path,
) -> TestResult<(crate::NativeLoginConfig, Receiver<()>)> {
    let mut config = stack.config();
    config.channel_ref = CHANNEL_B.into();
    config.preference_path = Some(folder.join("preferences.json"));
    config.device_sessions = Arc::new(crate::device_login::DeviceLogin::test_fixture(
        folder.to_path_buf(),
    ));
    std::fs::write(
        folder.join("last-character.json"),
        serde_json::to_vec(&serde_json::json!({
            "character": &config.character_id,
            "channel": CHANNEL_B,
        }))?,
    )?;
    let (opened, picker) = std::sync::mpsc::channel();
    config.select_character = Arc::new(move |_, _, _| {
        let _ = opened.send(());
        SelectionAction::Cancel
    });
    Ok((config, picker))
}

/// The id of the logout command the client sends to the server.
async fn logout_command(peer: &mut DuplexStream) -> Result<u64, String> {
    loop {
        let frame = read_frame(peer).await.map_err(|error| error.to_string())?;
        let envelope = wire::decode_wire_envelope(&frame).map_err(|error| format!("{error:?}"))?;
        if let Ok(command) = envelope.client_command(1)
            && command.command_type == wire::logout::COMMAND_TYPE_LOGOUT_INTENT
        {
            return Ok(command.command_id);
        }
    }
}

#[test]
fn the_change_character_key_logs_out_before_the_character_list_opens() -> TestResult {
    scenario(|| {
        let stack = Stack::start_two_channels()?;
        let folder = tempfile::tempdir()?;
        let (config, picker) = account(&stack, folder.path())?;
        let (mut client, mut server) = playing(SIZES[0], |owner| {
            assert!(owner.entry.as_mut().ok_or("entry")?.configure(config));
            change_character_key(owner)
        })?;
        press_change_character(&mut client)?;
        let peer = &mut server.peer;
        let command_id = server.runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(10), logout_command(peer))
                .await
                .map_err(|_| "no logout reached the server".to_owned())?
        })?;
        // The server has not answered: the player is still in the game.
        for _ in 0..5 {
            client.app.update();
        }
        assert_eq!(owner(&client).phase, Phase::Playing);
        assert!(owner(&client).play.is_some());
        assert!(
            picker.try_recv().is_err(),
            "the list opened over a session that still plays"
        );

        let body = wire::logout::encode_logout_result(wire::logout::LogoutResult::Accepted)
            .map_err(|error| format!("{error:?}"))?;
        let accepted =
            wire::encode_command_result(1, 41, command_id, wire::CommandStatus::Accepted, &body)
                .map_err(|error| format!("{error:?}"))?;
        let Server {
            runtime,
            mut peer,
            session,
        } = server;
        runtime.block_on(async {
            write_frame(&mut peer, &accepted)
                .await
                .map_err(|error| error.to_string())?;
            session.await.map_err(|error| error.to_string())
        })?;
        client.wait("the end of the old session", |app| {
            app.world().non_send::<HostOwner>().play.is_none()
        })?;
        picker
            .recv_timeout(Duration::from_secs(10))
            .map_err(|_| "the character list did not open")?;
        client.app.world_mut().non_send_mut::<HostOwner>().close();
        stack.finish();
        Ok(())
    })
}
