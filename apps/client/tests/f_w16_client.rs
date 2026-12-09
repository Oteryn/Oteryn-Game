//! Replay a Radiant hunt and expedition journal update through the play client.
use oteryn_client::play::{PlayEvent, PlayView, play_channel, run_session};
use oteryn_client_ui::quest_log::panel_text;
use oteryn_session::test_support::wire;
use oteryn_session::{Admission, CharacterId, Session, read_frame, write_frame};
use std::time::Duration;

type Error = Box<dyn std::error::Error + Send + Sync>;
const CAPS: &[u32] = &[4, 6, 16, 286];
const DEADLINE: Duration = Duration::from_secs(5);
const ROSTER: [&str; 6] = [
    "Radiant Acolyte",
    "Radiant Inquisitor",
    "Radiant Paragon",
    "Radiant Templar",
    "Radiant Warden",
    "Radiant Zealot",
];

#[test]
fn radiant_roster_death_loot_and_briefing_reach_the_play_view() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| oteryn_client_runtime::ClientRuntime::new()?.block_on(replay())?)?
        .join()
        .map_err(|_| "Radiant client replay panicked")?
}

async fn replay() -> Result<(), Error> {
    let (client, mut server) = tokio::io::duplex(64 * 1024);
    let (send_updates, receive_updates) = tokio::sync::oneshot::channel();
    let peer = tokio::spawn(async move {
        read_frame(&mut server).await?;
        let (startup, updates) = frames()?;
        for frame in startup {
            write_frame(&mut server, &frame).await?;
        }
        receive_updates.await?;
        for frame in updates {
            write_frame(&mut server, &frame).await?;
        }
        use tokio::io::AsyncReadExt;
        assert_eq!(server.read(&mut [0]).await?, 0);
        Ok::<(), Error>(())
    });
    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&id(5))?,
            admission_material: b"radiant-client-replay",
            client_build_id: "radiant-client-replay",
            supported_capabilities: CAPS,
            deadline: DEADLINE,
        },
    )
    .await?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    let (link, commands, outbox) = play_channel();
    let runner = tokio::spawn(run_session(session, commands, outbox));
    let initial_names = tokio::time::timeout(DEADLINE, async {
        loop {
            if let Some(PlayEvent::Pushed(pushed)) = link.poll() {
                view.apply_pushed(&pushed)?;
                if let Some(appearances) = pushed.appearances {
                    break Ok::<_, Error>(creature_names(&appearances));
                }
            }
            tokio::task::yield_now().await;
        }
    })
    .await??;
    assert_eq!(initial_names, ROSTER);
    let names_before = view.scene().name_count();
    assert_eq!(names_before, ROSTER.len() + 1);
    assert_eq!(link.inventory_panel().rows().len(), 1);

    send_updates
        .send(())
        .map_err(|()| "Radiant replay ended before updates")?;
    let surviving_names = tokio::time::timeout(DEADLINE, async {
        loop {
            if let Some(PlayEvent::Pushed(pushed)) = link.poll() {
                view.apply_pushed(&pushed)?;
                if let Some(appearances) = pushed.appearances {
                    break Ok::<_, Error>(creature_names(&appearances));
                }
            }
            tokio::task::yield_now().await;
        }
    })
    .await??;
    assert_eq!(
        surviving_names,
        ROSTER
            .map(str::to_owned)
            .into_iter()
            .filter(|name| name != "Radiant Warden")
            .collect::<Vec<_>>()
    );
    assert_eq!(view.scene().name_count(), names_before - 1);
    tokio::time::timeout(DEADLINE, async {
        while link.quest_panel().state.revision != Some(2)
            || link.inventory_panel().rows().len() != 2
        {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    assert!(link.quest_select_mission(1, 1));
    let journal = panel_text(&link.quest_panel());
    assert!(journal.contains("Briefing (completed)"));
    assert!(journal.contains("Report to Mira Sedge."));
    let rows = link.inventory_panel().rows();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].item_definition_ref.get(), 54_355);
    assert_eq!(rows[1].count.get(), 1);
    assert!(link.inventory_select(rows[1].handle));
    assert!(link.inventory_panel().text().contains("54355 ×1"));
    drop(link);
    tokio::time::timeout(DEADLINE, runner).await??;
    tokio::time::timeout(DEADLINE, peer).await???;
    Ok(())
}

fn creature_names(appearances: &[oteryn_session::VisibleAppearance]) -> Vec<String> {
    let mut names = appearances
        .iter()
        .filter(|actor| actor.entity.kind == oteryn_session::EntityKind::Creature)
        .filter_map(|actor| actor.entity.display_name)
        .filter_map(|name| name.as_str().ok().map(str::to_owned))
        .collect::<Vec<_>>();
    names.sort();
    names
}

