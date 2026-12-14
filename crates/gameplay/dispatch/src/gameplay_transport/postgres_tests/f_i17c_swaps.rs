use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin};
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, item_look_fixtures, prepare_current_session};
use crate::gameplay_transport::{
    ReceiptOutcome,
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{ConnectionEnd, FirstEntryOutcome, IDLE_LIVENESS, UseCommand, serve_admitted},
    hotkey_equip,
};
use oteryn_protocol_oteryn::{
    self as protocol, ClientCommandValue,
    hotkey_equip::{COMMAND_TYPE_HOTKEY_EQUIP, Request},
    item_view::ItemMoveOutcome,
};
use tokio::io::AsyncWriteExt;

const ARROW: &str = "oteryn:item.tibia.i3447";
const TWO_HANDED: &str = "oteryn:item.tibia.i50273";

#[derive(Clone, Copy)]
enum Case {
    ForgedAmmo,
    MergeAmmo,
    LostHandsAck,
    SupersededHands,
    SupersededAmmo,
}

#[test]
fn hotkey_forged_ammunition_tier_preserves_original_quiver() -> TestResult {
    scenario(
        "hotkey_forged_ammunition_tier_preserves_original_quiver",
        Case::ForgedAmmo,
    )
}

#[test]
fn hotkey_ammunition_fills_partial_stack_and_places_remainder_after_full_stack() -> TestResult {
    scenario(
        "hotkey_ammunition_fills_partial_stack_and_places_remainder_after_full_stack",
        Case::MergeAmmo,
    )
}

#[test]
fn hotkey_two_hand_swap_lost_ack_reconnect_replays_one_ordered_displacement() -> TestResult {
    scenario(
        "hotkey_two_hand_swap_lost_ack_reconnect_replays_one_ordered_displacement",
        Case::LostHandsAck,
    )
}

#[test]
fn hotkey_two_hand_swap_waiting_for_writer_refuses_superseded_generation() -> TestResult {
    scenario(
        "hotkey_two_hand_swap_waiting_for_writer_refuses_superseded_generation",
        Case::SupersededHands,
    )
}

#[test]
fn hotkey_quiver_merge_waiting_for_writer_refuses_superseded_generation() -> TestResult {
    scenario(
        "hotkey_quiver_merge_waiting_for_writer_refuses_superseded_generation",
        Case::SupersededAmmo,
    )
}

