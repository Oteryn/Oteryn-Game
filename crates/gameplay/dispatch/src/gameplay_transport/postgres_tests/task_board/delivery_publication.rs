//! Observe the open bag as soon as the real Task Board Deliver result arrives.
use super::super::{item_look_fixtures, kill_reward_e2e_fixtures};
use super::{
    Harness, TestResult, debug, delivery_publication_scenario, fixture_board_data, full_request, id,
};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{AdmittedSession, ConnectionEnd, IDLE_LIVENESS, serve_admitted},
};
use oteryn_gameplay_quests::quest::task_board::full::{DELIVERY_ITEMS, WeeklyDeliveryTask};
use oteryn_protocol_oteryn::{
    self as protocol, MessageType,
    container_tree::{
        CAPABILITY_CONTAINER_TREE_V1, COMMAND_TYPE_CONTAINER_VIEW_INTENT, ContainerViewIntent,
        ContainerViews, STATE_DOMAIN_CONTAINER_VIEWS, decode_container_views,
        encode_container_view_intent,
    },
    item_view::{
        CAPABILITY_ITEM_EQUIP_DROP_V1, CAPABILITY_ITEM_VIEW_MOVE_V1,
        STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory_with_equip_drop,
    },
    task_board as wire,
    world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
};
use std::{num::NonZeroU32, time::Duration};
use tokio::io::{AsyncWriteExt, DuplexStream};

#[test]
fn task_board_deliver_publishes_first_custody_read_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    kill_reward_e2e_fixtures::scenario_thread::run(
        "task-board-delivery-publication",
        delivery_publication_scenario,
    )
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    mut admitted: AdmittedSession,
) -> TestResult {
    let catalogue = owner.task_board_catalogue().ok_or("delivery catalogue")?;
    let index = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .ok_or("item index")?;
    let mut data = fixture_board_data(harness).await?;
    let deliveries = &mut data.weekly.as_mut().ok_or("weekly board")?.deliveries;
    let mut entries = vec![("oteryn:item.tibia.i2854", 1)];
    let mut assignments = Vec::new();
    // Two partial-stack consumptions at amounts inside the authored delivery ranges.
    for (slot, (required, funded)) in (0..).zip([(20, 31), (50, 100)]) {
        let item = DELIVERY_ITEMS
            .iter()
            .find(|item| {
                item.quantity.contains(&required)
                    && catalogue
                        .items
                        .get(&item.item_id)
                        .is_some_and(|facts| facts.stackable)
                    && !deliveries.iter().any(|task| task.item_id == item.item_id)
            })
            .ok_or("stackable delivery assignment")?;
        let entry = catalogue
            .items
            .get(&item.item_id)
            .ok_or("delivery definition")?;
        deliveries[slot] = WeeklyDeliveryTask {
            item_id: item.item_id,
            required,
            delivered: false,
        };
        entries.push((&entry.key, funded));
        let reference = index
            .definition_ref("Item", &entry.key, &entry.revision)
            .ok_or("item reference")?;
        assignments.push((reference, required, u32::try_from(funded)?));
    }
    item_look_fixtures::seed_main_backpack(harness, &entries).await?;
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE game_character_task_boards SET body=$2 WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .bind(serde_json::to_value(data)?)
    .execute(&mut *tx)
    .await?;
    // The lane opens an inner bag before Deliver and then reads that same open view.
    sqlx::query("WITH moved AS (
        DELETE FROM game_item_container_entries
        WHERE parent_item_instance_id=encode($1,'hex')::uuid AND placement_ordinal > 1
        RETURNING item_instance_id,world_id,placement_ordinal,placed_transaction_id
    ) INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id)
      SELECT item_instance_id,world_id,encode($2,'hex')::uuid,placement_ordinal-1,placed_transaction_id FROM moved")
        .bind(id(70).as_slice()).bind(id(71).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;

    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[
            1,
            CAPABILITY_ITEM_VIEW_MOVE_V1,
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            CAPABILITY_ITEM_EQUIP_DROP_V1,
            CAPABILITY_CONTAINER_TREE_V1,
            wire::CAPABILITY_TASK_BOARD_V1,
        ],
    )
    .ok_or("inventory, container and board capabilities")?;
    let (mut server, client) = tokio::io::duplex(1 << 20);
    let serve = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
    let read = exercise_wire(client, admitted.continuity.next_command_id, &assignments);
    let (end, result) = tokio::join!(serve, tokio::time::timeout(Duration::from_secs(30), read));
    result??;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    Ok(())
}

