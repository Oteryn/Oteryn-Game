use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin};
use super::fixture::{Harness, debug, id, run};
use super::item_mutation_receipt::{recover, reserve};
use super::{Dependencies, TestResult, item_look_fixtures, prepare_current_session};
use crate::gameplay_transport::{
    connection::{GraceExpiryResult, UseCommand},
    equipment_move::{fail_post_equip_refresh_once, move_equipment},
    item_move::{EquipmentMove, EquipmentMoveResult},
    item_view::ItemKey,
};
use oteryn_protocol_oteryn::item_view::{self, EquipmentSlot};

#[test]
fn timed_equipment_repairs_committed_moves_and_settles_expired_grace_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("timed-equipment-grace", exercise)
}

fn exercise() -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "timed_equipment_grace", true, false)
            .await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = production_generation_with_pin(world, "content-1")?;
        let active = controller.active().ok_or("active content")?;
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
        owner.active_generation = Some(active);
        deps.initialize(&owner).await;
        let session = deps.admitted.game_session_id;
        let fence = current_fence(&owner, session).await?.item_fence();
        let ring = "oteryn:item.tibia.i3052";
        item_look_fixtures::seed_main_backpack(&h, &[(ring, 1)]).await?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(active.identity().server_artifact_digest().as_slice())
            .bind(active.identity().client_artifact_digest().as_slice())
            .bind(frame.as_slice()).execute(&h.pool).await?;
        let item = ItemKey::Instance(id(71));
        let (current, _) =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(session)
                .await?;
        deps.runtime
            .lock()
            .await
            .bind_attacker_lease(deps.actor, session, current.current_character_lease())
            .map_err(debug)?;
        let mut admitted = deps.admitted;
        admitted.item_fence = Some(fence);
        admitted.runtime_actor = Some(deps.actor);
        for (command_id, worn) in [(1, true), (2, false), (3, true)] {
            let request = if worn {
                EquipmentMove::Equip {
                    item,
                    to: EquipmentSlot::Ring,
                }
            } else {
                EquipmentMove::Unequip {
                    item,
                    from: EquipmentSlot::Ring,
                }
            };
            let wire = item_view::encode_item_move_intent_for(
                &item_view::ItemMoveIntent {
                    source: std::num::NonZeroU64::MIN,
                    destination: if worn {
                        item_view::ItemMoveDestination::Equipment(EquipmentSlot::Ring)
                    } else {
                        item_view::ItemMoveDestination::MainBackpack
                    },
                },
                item_view::ItemMoveSelection {
                    equip_drop: true,
                    ..Default::default()
                },
            )
            .map_err(debug)?;
            let (stream, reference) = reserve(&owner, &admitted, &wire)?;
            assert_eq!(reference.command_id().get(), command_id);
            owner.mark_item_mutation(
                reference,
                crate::gameplay_transport::session_ingress::ItemMutationReceipt::Move,
            );
            let moving = move_equipment(
                &owner,
                deps.actor,
                UseCommand {
                    game_session_id: session,
                    command_id,
                    item_fence: Some(fence),
                },
                request,
            );
            let outcome = if command_id == 1 {
                let (outcome, lost_ack) =
                    crate::durability::character_equipment::with_lost_equipment_move_ack(moving).await;
                assert!(lost_ack, "the acknowledgement must be lost after PostgreSQL commits");
                outcome
            } else {
                fail_post_equip_refresh_once();
                moving.await
            };
            assert_eq!(outcome, EquipmentMoveResult::Unknown);
            assert!(stream.requires_receipt(command_id));
            drop(stream);
            // The lost COMMIT acknowledgement retires the single holder. Observe its
            // replacement before starting either of the two follow-up operations.
            owner.root.await_ready().await?;
            use crate::durability::DurabilityError;
            use crate::gameplay_transport::use_receipt_recovery::MOVE_RECOVERY_TERMINAL_BUSY;

            let checkpoint = || async {
                owner.root.await_ready().await?;
                let _permit = owner.spell_lane_permit().await?;
                owner.checkpoint_equipment_clock(deps.actor, session, false).await
            };
            let recovering = || async {
                MOVE_RECOVERY_TERMINAL_BUSY
                    .scope(std::cell::Cell::new(None), async {
                        let result = recover(&owner, admitted, reference).await;
                        match (result, MOVE_RECOVERY_TERMINAL_BUSY.with(std::cell::Cell::get)) {
                            (Err(_), Some(busy)) => Err(DurabilityError::HolderBusy(busy).into()),
                            (result, _) => result,
                        }
                    })
                    .await
            };
            let (next, payload) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
                let (recovered, checkpointed) = tokio::join!(recovering(), checkpoint());
                let replay = match recovered {
                    Err(error) if matches!(error.downcast_ref::<DurabilityError>(),
                        Some(DurabilityError::HolderBusy(_))) => {
                        eprintln!("TIMED_EQUIPMENT_RECEIPT_CHECKOUT_BUSY command={command_id}");
                        owner.root.await_ready().await?;
                        recovering().await?
                    }
                    result => result?,
                };
                let checkpointed = match checkpointed {
                    Err(error) if error.terminal_holder_busy() => {
                        eprintln!("TIMED_EQUIPMENT_CHECKPOINT_CHECKOUT_BUSY command={command_id}");
                        checkpoint().await
                    }
                    result => result,
                };
                checkpointed.map_err(|error| format!("the concurrent timed checkpoint failed: {error:?}"))?;
                Ok::<_, Box<dyn std::error::Error>>(replay)
            })
            .await
            .map_err(|_| "receipt settlement/checkpoint interleaving timed out")??;
            admitted = next;
            assert_eq!(
                item_view::decode_item_move_result(&payload).map_err(debug)?,
                item_view::ItemMoveOutcome::Moved
            );
            eprintln!(
                "TIMED_EQUIPMENT_RECEIPT_RECOVERED command={command_id} worn={worn} outcome=Moved"
            );
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let state = states
                .get(&runtime, deps.actor, session)
                .ok_or("spell state")?;
            assert_eq!(!state.equipped_regeneration().is_empty(), worn);
        }

        let budget = || async {
            sqlx::query_scalar::<_, i64>("SELECT remaining_ms FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(71).as_slice()).fetch_optional(&h.pool).await
        };
        let native = active.native_gameplay().ok_or("native gameplay")?;
        let definition = crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: ring.into(),
            revision_ref: "definition-r1".into(),
        };
        let (timed, _) = crate::gameplay_transport::timed_item_content::facts(native, &definition)
            .ok_or("life ring timer")?;
        let full = i64::try_from(timed.full.remaining_ms().ok_or("life ring duration")?)?;
        // A pass that ends just before the stop still has the write connection. The stop waits for
        // it without the lane, instead of failing at once on every attempt of the release.
        let mut held = crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready())
            .map_err(debug)?;
        let (stopped, ()) = tokio::join!(owner.stop_timed_actor(deps.actor, session), async {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            held.return_to_pool_observed_until(
                std::time::Instant::now() + crate::durability::DB_PASS_DEADLINE,
            )
            .await;
        });
        assert!(stopped, "the worn items are saved once the connection is back");
        let saved = budget().await?.unwrap_or(full);
        let elapsed = std::time::Duration::from_secs(20);
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(elapsed)
            .ok_or("test clock")?;
        deps.loss(&h, -1).await?;
        assert_eq!(
            owner.expire_session_control_loss(admitted).await,
            GraceExpiryResult::Released
        );
        let remaining = budget().await?.ok_or("forced grace checkpoint")?;
        assert!(remaining <= saved - i64::try_from(elapsed.as_millis())?);
        assert!(remaining > saved - 60_000);
        eprintln!(
            "TIMED_EQUIPMENT_GRACE_RELEASED remaining_ms={remaining} saved_ms={saved}"
        );
        Ok(())
    })
}
