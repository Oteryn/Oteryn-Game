//! Replay native frame sequences through the session, mailbox and battle panel.
use oteryn_client::play::{PlayView, play_channel, run_session};
use oteryn_client_ui::battle::Action;
use oteryn_protocol_oteryn as wire;
use oteryn_renderer::TileCoord;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;
use wire::{actor_spell as vitals, attack, item_view as inventory, presentation as cues};
use wire::{world_object, world_spatial as spatial, world_spatial_entities as entities};

type Error = Box<dyn std::error::Error + Send + Sync>;
const DEADLINE: Duration = Duration::from_secs(5);
const CAPS: &[u32] = &[4, 6, 12, 17, 23];
const TARGET: entities::EntityRef = entities::EntityRef {
    identity: [9; 16],
    generation: 3,
};
const FROM: spatial::ActorPosition = spatial::ActorPosition {
    x: 100,
    y: 200,
    floor: 7,
};
const TO: spatial::ActorPosition = spatial::ActorPosition { x: 103, ..FROM };

fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

fn equipped(wand: bool, arrows: u32) -> Result<inventory::CharacterInventory, Error> {
    let weapon = inventory::ItemEntry {
        appearance_id: 0,
        handle: 1_u64.try_into()?,
        item_definition_ref: (if wand { 21348_u32 } else { 3350 }).try_into()?,
        count: 1_u32.try_into()?,
        sub_type: 0,
    };
    let ammunition = inventory::ItemEntry {
        handle: 2_u64.try_into()?,
        item_definition_ref: 3447_u32.try_into()?,
        count: arrows.try_into()?,
        ..weapon
    };
    Ok(inventory::CharacterInventory {
        equipment: vec![
            inventory::EquippedItem {
                slot: inventory::EquipmentSlot::RightHand,
                item: weapon,
            },
            inventory::EquippedItem {
                slot: inventory::EquipmentSlot::Ammo,
                item: ammunition,
            },
        ],
        ..Default::default()
    })
}

fn encode_equipment(wand: bool, arrows: u32) -> Result<Vec<u8>, Error> {
    inventory::encode_character_inventory_with_equip_drop(&equipped(wand, arrows)?, true)
        .map_err(|error| format!("{error:?}").into())
}

fn pools(mana: u32) -> vitals::ActorVitals {
    vitals::ActorVitals {
        health: 100,
        max_health: 100,
        mana,
        max_mana: 20,
        ..Default::default()
    }
}

fn combat(target: Option<entities::EntityRef>) -> attack::ActorCombatState {
    attack::ActorCombatState {
        target,
        modes: attack::FightModes::DEFAULT,
        in_fight: target.is_some(),
    }
}

async fn admit_peer(peer: &mut DuplexStream, wand: bool) -> Result<(), Error> {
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
    let own = entities::WorldSpatialEntity {
        entity: entities::EntityRef {
            identity: id(4),
            generation: 1,
        },
        kind: entities::EntityKind::Player,
        position: FROM,
        detail: entities::EntityDetail::Actor {
            direction: spatial::StepDirection::East,
            appearance_ref: 0,
            health_percent: 100,
        },
        motion: None,
        display_name: None,
    };
    let rat = entities::WorldSpatialEntity {
        entity: TARGET,
        kind: entities::EntityKind::Creature,
        position: TO,
        ..own
    };
    let actors = entities::encode_world_spatial_entities_snapshot_with_item_handles(
        &entities::WorldSpatialEntitiesSnapshot {
            content_generation: [17; 32],
            actor_position: FROM,
            own_identity: own.entity.identity,
            entities: vec![own, rat],
        },
    )
    .map_err(|error| format!("{error:?}"))?;
    let empty_overlay = world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let inventory = encode_equipment(wand, 7)?;
    let pools = vitals::encode_actor_vitals(&pools(20)).map_err(|error| format!("{error:?}"))?;
    let combat =
        attack::encode_actor_combat_state(&combat(None)).map_err(|error| format!("{error:?}"))?;
    let cooldowns = cues::encode_actor_cooldowns(&cues::ActorCooldowns {
        server_now_ms: 0,
        rtt_ms: None,
        entries: Vec::new(),
    })
    .map_err(|error| format!("{error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        1,
        &[
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 2,
                payload: &actors,
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &empty_overlay,
            },
            wire::DomainSnapshot {
                domain_id: 3,
                revision: 1,
                snapshot_type: 1,
                payload: &pools,
            },
            wire::DomainSnapshot {
                domain_id: 9,
                revision: 1,
                snapshot_type: 1,
                payload: &inventory,
            },
            wire::DomainSnapshot {
                domain_id: 10,
                revision: 1,
                snapshot_type: 1,
                payload: &combat,
            },
            wire::DomainSnapshot {
                domain_id: 19,
                revision: 0,
                snapshot_type: 1,
                payload: &cues::encode_presentation_snapshot(),
            },
            wire::DomainSnapshot {
                domain_id: 20,
                revision: 0,
                snapshot_type: 1,
                payload: &cooldowns,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

#[test]
fn f_c02_bow_frames_show_spent_arrow_impact_and_held_target() -> Result<(), Error> {
    replay(false)
}

#[test]
fn f_c02_wand_frames_show_paid_mana_impact_and_held_target() -> Result<(), Error> {
    replay(true)
}

fn replay(wand: bool) -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async { tokio::time::timeout(DEADLINE, replay_shot(wand)).await? })
        })?
        .join()
        .map_err(|_| "ranged client replay thread panicked")?
}

