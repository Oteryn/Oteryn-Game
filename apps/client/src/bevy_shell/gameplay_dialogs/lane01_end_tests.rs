use super::{Choice, HostOwner, Phase, TileCoord};

impl crate::window_tests::HouseFixtures for crate::play::PlayLink {
    fn fixture_house_bid_refresh(self) -> Result<Self, String> {
        use bevy::prelude::{App, MinimalPlugins, Update};
        let mut owner = HostOwner::new(None).map_err(|error| error.to_string())?;
        owner.play = Some(super::super::owner::ActivePlay {
            view: crate::play::PlayView::new(TileCoord::new(101, 200), 7, &[])
                .map_err(|error| error.to_string())?,
            link: self,
        });
        owner.phase = Phase::Playing;
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_non_send(owner)
            .add_systems(Update, super::refresh_house_auction);
        app.update();
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        Ok(owner.play.take().ok_or("play missing")?.link)
    }

    fn fixture_force_disconnect_choice(self) -> Result<String, String> {
        let mut owner = HostOwner::new(None).map_err(|error| error.to_string())?;
        owner.play = Some(super::super::owner::ActivePlay {
            view: crate::play::PlayView::new(TileCoord::new(101, 200), 7, &[])
                .map_err(|error| error.to_string())?,
            link: self,
        });
        owner.phase = Phase::Playing;
        owner.request_logout_confirmation_at(
            std::time::Instant::now() + std::time::Duration::from_secs(6),
        );
        let id = owner
            .dialogs
            .pending
            .as_ref()
            .ok_or("force confirmation was not opened")?
            .id;
        assert!(owner.choose_dialog(id, Choice::ForceLogout));
        assert!(owner.play.is_none());
        assert!(!owner.choose_dialog(id, Choice::ForceLogout));
        Ok(owner.status.clone())
    }
}

type Error = Box<dyn std::error::Error + Send + Sync>;

#[test]
fn lane01_switch_correlation_wins_before_buffered_push_overflow() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()?
                .block_on(async {
                    tokio::time::timeout(
                        std::time::Duration::from_secs(15),
                        switch_before_overflow(),
                    )
                    .await?
                })
        })?
        .join()
        .map_err(|_| "switch scenario panicked")?
}

async fn switch_before_overflow() -> Result<(), Error> {
    use crate::play::{PlayEnd, PlayView};
    use oteryn_protocol_oteryn::{
        self as wire, channel_switch as channel, zones_nologout as messages,
    };
    use oteryn_session::{read_frame, write_frame};
    use std::time::Duration;
    let (session, mut peer) = switch_admission().await?;
    let (link, commands, outbox) = crate::play::play_channel();
    let task = tokio::spawn(crate::play::run_session(session, commands, outbox));
    let target = "05050505-0505-7005-8005-050505050505";
    let target_id =
        oteryn_platform_client::native_login::parse_uuid_v7(target).ok_or("target UUID")?;
    link.world_channels(
        "Test character",
        "04040404-0404-7004-8004-040404040404",
        &[crate::character_selection::ChannelChoice {
            ping: Default::default(),
            id: target.into(),
            name: "Second".into(),
            pvp_type: oteryn_platform_contracts::DirectoryPvpType::OptionalPvp,
            region: "test".into(),
        }],
    );
    while !link.channel_switch_panel().selected {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    link.channel_switch_open();
    let status = channel::encode_status(channel::SwitchStatus::READY).ok_or("switch ready")?;
    let load = channel::encode_load(&[(target_id, 0)]).ok_or("channel load")?;
    for (offset, kind, body) in [
        (1, channel::COMMAND_TYPE_CHANNEL_SWITCH_STATUS, &status),
        (2, channel::COMMAND_TYPE_CHANNEL_LOAD, &load),
    ] {
        let frame = read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_type, kind);
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                40 + offset,
                command.command_id,
                wire::CommandStatus::Accepted,
                body,
            )?,
        )
        .await?;
    }

    let notice = messages::encode_server_message(&messages::ServerMessage::StatusText(
        "Queued notice".into(),
    ))
    .map_err(|error| format!("{error:?}"))?;
    let limit = u64::try_from(oteryn_session::MAX_QUEUED_EVENTS)?;
    for revision in 1..=limit {
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, 42 + revision, 57, revision - 1, revision, 1, &notice)?,
        )
        .await?;
    }
    write_frame(&mut peer, &wire::encode_liveness_probe(1, 1)?).await?;
    let frame = read_frame(&mut peer).await?;
    assert_eq!(
        wire::decode_wire_envelope(&frame)?
            .liveness_ack(1)?
            .probe_id,
        1
    );

    link.channel_switch_select(target_id);
    assert!(link.channel_switch_confirm());
    let frame = read_frame(&mut peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(
        command.command_type,
        channel::COMMAND_TYPE_CHANNEL_SWITCH_REQUEST
    );
    assert_eq!(channel::decode_request(command.payload), Some(target_id));
    write_frame(
        &mut peer,
        &wire::encode_state_delta(1, 43 + limit, 57, limit, limit + 1, 1, &notice)?,
    )
    .await?;
    write_frame(
        &mut peer,
        &wire::encode_command_result(
            1,
            44 + limit,
            command.command_id,
            wire::CommandStatus::Accepted,
            &status,
        )?,
    )
    .await?;
    task.await?;
    let mut view = PlayView::new(TileCoord::new(101, 200), 7, &[])?;
    assert_eq!(
        view.tick(&link),
        Err(PlayEnd::LoggedOut),
        "the correlated switch must commit before draining the overflowing pushes"
    );
    assert_eq!(
        link.channel_switch_target()
            .as_ref()
            .map(|target| target.channel_id.as_str()),
        Some(target)
    );
    assert_eq!(view.tick(&link), Ok(()));
    Ok(())
}