fn scenario(name: &'static str, case: Case) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async move |admin| {
            let hands = matches!(case, Case::LostHandsAck | Case::SupersededHands);
            let h = Harness::create_with_admission_seed(admin, "f_i17c_swap", true, false).await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let recovery = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
            let (controller, pin) = production_generation_with_pin(world, "content-1")?;
            let active = controller.active().ok_or("active content")?;
            let native = active.native_gameplay().ok_or("native gameplay")?;
            let item = if hands { TWO_HANDED } else { ARROW };
            let definition = native
                .item_index()
                .ok_or("item index")?
                .definition_ref("Item", item, "definition-r1")
                .ok_or("hotkey item definition")?;
            let room = pin.qualified_room().clone();
            let frame = pin.frame_binding().digest();
            let deps = Dependencies::with_content(
                pin.into_channel_pin(),
                room,
                crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            deps.runtime
                .lock()
                .await
                .initialize_first_entry_position(deps.actor)?;
            let mut owner = deps.owner(&h, &authority);
            owner.evidence = &recovery.evidence;
            owner.active_generation = Some(active);
            deps.initialize(&owner).await;
            let session = deps.admitted.game_session_id;
            let fence = current_fence(&owner, session).await?.item_fence();
            let (current, _) =
                crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                    .current_session_at(session)
                    .await?;
            deps.runtime
                .lock()
                .await
                .bind_attacker_lease(deps.actor, session, current.current_character_lease())
                .map_err(debug)?;
            sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(active.identity().server_artifact_digest().as_slice())
            .bind(active.identity().client_artifact_digest().as_slice())
            .bind(frame.as_slice()).execute(&h.pool).await?;

            item_look_fixtures::seed_main_backpack(&h, &[(item, if hands { 1 } else { 20 })])
                .await?;
            seed_swap_targets(&h, hands).await?;
            super::maintain_ready(&h.root).await?;
            let request = Request { definition };
            let command = UseCommand {
                game_session_id: session,
                command_id: 1,
                item_fence: Some(fence),
            };
            if matches!(case, Case::SupersededHands) {
                let reference = crate::foundation::CommandRef::new(
                    session,
                    crate::foundation::CommandId::new(command.command_id).map_err(debug)?,
                );
                let weights =
                    crate::gameplay_transport::item_ref_admission::NativeItemWeights(native);
                let write = h.root.commit_hotkey_equipment(
                    owner.character,
                    owner.holder,
                    &fence,
                    reference,
                    &weights,
                    (
                        crate::durability::item_mint::TypedDefinitionRef {
                            family: "Item".into(),
                            production_key: TWO_HANDED.into(),
                            revision_ref: "definition-r1".into(),
                        },
                        5,
                    ),
                );
                let result =
                    supersede_waiting_write(&h, reference, "oteryn:equipment-move:", write).await?;
                assert!(
                    matches!(
                        result,
                        Ok(Err(
                            crate::durability::character_equipment::EquipmentMoveRefusal::Rejected
                        ))
                    ),
                    "{result:?}"
                );
                let hands: Vec<(i16, bool, i64)> = sqlx::query_as(
                    "SELECT s.slot,s.item_instance_id=encode($1,'hex')::uuid,i.state_revision::bigint
                     FROM game_character_equipment_slots s JOIN game_item_instances i USING(item_instance_id)
                     ORDER BY s.slot",
                ).bind(id(110).as_slice()).fetch_all(&h.pool).await?;
                assert_eq!(hands, [(5, true, 1), (6, false, 1)]);
                let backpack: Vec<(bool, i64, i64)> = sqlx::query_as(
                    "SELECT e.item_instance_id=encode($1,'hex')::uuid,e.placement_ordinal::bigint,i.state_revision::bigint
                     FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id)
                     WHERE e.parent_item_instance_id=encode($2,'hex')::uuid",
                ).bind(id(71).as_slice()).bind(id(70).as_slice()).fetch_all(&h.pool).await?;
                assert_eq!(backpack, [(true, 1, 1)]);
            } else if hands {
                let mut admitted = deps.admitted;
                admitted.runtime_actor = Some(deps.actor);
                admitted.item_fence = Some(fence);
                admitted.first_entry = FirstEntryOutcome::Positioned;
                admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                    BUNDLE_WORLD_OFFERED_CAPABILITIES,
                    &[4, 6, 12, 14, 179, 180],
                )
                .ok_or("hotkey capability selection")?;
                let payload = request.encode();
                let command_id = admitted.continuity.next_command_id;
                let frame = protocol::encode_client_command(
                    admitted.continuity.connection_generation,
                    &ClientCommandValue {
                        command_id,
                        command_type: COMMAND_TYPE_HOTKEY_EQUIP,
                        payload: &payload,
                    },
                )
                .map_err(debug)?;
                let last_sequence = admitted.continuity.server_sequence;
                let (mut server, mut client) = tokio::io::duplex(1 << 20);
                crate::gameplay_transport::tcp_tls::write_frame(&mut client, &frame).await?;
                client.shutdown().await?;
                let (end, commit_ack_lost) =
                    crate::durability::character_equipment::with_lost_equipment_move_ack(
                        serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS),
                    )
                    .await;
                assert!(
                    commit_ack_lost,
                    "the equipment COMMIT acknowledgement must be lost"
                );
                let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
                    return Err(format!("lost hotkey acknowledgement ended with {end:?}").into());
                };
                let reference = crate::foundation::CommandRef::new(
                    session,
                    crate::foundation::CommandId::new(command_id).map_err(debug)?,
                );
                assert!(
                    owner
                        .states
                        .command_ingress
                        .pending_reconciliation(reference)
                );
                assert_eq!(
                    owner
                        .lose_control_for_cause(lost, std::time::Duration::ZERO, None)
                        .await,
                    crate::gameplay_transport::connection::ControlLossResult::Recorded
                );

                let (resumed, replay) = super::item_mutation_receipt::resume_replay_command(
                    &owner,
                    lost,
                    reference,
                    COMMAND_TYPE_HOTKEY_EQUIP,
                    &payload,
                    last_sequence,
                )
                .await?;
                assert_eq!(resumed.continuity.next_command_id, command_id + 1);
                assert_eq!(
                    protocol::hotkey_equip::decode_reply(&replay).map_err(debug)?,
                    ItemMoveOutcome::Moved
                );

                let equipment: Vec<(i16, bool)> = sqlx::query_as(
                "SELECT slot,item_instance_id=encode($1,'hex')::uuid FROM game_character_equipment_slots ORDER BY slot"
            ).bind(id(71).as_slice()).fetch_all(&h.pool).await?;
                assert_eq!(equipment, vec![(5, true)]);
                // Crystal 201189f8 src/game/game.cpp:3761-3794 handles hand replacement before equipping.
                // The target-slot occupant takes the next backpack ordinal, followed by the opposite hand.
                let displaced: Vec<(Vec<u8>, i64, i64)> = sqlx::query_as(
                "SELECT uuid_send(e.item_instance_id),e.placement_ordinal::bigint,i.state_revision::bigint
                 FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id)
                 WHERE e.parent_item_instance_id=encode($1,'hex')::uuid
                 ORDER BY placement_ordinal"
            ).bind(id(70).as_slice()).fetch_all(&h.pool).await?;
                assert_eq!(
                    displaced,
                    [(id(110).to_vec(), 2, 2), (id(111).to_vec(), 3, 2)]
                );
            } else {
                let forged = matches!(case, Case::ForgedAmmo);
                let superseded = matches!(case, Case::SupersededAmmo);
                if superseded {
                    use crate::durability::item_loop_move::{
                        LoopDestination, LoopMoveRefusal, LoopMoveRequest,
                    };

                    let reference = crate::foundation::CommandRef::new(
                        session,
                        crate::foundation::CommandId::new(command.command_id).map_err(debug)?,
                    );
                    let weights =
                        crate::gameplay_transport::item_ref_admission::NativeItemWeights(native);
                    let permit = owner
                        .optional_spell_lane_permit()
                        .await
                        .ok_or("spell lane")?;
                    let write = h.root.commit_item_loop_move(
                        &permit,
                        owner.character,
                        owner.holder,
                        &fence,
                        reference,
                        &weights,
                        LoopMoveRequest {
                            item: id(71),
                            count: None,
                            pickup_cell: None,
                            destination: LoopDestination::Container(id(110)),
                        },
                    );
                    let result =
                        supersede_waiting_write(&h, reference, "oteryn:item-loop-move:", write)
                            .await?;
                    assert!(
                        matches!(result, Ok(Err(LoopMoveRefusal::Rejected))),
                        "{result:?}"
                    );
                } else {
                    let outcome = hotkey_equip::execute(
                        &owner,
                        deps.actor,
                        command,
                        request,
                        true,
                        Some(u8::from(forged)),
                    )
                    .await;
                    assert_eq!(
                        outcome,
                        Ok(ReceiptOutcome::Committed(if forged {
                            ItemMoveOutcome::Stale
                        } else {
                            ItemMoveOutcome::Moved
                        }))
                    );
                }
                let unchanged = forged || superseded;
                // Crystal 201189f8 src/game/game.cpp:3761-3765 moves ammunition into the worn quiver.
                // Tibia Wiki (https://tibia.fandom.com/wiki/Arrow) identifies arrows as stackable.
                // Oteryn's GAMEITEM01-STACK-QUANTITY-MAX contract caps the stack at 100.
                let stacks: Vec<(i64, i64, bool)> = sqlx::query_as(
                "SELECT n.placement_ordinal::bigint,i.quantity::bigint,
                        i.item_instance_id=encode($1,'hex')::uuid
                 FROM game_item_nested_entries n JOIN game_item_instances i USING(item_instance_id)
                 WHERE n.parent_item_instance_id=encode($2,'hex')::uuid ORDER BY n.placement_ordinal"
            ).bind(id(71).as_slice()).bind(id(110).as_slice()).fetch_all(&h.pool).await?;
                assert_eq!(
                    stacks,
                    if unchanged {
                        vec![(1, 90, false), (2, 100, false)]
                    } else {
                        vec![(1, 100, false), (2, 100, false), (3, 10, true)]
                    }
                );
                let original: (bool, bool, i64) = sqlx::query_as(
                    "SELECT EXISTS (SELECT 1 FROM game_character_equipment_slots
                                WHERE slot=6 AND item_instance_id=encode($1,'hex')::uuid),
                        EXISTS (SELECT 1 FROM game_item_container_entries
                                WHERE item_instance_id=encode($2,'hex')::uuid),
                        (SELECT quantity::bigint FROM game_item_instances
                         WHERE item_instance_id=encode($2,'hex')::uuid)",
                )
                .bind(id(110).as_slice())
                .bind(id(71).as_slice())
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(original, (true, unchanged, if unchanged { 20 } else { 10 }));
            }
            let receipts: (i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM game_character_equipment_receipts),
                    (SELECT count(*) FROM game_item_loop_move_receipts)",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(
                receipts,
                (
                    i64::from(matches!(case, Case::LostHandsAck)),
                    i64::from(matches!(case, Case::MergeAmmo))
                )
            );
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            eprintln!("POSTGRES_CASE_COMPLETED {name}");
            Ok(())
        })
    })
}

