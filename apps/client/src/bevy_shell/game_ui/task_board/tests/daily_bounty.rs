use super::*;

type DailyClaimError = Box<dyn std::error::Error + Send + Sync>;

#[test]
fn task_board_daily_bounty_gap_0578() -> Result<(), DailyClaimError> {
    daily_bounty_scenario(true, false, ClockSkew::None)
}

#[test]
fn task_board_daily_bounty_gap_0578_legacy_bytes() -> Result<(), DailyClaimError> {
    daily_bounty_scenario(false, false, ClockSkew::None)
}

#[test]
fn review_3557_task_board_sends_claim_and_shows_server_refusal() -> Result<(), DailyClaimError> {
    daily_bounty_scenario(true, true, ClockSkew::None)
}

#[test]
fn daily_claim_clock_skew_elapsed_boundary_still_requires_committed_reset()
-> Result<(), DailyClaimError> {
    daily_bounty_scenario(true, false, ClockSkew::DelayedReset)
}

#[test]
fn daily_claim_clock_skew_eligible_without_character_effects_sample() -> Result<(), DailyClaimError>
{
    daily_bounty_scenario(true, false, ClockSkew::LocalBehind)
}

#[derive(Clone, Copy)]
enum ClockSkew {
    None,
    DelayedReset,
    LocalBehind,
}

fn daily_bounty_scenario(
    negotiated: bool,
    refused: bool,
    skew: ClockSkew,
) -> Result<(), DailyClaimError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let (link, commands, outbox) = crate::play::play_channel();
            link.use_shared_frontend();
            let mut app = task_board_app(link).map_err(|e| e.to_string())?;
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(
                        std::time::Duration::from_secs(5),
                        daily_bounty_session(negotiated, refused, skew, &mut app, commands, outbox),
                    )
                    .await?
                })
        })?
        .join()
        .map_err(|_| "daily bounty session test panicked")?
}

