use oteryn_client::play::{FeatureForm, PlayLink, play_channel, run_session};
use oteryn_session::test_support::wire::{self, DomainSnapshot};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;

const CAPS: &[u32] = &[4, 6, 18, 21, 54, 604];
const DEADLINE: Duration = Duration::from_secs(5);

fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

async fn admit_peer(peer: &mut DuplexStream, session_id: u8) -> Result<(), Error> {
    read_frame(peer).await?;
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(session_id))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPS,
        })?,
    )
    .await?;
    let origin = wire::world_spatial::ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let content_generation = [17; 32];
    let own_identity = id(5);
    let spatial = wire::world_spatial_entities::encode_world_spatial_entities_snapshot(
        &wire::world_spatial_entities::WorldSpatialEntitiesSnapshot {
            content_generation,
            actor_position: origin,
            own_identity,
            entities: vec![wire::world_spatial_entities::WorldSpatialEntity {
                kind: wire::world_spatial_entities::EntityKind::Player,
                entity: wire::world_spatial_entities::EntityRef {
                    identity: own_identity,
                    generation: 1,
                },
                position: origin,
                detail: wire::world_spatial_entities::EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
                motion: None,
                display_name: None,
            }],
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    let inventory = wire::item_view::encode_character_inventory(&Default::default())
        .map_err(|e| format!("{e:?}"))?;
    let map = wire::world_map::encode_world_map_snapshot(&wire::world_map::WorldMapViewSnapshot {
        header: wire::world_map::MapViewHeader {
            content_generation,
            bundle_digest: [18; 32],
            reset_epoch: 1,
            origin,
            first_visible_floor: wire::world_map::first_visible_floor_start(origin.floor),
        },
        tiles: vec![],
    })
    .map_err(|e| format!("{e:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        0,
        &[
            DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 2,
                payload: &spatial,
            },
            DomainSnapshot {
                domain_id: 9,
                revision: 1,
                snapshot_type: 1,
                payload: &inventory,
            },
            DomainSnapshot {
                domain_id: 17,
                revision: 1,
                snapshot_type: 1,
                payload: &map,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn exchange(
    peer: &mut DuplexStream,
    kind: u32,
    payload: &[u8],
    status: wire::CommandStatus,
    reply: &[u8],
) -> Result<(), Error> {
    let frame = read_frame(peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!((command.command_type, command.payload), (kind, payload));
    write_frame(
        peer,
        &wire::encode_command_result(1, command.command_id, command.command_id, status, reply)?,
    )
    .await?;
    Ok(())
}

async fn login(
    session_id: u8,
) -> Result<(PlayLink, DuplexStream, tokio::task::JoinHandle<()>), Error> {
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (session, joined) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"training",
                client_build_id: "offline-training-relogin",
                supported_capabilities: CAPS,
                deadline: DEADLINE,
            }
        ),
        admit_peer(&mut peer, session_id),
    );
    joined?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session?, commands, outbox));
    tokio::time::timeout(DEADLINE, async {
        while !link.training_panel().choice_selected {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    link.training_open();
    Ok((link, peer, task))
}

fn click(link: &PlayLink, form: FeatureForm, caption: &str) -> Result<(), Error> {
    let view = link.feature_form_view(form);
    let button = view
        .buttons
        .iter()
        .position(|label| *label == caption)
        .ok_or_else(|| format!("missing training action {caption}"))?;
    link.feature_form_submit(form, button, view.fields);
    assert!(link.training_panel().pending);
    Ok(())
}

#[test]
fn f_p14_chosen_sword_and_debited_pool_appear_on_next_login() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async { tokio::time::timeout(DEADLINE, replay_training()).await? })
        })?
        .join()
        .map_err(|_| "training relogin thread panicked")?
}

async fn replay_training() -> Result<(), Error> {
    use wire::CommandStatus::Accepted;
    // Command-result payloads from the dispatch PostgreSQL training cases. The
    // session fixture wraps them in fresh envelopes for each connection.
    const BEFORE: &[u8] = &[0, 0, 10, 0, 10, 0, 10, 0, 10, 0, 10, 0, 208, 2];
    const CHOSEN: &[u8] = &[8, 3, 16, 4, 24, 192, 209, 2, 32, 0];
    const SETTLED: &[u8] = &[0, 0, 10, 0, 10, 0, 12, 0, 10, 0, 10, 0, 198, 2];

    let (link, mut peer, task) = login(1).await?;
    let form = FeatureForm::all()
        .iter()
        .copied()
        .find(|form| form.title(&link) == "Training")
        .ok_or("training form")?;
    click(&link, form, "Compare skills")?;
    exchange(&mut peer, 6369, &[], Accepted, BEFORE).await?;
    while link.training_panel().pending {
        tokio::task::yield_now().await;
    }
    let view = link.feature_form_view(form);
    assert!(view.text.contains("Sword: 10"), "{}", view.text);
    assert!(
        view.text.contains("Offline training: 720 minutes"),
        "{}",
        view.text
    );
    click(&link, form, "Train Sword")?;
    exchange(&mut peer, 6370, &[3], Accepted, CHOSEN).await?;
    task.await?;
    assert!(link.training_completion()());
    assert_eq!(link.training_panel().pool_seconds, Some(43_200));
    drop(peer);

    let (next, mut peer, task) = login(6).await?;
    assert!(!next.training_completion()());
    click(&next, form, "Compare skills")?;
    exchange(&mut peer, 6369, &[], Accepted, SETTLED).await?;
    while next.training_panel().pending {
        tokio::task::yield_now().await;
    }
    let panel = next.training_panel();
    let skills = panel.skills.ok_or("settled skills missing")?;
    assert_eq!(skills.levels, [0, 10, 10, 12, 10, 10]);
    assert_eq!(skills.pool_minutes, 710);
    let view = next.feature_form_view(form);
    assert!(view.text.contains("Sword: 12"), "{}", view.text);
    assert!(
        view.text.contains("Offline training: 710 minutes"),
        "{}",
        view.text
    );
    drop(peer);
    task.await?;
    Ok(())
}
