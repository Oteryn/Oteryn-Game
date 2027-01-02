//! Wire peer for the native repair scenario. Assertions run on bytes emitted by Session.
use super::{Checked, Error, wire as timed};
use oteryn_session::{
    ActorPosition, CommandStatus, EntityDetail, EntityKind, EntityRef, ItemHandle,
    NpcIntentDisposition, StepDirection, WorldSpatialEntity, npc_service, read_frame,
    test_support::wire, write_frame,
};
use wire::{DomainSnapshot, entity_names, item_view, world_spatial_entities::*};

pub(super) const CAPS: &[u32] = &[
    npc_service::CAPABILITY_NPC_SERVICE_V1,
    item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
    6,
    timed::CAPABILITY_TIMED_ITEM_V1,
    entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
];
pub(super) const ALDO: EntityRef = EntityRef {
    identity: id(9),
    generation: 17,
};
pub(super) const WORN_REVISION: u64 = 0;

pub(super) const fn id(value: u8) -> [u8; 16] {
    let mut bytes = [value; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

pub(super) fn boots() -> Result<ItemHandle, Error> {
    ItemHandle::new(7).ok_or_else(|| "worn boots handle".into())
}

pub(super) fn aldo() -> Result<WorldSpatialEntity, Error> {
    Ok(WorldSpatialEntity {
        motion: None,
        entity: ALDO,
        kind: EntityKind::Npc,
        display_name: Some(entity_names::EntityDisplayName::new("Aldo").checked()?),
        position: ActorPosition {
            x: 101,
            y: 100,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 0,
            health_percent: 100,
        },
    })
}

pub(super) fn conversation() -> npc_service::NpcConversation {
    npc_service::NpcConversation {
        open: Some((ALDO, npc_service::NpcConversationState::Open)),
        lines: vec!["Hello.".into()],
    }
}

pub(super) fn newest_boots() -> Result<ItemHandle, Error> {
    ItemHandle::new(8).ok_or_else(|| "newest worn boots handle".into())
}

async fn join(
    server: &mut tokio::io::DuplexStream,
    two_pairs: bool,
    with_refusal_revision: bool,
) -> Result<(), Error> {
    let frame = read_frame(server).await?;
    let mut selected = CAPS.to_vec();
    if with_refusal_revision {
        let envelope = wire::decode_wire_envelope(&frame)?;
        let bootstrap = envelope.client_bootstrap()?;
        assert!(
            bootstrap
                .supported_capabilities
                .contains(&timed::CAPABILITY_TIMED_ITEM_REFUSAL_REVISION_V1),
            "the shipped client must advertise revision-bearing refusals"
        );
        selected.push(timed::CAPABILITY_TIMED_ITEM_REFUSAL_REVISION_V1);
    }
    write_frame(
        server,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(2))?,
            world_id: wire::WorldId::decode(&id(3))?,
            channel_id: wire::ChannelId::decode(&id(4))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: &selected,
        })?,
    )
    .await?;

    let own = WorldSpatialEntity {
        entity: EntityRef {
            identity: id(5),
            generation: 1,
        },
        kind: EntityKind::Player,
        display_name: Some(entity_names::EntityDisplayName::new("Player").checked()?),
        position: ActorPosition {
            x: 100,
            y: 100,
            floor: 7,
        },
        ..aldo()?
    };
    let spatial = encode_world_spatial_entities_snapshot_with_fields(
        &WorldSpatialEntitiesSnapshot {
            content_generation: [7; 32],
            actor_position: own.position,
            own_identity: own.entity.identity,
            entities: vec![own, aldo()?],
        },
        EntityFields::selected(CAPS),
        &EntityLights::new(),
    )
    .checked()?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[]).checked()?;
    let item = |handle, definition: u32| -> Result<item_view::ItemEntry, Error> {
        Ok(item_view::ItemEntry {
            appearance_id: 0,
            handle,
            item_definition_ref: definition.try_into()?,
            count: 1.try_into()?,
            sub_type: 0,
        })
    };
    let worn = crate::play::PreferenceStore::item_definition_ref(6530).ok_or("worn soft boots")?;
    let mut entries = vec![item(boots()?, worn)?];
    if two_pairs {
        entries.insert(0, item(newest_boots()?, worn)?);
    }
    let inventory = item_view::encode_character_inventory(&item_view::CharacterInventory {
        main_backpack: Some(item(ItemHandle::new(1).ok_or("backpack handle")?, 1)?),
        entries,
        equipment: Vec::new(),
    })
    .checked()?;
    let container = item_view::encode_open_container(&Default::default()).checked()?;
    let conversation = npc_service::encode_npc_conversation(&Default::default()).checked()?;
    let trade = npc_service::encode_npc_trade_window(&Default::default()).checked()?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        1,
        &[
            DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 2,
                payload: &spatial,
            },
            DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
            DomainSnapshot {
                domain_id: npc_service::STATE_DOMAIN_NPC_CONVERSATION,
                revision: 0,
                snapshot_type: 1,
                payload: &conversation,
            },
            DomainSnapshot {
                domain_id: npc_service::STATE_DOMAIN_NPC_TRADE_WINDOW,
                revision: 0,
                snapshot_type: 1,
                payload: &trade,
            },
            DomainSnapshot {
                domain_id: item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
                revision: 0,
                snapshot_type: item_view::SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1,
                payload: &inventory,
            },
            DomainSnapshot {
                domain_id: item_view::STATE_DOMAIN_OPEN_CONTAINER,
                revision: 0,
                snapshot_type: item_view::SNAPSHOT_TYPE_OPEN_CONTAINER_V1,
                payload: &container,
            },
        ],
    )? {
        write_frame(server, &frame).await?;
    }
    Ok(())
}