async fn replay_shot(wand: bool) -> Result<(), Error> {
    let (client, mut peer) = tokio::io::duplex(16 << 10);
    let (admission, session) = tokio::join!(
        admit_peer(&mut peer, wand),
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"ranged-replay",
                client_build_id: "ranged-replay",
                supported_capabilities: CAPS,
                deadline: DEADLINE,
            }
        ),
    );
    admission?;
    let session = session?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));
    let tile = TileCoord::new(TO.x, TO.y);
    while !link
        .battle_panel()
        .rows
        .iter()
        .any(|row| row.entity == TARGET)
        || link.battle_panel().combat.is_none()
    {
        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        tokio::task::yield_now().await;
    }
    view.tick(&link).map_err(|error| format!("{error:?}"))?;
    assert_eq!(view.attack_context(tile, &link), Some(false));
    link.battle_request(Action::Attack(TARGET));
    assert!(link.battle_panel().pending);
    let request = read_frame(&mut peer).await?;
    let command = wire::decode_wire_envelope(&request)?.client_command(1)?;
    assert_eq!(
        command.command_type,
        attack::COMMAND_TYPE_ATTACK_TARGET_INTENT
    );
    assert_eq!(
        attack::decode_attack_target_intent(command.payload)
            .map_err(|error| format!("{error:?}"))?,
        Some(TARGET)
    );
    let held = combat(Some(TARGET));
    let arrows = if wand { 7 } else { 6 };
    let expected_pools = pools(if wand { 19 } else { 20 });
    let result = wire::encode_command_result(
        1,
        2,
        command.command_id,
        wire::CommandStatus::Accepted,
        &attack::encode_attack_intent_result(attack::AttackIntentDisposition::Ok),
    )?;
    let resource_delta = if wand {
        let paid = vitals::encode_actor_vitals_delta(&expected_pools, false)
            .map_err(|error| format!("{error:?}"))?;
        wire::encode_state_delta(1, 3, 3, 1, 2, 1, &paid)?
    } else {
        wire::encode_state_delta(1, 3, 9, 1, 2, 1, &encode_equipment(wand, arrows)?)?
    };
    let impact = cues::encode_presentation_batch(&[cues::PresentationEvent {
        decision_ordinal: 1,
        emission_ordinal: 1,
        kind: cues::PresentationEventKind::MagicEffect {
            position: TO,
            effect_id: if wand { 15 } else { 3 },
            source: cues::PresentationSource::Own,
        },
    }])
    .map_err(|error| format!("{error:?}"))?;
    for frame in [
        result,
        resource_delta,
        wire::encode_state_delta(
            1,
            4,
            10,
            1,
            2,
            1,
            &attack::encode_actor_combat_state(&held).map_err(|error| format!("{error:?}"))?,
        )?,
    ] {
        write_frame(&mut peer, &frame).await?;
    }
    while link.battle_panel().combat != Some(held) {
        tokio::task::yield_now().await;
    }
    view.tick(&link).map_err(|error| format!("{error:?}"))?;
    let panel = link.battle_panel();
    assert_eq!(panel.feedback, Some("Attacking"));
    assert!(!panel.pending);
    assert_eq!(view.attack_context(tile, &link), Some(true));
    assert_eq!(link.actor_vitals(), Some(expected_pools));
    assert_eq!(
        link.inventory_panel().inventory,
        Some(equipped(wand, arrows)?)
    );
    let before_impact = view.scene().sprites().len();
    write_frame(
        &mut peer,
        &wire::encode_state_delta(1, 5, 19, 0, 1, 1, &impact)?,
    )
    .await?;
    while view.scene().sprites().len() <= before_impact {
        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        tokio::task::yield_now().await;
    }
    drop(link);
    drop(peer);
    task.await?;
    Ok(())
}
