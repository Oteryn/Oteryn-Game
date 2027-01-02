use super::*;
use crate::play::{Stepper, feature_0011_world_interaction::protocol::use_receipts as peer};
use oteryn_session::CommandStatus;

#[test]
fn gap_0148_gift_of_life_status_reaches_native_wheel() -> TestResult {
    gift_status_from_button(false, false)
}

#[test]
fn gap_0594_gift_activation_reaches_native_wheel() -> TestResult {
    gift_status_from_button(true, false)
}

#[test]
fn refused_gift_activation_is_visible_with_confirmed_status() -> TestResult {
    gift_status_from_button(true, true)
}

/// A wheel whose first corner is Gift of Life.
fn gifted() -> WheelPanel {
    let mut panel = model();
    if let Some(reply) = &mut panel.diagram.reply {
        reply.revelations[0].name = "Gift of Life".into();
    }
    panel
}

fn gift_status_from_button(activation: bool, rejected: bool) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), peer::Error> {
            let (mut app, mut commands, outbox) =
                fixture(gifted()).map_err(|error| error.to_string())?;
            // The corner of the perk shows its button.
            activate_kind(&mut app, Kind::Perk(0)).map_err(|error| error.to_string())?;
            let button = app
                .world_mut()
                .query::<(&ChildOf, &Text)>()
                .iter(app.world())
                .find_map(|(parent, text)| {
                    (text.0 == "Gift of Life status").then_some(parent.parent())
                })
                .ok_or("Gift of Life status control absent")?;
            app.world_mut().trigger(Activate { entity: button });
            let PlayCommand::Wheel(command) = commands.try_recv()? else {
                return Err("expected a Wheel query".into());
            };
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let mut caps = vec![4, 6, 148];
                    if activation {
                        caps.push(594);
                    }
                    let (client, mut server) = tokio::io::duplex(4096);
                    let server_caps = caps.clone();
                    let server = tokio::spawn(async move {
                        peer::admit_peer(&mut server, &server_caps).await?;
                        let mut status = [2; 9];
                        // Server unit: milliseconds (59_001 ms is shown as 60 s).
                        status[1..].copy_from_slice(&59_001_u64.to_le_bytes());
                        peer::exchange(&mut server, 0, 6379, &[], CommandStatus::Accepted, &status)
                            .await?;
                        if activation {
                            let reply = wheel::GiftActivationReply(Some([7; 16]))
                                .encode()
                                .ok_or("activation encoding")?;
                            let (status, payload) = if rejected {
                                (CommandStatus::Rejected, [].as_slice())
                            } else {
                                (CommandStatus::Accepted, reply.as_slice())
                            };
                            peer::exchange(&mut server, 1, 6355, &[], status, payload).await?;
                        }
                        let mut extra = [0];
                        assert_eq!(
                            tokio::io::AsyncReadExt::read(&mut server, &mut extra).await?,
                            0
                        );
                        Ok::<_, peer::Error>(())
                    });
                    let mut session = peer::admit(client, &caps).await?;
                    outbox.bevy_wheel_result(&Stepper::wheel(&mut session, &command).await?);
                    drop(session);
                    server.await??;
                    Ok::<_, peer::Error>(())
                })?;
            app.update();
            let mut text = app.world_mut().query::<&Text>();
            assert!(
                text.iter(app.world())
                    .any(|label| label.0 == "Gift of Life stage 2 · Cooldown 60 s")
            );
            assert_eq!(
                text.iter(app.world())
                    .any(|label| label.0 == "Gift of Life has activated."),
                activation && !rejected
            );
            assert_eq!(
                text.iter(app.world())
                    .any(|label| { label.0 == "Gift of Life activation record unavailable." }),
                rejected
            );
            Ok(())
        })?
        .join()
        .map_err(|_| "Wheel status test failed")?
        .map_err(|error| error.to_string().into())
}

#[test]
fn refused_atelier_refresh_is_visible_when_wheel_also_refuses() -> TestResult {
    refused_atelier_refresh(false)
}

#[test]
fn atelier_eligibility_refusal_is_visible_when_wheel_also_refuses() -> TestResult {
    refused_atelier_refresh(true)
}