pub(super) async fn peer(
    mut server: tokio::io::DuplexStream,
    expired_revision: u64,
    two_pairs: bool,
) -> Result<(), Error> {
    join(&mut server, two_pairs, expired_revision != 0).await?;
    let frame = read_frame(&mut server).await?;
    let envelope = wire::decode_wire_envelope(&frame)?;
    let command = envelope.client_command(1)?;
    assert_eq!(
        command.command_type,
        npc_service::COMMAND_TYPE_NPC_TALK_INTENT
    );
    let talk = npc_service::decode_npc_talk_intent(command.payload).checked()?;
    assert_eq!((talk.npc_actor, talk.text.as_str()), (ALDO, "hi"));
    write_frame(
        &mut server,
        &wire::encode_command_result(
            1,
            2,
            command.command_id,
            CommandStatus::Accepted,
            &npc_service::encode_npc_intent_result(NpcIntentDisposition::Ok),
        )?,
    )
    .await?;
    write_frame(
        &mut server,
        &wire::encode_state_delta(
            1,
            3,
            npc_service::STATE_DOMAIN_NPC_CONVERSATION,
            0,
            1,
            npc_service::DELTA_TYPE_NPC_CONVERSATION_V1,
            &npc_service::encode_npc_conversation(&conversation()).checked()?,
        )?,
    )
    .await?;

    // Worn boots without a stored timed row can be repaired at revision 0.
    // The worn definition itself is untimed, so Inspect is refused.
    let inspected = timed::TimedItemResult::refused(timed::TimedDisposition::Rejected);
    let repaired = timed::TimedItemResult {
        disposition: timed::TimedDisposition::Ok,
        revision: expired_revision + 1,
        charges: None,
        remaining_ms: Some(14_400_000),
        retired: false,
        fee_gold: 10_000,
    };
    let mut exchanges = vec![(
        4,
        boots()?,
        0,
        timed::TimedAction::Inspect,
        None,
        CommandStatus::Rejected,
        inspected,
    )];
    if two_pairs {
        exchanges.push((
            5,
            newest_boots()?,
            0,
            timed::TimedAction::Inspect,
            None,
            CommandStatus::Rejected,
            inspected,
        ));
    }
    if expired_revision != 0 {
        exchanges.push((
            5,
            boots()?,
            0,
            timed::TimedAction::Repair,
            Some(ALDO),
            CommandStatus::Rejected,
            timed::TimedItemResult {
                revision: expired_revision,
                ..timed::TimedItemResult::refused(timed::TimedDisposition::Stale)
            },
        ));
    }
    let selected = if two_pairs { newest_boots()? } else { boots()? };
    let backpack = timed::TimedItemIntent {
        action: timed::TimedAction::Inspect,
        target: ItemHandle::new(1).ok_or("backpack handle")?,
        expected_revision: 0,
        npc: None,
    };
    let mut automatic = 0;
    exchanges.push((
        5 + u64::from(expired_revision != 0 || two_pairs),
        selected,
        expired_revision,
        timed::TimedAction::Repair,
        Some(ALDO),
        CommandStatus::Accepted,
        repaired,
    ));
    for (sequence, target, expected_revision, action, npc, status, result) in exchanges {
        let mut frame = read_frame(&mut server).await?;
        // The open inventory asks for the time on its first item by itself, before the click.
        if cfg!(bevy_shell) && action == timed::TimedAction::Inspect {
            let envelope = wire::decode_wire_envelope(&frame)?;
            let command = envelope.client_command(1)?;
            assert_eq!(command.command_type, timed::COMMAND_TYPE_TIMED_ITEM_INTENT);
            assert_eq!(
                timed::decode_timed_item_intent(command.payload).checked()?,
                backpack
            );
            write_frame(
                &mut server,
                &wire::encode_command_result(
                    1,
                    sequence + automatic,
                    command.command_id,
                    CommandStatus::Rejected,
                    &timed::encode_timed_item_result(inspected).checked()?,
                )?,
            )
            .await?;
            automatic += 1;
            frame = read_frame(&mut server).await?;
        }
        let envelope = wire::decode_wire_envelope(&frame)?;
        let command = envelope.client_command(1)?;
        assert_eq!(command.command_type, timed::COMMAND_TYPE_TIMED_ITEM_INTENT);
        assert_eq!(
            timed::decode_timed_item_intent(command.payload).checked()?,
            timed::TimedItemIntent {
                action,
                target,
                expected_revision,
                npc
            },
        );
        write_frame(
            &mut server,
            &wire::encode_command_result(
                1,
                sequence + automatic,
                command.command_id,
                status,
                &if result.disposition == timed::TimedDisposition::Stale {
                    // Native peer bytes, including the existing revision field.
                    vec![8, 3, 16, u8::try_from(expired_revision)?, 40, 0, 48, 0]
                } else {
                    timed::encode_timed_item_result(result).checked()?
                },
            )?,
        )
        .await?;
    }
    // Keep the connection open until the native test has observed the reduced result.
    assert_eq!(
        tokio::io::AsyncReadExt::read(&mut server, &mut [0]).await?,
        0
    );
    Ok(())
}