async fn exercise_wire(
    mut client: DuplexStream,
    first: u64,
    assignments: &[(NonZeroU32, u32, u32)],
) -> TestResult {
    let mut bag = None;
    loop {
        let frame = item_look_fixtures::read_frame(&mut client).await?;
        let envelope = protocol::decode_wire_envelope(&frame)?;
        match envelope.message_type() {
            MessageType::SnapshotChunk => {
                let (_, domains) = protocol::decode_snapshot_chunk(envelope.payload())?;
                for domain in domains {
                    if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                        let inventory =
                            decode_character_inventory_with_equip_drop(domain.payload, true)
                                .map_err(debug)?;
                        assert_eq!(inventory.entries.len(), 1);
                        bag = inventory.entries.first().map(|entry| entry.handle);
                    }
                }
            }
            MessageType::SnapshotCommit => break,
            _ => {}
        }
    }
    let open = encode_container_view_intent(&ContainerViewIntent::Open {
        handle: bag.ok_or("delivery bag")?,
        replace_view: None,
    })
    .map_err(debug)?;
    send(
        &mut client,
        first,
        COMMAND_TYPE_CONTAINER_VIEW_INTENT,
        &open,
    )
    .await?;
    let mut views = loop {
        let frame = item_look_fixtures::read_frame(&mut client).await?;
        let envelope = protocol::decode_wire_envelope(&frame)?;
        if let Some(views) = container_delta(envelope.message_type(), envelope.payload())? {
            break views;
        }
    };
    let counts = |views: &ContainerViews| {
        assignments
            .iter()
            .map(|&(reference, _, _)| {
                views.views[0]
                    .entries
                    .iter()
                    .filter(|entry| entry.item_definition_ref == reference)
                    .map(|entry| entry.count.get())
                    .sum::<u32>()
            })
            .collect::<Vec<_>>()
    };
    let mut expected: Vec<_> = assignments.iter().map(|&(_, _, funded)| funded).collect();
    assert_eq!(counts(&views), expected);
    for (slot, &(_, required, funded)) in assignments.iter().enumerate() {
        let command_id = first + 1 + u64::try_from(slot)?;
        let payload = full_request(6, u16::try_from(slot)?, "");
        send(
            &mut client,
            command_id,
            wire::COMMAND_TYPE_TASK_BOARD,
            &payload,
        )
        .await?;
        loop {
            let frame = item_look_fixtures::read_frame(&mut client).await?;
            let envelope = protocol::decode_wire_envelope(&frame)?;
            if let Some(updated) = container_delta(envelope.message_type(), envelope.payload())? {
                views = updated;
            }
            if envelope.message_type() == MessageType::CommandResult {
                let result = protocol::decode_command_result(envelope.payload())?;
                assert_eq!(result.command_id, command_id);
                assert_eq!(result.status, protocol::CommandStatus::Accepted);
                let board = wire::full::decode_reply(result.payload).map_err(debug)?;
                assert_eq!(board.refusal, 0);
                assert!(board.weekly.deliveries[slot].delivered);
                assert_eq!(board.weekly.deliveries[slot].required, required);
                break;
            }
        }
        expected[slot] = funded - required;
        assert_eq!(
            counts(&views),
            expected,
            "first open-bag custody read after accepted Deliver"
        );
    }
    client.shutdown().await?;
    eprintln!("PG_EXECUTED task_board_deliver first custody counts 31 -> 11 and 100 -> 50");
    Ok(())
}

fn container_delta(kind: MessageType, payload: &[u8]) -> TestResult<Option<ContainerViews>> {
    if kind == MessageType::StateDelta {
        let delta = protocol::decode_state_delta(payload)?;
        if delta.domain_id == STATE_DOMAIN_CONTAINER_VIEWS {
            return Ok(Some(decode_container_views(delta.payload).map_err(debug)?));
        }
    }
    Ok(None)
}

async fn send(
    client: &mut DuplexStream,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
) -> TestResult {
    let command = protocol::encode_client_command(
        1,
        &protocol::ClientCommandValue {
            command_id,
            command_type,
            payload,
        },
    )?;
    client.write_u32(u32::try_from(command.len())?).await?;
    client.write_all(&command).await?;
    Ok(())
}