async fn daily_bounty_session(
    negotiated: bool,
    refused: bool,
    skew: ClockSkew,
    app: &mut App,
    commands: tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>,
    outbox: crate::play::Outbox,
) -> Result<(), DailyClaimError> {
    use oteryn_session::test_support::wire;
    use oteryn_session::{Admission, Session};

    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let caps = if negotiated {
        &[72, CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1][..]
    } else {
        &[72][..]
    };
    let id = |marker| [marker, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 0];
    let mut reply = panel().weekly.ok_or("Task Board fixture")?;
    reply.weekly_results = None;
    reply.weekly.kills[0].race = "oteryn:creature.rat".into();
    reply.bounty.state = 0;
    reply.bounty.offers.clear();
    reply.bounty.current = 0;
    reply.bounty.selected = 0;
    let local_now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();
    let day = 86_400;
    let (committed_start, server_now) = match skew {
        ClockSkew::None => (local_now - day / 2, local_now),
        ClockSkew::DelayedReset => (local_now - 2 * day, local_now - day - 60),
        ClockSkew::LocalBehind => (local_now + day, local_now + day + 60),
    };
    let scheduled_reset = committed_start + day;
    assert!(committed_start <= server_now && server_now < scheduled_reset);
    reply.bounty.daily_reroll_at = if negotiated { committed_start } else { 0 };
    let server = tokio::spawn(async move {
        use oteryn_session::{read_frame, write_frame};
        let bootstrap = read_frame(&mut peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&bootstrap)?
                .client_bootstrap()?
                .supported_capabilities,
            caps
        );
        write_frame(
            &mut peer,
            &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id: wire::GameSessionId::decode(&id(1))?,
                world_id: wire::WorldId::decode(&id(2))?,
                channel_id: wire::ChannelId::decode(&id(3))?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: caps,
            })?,
        )
        .await?;
        let spatial = wire::world_spatial::encode_world_spatial(
            &wire::world_spatial::WorldSpatialObservation {
                content_generation: [17; 32],
                actor_position: wire::world_spatial::ActorPosition {
                    x: 100,
                    y: 100,
                    floor: 7,
                },
            },
        );
        let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
            .map_err(|e| format!("{e:?}"))?;
        for frame in wire::encode_single_chunk_snapshot(
            1,
            1,
            0,
            &[
                wire::DomainSnapshot {
                    domain_id: 1,
                    revision: 1,
                    snapshot_type: 1,
                    payload: &spatial,
                },
                wire::DomainSnapshot {
                    domain_id: 2,
                    revision: 1,
                    snapshot_type: 1,
                    payload: &overlay,
                },
            ],
        )? {
            write_frame(&mut peer, &frame).await?;
        }

        let script: &[(u32, &[u8])] = if negotiated {
            &[
                (89, &[8, 4, 16, 0, 26, 0]),
                (COMMAND_CLAIM_DAILY_BOUNTY_TOKEN, &[8, 20, 16, 0, 26, 0]),
            ]
        } else {
            &[(89, &[8, 4, 16, 0, 26, 0])]
        };
        for (i, &(kind, payload)) in script.iter().enumerate() {
            let frame = read_frame(&mut peer).await?;
            let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
            assert_eq!((command.command_type, command.payload), (kind, payload));
            assert_eq!(command.command_id, i as u64 + 1);
            if kind == COMMAND_CLAIM_DAILY_BOUNTY_TOKEN && refused {
                reply.refusal = 6;
                reply.bounty.rerolls = model::REROLL_TOKEN_CAP;
            } else if kind == COMMAND_CLAIM_DAILY_BOUNTY_TOKEN {
                reply.bounty.rerolls += 1;
                reply.bounty.daily_reroll_at = scheduled_reset;
            }
            let payload = encode_reply(&reply).map_err(|e| format!("{e:?}"))?;
            write_frame(
                &mut peer,
                &wire::encode_command_result(
                    1,
                    i as u64 + 1,
                    command.command_id,
                    wire::CommandStatus::Accepted,
                    &payload,
                )?,
            )
            .await?;
        }
        // Keep the admitted session live until the client has projected the last reply.
        let _ = read_frame(&mut peer).await;
        Ok::<(), DailyClaimError>(())
    });

    let mut session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&id(4))?,
            admission_material: b"task-board-test",
            client_build_id: "task-board-test",
            supported_capabilities: caps,
            deadline: std::time::Duration::from_secs(3),
        },
    )
    .await?;
    if !negotiated {
        assert!(matches!(
            session
                .gated_command(
                    CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1,
                    COMMAND_CLAIM_DAILY_BOUNTY_TOKEN,
                    &[8, 20, 16, 0, 26, 0],
                )
                .await,
            Err(oteryn_session::SessionError::CapabilityNotSelected {
                capability: CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1
            })
        ));
    }
    let task = tokio::spawn(crate::play::run_session(session, commands, outbox));
    let owner = app.world().non_send::<HostOwner>();
    let link = &owner.play.as_ref().ok_or("active Task Board session")?.link;
    while !link.task_board_panel().selected {
        tokio::task::yield_now().await;
    }
    link.open_task_board();
    while link.task_board_panel().pending {
        tokio::task::yield_now().await;
    }
    let opened = link.task_board_panel();
    if opened.weekly.is_none() {
        if server.is_finished() {
            server.await??;
        }
        return Err(format!("Task Board query failed: {:?}", opened.feedback).into());
    }

    if matches!(skew, ClockSkew::DelayedReset) {
        set_claim_server_clock(app, server_now)?;
    }
    if matches!(skew, ClockSkew::LocalBehind) {
        assert!(link.mechanics_status_clock().is_none());
        assert!(local_now < committed_start && committed_start < server_now);
    }
    app.update();
    let claim_button = |app: &mut App| {
        app.world_mut()
            .query::<(&Text, &ChildOf)>()
            .iter(app.world())
            .find_map(|(text, parent)| {
                (text.0 == "Claim daily reroll token"
                    && app.world().get::<Action>(parent.parent()).is_some())
                .then_some(parent.parent())
            })
    };
    if negotiated {
        let entity = claim_button(app).ok_or("Task Board did not offer the daily bounty claim")?;
        app.world_mut().trigger(Activate { entity });
        let owner = app.world().non_send::<HostOwner>();
        let link = &owner.play.as_ref().ok_or("active Task Board session")?.link;
        assert!(link.task_board_panel().pending);
        while link.task_board_panel().pending {
            tokio::task::yield_now().await;
        }
        app.update();
        if refused {
            let owner = app.world().non_send::<HostOwner>();
            let link = &owner.play.as_ref().ok_or("active Task Board session")?.link;
            assert_eq!(
                link.task_board_panel().feedback,
                Some("The server refused: progression or claim limit reached")
            );
        } else {
            assert!(
                app.world_mut()
                    .query::<&Text>()
                    .iter(app.world())
                    .any(|text| text.0 == "Reroll Tokens: 3 / 10")
            );
        }
        assert!(claim_button(app).is_none());
        if matches!(skew, ClockSkew::DelayedReset) {
            // The scheduled boundary has passed on the server, yet it still
            // serves the same committed reset day and the same claim reply.
            set_claim_server_clock(app, scheduled_reset + 60)?;
            app.update();
            let button = claim_button(app);
            if let Some(entity) = button {
                app.world_mut().trigger(Activate { entity });
            }
            let owner = app.world().non_send::<HostOwner>();
            let link = &owner.play.as_ref().ok_or("active Task Board session")?.link;
            assert_eq!(
                (button.is_some(), link.task_board_panel().pending),
                (false, false),
                "the elapsed boundary must not restore the button or queue a claim"
            );
        }
    } else {
        assert!(claim_button(app).is_none());
        assert!(
            app.world_mut()
                .query::<&Text>()
                .iter(app.world())
                .any(|text| text.0 == "Daily token claim unavailable in this session")
        );
    }
    app.world_mut().non_send_mut::<HostOwner>().play = None;
    task.await?;
    server.await??;
    Ok(())
}

