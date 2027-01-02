use crate::character_selection::ChannelChoice;
use crate::play::{play_channel, run_session};
use oteryn_platform_contracts::DirectoryPvpType;
use oteryn_session::channel_switch::{self, SwitchLock, SwitchStatus};
use oteryn_session::test_support::wire::{self, DomainSnapshot};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
const DEADLINE: Duration = Duration::from_secs(5);
const CURRENT: &str = "03030303-0303-7003-8003-030303030303";
const TARGET: &str = "05050505-0505-7005-8005-050505050505";
const CAPABILITIES: &[u32] = &[channel_switch::CAPABILITY_CHANNEL_SWITCH_V1];

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

async fn join(peer: &mut DuplexStream) -> Result<(), Error> {
    read_frame(peer).await?;
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPABILITIES,
        })?,
    )
    .await?;
    let spatial =
        wire::world_spatial::encode_world_spatial(&wire::world_spatial::WorldSpatialObservation {
            content_generation: [1; 32],
            actor_position: wire::world_spatial::ActorPosition {
                x: 100,
                y: 100,
                floor: 7,
            },
        });
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let domains = [
        DomainSnapshot {
            domain_id: 1,
            revision: 1,
            snapshot_type: 1,
            payload: &spatial,
        },
        DomainSnapshot {
            domain_id: 2,
            revision: 1,
            snapshot_type: 1,
            payload: &overlay,
        },
    ];
    for frame in wire::encode_single_chunk_snapshot(1, 1, 0, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn reply(
    peer: &mut DuplexStream,
    kind: u32,
    payload: &[u8],
    response: &[u8],
) -> Result<(), Error> {
    let received = read_frame(peer).await?;
    let command = wire::decode_wire_envelope(&received)?.client_command(1)?;
    assert_eq!(command.command_type, kind);
    assert_eq!(command.payload, payload);
    let frame = wire::encode_command_result(
        1,
        command.command_id,
        command.command_id,
        wire::CommandStatus::Accepted,
        response,
    )?;
    write_frame(peer, &frame).await?;
    Ok(())
}

#[test]
fn channel_picker_rechecks_cleared_combat_lock() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(DEADLINE, exercise_picker()).await? })
        })?
        .join()
        .map_err(|_| "channel picker scenario panicked")?
}

async fn exercise_picker() -> Result<(), Error> {
    let (client, mut peer) = tokio::io::duplex(16 * 1024);
    let character = id(4);
    let (session, joined) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&character)?,
                admission_material: b"grant",
                client_build_id: "channel-picker-test",
                supported_capabilities: CAPABILITIES,
                deadline: DEADLINE,
            },
        ),
        join(&mut peer),
    );
    joined?;
    let (link, commands, outbox) = play_channel();
    let target = id(5);
    let channels = [CURRENT, TARGET].map(|id| ChannelChoice {
        ping: Default::default(),
        id: id.into(),
        name: id.into(),
        region: "Test".into(),
        pvp_type: DirectoryPvpType::OptionalPvp,
    });
    link.world_channels("character", CURRENT, &channels);
    let task = tokio::spawn(run_session(session?, commands, outbox));
    while !link.channel_switch_panel().selected {
        tokio::task::yield_now().await;
    }
    link.channel_switch_open();
    let locked = SwitchStatus {
        lock: SwitchLock::Combat,
        cooldown_left_ms: 0,
    };
    let status = channel_switch::COMMAND_TYPE_CHANNEL_SWITCH_STATUS;
    reply(
        &mut peer,
        status,
        &[],
        &channel_switch::encode_status(locked).ok_or("combat status")?,
    )
    .await?;
    let counts = channel_switch::encode_load(&[(id(3), 2), (target, 1)]).ok_or("channel load")?;
    reply(
        &mut peer,
        channel_switch::COMMAND_TYPE_CHANNEL_LOAD,
        &[],
        &counts,
    )
    .await?;

    assert_eq!(link.channel_switch_panel().status, Some(locked));
    link.channel_switch_select(target);
    assert_eq!(
        link.channel_switch_panel().error,
        Some(oteryn_client_ui::channel_switch::lock_text(locked.lock, 0))
    );

    // The next server status is ready. Dismiss the lock in the same picker to get it.
    let ready = channel_switch::encode_status(SwitchStatus::READY).ok_or("ready status")?;
    link.channel_switch_back();
    let panel = link.channel_switch_panel();
    assert!(panel.open);
    assert!(
        panel.pending,
        "dismissing the combat lock must re-request status"
    );
    assert_eq!(panel.error, None);
    link.channel_switch_select(target);
    let panel = link.channel_switch_panel();
    assert_eq!(
        panel.error, None,
        "a click during refresh must not restore the stale lock"
    );
    assert_eq!(panel.confirming, None);
    reply(&mut peer, status, &[], &ready).await?;
    while link.channel_switch_panel().pending {
        tokio::task::yield_now().await;
    }

    assert_eq!(
        link.channel_switch_panel().status,
        Some(SwitchStatus::READY)
    );
    assert!(link.channel_switch_panel().open);
    link.channel_switch_select(target);
    assert_eq!(link.channel_switch_panel().confirming, Some(target));
    assert!(link.channel_switch_confirm());
    reply(
        &mut peer,
        channel_switch::COMMAND_TYPE_CHANNEL_SWITCH_REQUEST,
        &target,
        &ready,
    )
    .await?;
    drop(peer);
    task.await?;
    assert_eq!(
        link.channel_switch_target()
            .ok_or("accepted switch target")?
            .channel_id,
        TARGET
    );
    Ok(())
}

#[test]
fn dismissing_channel_lock_errors_refreshes_all_statuses() -> Result<(), Error> {
    for lock in [SwitchLock::Combat, SwitchLock::Trade, SwitchLock::ValueTransaction,
        SwitchLock::Event, SwitchLock::Transition, SwitchLock::Checkpoint, SwitchLock::NoLogout] {
        let (link, mut commands, outbox) = play_channel();
        {
            let mut mailbox = crate::play::mailbox::lock(&outbox.0);
            let panel = &mut mailbox.channel_switch;
            panel.selected = true;
            panel.open = true;
            panel.status = Some(SwitchStatus { lock, cooldown_left_ms: 0 });
            panel.error = Some(format!("{lock:?}"));
        }
        link.channel_switch_back();
        let Some(command) = outbox.fixture_feature_command(commands.try_recv()?) else {
            return Err("expected a channel status query".into());
        };
        assert_eq!(command.kind, channel_switch::COMMAND_TYPE_CHANNEL_SWITCH_STATUS);
    }
    Ok(())
}
