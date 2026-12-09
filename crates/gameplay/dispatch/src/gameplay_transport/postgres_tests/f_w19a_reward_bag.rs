use std::num::{NonZeroU32, NonZeroU64};

use oteryn_protocol_oteryn::world_object::{
    UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};

use super::fixture::{Harness, debug, id, run};
use super::item_craft_fixtures::exchange;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{
    ChannelContentPin, CommandId, CommandRef, ConnectionGeneration, MovementLocalPosition,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::gameplay_transport::{item_fence_of, item_view::ItemKey};

const BOX: &str = "oteryn:item.tibia.i39704";
const MUSIC_BOX: &str = "oteryn:item.tibia.i12045";
const BACKPACK: &str = "oteryn:item.tibia.i2854";
const SWORD: &str = "oteryn:item.tibia.i3273";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Anniversary,
    Nested,
    Changed,
    NonReward,
    Missing,
    Malformed,
    LostReply,
    Concurrent,
    Stale,
    Weighted {
        nonce: u16,
        item: &'static str,
        count: u32,
    },
}

#[test]
fn anniversary_gift_mints_all_outputs_in_donor_order() -> TestResult {
    run_case(
        "anniversary_gift_mints_all_outputs_in_donor_order",
        Case::Anniversary,
    )
}

#[test]
fn opening_a_nested_anniversary_gift_delivers_every_output_to_the_backpack() -> TestResult {
    run_case(
        "opening_a_nested_anniversary_gift_delivers_every_output_to_the_backpack",
        Case::Nested,
    )
}

#[test]
fn changed_gift_intent_is_rejected_without_a_second_craft() -> TestResult {
    run_case(
        "changed_gift_intent_is_rejected_without_a_second_craft",
        Case::Changed,
    )
}

#[test]
fn carried_non_reward_returns_nothing_to_use_without_a_craft() -> TestResult {
    run_case(
        "carried_non_reward_returns_nothing_to_use_without_a_craft",
        Case::NonReward,
    )
}

#[test]
fn missing_carried_definition_returns_nothing_to_use_without_a_craft() -> TestResult {
    run_case(
        "missing_carried_definition_returns_nothing_to_use_without_a_craft",
        Case::Missing,
    )
}

#[test]
fn malformed_reward_bag_intent_is_rejected_without_a_craft() -> TestResult {
    run_case(
        "malformed_reward_bag_intent_is_rejected_without_a_craft",
        Case::Malformed,
    )
}

#[test]
fn reconnect_after_lost_gift_reply_preserves_the_original_craft() -> TestResult {
    run_case(
        "reconnect_after_lost_gift_reply_preserves_the_original_craft",
        Case::LostReply,
    )
}

#[test]
fn concurrent_duplicate_gift_intents_consume_the_box_once() -> TestResult {
    run_case(
        "concurrent_duplicate_gift_intents_consume_the_box_once",
        Case::Concurrent,
    )
}

#[test]
fn stale_generation_cannot_consume_a_carried_gift() -> TestResult {
    run_case(
        "stale_generation_cannot_consume_a_carried_gift",
        Case::Stale,
    )
}

#[test]
fn music_box_uses_the_donor_cumulative_boundary() -> TestResult {
    // Crystal 201189f8, data/scripts/actions/items/surprise_music_box.lua:2–8,18–25.
    // Independently evaluated SHA-256 fixture inputs give one-based rolls 15 and 16.
    run_cases(
        "music_box_uses_the_donor_cumulative_boundary",
        [
            Case::Weighted {
                nonce: 150,
                item: "oteryn:item.tibia.i3420",
                count: 1,
            },
            Case::Weighted {
                nonce: 191,
                item: "oteryn:item.tibia.i3043",
                count: 17,
            },
        ],
    )
}

fn run_case(name: &'static str, case: Case) -> TestResult {
    run_cases(name, [case])
}

