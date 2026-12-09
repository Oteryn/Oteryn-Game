use oteryn_client::play::{PlayLink, PlayView, play_channel, run_session};
use oteryn_protocol_oteryn as wire;
use oteryn_renderer::TileCoord;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;
use wire::attack::{self, ActorCombatState, FightModes};
use wire::world_spatial::{ActorPosition, StepDirection};
use wire::world_spatial_entities::{
    self as entities, EntityDetail, EntityFields, EntityKind, EntityLights, EntityRef,
    WorldSpatialEntitiesSnapshot, WorldSpatialEntity,
};

type Error = Box<dyn std::error::Error + Send + Sync>;

const CAPABILITIES: &[u32] = &[6, 17, 286];
const OWN: ActorPosition = ActorPosition {
    x: 100,
    y: 200,
    floor: 7,
};
const GENERATION: [u8; 32] = [17; 32];

// Wire fixture recorded with the protocol encoders for the two players below.
// Sequences 2, 3 and 4 remove the caster, clear combat and restore the same incarnation.
const HIDDEN: &[u8] = &[
    8, 9, 16, 1, 24, 2, 34, 76, 8, 1, 16, 1, 24, 2, 32, 2, 42, 66, 10, 32, 17, 17, 17, 17, 17, 17,
    17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17,
    17, 17, 18, 8, 8, 200, 1, 16, 144, 3, 24, 14, 42, 20, 10, 16, 2, 2, 2, 2, 2, 2, 112, 2, 128, 2,
    2, 2, 2, 2, 2, 2, 16, 1,
];
const CLEARED: &[u8] = &[
    8, 9, 16, 1, 24, 3, 34, 16, 8, 10, 16, 1, 24, 2, 32, 1, 42, 6, 16, 2, 24, 1, 32, 1,
];
const RESTORED: &[u8] = &[
    8, 9, 16, 1, 24, 4, 34, 100, 8, 1, 16, 2, 24, 3, 32, 2, 42, 90, 10, 32, 17, 17, 17, 17, 17, 17,
    17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17,
    17, 17, 18, 8, 8, 200, 1, 16, 144, 3, 24, 14, 26, 44, 8, 1, 18, 16, 2, 2, 2, 2, 2, 2, 112, 2,
    128, 2, 2, 2, 2, 2, 2, 2, 24, 1, 34, 8, 8, 202, 1, 16, 144, 3, 24, 14, 40, 3, 56, 100, 106, 6,
    67, 97, 115, 116, 101, 114,
];

#[test]
fn invisibility_replay_removes_selection_and_attack_target_until_actor_returns() -> Result<(), Error>
{
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(replay())
        })?
        .join()
        .map_err(|_| "client replay thread panicked")?
}