fn set_claim_server_clock(app: &App, unix_seconds: u64) -> Result<(), DailyClaimError> {
    use oteryn_client_ui::mechanics_status::{MechanicsStatus, MechanicsStatusPanel};
    let payload = MechanicsStatus {
        observed_unix_ms: i64::try_from(unix_seconds * 1000)?,
        dust: 0,
        dust_limit: 100,
        deaths: vec![],
        timers: vec![],
        members: vec![],
    }
    .encode()
    .ok_or("Character Effects clock observation")?;
    let mut panel = MechanicsStatusPanel::default();
    assert!(panel.finish(true, &payload));
    let owner = app.world().non_send::<HostOwner>();
    owner
        .play
        .as_ref()
        .ok_or("active session")?
        .link
        .bevy_status_fixture(
            Default::default(),
            Default::default(),
            Default::default(),
            panel,
        );
    Ok(())
}

#[test]
fn daily_claim_button_tracks_confirmed_cooldown_and_token_cap()
-> Result<(), Box<dyn std::error::Error>> {
    let mut value = panel();
    value.daily_bounty_selected = true;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();
    let mut reply = value.weekly.take().ok_or("Task Board fixture")?;
    reply.weekly_results = None;
    reply.weekly.kills[0].race = "oteryn:creature.rat".into();
    reply.bounty.state = 0;
    reply.bounty.selected = 0;
    reply.bounty.current = 0;
    reply.bounty.offers.clear();
    let (mut app, mut commands, outbox) = extra_fixture(value)?;
    for (rerolls, claim_at, refusal, enabled) in [
        (0, now + 86_400, 0, true),
        (0, 0, 0, true),
        (model::REROLL_TOKEN_CAP, now, 0, false),
        (model::REROLL_TOKEN_CAP + 1, now, 0, false),
        (model::REROLL_TOKEN_CAP - 1, now, 0, true),
        (model::REROLL_TOKEN_CAP - 1, now, 5, false),
        (model::REROLL_TOKEN_CAP - 1, now, 0, false),
    ] {
        reply.bounty.rerolls = rerolls;
        reply.bounty.daily_reroll_at = claim_at;
        reply.refusal = refusal;
        outbox.bevy_task_board_full_result(
            &oteryn_client_runtime::raw_feature::GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: oteryn_session::CommandStatus::Accepted,
                payload: encode_reply(&reply).map_err(|error| format!("{error:?}"))?,
            },
        );
        app.update();
        let button = app
            .world_mut()
            .query::<(Entity, &Action)>()
            .iter(app.world())
            .find_map(|(entity, action)| {
                matches!(action.kind, Kind::ClaimDailyBountyToken).then_some(entity)
            });
        assert_eq!(
            button.is_some(),
            enabled,
            "{rerolls} tokens, claim at {claim_at}, refusal {refusal}"
        );
        if let Some(entity) = button {
            app.world_mut().trigger(Activate { entity });
            assert!(matches!(
                commands.try_recv()?,
                crate::combat_input::PlayCommand::Feature(command)
                    if command.kind == COMMAND_CLAIM_DAILY_BOUNTY_TOKEN
            ));
        }
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}
