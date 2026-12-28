use super::{Error, switch_admission};
use crate::play::{PlayEnd, PlayLink, PlayView, play_channel};
use oteryn_protocol_oteryn::{
    self as wire, channel_switch as channel, loop_training as training, world_spatial,
    world_spatial_entities,
};
use oteryn_renderer::TileCoord;
use oteryn_session::{CommandStatus, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

fn run(case: impl Future<Output = Result<(), Error>> + Send + 'static) -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()?
                .block_on(async { tokio::time::timeout(Duration::from_secs(15), case).await? })
        })?
        .join()
        .map_err(|_| "exit race panicked")?
}

#[derive(Clone, Copy)]
enum Exit {
    Switch,
    Training,
}

async fn switched_target(link: &PlayLink, peer: &mut DuplexStream) -> Result<[u8; 16], Error> {
    let target = "05050505-0505-7005-8005-050505050505";
    let id = oteryn_platform_client::native_login::parse_uuid_v7(target).ok_or("target UUID")?;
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
    let load = channel::encode_load(&[(id, 0)]).ok_or("channel load")?;
    for (sequence, kind, body) in [
        (41, channel::COMMAND_TYPE_CHANNEL_SWITCH_STATUS, status),
        (42, channel::COMMAND_TYPE_CHANNEL_LOAD, load),
    ] {
        let frame = read_frame(peer).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_type, kind);
        reply(peer, sequence, command.command_id, &body).await?;
    }
    Ok(id)
}

async fn reply(
    peer: &mut DuplexStream,
    sequence: u64,
    command: u64,
    body: &[u8],
) -> Result<(), Error> {
    write_frame(
        peer,
        &wire::encode_command_result(1, sequence, command, CommandStatus::Accepted, body)?,
    )
    .await?;
    Ok(())
}

async fn queue_render_failure(
    peer: &mut DuplexStream,
    sequence: u64,
    exit: Exit,
) -> Result<(), Error> {
    // The world-position codec admits the full i32 range. Drawing a viewport centered at
    // this position fails its checked right-edge calculation.
    let actor_position = world_spatial::ActorPosition {
        x: i32::MAX,
        y: 200,
        floor: 7,
    };
    let (kind, spatial) = match exit {
        Exit::Switch => (
            1,
            world_spatial::encode_world_spatial(&world_spatial::WorldSpatialObservation {
                content_generation: [1; 32],
                actor_position,
            }),
        ),
        Exit::Training => {
            use world_spatial_entities as spatial;
            let mut identity = [4; 16];
            identity[6] = 0x70;
            identity[8] = 0x80;
            let delta = spatial::encode_world_spatial_entities_delta_with_item_handles(
                &spatial::WorldSpatialEntitiesDelta {
                    content_generation: [1; 32],
                    actor_position,
                    enter: Vec::new(),
                    update: vec![spatial::WorldSpatialEntity {
                        entity: spatial::EntityRef {
                            identity,
                            generation: 1,
                        },
                        position: actor_position,
                        kind: spatial::EntityKind::Player,
                        motion: None,
                        display_name: None,
                        detail: spatial::EntityDetail::Actor {
                            direction: world_spatial::StepDirection::South,
                            appearance_ref: 0,
                            health_percent: 100,
                        },
                    }],
                    leave: Vec::new(),
                },
            )
            .map_err(oteryn_session::SessionError::WorldSpatial)?;
            (2, delta)
        }
    };
    write_frame(
        peer,
        &wire::encode_state_delta(1, sequence, 1, 1, 2, kind, &spatial)?,
    )
    .await?;
    write_frame(peer, &wire::encode_liveness_probe(1, 1)?).await?;
    let frame = read_frame(peer).await?;
    assert_eq!(
        wire::decode_wire_envelope(&frame)?
            .liveness_ack(1)?
            .probe_id,
        1
    );
    Ok(())
}

async fn render_exit_race(exit: Exit, exit_first: bool) -> Result<(), Error> {
    let (link, mut peer, task) = match exit {
        Exit::Switch => {
            let (session, peer) = switch_admission().await?;
            let (link, commands, outbox) = play_channel();
            let task = tokio::spawn(crate::play::run_session(session, commands, outbox));
            (link, peer, task)
        }
        Exit::Training => PlayLink::fixture_start_wire(&[4, 6, 18, 21, 54]).await?,
    };
    let (target, sequence, body) = match exit {
        Exit::Switch => {
            let target = switched_target(&link, &mut peer).await?;
            (
                Some(target),
                43,
                channel::encode_status(channel::SwitchStatus::READY).ok_or("ready")?,
            )
        }
        Exit::Training => {
            while !link.training_panel().selected {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let body = training::encode_training_result(training::TrainingResult {
                disposition: 3,
                revision: 4,
                pool_seconds: 600,
                charges: 0,
            })
            .map_err(|error| format!("{error:?}"))?;
            (None, 41, body)
        }
    };
    queue_render_failure(&mut peer, sequence, exit).await?;
    if let Some(target) = target {
        link.channel_switch_select(target);
        assert!(link.channel_switch_confirm());
    } else {
        link.training_open();
        link.training_edit(0, "12".into());
        link.training_request(oteryn_client_ui::training::Intent::Offline);
    }
    let frame = read_frame(&mut peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(
        command.command_type,
        match exit {
            Exit::Switch => channel::COMMAND_TYPE_CHANNEL_SWITCH_REQUEST,
            Exit::Training => training::COMMAND_TYPE_OFFLINE_TRAINING,
        }
    );
    let mut view = PlayView::new(TileCoord::new(101, 200), 7, &[])?;
    if !exit_first {
        assert!(
            matches!(view.tick(&link), Err(PlayEnd::Ended(_))),
            "render fault must claim the report while the reply is pending"
        );
    }
    reply(&mut peer, sequence + 1, command.command_id, &body).await?;
    task.await?;
    let expected = if exit_first {
        Err(PlayEnd::LoggedOut)
    } else {
        Ok(())
    };
    assert_eq!(
        view.tick(&link),
        expected,
        "late render or exit delivered the wrong disposition"
    );
    assert_eq!(
        link.channel_switch_target().is_some(),
        exit_first && target.is_some(),
        "fault-first switch must never publish a destination"
    );
    assert_eq!(
        link.training_completion()(),
        exit_first && target.is_none(),
        "fault-first training must never confirm a training action"
    );
    assert_eq!(
        view.tick(&link),
        Ok(()),
        "terminal report was delivered twice"
    );
    Ok(())
}

#[test]
fn render_fault_blocks_a_late_valid_channel_switch() -> Result<(), Error> {
    run(render_exit_race(Exit::Switch, false))
}

#[test]
fn correlated_channel_switch_wins_over_a_pending_render_fault() -> Result<(), Error> {
    run(render_exit_race(Exit::Switch, true))
}

#[test]
fn render_fault_blocks_a_late_valid_training_acceptance() -> Result<(), Error> {
    run(render_exit_race(Exit::Training, false))
}

#[test]
fn correlated_training_wins_over_a_pending_render_fault() -> Result<(), Error> {
    run(render_exit_race(Exit::Training, true))
}