async fn replay() -> Result<(), Error> {
    let own = actor(1, OWN, "Observer")?;
    let other = actor(2, ActorPosition { x: 101, ..OWN }, "Caster")?;
    let own_tile = TileCoord::new(OWN.x, OWN.y);
    let target_tile = TileCoord::new(other.position.x, other.position.y);
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (prepared, session) = tokio::join!(
        admit_peer(&mut peer, own, other),
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"visibility-replay",
                client_build_id: "visibility-replay",
                supported_capabilities: CAPABILITIES,
                deadline: Duration::from_secs(5),
            }
        ),
    );
    prepared?;
    let session = session?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    view.set_own_identity(own.entity.identity);
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));

    wait_for(&mut view, &link, |view| {
        view.attack_context(target_tile, &link) == Some(true)
    })
    .await?;
    assert_eq!(view.scene().name_count(), 2);
    assert_eq!(view.attack_context(own_tile, &link), None);
    view.click(target_tile)?;
    assert_eq!(
        view.scene().target().and_then(|picked| picked.entity),
        Some(other.entity)
    );
    let visible_sprites = view.scene().sprites().len();

    let own_quad_counts: Vec<_> = view
        .scene()
        .player_quads()
        .iter()
        .filter(|range| !range.is_empty())
        .map(ExactSizeIterator::len)
        .collect();
    assert_eq!(own_quad_counts.len(), 2, "own model and name");
    for frame in [HIDDEN, CLEARED] {
        write_frame(&mut peer, frame).await?;
    }
    wait_for(&mut view, &link, |view| {
        view.attack_context(target_tile, &link).is_none()
            && link
                .battle_panel()
                .combat
                .is_some_and(|state| state.target.is_none())
    })
    .await?;
    assert_eq!(view.scene().name_count(), 1);
    assert_eq!(
        view.scene()
            .player_quads()
            .iter()
            .filter(|range| !range.is_empty())
            .map(ExactSizeIterator::len)
            .collect::<Vec<_>>(),
        own_quad_counts,
    );
    assert!(view.scene().sprites().len() < visible_sprites);
    assert!(view.scene().target().is_none());
    assert!(!view.attack_toggle_click(target_tile, &link));
    assert!(
        !link
            .battle_panel()
            .visible_actors
            .iter()
            .any(|actor| actor.entity == other.entity),
        "battle hover must lose the invisible player's exact entity reference",
    );

    write_frame(&mut peer, RESTORED).await?;
    wait_for(&mut view, &link, |view| {
        view.attack_context(target_tile, &link) == Some(false)
    })
    .await?;
    assert_eq!(view.scene().name_count(), 2);
    assert_eq!(
        view.scene()
            .player_quads()
            .iter()
            .filter(|range| !range.is_empty())
            .map(ExactSizeIterator::len)
            .collect::<Vec<_>>(),
        own_quad_counts,
    );
    assert!(view.scene().target().is_none());
    assert_eq!(view.attack_context(own_tile, &link), None);

    assert!(
        link.battle_panel()
            .visible_actors
            .iter()
            .any(|actor| actor.entity == other.entity)
    );
    assert!(view.attack_toggle_click(target_tile, &link));
    let command = tokio::time::timeout(Duration::from_secs(5), read_frame(&mut peer)).await??;
    let command = wire::decode_wire_envelope(&command)?.client_command(1)?;
    assert_eq!(
        command.command_type,
        attack::COMMAND_TYPE_ATTACK_TARGET_INTENT
    );
    assert_eq!(
        attack::decode_attack_target_intent(command.payload).map_err(debug)?,
        Some(other.entity)
    );

    drop(peer);
    tokio::time::timeout(Duration::from_secs(5), task).await??;
    Ok(())
}

async fn wait_for(
    view: &mut PlayView,
    link: &PlayLink,
    ready: impl Fn(&PlayView) -> bool,
) -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            view.tick(link).map_err(debug)?;
            if ready(view) {
                return Ok::<_, String>(());
            }
            tokio::task::yield_now().await;
        }
    })
    .await??;
    Ok(())
}

async fn admit_peer(
    peer: &mut DuplexStream,
    own: WorldSpatialEntity,
    other: WorldSpatialEntity,
) -> Result<(), Error> {
    read_frame(peer).await?;
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 1,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPABILITIES,
        })?,
    )
    .await?;
    let spatial = entities::encode_world_spatial_entities_snapshot_with_fields(
        &WorldSpatialEntitiesSnapshot {
            content_generation: GENERATION,
            actor_position: OWN,
            own_identity: own.entity.identity,
            entities: vec![own, other],
        },
        EntityFields::selected(CAPABILITIES),
        &EntityLights::new(),
    )
    .map_err(debug)?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[]).map_err(debug)?;
    let combat = combat(Some(other.entity))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        1,
        &[
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 2,
                payload: &spatial,
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
            wire::DomainSnapshot {
                domain_id: attack::STATE_DOMAIN_ACTOR_COMBAT_STATE,
                revision: 1,
                snapshot_type: attack::SNAPSHOT_TYPE_ACTOR_COMBAT_STATE_V1,
                payload: &combat,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

fn actor(marker: u8, position: ActorPosition, name: &str) -> Result<WorldSpatialEntity, Error> {
    Ok(WorldSpatialEntity {
        motion: None,
        display_name: Some(wire::entity_names::EntityDisplayName::new(name).map_err(debug)?),
        kind: EntityKind::Player,
        entity: EntityRef {
            identity: id(marker),
            generation: 1,
        },
        position,
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 0,
            health_percent: 100,
        },
    })
}

fn combat(target: Option<EntityRef>) -> Result<Vec<u8>, Error> {
    Ok(attack::encode_actor_combat_state(&ActorCombatState {
        target,
        modes: FightModes::DEFAULT,
        in_fight: target.is_some(),
    })
    .map_err(debug)?)
}

fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}
