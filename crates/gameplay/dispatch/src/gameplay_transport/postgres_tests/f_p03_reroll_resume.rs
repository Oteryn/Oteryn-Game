use super::prey_fixtures::exchange;
use super::*;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::guild_intent::GuildReply;
use oteryn_protocol_oteryn::{CommandStatus, prey as wire};

#[test]
fn paid_prey_reroll_with_lost_commit_ack_replays_once_and_preserves_other_slots_time() -> TestResult
{
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Prey reroll reconnect scenario panicked")??;
    eprintln!(
        "POSTGRES_CASE_COMPLETED paid_prey_reroll_with_lost_commit_ack_replays_once_and_preserves_other_slots_time"
    );
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "prey_lost_reroll", true, false).await?;
        prepare_current_session(&h).await?;
        super::daily_reward_fixtures::epoch(&h, 1).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (generation, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let room = pin.qualified_room().clone();
        let (channel_pin, _, _, _) = pin.into_channel_parts();
        let deps = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let source = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
        let (consumer, clock, activation, _) =
            crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
        h.root
            .latch_premium_activation(
                &activation.activation_id,
                activation.switch_over_us,
                activation.switch_over_us + 60_000_000,
            )
            .await
            .map_err(debug)?;
        let coordinator =
            crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
                consumer,
                Some(clock),
                Some(activation),
                Some(h.root.clone()),
            );
        let mut owner = deps.owner(&h, &authority);
        owner.evidence = &source.evidence;
        owner.premium_coordinator = Some(&coordinator);
        owner.active_generation = generation.active();
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let mut admitted = deps.admitted;
        let current = crate::gameplay_transport::character_gameplay_fence::current(
            &owner,
            admitted.game_session_id,
            false,
        )
        .await
        .ok_or("current character fence")?;
        let formula = owner
            .active_generation
            .and_then(|active| active.native_gameplay())
            .and_then(|native| native.training_formula())
            .ok_or("training formula")?;
        let choice = crate::gameplay_transport::vocation_choice::vocation_choice_request(
            crate::durability::character_build::BuildOccurrence::from_bytes(id(94))
                .map_err(debug)?,
            crate::durability::character_build::DurableBuildState::default(),
            "monk",
            formula,
            None,
        )
        .map_err(debug)?;
        owner
            .revision_sequencer
            .acquire(current.character_id)
            .await
            .commit_build(
                owner.root,
                owner.character,
                owner.holder,
                current,
                choice,
                formula,
                None,
            )
            .await
            .map_err(debug)?;
        admitted.item_fence = Some(current.item_fence());
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let offered = crate::gameplay_transport::prey::offered(
            crate::gameplay_transport::capabilities::PRODUCTION_OFFERED_CAPABILITIES,
            true,
        );
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(&offered, &[1, 6, wire::CAPABILITY_PREY_V1])
                .ok_or("Prey capability")?;
        sqlx::query("UPDATE game_prey_decision_root SET secret=$1")
            .bind([0xA9_u8; 32].as_slice())
            .execute(&h.pool)
            .await?;
        {
            let runtime = owner.runtime.lock().await;
            let mut spells = owner.states.spell_states.lock().await;
            spells
                .get_mut(&runtime, deps.actor, admitted.game_session_id)
                .ok_or("live spell state")?
                .apply_owner_promotion_transition(true, true, Some(u64::MAX))
                .map_err(debug)?;
        }
        assert!(owner.admit_prey(admitted).await);
        let query = wire::encode_request(&wire::Request::Query).map_err(debug)?;
        let list = wire::encode_request(&wire::Request::ListReroll { slot: 1 }).map_err(debug)?;
        let select =
            wire::encode_request(&wire::Request::Select { slot: 2, index: 1 }).map_err(debug)?;
        let opened = exchange(&owner, &mut admitted, &[(1, &list), (2, &select)]).await?;
        assert_eq!(opened[0].0, CommandStatus::Accepted);
        assert_eq!(opened[1].0, CommandStatus::Accepted);
        let initial = wire::decode_reply(&opened[1].1).map_err(debug)?;
        assert_eq!(initial.slots[1].hunting_seconds, 7200);
        {
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            states.load_stamina(&runtime, deps.actor, admitted.game_session_id, 2520);
            let kind = if initial.slots[1].bonus == 2 {
                oteryn_gameplay_progression::prey::PreyActivityKind::ReceivedDamage
            } else {
                oteryn_gameplay_progression::prey::PreyActivityKind::DealtDamage
            };
            for now in [0, 60_000_000] {
                states.prey_activity(
                    &runtime,
                    deps.actor,
                    admitted.game_session_id,
                    crate::gameplay_transport::prey::PreyActivity {
                        creature: &initial.slots[1].selected,
                        kind,
                        now,
                    },
                );
            }
        }
        assert!(owner.flush_prey(admitted.game_session_id).await);
        let pre_loss = exchange(&owner, &mut admitted, &[(3, &query)]).await?;
        let pre_loss = wire::decode_reply(&pre_loss[0].1).map_err(debug)?;
        assert_eq!(pre_loss.slots[1].hunting_seconds, 7140);
        // Advance the offered-creature epoch while retaining the paid reroll cooldown.
        super::daily_reward_fixtures::epoch(&h, 2).await?;
        seed_coins(
            &h,
            owner
                .active_generation
                .and_then(|active| active.native_gameplay())
                .ok_or("native gameplay")?,
        )
        .await?;

        let original = admitted;
        let ordinal = original.continuity.next_command_id;
        let reference = crate::foundation::CommandRef::new(
            original.game_session_id,
            crate::foundation::CommandId::new(ordinal).map_err(debug)?,
        );
        let mut gate = h.pool.begin().await?;
        sqlx::query("LOCK TABLE game_character_prey_receipts IN SHARE MODE")
            .execute(&mut *gate)
            .await?;
        let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *gate)
            .await?;
        let (first, committed) = {
            let mut exchange = Box::pin(super::guild_wire_fixtures::exchange(
                &owner,
                &mut admitted,
                ordinal,
                wire::COMMAND_TYPE_PREY,
                &list,
            ));
            let receipt_blocked = tokio::time::timeout(Duration::from_secs(10), async {
                loop {
                    let blocked: bool = sqlx::query_scalar(
                        "SELECT EXISTS(
                        SELECT 1 FROM pg_stat_activity WHERE datname=current_database()
                        AND $1=ANY(pg_blocking_pids(pid)) AND wait_event_type='Lock'
                        AND query LIKE 'INSERT INTO game_character_prey_receipts%'
                    )",
                    )
                    .bind(blocker)
                    .fetch_one(&h.pool)
                    .await?;
                    if blocked {
                        return Ok::<_, sqlx::Error>(());
                    }
                    tokio::task::yield_now().await;
                }
            });
            tokio::select! {
                result = &mut exchange => return Err(format!("reroll returned before its write: {result:?}").into()),
                blocked = receipt_blocked => blocked??,
            }
            gate.rollback().await?;
            crate::durability::with_stalled_commit_response(exchange).await
        };
        assert!(
            committed,
            "the stall starts after the paid PostgreSQL COMMIT"
        );
        assert!(
            first.is_err(),
            "the original stream acknowledged its reroll: {first:?}"
        );
        let (expected, level, fee): (Vec<u8>, i64, i64) = sqlx::query_as(
            "SELECT result, level_before, fee_gold_units FROM game_character_prey_receipts WHERE fee_gold_units > 0",
        ).fetch_one(&h.pool).await?;
        assert_eq!(fee, level * 200);
        owner.root.await_ready().await?;
        assert_eq!(
            owner
                .lose_control_for_cause(admitted, Duration::ZERO, None)
                .await,
            crate::gameplay_transport::connection::ControlLossResult::Recorded,
        );
        let (mut resumed, replayed) = super::item_mutation_receipt::resume_replay_command(
            &owner,
            admitted,
            reference,
            wire::COMMAND_TYPE_PREY,
            &list,
            original.continuity.server_sequence,
        )
        .await?;
        assert_eq!(replayed, expected);
        assert_eq!(
            resumed.continuity.connection_generation,
            original.continuity.connection_generation + 1
        );
        let next = resumed.continuity.next_command_id;
        let restored = exchange(&owner, &mut resumed, &[(next, &query)]).await?;
        assert_eq!(restored[0].0, CommandStatus::Accepted);
        let state = wire::decode_reply(&restored[0].1).map_err(debug)?;
        assert_eq!(state.slots[1], pre_loss.slots[1]);
        assert!(matches!(
            owner.prey_command(original, 99, &list).await,
            GuildReply::Rejected
        ));
        let charges: Vec<i64> = sqlx::query_scalar(
            "SELECT fee_gold_units FROM game_item_fee_burns WHERE cause_kind=12",
        )
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(charges, [fee]);
        Ok(())
    })
}

async fn seed_coins(
    h: &Harness,
    native: &oteryn_gameplay_content::content::native_gameplay::NativeGameplayState,
) -> TestResult {
    let index = native.item_index().ok_or("items")?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for (seed, key, quantity) in [
        (210, "oteryn:item.tibia.i2854", 1),
        (212, "oteryn:item.tibia.i3043", 100),
    ] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            crate::durability::item_fee_burn::test_support::item(
                seed,
                key,
                index.revision(key).ok_or("revision")?,
                quantity,
            ),
        ))
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(210).as_slice()).bind(id(42).as_slice()).bind(id(214).as_slice())
        .execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,encode($5,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(210).as_slice()).bind(id(212).as_slice()).bind(id(42).as_slice()).bind(id(215).as_slice())
        .execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
