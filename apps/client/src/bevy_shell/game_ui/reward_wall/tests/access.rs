use super::*;
use crate::play::run_session;
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_session::{
    Admission, CommandStatus, Session, read_frame, test_support::wire, write_frame,
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::DuplexStream;

type WireError = Box<dyn std::error::Error + Send + Sync>;
const DEADLINE: Duration = Duration::from_secs(10);

#[test]
fn gap_0580_daily_reward_access() -> Result<(), WireError> {
    scenario(true)
}

#[test]
fn daily_reward_legacy_bytes_without_access() -> Result<(), WireError> {
    scenario(false)
}

fn scenario(remote: bool) -> Result<(), WireError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let (mut app, commands, outbox) = fixture().map_err(|err| err.to_string())?;
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(DEADLINE, exchange(&mut app, commands, outbox, remote))
                        .await?
                })
        })?
        .join()
        .map_err(|_| "Reward Wall test thread panicked")?
}

async fn exchange(
    app: &mut App,
    commands: tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    outbox: Outbox,
    remote: bool,
) -> Result<(), WireError> {
    let (client, server) = tokio::io::duplex(16 * 1024);
    let mut peer = tokio::spawn(script(server, remote));
    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&id(4))?,
            admission_material: b"grant",
            client_build_id: "reward-wall-wire",
            supported_capabilities: &[182, 580],
            deadline: DEADLINE,
        },
    )
    .await?;
    let task = tokio::spawn(run_session(session, commands, outbox.clone()));
    wait(app, |panel| panel.selected).await?;
    app.world_mut().non_send_mut::<HostOwner>().route_input(
        &[NormalizedInputEvent::Key {
            code: KeyCode::new(7)?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::one(Modifier::Control),
            repeat: false,
        }],
        false,
    );
    tokio::select! {
        result = wait(app, |panel| panel.details.is_some() && !panel.pending) => result?,
        result = &mut peer => {
            result??;
            return Err("Wire peer finished before the Reward Wall loaded".into());
        }
    }
    if remote {
        outbox.push(vec![oteryn_session::SessionEvent::ServerSaveCountdown(
            oteryn_session::AppliedDelta {
                server_sequence: 10,
                base_revision: 0,
                new_revision: 1,
                value: oteryn_session::ServerSaveCountdown {
                    ending_epoch: 42,
                    minutes_remaining: 3,
                },
            },
        )]);
        app.update();
        let text = texts(app);
        assert!(text.contains("Instant Reward Access tokens: 2"), "{text}");
        assert!(text.contains("Reward resets in about 20 min"), "{text}");
        assert!(!text.contains("Reward resets in about 3 min"), "{text}");
        click(app, Kind::Collect).map_err(|err| err.to_string())?;
        click_caption(app, "Collect remotely (1 token)").map_err(|err| err.to_string())?;
    } else {
        assert!(!texts(app).contains("Collect remotely"));
        click(app, Kind::Collect).map_err(|err| err.to_string())?;
    }
    peer.await??;
    wait(app, |panel| panel.wall.is_some_and(|wall| wall.claimed)).await?;
    let text = texts(app);
    assert!(text.contains("Daily reward claimed"));
    if remote {
        assert!(text.contains("Instant Reward Access tokens: 1"), "{text}");
    }
    task.abort();
    Ok(())
}

async fn wait(app: &mut App, ready: impl Fn(&DailyRewardPanel) -> bool) -> Result<(), WireError> {
    loop {
        app.update();
        let owner = app.world().non_send::<HostOwner>();
        if ready(&owner.play.as_ref().ok_or("play")?.link.daily_reward_panel()) {
            return Ok(());
        }
        tokio::task::yield_now().await;
    }
}

fn id(last: u8) -> [u8; 16] {
    let mut id = [last; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

async fn script(mut server: DuplexStream, remote: bool) -> Result<(), WireError> {
    read_frame(&mut server).await?;
    write_frame(
        &mut server,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: if remote { &[182, 580] } else { &[182] },
        })?,
    )
    .await?;
    let spatial =
        wire::world_spatial::encode_world_spatial(&wire::world_spatial::WorldSpatialObservation {
            content_generation: [17; 32],
            actor_position: wire::world_spatial::ActorPosition {
                x: 100,
                y: 100,
                floor: 7,
            },
        });
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|err| format!("{err:?}"))?;
    let domains = [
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
    ];
    for frame in wire::encode_single_chunk_snapshot(1, 1, 0, &domains)? {
        write_frame(&mut server, &frame).await?;
    }
    let wall = daily_reward::DailyRewardWall {
        lane_day: 8,
        streak: 9,
        jokers: 2,
        claimed: false,
        claim_enabled: !remote,
    };
    let mut details = daily_reward::details::Details::empty(42);
    if remote {
        details.next_reset_at = Some(i64::try_from(
            (SystemTime::now() + Duration::from_secs(1200))
                .duration_since(UNIX_EPOCH)?
                .as_millis(),
        )?);
    }
    let wall = if remote {
        wall.encode_remote(true, 2)
    } else {
        wall.encode()
    }
    .map_err(|err| format!("{err:?}"))?;
    let details = details.encode()?;
    if !remote {
        assert_eq!(wall, [8, 8, 16, 9, 24, 2, 32, 0, 40, 1]);
        assert_eq!(&details[..12], b"DRD1\x2a\0\0\0\0\0\0\0");
        assert_eq!(&details[12..], &[0; 361]);
    }
    let shrine_use =
        wire::world_object::encode_use_intent(&wire::world_object::WorldObjectTarget {
            placement: b"oteryn:placement/daily-reward-shrine".to_vec(),
            expected_revision: 0,
        })
        .map_err(|err| format!("{err:?}"))?;
    let claim = daily_reward::DailyRewardResult {
        disposition: 1,
        transaction_id: Some(id(5)),
    }
    .encode()
    .map_err(|err| format!("{err:?}"))?;
    for (index, (kind, request, reply)) in [
        (
            daily_reward::returner::QUERY,
            &[][..],
            daily_reward::returner::Reply { state: 0, id: None }.encode()?,
        ),
        (
            2,
            shrine_use.as_slice(),
            vec![8, if remote { 5 } else { 1 }],
        ),
        (if remote { 6322 } else { 355 }, &[], wall),
        (if remote { 6323 } else { 738 }, &[], details),
        (if remote { 6321 } else { 354 }, &[], claim),
    ]
    .into_iter()
    .enumerate()
    {
        let frame = read_frame(&mut server).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(
            command.command_type, kind,
            "Reward Wall command at exchange {index}"
        );
        assert_eq!(command.payload, request);
        write_frame(
            &mut server,
            &wire::encode_command_result(
                1,
                index as u64 + 1,
                command.command_id,
                CommandStatus::Accepted,
                &reply,
            )?,
        )
        .await?;
    }
    Ok(())
}