async fn seed_swap_targets(h: &Harness, hands: bool) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    if hands {
        sqlx::query("INSERT INTO game_character_build_state(character_id,vocation,magic_level,mana_spent,fist_level,fist_tries,club_level,club_tries,sword_level,sword_tries,axe_level,axe_tries,distance_level,distance_tries,shielding_level,shielding_tries,fishing_level,fishing_tries,committed_character_revision,last_build_occurrence_id) VALUES(encode($1,'hex')::uuid,'monk',0,0,10,0,10,0,10,0,10,0,10,0,10,0,10,0,2,encode($2,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(112).as_slice()).execute(&mut *tx).await?;
    }
    let worn: &[(u8, &str, i16)] = if hands {
        &[
            (110, "oteryn:item.tibia.i3277", 5),
            (111, "oteryn:item.tibia.i3412", 6),
        ]
    } else {
        &[(110, "oteryn:item.tibia.i35562", 6)]
    };
    for &(seed, key, slot) in worn {
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            crate::durability::item_fee_burn::test_support::item(seed, key, "definition-r1", 1),
        ))
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid,encode($4,'hex')::uuid,encode($3,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(slot).bind(id(seed).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
    }
    if !hands {
        for (seed, ordinal, quantity) in [(120, 1_i64, 90), (121, 2, 100)] {
            sqlx::raw_sql(sqlx::AssertSqlSafe(
                crate::durability::item_fee_burn::test_support::item(
                    seed,
                    ARROW,
                    "definition-r1",
                    quantity,
                ),
            ))
            .execute(&mut *tx)
            .await?;
            sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,encode($1,'hex')::uuid)")
                .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(id(110).as_slice()).bind(ordinal).execute(&mut *tx).await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

async fn supersede_waiting_write<T>(
    h: &Harness,
    command: crate::foundation::CommandRef,
    lock_prefix: &str,
    write: impl std::future::Future<Output = T>,
) -> Result<T, Box<dyn std::error::Error>> {
    let mut successor = h.pool.begin().await?;
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *successor)
        .await?;
    let mut key = command.game_session_id().as_bytes().to_vec();
    key.extend_from_slice(&command.command_id().get().to_be_bytes());
    // Hold the writer's command lock so the generation changes after the old
    // attempt starts and before it can fence or mutate any placement.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1::text || encode($2,'hex'),0))")
        .bind(lock_prefix)
        .bind(key)
        .execute(&mut *successor)
        .await?;
    let advance = async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity a WHERE $1=ANY(pg_blocking_pids(a.pid)))",
            ).bind(pid).fetch_one(&h.pool).await?;
            if waiting {
                break;
            }
            tokio::task::yield_now().await;
        }
        let changed = sqlx::query(
            "UPDATE game_durability_reconnect_sessions SET current_generation=current_generation+1
             WHERE game_session_id=encode($1,'hex')::uuid",
        )
        .bind(command.game_session_id().as_bytes().as_slice())
        .execute(&mut *successor)
        .await?;
        assert_eq!(changed.rows_affected(), 1);
        successor.commit().await
    };
    let (result, advanced) = tokio::time::timeout(std::time::Duration::from_secs(15), async {
        tokio::join!(write, advance)
    })
    .await?;
    advanced?;
    Ok(result)
}
