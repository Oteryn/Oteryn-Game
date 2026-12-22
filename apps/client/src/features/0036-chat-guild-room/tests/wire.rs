//! In-memory peer for the native Guild chat tests, using the production admission and chat codecs.
use crate::play::{PlayLink, play_channel, run_session};
use oteryn_session::test_support::wire::{self, DomainSnapshot, chat};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::{io::DuplexStream, task::JoinHandle};

pub(crate) type Error = Box<dyn std::error::Error + Send + Sync>;
pub(crate) const DEADLINE: Duration = Duration::from_secs(5);
pub(crate) const GUILD_ID: [u8; 16] = id(4);
#[cfg(bevy_shell)]
const CAPS: &[u32] = &[
    chat::CAPABILITY_CHAT_V1,
    chat::guild_room::CAPABILITY_CHAT_GUILD_ROOM_V1,
];

const fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

async fn join(
    peer: &mut DuplexStream,
    caps: &[u32],
    guild: oteryn_session::GuildRoomState,
) -> Result<(), Error> {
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
            selected_capabilities: caps,
        })?,
    )
    .await?;
    use wire::{world_object, world_spatial};
    let spatial = world_spatial::encode_world_spatial(&world_spatial::WorldSpatialObservation {
        content_generation: [1; 32],
        actor_position: world_spatial::ActorPosition {
            x: 100,
            y: 100,
            floor: 7,
        },
    });
    let overlay = world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(oteryn_session::SessionError::from)?;
    let snapshot = chat::guild_room::encode_snapshot(&chat::guild_room::GuildChatSnapshot {
        rooms: Default::default(),
        guild,
    })
    .map_err(oteryn_session::SessionError::from)?;
    let domains = [
        DomainSnapshot {
            domain_id: world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            revision: 1,
            snapshot_type: world_spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
            payload: &spatial,
        },
        DomainSnapshot {
            domain_id: world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
            revision: 1,
            snapshot_type: world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
            payload: &overlay,
        },
        DomainSnapshot {
            domain_id: chat::STATE_DOMAIN_CHAT,
            revision: 1,
            snapshot_type: chat::guild_room::SNAPSHOT_TYPE_GUILD_CHAT_V1,
            payload: &snapshot,
        },
    ];
    for frame in wire::encode_single_chunk_snapshot(1, 1, 0, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

#[cfg(bevy_shell)]
pub(crate) async fn start() -> Result<(PlayLink, DuplexStream, JoinHandle<()>), Error> {
    let member = oteryn_session::GuildRoomState::Member {
        guild_id: GUILD_ID,
        rank: 3,
        motd: "Welcome".into(),
    };
    let started = start_with(CAPS, member).await?;
    wait_for(&started.0, oteryn_client_ui::chat_guild_room::available).await?;
    Ok(started)
}

pub(crate) async fn admit_with(
    caps: &[u32],
    guild: oteryn_session::GuildRoomState,
) -> Result<(Session<DuplexStream>, DuplexStream), Error> {
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (session, joined) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(5))?,
                admission_material: b"guild-chat",
                client_build_id: "guild-chat-test",
                supported_capabilities: caps,
                deadline: DEADLINE,
            }
        ),
        join(&mut peer, caps, guild),
    );
    joined?;
    Ok((session?, peer))
}

pub(crate) async fn start_with(
    caps: &[u32],
    guild: oteryn_session::GuildRoomState,
) -> Result<(PlayLink, DuplexStream, JoinHandle<()>), Error> {
    let (session, peer) = admit_with(caps, guild).await?;
    let (link, incoming, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, incoming, outbox));
    Ok((link, peer, task))
}

pub(crate) async fn wait_for(
    link: &PlayLink,
    predicate: impl Fn(&oteryn_client_ui::chat::ChatPanel) -> bool,
) -> Result<(), Error> {
    tokio::time::timeout(DEADLINE, async {
        while !predicate(&link.chat_panel()) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| format!("chat never got there: {:?}", link.chat_panel()))?;
    Ok(())
}

pub(crate) fn scenario<F: Future<Output = Result<(), Error>>>(
    run: impl FnOnce() -> F + Send + 'static,
) -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async { tokio::time::timeout(DEADLINE, run()).await? })?
        })?
        .join()
        .map_err(|_| "Guild chat test thread panicked")?
}
