use crate::play::{play_channel, run_session};
use bevy::prelude::App;
use oteryn_session::{
    Admission, CommandStatus, Session, read_frame, test_support::wire, write_frame,
};
use std::time::Duration;
use tokio::{io::DuplexStream, runtime::Runtime, task::JoinHandle};

pub(crate) type Error = Box<dyn std::error::Error + Send + Sync>;
const DEADLINE: Duration = Duration::from_secs(3);

pub(crate) struct StatusWindowTest {
    pub app: App,
    peer: DuplexStream,
    runtime: Runtime,
    task: JoinHandle<()>,
}

pub(crate) fn scenario(
    test: impl FnOnce() -> Result<(), Error> + Send + 'static,
) -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(test)?
        .join()
        .map_err(|_| "status test thread failed")?
}

async fn join(peer: &mut DuplexStream, caps: &[u32]) -> Result<(), Error> {
    read_frame(peer).await?;
    let mut id = [1; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id)?,
            world_id: wire::WorldId::decode(&id)?,
            channel_id: wire::ChannelId::decode(&id)?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: caps,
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
        .map_err(|error| format!("{error:?}"))?;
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
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

impl StatusWindowTest {
    pub(crate) fn new(capability: u32, compact: bool) -> Result<Self, Error> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let (link, commands, outbox) = play_channel();
        let (client, mut peer) = tokio::io::duplex(64 * 1024);
        let caps = [capability];
        let mut character = [4; 16];
        character[6] = 0x70;
        character[8] = 0x80;
        let task = runtime.block_on(async {
            let admission = Session::admit(
                client,
                Admission {
                    appearance_items: None,
                    schema_revision: 1,
                    character_id: wire::CharacterId::decode(&character)?,
                    admission_material: b"status-fixture",
                    client_build_id: "status-test",
                    supported_capabilities: &caps,
                    deadline: DEADLINE,
                },
            );
            let (session, joined) = tokio::join!(admission, join(&mut peer, &caps));
            joined?;
            let task = tokio::spawn(run_session(session?, commands, outbox));
            tokio::time::timeout(DEADLINE, async {
                while !match capability {
                    276 => link.condition_status_panel().selected,
                    277 => link.rest_status_panel().selected,
                    278 => link.battle_instinct_status_panel().selected,
                    279 => link.skill_progress_panel().selected,
                    384 => link.mechanics_status_panel().selected,
                    _ => return Err("unsupported fixture capability"),
                } {
                    tokio::task::yield_now().await;
                }
                Ok(())
            })
            .await??;
            Ok::<_, Error>(task)
        })?;
        let app = Self::app(link, compact)?;
        Ok(Self {
            app,
            peer,
            runtime,
            task,
        })
    }

    pub(crate) fn reply(
        &mut self,
        kind: u32,
        sequence: u64,
        status: CommandStatus,
        payload: &[u8],
    ) -> Result<(), Error> {
        self.runtime.block_on(async {
            let frame = tokio::time::timeout(DEADLINE, read_frame(&mut self.peer)).await??;
            let envelope = wire::decode_wire_envelope(&frame)?;
            let command = envelope.client_command(1)?;
            assert_eq!(command.command_type, kind);
            assert_eq!(command.command_id, sequence);
            assert!(command.payload.is_empty());
            let reply = wire::encode_command_result(1, sequence, sequence, status, payload)?;
            write_frame(&mut self.peer, &reply).await?;
            Ok(())
        })
    }

    pub(crate) fn wait_for(
        &mut self,
        mut ready: impl FnMut(&mut App) -> bool,
    ) -> Result<(), Error> {
        self.runtime.block_on(async {
            tokio::time::timeout(DEADLINE, async {
                loop {
                    self.app.update();
                    if ready(&mut self.app) {
                        break;
                    }
                    assert!(!self.task.is_finished(), "status session ended");
                    tokio::task::yield_now().await;
                }
            })
            .await?;
            Ok(())
        })
    }
}