async fn switch_admission() -> Result<(oteryn_session::Session<DuplexStream>, DuplexStream), Error>
{
    use oteryn_protocol_oteryn::{self as wire, DomainSnapshot, world_spatial};
    use oteryn_session::{Admission, Session, read_frame, write_frame};
    use std::time::Duration;

    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let caps = &[92, 512];
    let identity = |marker| {
        let mut bytes = [marker; 16];
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        bytes
    };
    let server = async {
        let frame = read_frame(&mut peer).await?;
        let envelope = wire::decode_wire_envelope(&frame)?;
        let hello = envelope.client_bootstrap()?;
        assert_eq!(hello.supported_capabilities, caps);
        let accepted = wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&identity(1))?,
            world_id: wire::WorldId::decode(&identity(20))?,
            channel_id: wire::ChannelId::decode(&identity(21))?,
            connection_generation: 1,
            current_server_sequence: 40,
            next_command_id: 7,
            schema_revision: 1,
            selected_capabilities: caps,
        })?;
        write_frame(&mut peer, &accepted).await?;
        let spatial =
            world_spatial::encode_world_spatial(&world_spatial::WorldSpatialObservation {
                content_generation: [1; 32],
                actor_position: world_spatial::ActorPosition {
                    x: 101,
                    y: 200,
                    floor: 7,
                },
            });
        for frame in wire::encode_single_chunk_snapshot(
            1,
            1,
            40,
            &[
                DomainSnapshot {
                    domain_id: 1,
                    revision: 1,
                    snapshot_type: 1,
                    payload: &spatial,
                },
                DomainSnapshot {
                    domain_id: 2,
                    revision: 0,
                    snapshot_type: 1,
                    payload: &[],
                },
                DomainSnapshot {
                    domain_id: 57,
                    revision: 0,
                    snapshot_type: 1,
                    payload: &[8, 1],
                },
            ],
        )? {
            write_frame(&mut peer, &frame).await?;
        }
        Ok::<(), Error>(())
    };
    let admission = Admission {
        appearance_items: None,
        schema_revision: 1,
        character_id: wire::CharacterId::decode(&identity(4))?,
        admission_material: b"switch race grant",
        client_build_id: "client-switch-race",
        supported_capabilities: caps,
        deadline: Duration::from_secs(3),
    };
    let (session, served) = tokio::join!(Session::admit(client, admission), server);
    served?;
    Ok((session?, peer))
}

use std::{
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll, Waker},
};
use tokio::io::{AsyncRead, AsyncWrite, DuplexStream, ReadBuf};

#[derive(Clone, Copy)]
enum WireMode {
    Open,
    Zero,
    Prefix,
    Failed,
}

struct WritePause {
    state: Mutex<(WireMode, Option<Waker>)>,
    reached: tokio::sync::Notify,
}

impl WritePause {
    fn mode(&self, mode: WireMode) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.0 = mode;
        if let Some(waker) = state.1.take() {
            waker.wake();
        }
    }
}

struct PausedWire {
    stream: DuplexStream,
    pause: Arc<WritePause>,
}

impl AsyncRead for PausedWire {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, buffer)
    }
}

impl AsyncWrite for PausedWire {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let pause = self.pause.clone();
        let mut state = pause
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match state.0 {
            WireMode::Open => Pin::new(&mut self.stream).poll_write(cx, bytes),
            WireMode::Zero => {
                state.1 = Some(cx.waker().clone());
                pause.reached.notify_one();
                Poll::Pending
            }
            WireMode::Prefix => {
                let written =
                    std::task::ready!(Pin::new(&mut self.stream).poll_write(cx, &bytes[..1]))?;
                state.0 = WireMode::Zero;
                pause.reached.notify_one();
                Poll::Ready(Ok(written))
            }
            WireMode::Failed => {
                Poll::Ready(Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe)))
            }
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

#[test]
fn lane01_zero_byte_move_retirement_sends_no_mutation_and_gives_no_advice() -> Result<(), Error> {
    write_pause_scenario(false)
}