fn run_cases<const N: usize>(name: &'static str, cases: [Case; N]) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                for case in cases {
                    tokio::time::timeout(
                        std::time::Duration::from_secs(120),
                        scenario(admin.clone(), case),
                    )
                    .await??;
                }
                Ok(())
            })
            .map_err(|err| err.to_string())
        })?
        .join()
        .map_err(|_| "W19a PostgreSQL case panicked")??;
    println!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn scenario(admin: String, case: Case) -> TestResult {
    let (key, expected) = match case {
        Case::NonReward => (SWORD, UseDisposition::NothingToUse),
        Case::Missing => (BOX, UseDisposition::NothingToUse),
        Case::Malformed | Case::Stale => (BOX, UseDisposition::Rejected),
        Case::Weighted { .. } => (MUSIC_BOX, UseDisposition::Committed),
        _ => (BOX, UseDisposition::Committed),
    };
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let content_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        pin.qualified_room().map_revision_digest(),
        (6, 0, 7),
    );
    let deps = Dependencies::with_content(
        content_pin,
        crate::content::qualify_native_entry_room(world).map_err(debug)?,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    deps.runtime
        .lock()
        .await
        .initialize_pinned_test_position(
            deps.actor,
            MovementLocalPosition {
                x: 6,
                y: 0,
                floor: 7,
            },
        )
        .map_err(debug)?;
    let active = controller.active().ok_or("active content")?;
    let native = active.native_gameplay().ok_or("native content")?;
    let index = native.item_index().ok_or("item index")?;
    let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
    let stove = "oteryn:item.tibia.i2535";
    let (bytes, bundle) = crate::map::boot::tests::bundle_with_item_ids(
        (
            BACKPACK,
            reference(BACKPACK).ok_or("backpack definition")?.get() - 1,
        ),
        (
            stove,
            reference(stove).ok_or("map fixture definition")?.get() - 1,
        ),
    );
    let loaded = crate::map::load(&bytes, &bundle).map_err(debug)?;
    let map = crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&loaded),
            bundle,
            start: crate::map::overlay::TilePos {
                x: 6,
                y: 0,
                floor: -7,
            },
        },
        world,
        deps.admitted.channel_id,
        |key| {
            let policy = native.item_policy(key, "definition-r1")?.record();
            let crate::content::ReferenceItemField::Known(physical) = &policy.semantics.physical
            else {
                return None;
            };
            Some(crate::map::facts::ItemDefinition {
                reference: reference(key)?,
                solid: policy.attributes.blocks_movement,
                blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                pickupable: physical.pickupable == crate::content::ReferenceItemField::Known(true),
                door: false,
            })
        },
    )
    .map_err(debug)?;
    let cells = map
        .movement_cells(deps.room.movement_cells())
        .map_err(debug)?;
    let harness = Harness::create_with_admission_seed(admin, "f_w19a", true, false).await?;
    super::reset();
    prepare_current_session(&harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let recovery = if case == Case::LostReply {
        Some(super::house_transfer_fixtures::RecoverySource::start(&harness).await?)
    } else {
        None
    };
    let mut owner = deps.owner(&harness, &authority);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    deps.initialize(&owner).await;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&harness.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice())
        .bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
    let entries = [
        (key, 1),
        (
            if case == Case::Nested {
                BACKPACK
            } else {
                MUSIC_BOX
            },
            1,
        ),
    ];
    let count = if matches!(case, Case::Nested | Case::Changed) {
        2
    } else {
        1
    };
    super::item_look_fixtures::seed_main_backpack(&harness, &entries[..count]).await?;
    if case == Case::Nested {
        let mut tx = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        assert_eq!(sqlx::query("WITH source AS (DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid RETURNING *) INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) SELECT item_instance_id,world_id,encode($2,'hex')::uuid,1,placed_transaction_id FROM source")
            .bind(id(71).as_slice()).bind(id(72).as_slice()).execute(&mut *tx).await?.rows_affected(), 1);
        tx.commit().await?;
    }
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(harness.root.clone())
            .current_session_at(deps.admitted.game_session_id)
            .await?
            .0;
    let fence = item_fence_of(current).ok_or("item fence")?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);
    let capabilities: &[u32] = if case == Case::Nested {
        &[4, 6, 11, 12, 14, 15, 18]
    } else {
        &[4, 6, 11, 15, 18]
    };
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), capabilities)
            .ok_or("item USE capabilities")?;
    assert_eq!(
        admitted.continuity.selected_capabilities.as_slice(),
        capabilities
    );

    let target = if case == Case::Missing {
        UseTarget::ItemByDefinition(NonZeroU32::MAX)
    } else {
        UseTarget::Item(NonZeroU64::MIN)
    };
    let intent = UseIntent {
        target,
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    };
    let mut payload = encode_item_use_intent(&intent).map_err(debug)?;
    let source = index
        .definition_ref("Item", key, "definition-r1")
        .ok_or("source definition")?;
    let mut source_id = id(71);
    if let Case::Weighted { nonce, .. } = case {
        source_id[14..].copy_from_slice(&nonce.to_be_bytes());
        let mut tx = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        for statement in [
            "UPDATE game_item_instances SET item_instance_id=encode($2,'hex')::uuid WHERE item_instance_id=encode($1,'hex')::uuid",
            "UPDATE game_item_container_entries SET item_instance_id=encode($2,'hex')::uuid WHERE item_instance_id=encode($1,'hex')::uuid",
        ] {
            assert_eq!(
                sqlx::query(statement)
                    .bind(id(71).as_slice())
                    .bind(source_id.as_slice())
                    .execute(&mut *tx)
                    .await?
                    .rows_affected(),
                1
            );
        }
        tx.commit().await?;
    }
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: 1,
        item_fence: Some(fence),
    };
    let item = ItemKey::Instance(source_id);
    let result = match case {
        Case::Stale => {
            let mut stale = fence;
            stale.connection_generation =
                ConnectionGeneration::new(fence.connection_generation.get() + 1).map_err(debug)?;
            owner
                .use_item_completion(
                    deps.actor,
                    UseCommand {
                        item_fence: Some(stale),
                        ..command
                    },
                    item,
                )
                .await
                .ok_or("stale generation disposition")?
                .disposition
        }
        Case::Nested => {
            super::rust_lottery_fixtures::exchange(
                &owner,
                admitted,
                2,
                &payload,
                Some(source),
                None,
            )
            .await?
            .1
        }
        Case::Changed => {
            let (_, result, _) = exchange(&owner, admitted, 1, &payload, Some(source)).await?;
            let other = ItemKey::Instance(id(72));
            let changed = owner
                .use_item_completion(deps.actor, command, other)
                .await
                .ok_or("changed gift disposition")?;
            assert_eq!(changed.disposition, UseDisposition::Rejected);
            let unchanged: (i64, i16) = sqlx::query_as(
                "SELECT quantity,lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
            ).bind(id(72).as_slice()).fetch_one(&harness.pool).await?;
            assert_eq!(unchanged, (1, 1));
            result
        }
        Case::Concurrent => {
            let (first, second) = tokio::join!(
                owner.use_item_completion(deps.actor, command, item),
                owner.use_item_completion(deps.actor, command, item),
            );
            assert_eq!(
                first.ok_or("first gift disposition")?.disposition,
                UseDisposition::Committed
            );
            second.ok_or("duplicate gift disposition")?.disposition
        }
        Case::LostReply => {
            let (lost, original, last_applied) =
                lose_terminal_reply(&owner, admitted, source, &harness.pool).await?;
            let output_ids = || {
                sqlx::query_scalar::<_, Vec<u8>>(
                "SELECT uuid_send(item_instance_id) FROM game_item_instances WHERE minted_transaction_id=(SELECT transaction_id FROM game_item_craft_records) ORDER BY item_instance_id",
            ).fetch_all(&harness.pool)
            };
            let before = output_ids().await?;
            assert_eq!(before.len(), 8);
            owner.root.await_ready().await?;
            assert_eq!(
                owner
                    .lose_control_for_cause(lost, std::time::Duration::ZERO, None)
                    .await,
                ControlLossResult::Recorded
            );
            let reference =
                CommandRef::new(lost.game_session_id, CommandId::new(1).map_err(debug)?);
            let (resumed, replay) = super::item_mutation_receipt::resume_replay_command(
                &owner,
                lost,
                reference,
                oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
                &original,
                last_applied,
            )
            .await?;
            assert_eq!(resumed.continuity.next_command_id, 2);
            assert_eq!(output_ids().await?, before);
            oteryn_protocol_oteryn::world_object::decode_use_result(&replay).map_err(debug)?
        }
        Case::Malformed => {
            payload.pop();
            exchange(&owner, admitted, 1, &payload, None).await?.1
        }
        Case::Missing => exchange(&owner, admitted, 1, &payload, None).await?.1,
        _ => {
            exchange(&owner, admitted, 1, &payload, Some(source))
                .await?
                .1
        }
    };
    assert_eq!(result, expected);
    let source_state: (i64, i16) = sqlx::query_as(
        "SELECT quantity,lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    ).bind(source_id.as_slice()).fetch_one(&harness.pool).await?;
    assert_eq!(
        source_state,
        if expected == UseDisposition::Committed {
            (0, 2)
        } else {
            (1, 1)
        }
    );

    let backpack = harness
        .root
        .read_character_backpack(&authority, fence.character_id)
        .await?
        .ok_or("durable backpack")?;
    let mut entries: Vec<_> = backpack
        .entries
        .iter()
        .map(|e| (e.item.definition.production_key.as_str(), e.item.quantity))
        .collect();
    let receipts: Vec<serde_json::Value> =
        sqlx::query_scalar("SELECT outputs FROM game_item_craft_records")
            .fetch_all(&harness.pool)
            .await?;
    if expected == UseDisposition::Committed {
        // Crystal 201189f8, data/scripts/actions/items/anniversary_reward_boxes.lua:2–10,65–70.
        let anniversary = [
            ("oteryn:item.tibia.i37533", 1),
            ("oteryn:item.tibia.i37530", 1),
            ("oteryn:item.tibia.i37531", 1),
            ("oteryn:item.tibia.i37532", 1),
            ("oteryn:item.tibia.i37461", 1),
            ("oteryn:item.tibia.i37463", 1),
            ("oteryn:item.tibia.i37467", 1),
            ("oteryn:item.tibia.i37468", 1),
        ];
        let weighted;
        let expected = if let Case::Weighted { item, count, .. } = case {
            weighted = [(item, count)];
            weighted.as_slice()
        } else {
            anniversary.as_slice()
        };
        if matches!(case, Case::Changed | Case::Nested) {
            let retained = if case == Case::Nested {
                BACKPACK
            } else {
                MUSIC_BOX
            };
            let position = entries
                .iter()
                .position(|entry| *entry == (retained, 1))
                .ok_or("untouched container or second gift")?;
            entries.remove(position);
        }
        // Durable backpack views list newest placements first.
        let display_order: Vec<_> = expected.iter().rev().copied().collect();
        assert_eq!(entries, display_order);
        let outputs: Vec<_> = expected
            .iter()
            .map(|(item, count)| serde_json::json!({"key": item, "count": count}))
            .collect();
        let [receipt] = receipts.as_slice() else {
            return Err(format!("expected one craft receipt, got {}", receipts.len()).into());
        };
        let actual: Vec<_> = receipt
            .as_array()
            .ok_or("receipt outputs")?
            .iter()
            .map(|output| serde_json::json!({"key": output["key"], "count": output["count"]}))
            .collect();
        assert_eq!(actual, outputs);
    } else {
        assert_eq!(entries, [(key, 1)]);
        assert!(receipts.is_empty());
    }
    drop(owner);
    drop(authority);
    drop(seal);
    harness.cleanup().await
}

