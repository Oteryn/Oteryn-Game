use super::*;
use crate::play::{PlayLink, run_session};
use bevy::ui::InteractionDisabled;
use oteryn_session::{
    Admission, Session, read_frame,
    test_support::wire::{self, DomainSnapshot, weapon_proficiency_state as shaping},
    write_frame,
};
use std::time::Duration;
use tokio::io::DuplexStream;

const DEADLINE: Duration = Duration::from_secs(5);
const CAPABILITIES: &[u32] = &[
    wire::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
    wire::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    wire::weapon_proficiency::CAPABILITY_WEAPON_PROFICIENCY_V1,
    shaping::CAPABILITY_WEAPON_PROFICIENCY_STATE_V1,
];

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

async fn accept(peer: &mut DuplexStream) -> Result {
    use wire::world_spatial_entities::{
        EntityDetail, EntityKind, EntityRef, SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
        WorldSpatialEntitiesSnapshot, WorldSpatialEntity,
        encode_world_spatial_entities_snapshot_with_item_handles,
    };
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
    let position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let spatial =
        encode_world_spatial_entities_snapshot_with_item_handles(&WorldSpatialEntitiesSnapshot {
            content_generation: [17; 32],
            actor_position: position,
            own_identity: id(4),
            entities: vec![WorldSpatialEntity {
                motion: None,
                display_name: None,
                kind: EntityKind::Player,
                entity: EntityRef {
                    identity: id(4),
                    generation: 1,
                },
                position,
                detail: EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 0,
                    health_percent: 100,
                },
            }],
        })
        .map_err(|error| format!("{error:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let domains = [
        DomainSnapshot {
            domain_id: 1,
            revision: 1,
            snapshot_type: SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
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

async fn answer(peer: &mut DuplexStream, kind: u32, request: &[u8], payload: &[u8]) -> Result {
    let frame = read_frame(peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(command.command_type, kind);
    assert_eq!(command.payload, request);
    write_frame(
        peer,
        &wire::encode_command_result(
            1,
            command.command_id,
            command.command_id,
            CommandStatus::Accepted,
            payload,
        )?,
    )
    .await?;
    Ok(())
}

fn link(app: &App) -> std::result::Result<&PlayLink, &'static str> {
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .map(|play| &play.link)
        .ok_or("active play")
}

#[test]
fn rank_ten_slot_disables_rank_up_actions() -> Result {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?
                .block_on(async { tokio::time::timeout(DEADLINE, exercise()).await? })
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "rank max test thread failed")??;
    Ok(())
}

async fn exercise() -> Result {
    let (client, mut peer) = tokio::io::duplex(256 * 1024);
    let admission = Admission {
        appearance_items: None,
        schema_revision: 1,
        character_id: wire::CharacterId::decode(&id(4))?,
        admission_material: b"grant",
        client_build_id: "proficiency-rank-test",
        supported_capabilities: CAPABILITIES,
        deadline: DEADLINE,
    };
    let (session, ()) = tokio::try_join!(
        async { Ok(Session::admit(client, admission).await?) },
        accept(&mut peer),
    )?;
    let (play, commands, outbox) = play_channel();
    play.use_shared_frontend();
    let task = tokio::spawn(run_session(session, commands, outbox));
    while !play.weapon_proficiency_panel().state_selected && !task.is_finished() {
        tokio::task::yield_now().await;
    }
    assert!(play.weapon_proficiency_panel().state_selected);
    open(&play)?;
    let mut page = catalogue(400);
    page.entries[0].levels[1].selected = Some(0);
    answer(
        &mut peer,
        wire::weapon_proficiency::COMMAND_TYPE_PROFICIENCY_CATALOGUE,
        &0u32.to_be_bytes(),
        &page.encode().ok_or("catalogue")?,
    )
    .await?;
    while play.weapon_proficiency_panel().catalogue.is_none() && !task.is_finished() {
        tokio::task::yield_now().await;
    }
    let mut app = shell(play)?;
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::Weapon(0)))?;
    let state = shaping::State {
        definition: 258,
        revision: 9,
        slots: [
            Some(shaping::Slot {
                level: 0,
                rank: 9,
                current: "Attack +9".into(),
                next: "Attack +10".into(),
                maximum: "Attack +10".into(),
                offers: vec![],
            }),
            Some(shaping::Slot {
                level: 1,
                rank: 10,
                current: "Life leech +10%".into(),
                next: "Life leech +10%".into(),
                maximum: "Life leech +10%".into(),
                offers: vec![],
            }),
        ],
        modify_dust: [10, 20],
        rank_dust: [5; 10],
        reshape_dust: 30,
        clear_dust: 40,
        orbs: 2,
    };
    answer(
        &mut peer,
        shaping::COMMAND_TYPE_WEAPON_PROFICIENCY_STATE,
        &258u32.to_be_bytes(),
        &state.encode().ok_or("shaping state")?,
    )
    .await?;
    while link(&app)?.weapon_proficiency_panel().shaping.is_none() && !task.is_finished() {
        tokio::task::yield_now().await;
    }
    assert_eq!(link(&app)?.weapon_proficiency_panel().shaping, Some(state));
    app.update();
    show_shaping(&mut app)?;

    for (slot, disabled) in [(1, false), (2, true)] {
        if link(&app)?.weapon_proficiency_panel().slot != slot {
            click(
                &mut app,
                |kind| matches!(kind, Kind::Slot(number) if number == slot),
            )?;
            app.update();
        }
        assert_eq!(link(&app)?.weapon_proficiency_panel().slot, slot);
        for intent in [Intent::RankUp, Intent::OrbRank] {
            let (entity, _, disabled_marker) = app
                .world_mut()
                .query::<(Entity, &Control, Option<&InteractionDisabled>)>()
                .iter(app.world())
                .find(|(_, control, _)| matches!(control.kind, Kind::Shape(action) if action == intent))
                .ok_or("rank control")?;
            assert_eq!(
                disabled_marker.is_some(),
                disabled,
                "{intent:?} in slot {slot}"
            );
            if disabled {
                app.world_mut().trigger(Activate { entity });
                assert!(!link(&app)?.weapon_proficiency_panel().pending);
            }
        }
    }
    drop(app);
    drop(peer);
    task.await?;
    Ok(())
}