fn id(tag: u8) -> [u8; 16] {
    let mut id = [tag; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn frames() -> Result<(Vec<Vec<u8>>, Vec<Vec<u8>>), Error> {
    use wire::item_view::{CharacterInventory, ItemEntry, encode_character_inventory};
    use wire::quest_log::{QuestLine, QuestLog, QuestLogView, QuestMission, encode_quest_log};
    use wire::world_spatial::{ActorPosition, StepDirection};
    use wire::world_spatial_entities::*;

    let position = ActorPosition {
        x: 100,
        y: 200,
        floor: 0,
    };
    let actor = |marker, position, kind, name| -> Result<WorldSpatialEntity, Error> {
        Ok(WorldSpatialEntity {
            motion: None,
            display_name: Some(
                wire::entity_names::EntityDisplayName::new(name)
                    .map_err(|error| format!("{error:?}"))?,
            ),
            kind,
            position,
            entity: EntityRef {
                identity: id(marker),
                generation: 1,
            },
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 0,
                health_percent: 100,
            },
        })
    };
    let mut entities = vec![actor(1, position, EntityKind::Player, "Explorer")?];
    for (offset, name) in ROSTER.into_iter().enumerate() {
        let offset = u8::try_from(offset)?;
        entities.push(actor(
            10 + offset,
            ActorPosition {
                x: 101 + i32::from(offset),
                ..position
            },
            EntityKind::Creature,
            name,
        )?);
    }
    let fields = EntityFields::selected(CAPS);
    let spatial = encode_world_spatial_entities_snapshot_with_fields(
        &WorldSpatialEntitiesSnapshot {
            content_generation: [7; 32],
            actor_position: position,
            own_identity: id(1),
            entities,
        },
        fields,
        &EntityLights::new(),
    )
    .map_err(|error| format!("{error:?}"))?;
    let backpack = ItemEntry {
        appearance_id: 0,
        handle: 1.try_into()?,
        item_definition_ref: 2_854.try_into()?,
        count: 1.try_into()?,
        sub_type: 0,
    };
    let inventory = encode_character_inventory(&CharacterInventory {
        main_backpack: Some(backpack),
        ..CharacterInventory::default()
    })
    .map_err(|error| format!("{error:?}"))?;
    let journal = |done| {
        encode_quest_log(&QuestLog {
            view: Some(QuestLogView::Line(QuestLine {
                quest_index: 1,
                completed: false,
                missions: vec![QuestMission {
                    mission_index: 1,
                    name: "Briefing".into(),
                    text: if done {
                        "Report to Mira Sedge."
                    } else {
                        "Speak with Arden Cole."
                    }
                    .into(),
                    done,
                }],
            })),
            ..QuestLog::default()
        })
        .map_err(|error| format!("{error:?}"))
    };
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let mut startup = vec![wire::encode_server_accepted(&wire::ServerAcceptedValue {
        game_session_id: wire::GameSessionId::decode(&id(2))?,
        world_id: wire::WorldId::decode(&id(3))?,
        channel_id: wire::ChannelId::decode(&id(4))?,
        connection_generation: 1,
        current_server_sequence: 0,
        next_command_id: 1,
        schema_revision: 1,
        selected_capabilities: CAPS,
    })?];
    startup.extend(wire::encode_single_chunk_snapshot(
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
                domain_id: 9,
                revision: 1,
                snapshot_type: 1,
                payload: &inventory,
            },
            wire::DomainSnapshot {
                domain_id: 16,
                revision: 1,
                snapshot_type: 1,
                payload: &journal(false)?,
            },
        ],
    )?);
    let death = encode_world_spatial_entities_delta_with_fields(
        &WorldSpatialEntitiesDelta {
            content_generation: [7; 32],
            actor_position: position,
            enter: vec![],
            update: vec![],
            leave: vec![EntityRef {
                identity: id(14),
                generation: 1,
            }],
        },
        fields,
        &EntityLights::new(),
    )
    .map_err(|error| format!("{error:?}"))?;
    let loot = encode_character_inventory(&CharacterInventory {
        main_backpack: Some(backpack),
        entries: vec![ItemEntry {
            appearance_id: 0,
            handle: 2.try_into()?,
            item_definition_ref: 54_355.try_into()?,
            count: 1.try_into()?,
            sub_type: 0,
        }],
        ..CharacterInventory::default()
    })
    .map_err(|error| format!("{error:?}"))?;
    Ok((
        startup,
        vec![
            wire::encode_state_delta(1, 2, 1, 1, 2, 2, &death)?,
            wire::encode_state_delta(1, 3, 9, 1, 2, 1, &loot)?,
            wire::encode_state_delta(1, 4, 16, 1, 2, 1, &journal(true)?)?,
        ],
    ))
}