#[test]
fn lane01_positive_move_prefix_gets_one_notice_when_logout_races_loss() -> Result<(), Error> {
    write_pause_scenario(true)
}

fn write_pause_scenario(issued: bool) -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()?
                .block_on(async {
                    tokio::time::timeout(
                        std::time::Duration::from_secs(15),
                        move_write_pause(issued),
                    )
                    .await?
                })
        })?
        .join()
        .map_err(|_| "item write scenario panicked")?
}

async fn move_write_pause(issued: bool) -> Result<(), Error> {
    use crate::play::{play_channel, run_session};
    use oteryn_client_ui::inventory::movement::DragItem;
    use oteryn_protocol_oteryn::{self as wire, DomainSnapshot, world_spatial_entities as spatial};
    use oteryn_session::{Admission, Session, read_frame, write_frame};
    use std::{num::NonZeroU64, time::Duration};
    use tokio::io::AsyncReadExt;
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let pause = Arc::new(WritePause {
        state: Mutex::new((WireMode::Open, None)),
        reached: tokio::sync::Notify::new(),
    });
    let mut id = [7; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    let caps = [4, 6, 21];
    let admission = Admission {
        appearance_items: None,
        schema_revision: 1,
        character_id: wire::CharacterId::decode(&id)?,
        admission_material: b"write-pause grant",
        client_build_id: "lane01",
        supported_capabilities: &caps,
        deadline: Duration::from_secs(3),
    };
    let server = async {
        read_frame(&mut peer).await?;
        write_frame(
            &mut peer,
            &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id: wire::GameSessionId::decode(&id)?,
                world_id: wire::WorldId::decode(&id)?,
                channel_id: wire::ChannelId::decode(&id)?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: &caps,
            })?,
        )
        .await?;
        let position = wire::world_spatial::ActorPosition {
            x: 101,
            y: 200,
            floor: 7,
        };
        let actor = spatial::encode_world_spatial_entities_snapshot(
            &spatial::WorldSpatialEntitiesSnapshot {
                content_generation: [1; 32],
                actor_position: position,
                own_identity: id,
                entities: vec![spatial::WorldSpatialEntity {
                    entity: spatial::EntityRef {
                        identity: id,
                        generation: 1,
                    },
                    position,
                    kind: spatial::EntityKind::Player,
                    motion: None,
                    display_name: None,
                    detail: spatial::EntityDetail::Actor {
                        direction: wire::world_spatial::StepDirection::South,
                        appearance_ref: 0,
                        health_percent: 100,
                    },
                }],
            },
        )
        .map_err(|error| format!("{error:?}"))?;
        for frame in wire::encode_single_chunk_snapshot(
            1,
            1,
            0,
            &[
                DomainSnapshot {
                    domain_id: 1,
                    revision: 1,
                    snapshot_type: 2,
                    payload: &actor,
                },
                DomainSnapshot {
                    domain_id: 2,
                    revision: 0,
                    snapshot_type: 1,
                    payload: &[],
                },
                DomainSnapshot {
                    domain_id: 9,
                    revision: 1,
                    snapshot_type: 1,
                    payload: &[],
                },
            ],
        )? {
            write_frame(&mut peer, &frame).await?;
        }
        Ok::<(), Error>(())
    };
    let (session, server) = tokio::join!(
        Session::admit(
            PausedWire {
                stream: client,
                pause: pause.clone()
            },
            admission
        ),
        server
    );
    server?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session?, commands, outbox));
    while link.inventory_panel().inventory.is_none() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    pause.mode(if issued {
        WireMode::Prefix
    } else {
        WireMode::Zero
    });
    assert!(link.item_drag_begin(DragItem {
        handle: NonZeroU64::MIN,
        count: 1,
        equipped: false
    }));
    link.item_drag_drop(Some(oteryn_session::ItemMoveDestination::MainBackpack));
    pause.reached.notified().await;
    if issued {
        assert_eq!(peer.read_u8().await?, 0, "positive length-prefix byte");
    }
    link.request_logout();
    pause.mode(if issued {
        WireMode::Failed
    } else {
        WireMode::Open
    });
    if !issued {
        let frame = read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!((command.command_type, command.command_id), (23, 1));
        let body = wire::logout::encode_logout_result(wire::logout::LogoutResult::Accepted)
            .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                1,
                command.command_id,
                wire::CommandStatus::Accepted,
                &body,
            )?,
        )
        .await?;
    }
    task.await?;
    assert!(!link.item_movement().pending);
    let status = crate::bevy_shell::offline_training_logout_status(link)?;
    assert_eq!(
        status
            .matches("Check both locations before moving the item again.")
            .count(),
        usize::from(issued),
        "{status:?}"
    );
    Ok(())
}

#[path = "lane01_exit_race_tests.rs"]
mod exit_races;