// Stall the actual craft COMMIT response after the INSERT acquires its lock.
// This excludes the preceding inventory reads and receipt probes from injection.
async fn lose_terminal_reply(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: super::AdmittedSession,
    definition: NonZeroU32,
    pool: &sqlx::PgPool,
) -> TestResult<(super::AdmittedSession, Vec<u8>, u64)> {
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::{self as wire, MessageType, item_view};

    let mut lock = pool.begin().await?;
    sqlx::query("LOCK TABLE game_item_craft_records IN SHARE MODE")
        .execute(&mut *lock)
        .await?;
    let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *lock)
        .await?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let mut serving = Box::pin(async move {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    });
    let mut driving = Box::pin(async move {
        let mut bag = None;
        let last_applied = loop {
            let frame = read_frame(&mut client).await?;
            let envelope = wire::decode_wire_envelope(&frame)?;
            if envelope.message_type() == MessageType::SnapshotChunk {
                let (_, domains) = wire::decode_snapshot_chunk(envelope.payload())?;
                for domain in domains {
                    if domain.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                        bag = item_view::decode_character_inventory(domain.payload)
                            .map_err(debug)?
                            .entries
                            .into_iter()
                            .find(|entry| entry.item_definition_ref == definition)
                            .map(|entry| entry.handle);
                    }
                }
            }
            if envelope.message_type() == MessageType::SnapshotCommit {
                break envelope.server_sequence();
            }
        };
        let original =
            wire::world_object::encode_use_item_intent(bag.ok_or("published bag handle")?);
        let frame = wire::encode_client_command(
            admitted.continuity.connection_generation,
            &wire::ClientCommandValue {
                command_id: 1,
                command_type: wire::world_object::COMMAND_TYPE_USE_INTENT,
                payload: &original,
            },
        )?;
        write_frame(&mut client, &frame).await?;
        loop {
            match read_frame(&mut client).await {
                Ok(frame) => {
                    let envelope = wire::decode_wire_envelope(&frame)?;
                    assert_ne!(
                        envelope.message_type(),
                        MessageType::CommandResult,
                        "original client received a terminal reply"
                    );
                }
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Ok::<_, Box<dyn std::error::Error>>((original, last_applied));
                }
                Err(error) => return Err(error.into()),
            }
        }
    });
    let blocked = async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE datname=current_database()                  AND $1=ANY(pg_blocking_pids(pid)) AND query LIKE 'INSERT INTO game_item_craft_records%')",
            ).bind(blocker).fetch_one(pool).await?;
            if waiting {
                return Ok::<_, sqlx::Error>(());
            }
            tokio::task::yield_now().await;
        }
    };
    tokio::select! {
        end = &mut serving => return Err(format!("connection exited before craft INSERT: {end:?}").into()),
        client = &mut driving => return Err(format!("client exited before craft INSERT: {client:?}").into()),
        result = tokio::time::timeout(std::time::Duration::from_secs(10), blocked) => result??,
    }
    lock.rollback().await?;
    let ((end, committed), received) = super::fixture::join_two(
        crate::durability::with_stalled_commit_response(serving),
        driving,
    )
    .await;
    assert!(
        committed,
        "PostgreSQL must commit the craft before the reply is lost"
    );
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("connection exited with {end:?}").into());
    };
    let (original, last_applied) = received?;
    Ok((lost, original, last_applied))
}