fn refused_atelier_refresh(typed: bool) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), peer::Error> {
            let (mut app, mut commands, outbox) =
                fixture(model()).map_err(|error| error.to_string())?;
            let button = control(&mut app, Kind::Refresh).map_err(|error| error.to_string())?;
            app.world_mut().trigger(Activate { entity: button });
            let PlayCommand::Wheel(command) = commands.try_recv()? else {
                return Err("expected a Wheel refresh".into());
            };
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let caps = [4, 6, 148];
                    let (client, mut server) = tokio::io::duplex(4096);
                    let server = tokio::spawn(async move {
                        peer::admit_peer(&mut server, &caps).await?;
                        for sequence in 0..2 {
                            peer::exchange(
                                &mut server,
                                sequence,
                                wheel::COMMAND_TYPE_WHEEL_ALLOCATION,
                                &[8, 0],
                                CommandStatus::Rejected,
                                &[],
                            )
                            .await?;
                        }
                        let (status, reply) = if typed {
                            let payload = atelier::encode_reply(&atelier::AtelierReply {
                                refused: true,
                                revision: 0,
                                gems: Vec::new(),
                                grades: Vec::new(),
                                quality_quotes: Vec::new(),
                                grade_quotes: Vec::new(),
                            })
                            .map_err(|error| format!("{error:?}"))?;
                            (CommandStatus::Accepted, payload)
                        } else {
                            (CommandStatus::Rejected, Vec::new())
                        };
                        peer::exchange(
                            &mut server,
                            2,
                            atelier::COMMAND_TYPE_ATELIER_QUERY,
                            &[],
                            status,
                            &reply,
                        )
                        .await
                    });
                    let mut session = peer::admit(client, &caps).await?;
                    outbox.bevy_wheel_result(&Stepper::wheel(&mut session, &command).await?);
                    server.await??;
                    Ok::<_, peer::Error>(())
                })?;
            app.update();
            let mut text = app.world_mut().query::<&Text>();
            for expected in [
                "The server refused the request",
                if typed {
                    "Atelier is unavailable for this character. Check level, promotion and Premium."
                } else {
                    "The server refused the Atelier refresh"
                },
            ] {
                assert!(
                    text.iter(app.world())
                        .any(|label| label.0.contains(expected))
                );
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "Wheel refresh test failed")?
        .map_err(|error| error.to_string().into())
}

#[test]
fn gap_0148_character_inspection_displays_server_refusal() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), peer::Error> {
            let (mut app, mut commands, outbox) =
                fixture(model()).map_err(|error| error.to_string())?;
            let id = "08080808-0808-7008-8008-080808080808";
            let identity = peer::identity(8);
            // The window has no field for the id of a character; the command stays served.
            let shown = crate::bevy_shell::game_ui::live_client_tests::batch33_window::texts_in(
                &mut app,
                "wheel.window",
            );
            assert!(!shown.is_empty() && !shown.contains("Character"), "{shown}");
            let link = &app
                .world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .ok_or("play")?
                .link;
            assert!(link.wheel_control_bound(
                &link.wheel_panel(),
                WheelControl::InspectCharacter(id.into())
            ));
            let PlayCommand::Wheel(command) = commands.try_recv()? else {
                return Err("expected a Wheel query".into());
            };
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let caps = [4, 6, 148];
                    let (client, mut server) = tokio::io::duplex(4096);
                    let server = tokio::spawn(async move {
                        peer::admit_peer(&mut server, &caps).await?;
                        peer::exchange(
                            &mut server,
                            0,
                            6378,
                            &identity,
                            CommandStatus::Rejected,
                            wire::WHEEL_INSPECT_REFUSAL,
                        )
                        .await
                    });
                    let mut session = peer::admit(client, &caps).await?;
                    outbox.bevy_wheel_result(&Stepper::wheel(&mut session, &command).await?);
                    server.await??;
                    Ok::<_, peer::Error>(())
                })?;
            app.update();
            assert!(panel(&app).map_err(|error| error.to_string())?.synchronized);
            assert!(
                app.world_mut()
                    .query::<&Text>()
                    .iter(app.world())
                    .any(|label| label.0 == "Sorry, not possible.")
            );
            Ok(())
        })?
        .join()
        .map_err(|_| "Wheel inspect test failed")?
        .map_err(|error| error.to_string().into())
}
