use super::*;
use oteryn_session::test_support::wire;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
const DEADLINE: Duration = Duration::from_secs(5);
const CAPS: &[u32] = &[
    wire::tutorial_notices::CAPABILITY_TUTORIAL_NOTICES_V1,
    wire::tutorial_vocation::CAPABILITY_TUTORIAL_VOCATION_V1,
];

fn id(value: u8) -> [u8; 16] {
    let mut id = [value; 16];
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
            selected_capabilities: CAPS,
        })?,
    )
    .await?;
    let spatial =
        wire::world_spatial::encode_world_spatial(&wire::world_spatial::WorldSpatialObservation {
            content_generation: [7; 32],
            actor_position: wire::world_spatial::ActorPosition {
                x: 100,
                y: 100,
                floor: 7,
            },
        });
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    use wire::tutorial_notices::{STATE_DOMAIN_TUTORIAL_NOTICES, TUTORIAL_NOTICES_SNAPSHOT};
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
            wire::DomainSnapshot {
                domain_id: STATE_DOMAIN_TUTORIAL_NOTICES,
                revision: 1,
                snapshot_type: 1,
                payload: TUTORIAL_NOTICES_SNAPSHOT,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

#[test]
fn vocation_background_refusal_is_visible_until_the_offer_retry_replies() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let mut app = App::new();
            app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
                .init_asset::<Image>()
                .init_asset::<Font>()
                .insert_non_send(HostOwner::new(None).map_err(|error| error.to_string())?)
                .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
                    Duration::from_secs(3),
                ))
                .add_systems(Startup, crate::bevy_shell::ui::setup);
            install(&mut app);
            oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
                tokio::time::timeout(DEADLINE, background_poll(&mut app)).await?
            })?
        })?
        .join()
        .map_err(|_| "vocation background poll thread panicked")?
}

async fn background_poll(app: &mut App) -> Result<(), Error> {
    let (client, mut peer) = tokio::io::duplex(8192);
    let (session, joined) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"vocation-poll",
                client_build_id: "vocation-poll",
                supported_capabilities: CAPS,
                deadline: DEADLINE,
            },
        ),
        join(&mut peer)
    );
    joined?;
    let session = session?;
    let (play_link, commands, outbox) = crate::play::play_channel();
    app.world_mut().non_send_mut::<HostOwner>().play = Some(crate::bevy_shell::owner::ActivePlay {
        link: play_link,
        view: crate::play::PlayView::from_join(session.join_snapshot())
            .map_err(|error| format!("{error:?}"))?,
    });
    let runner = tokio::spawn(crate::play::run_session(session, commands, outbox));
    while !link(app)?.tutorial_vocation_panel().selected {
        tokio::task::yield_now().await;
    }
    app.update();
    answer_poll(&mut peer, 1, wire::CommandStatus::Rejected, &[]).await?;
    wait_for_result(app).await?;

    app.update();
    assert!(app.world().resource::<State>().panel.is_some());
    app.update();
    assert!(!link(app)?.tutorial_vocation_panel().pending);
    assert!(offer_refusal_is_visible(app));
    // The next vocation hint should still trigger a query. An idle reply to
    // that query should settle it even while the hint remains visible.
    let hint = wire::tutorial_notices::encode_tutorial_notice(
        &wire::tutorial_notices::TutorialNotice::Hint(2),
    )
    .map_err(|error| format!("{error:?}"))?;
    write_frame(
        &mut peer,
        &wire::encode_state_delta(
            1,
            2,
            wire::tutorial_notices::STATE_DOMAIN_TUTORIAL_NOTICES,
            1,
            2,
            1,
            &hint,
        )?,
    )
    .await?;
    while link(app)?.notices_panel().tutorial.is_empty() {
        tokio::task::yield_now().await;
    }
    app.update();
    assert!(link(app)?.tutorial_vocation_panel().pending);
    app.update();
    assert!(offer_refusal_is_visible(app));
    answer_poll(&mut peer, 3, wire::CommandStatus::Accepted, &[0, 0]).await?;
    wait_for_result(app).await?;
    app.update();
    let panel = link(app)?.tutorial_vocation_panel();
    assert_eq!(
        panel.observation,
        Some(wire::tutorial_vocation::Observation::default())
    );
    assert!(!panel.pending);
    assert!(app.world().resource::<State>().panel.is_none());
    app.world_mut().non_send_mut::<HostOwner>().play = None;
    drop(peer);
    runner.await?;
    Ok(())
}

fn offer_refusal_is_visible(app: &mut App) -> bool {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .any(|text| text.0 == "The server refused the vocation offer request.")
}

async fn answer_poll(
    peer: &mut DuplexStream,
    server_sequence: u64,
    status: wire::CommandStatus,
    payload: &[u8],
) -> Result<(), Error> {
    let frame = read_frame(peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(
        command.command_type,
        wire::tutorial_vocation::COMMAND_TYPE_TUTORIAL_VOCATION
    );
    assert!(command.payload.is_empty());
    write_frame(
        peer,
        &wire::encode_command_result(1, server_sequence, command.command_id, status, payload)?,
    )
    .await?;
    Ok(())
}

async fn wait_for_result(app: &App) -> Result<(), Error> {
    while link(app)?.tutorial_vocation_panel().pending {
        tokio::task::yield_now().await;
    }
    Ok(())
}

fn link(app: &App) -> Result<&crate::play::PlayLink, Error> {
    let owner = app.world().non_send::<HostOwner>();
    Ok(&owner.play.as_ref().ok_or("missing play")?.link)
}
