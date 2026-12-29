//! PREY-LIVE-1: offered command bytes, durable draws/receipts and hunting expiry.
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use super::prey_fixtures::{exchange};

use super::*;
use super::prey_difficulty_fixtures::{HistoryCounters, assert_history, selected_at};

use crate::gameplay_transport::capabilities::SelectedCapabilities;

use oteryn_protocol_oteryn::prey as wire;
use oteryn_protocol_oteryn::CommandStatus;

#[test]
fn prey_postgres_real_dispatch_draw_select_reroll_expiry_and_replay() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        eprintln!("PREY_DIFF POSTGRES_CASE_COMPLETED route_less");
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario(None).map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "prey scenario panicked")??;
    eprintln!("PREY_DIFF POSTGRES_CASE_COMPLETED");
    Ok(())
}
#[test]
fn prey_route_distinguishes_cards_quote_and_slot_refusals() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            (|| {
                scenario(Some(true))?;
                scenario(Some(false))
            })()
            .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "Prey refusal scenario panicked")??;
    eprintln!("PREY_REFUSALS POSTGRES_CASE_COMPLETED");
    Ok(())
}

fn scenario(refusals: Option<bool>) -> TestResult {
    run(async move |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "prey_live", true, false).await?;
        eprintln!("PREY_POSTGRES_STARTED");
        // Deliberate reapplication must retain constraints, roles and the private draw root.
        sqlx::raw_sql(include_str!(
            "../../../../../../apps/game-server/migrations/0337_prey_owner.sql"
        ))
        .execute(&h.pool)
        .await?;
        // Preserve the current Task Board and capped-credit token guard, and
        // the line guard that 3443 would otherwise patch a second time.
        let (token_guard, line_guard): (String, String) = sqlx::query_as(
            "SELECT pg_get_functiondef('game_bounty_reroll_token_guard()'::regprocedure), \
             pg_get_functiondef('game_daily_reward_line_guard()'::regprocedure)",
        )
        .fetch_one(&h.pool)
        .await?;
        // Reapply the current daily successor too: v2 adds two-card grants to
        // PREY's sole Account/World ledger and preserves its spend proof.
        sqlx::raw_sql(include_str!(
            "../../../../../../apps/game-server/migrations/0547_daily_reward_v2.sql"
        ))
        .execute(&h.pool)
        .await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(token_guard))
            .execute(&h.pool)
            .await?;
        // Restore the current delivery successor after reapplying v2: 0547's
        // guard intentionally still describes the old pending temple scroll.
        sqlx::raw_sql(include_str!(
            "../../../../../../apps/game-server/migrations/0913_daily_reward_missing_parts.sql"
        ))
        .execute(&h.pool)
        .await?;
        // Reapplying 0547 also replaces the projection guard. Restore its current
        // seven-day wrap before claiming day 7 through the real dispatch.
        sqlx::raw_sql(include_str!(
            "../../../../../../apps/game-server/migrations/2763_daily_reward_seven_day_cycle.sql"
        ))
        .execute(&h.pool)
        .await?;
        // Restore the wall's zero-token claim spec and its delivery proof.
        sqlx::raw_sql(include_str!(
            "../../../../../../apps/game-server/migrations/3443_board_only_daily_reroll.sql"
        ))
        .execute(&h.pool)
        .await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(line_guard))
            .execute(&h.pool)
            .await?;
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
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
        let room = pin.qualified_room().clone();
        let (channel_pin, _, _, _) = pin.into_channel_parts();
        let deps = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = generation.active();
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let current = crate::gameplay_transport::character_gameplay_fence::current(
            &owner,
            deps.admitted.game_session_id,
            false,
        )
        .await
        .ok_or("fence")?;
        let formula = owner
            .active_generation
            .and_then(|a| a.native_gameplay())
            .and_then(|n| n.training_formula())
            .ok_or("formula")?;
        let before = crate::durability::character_build::DurableBuildState::default();
        let choice = crate::gameplay_transport::vocation_choice::vocation_choice_request(
            crate::durability::character_build::BuildOccurrence::from_bytes(id(94))
                .map_err(debug)?,
            before,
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
        let mut admitted = deps.admitted;
        admitted.item_fence = Some(current.item_fence());
        admitted.first_entry = FirstEntryOutcome::Positioned;
        assert!(owner.prey_available());
        assert!(owner.daily_reward_available());
        let base = crate::gameplay_transport::daily_reward::offered(
            crate::gameplay_transport::capabilities::PRODUCTION_OFFERED_CAPABILITIES,
            true,
        );
        let offered = crate::gameplay_transport::prey::offered(&base, true);
        assert!(offered.iter().any(|c| c.id == 140));
        use oteryn_protocol_oteryn::refusal_detail::{
            CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, CAPABILITY_REFUSAL_DETAIL_V1,
        };
        let mut supported = vec![1, 6, 182, 140];
        if let Some(selected) = refusals {
            supported.push(CAPABILITY_REFUSAL_DETAIL_V1);
            if selected {
                supported.push(CAPABILITY_COMMAND_REFUSAL_DETAIL_V1);
            }
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                &crate::gameplay_transport::prey::offered(
                    &crate::gameplay_transport::daily_reward::offered(
                        crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                        true,
                    ),
                    true,
                ),
                &supported,
            )
            .ok_or("Prey refusal capability")?;
        } else {
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(&offered, &supported).ok_or("prey capability")?;
        }
        sqlx::query("UPDATE game_prey_decision_root SET secret=decode($1,'hex')")
            .bind("a9f248eab2b6a601f753a75c7741a6c8be1e428c3923b13995e3f3ef64b0ac2a")
            .execute(&h.pool)
            .await?;
        assert!(owner.admit_prey(admitted).await);
        let initial = admitted;
        let query = wire::encode_request(&wire::Request::Query).map_err(debug)?;
        let values = exchange(&owner, &mut admitted, &[(1, &query)]).await?;
        assert!(
            admitted.continuity.selected_capabilities.contains(182),
            "negotiated daily capability survives Prey query"
        );
        assert_eq!(values[0].0, CommandStatus::Accepted);
        let state = wire::decode_reply(&values[0].1).map_err(debug)?;
        assert_eq!(state.slots.len(), 3);
        assert_eq!(state.slots[0].state, 1);
        assert_eq!(state.slots[0].creatures.len(), 9);
        assert_eq!(state.slots[1].state, 0);
        assert_eq!(state.slots[2].state, 0);
        if let Some(selected) = refusals {
            verify_refusals(&h, &owner, &mut admitted, &state, selected).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        let locked = wire::encode_request(&wire::Request::ListReroll { slot: 3 }).map_err(debug)?;
        let native = owner
            .active_generation
            .and_then(|a| a.native_gameplay())
            .ok_or("native")?;
        let catalogue = crate::durability::prey::PreyCatalogue::try_from(native).map_err(debug)?;
        // Every listed creature is selectable, so the last one stands for all.
        assert!(state.slots[0].creatures.iter().all(|key| {
            !native
                .reward_table()
                .row(key)
                .is_ok_and(|r| r.loot_table.entries.len() > 7)
        }));
        let index = state.slots[0].creatures.len() - 1;
        let select = wire::encode_request(&wire::Request::Select {
            slot: 1,
            index: (index + 1) as u8,
        })
        .map_err(debug)?;
        let commands = [(2, locked.as_slice()), (3, select.as_slice())];
        let values =
            oteryn_gameplay_dispatch_progression::gameplay_transport::prey::PREY_HOLD_REFRESH
                .scope(
                    std::cell::Cell::new(true),
                    exchange(&owner, &mut admitted, &commands),
                )
                .await?;
        assert!(
            owner
                .states
                .spell_states
                .lock()
                .await
                .prey_is_deferred(admitted.game_session_id),
            "a committed selection whose refresh was busy must schedule a reload"
        );
        assert_eq!(values[0].0, CommandStatus::Rejected);
        assert_eq!(values[1].0, CommandStatus::Accepted);
        let active_bytes = values[1].1.clone();
        let selected = wire::decode_reply(&active_bytes).map_err(debug)?;
        assert_eq!(selected.slots[0].selected, state.slots[0].creatures[index]);
        assert_eq!(selected.slots[0].hunting_seconds, 7200);
        assert!((1..=4).contains(&selected.slots[0].bonus));
        assert!((1..=10).contains(&selected.slots[0].grade));
        assert_eq!(
            exchange(&owner, &mut admitted, &[(4, &select)]).await?[0].0,
            CommandStatus::Rejected
        );
        let reroll = wire::encode_request(&wire::Request::ListReroll { slot: 1 }).map_err(debug)?;
        sqlx::query("UPDATE game_prey_decision_root SET secret=decode($1,'hex')")
            .bind("a9f248eab2b6a601f753a75c7741a6c8be1e428c3923b13995e3f3ef64b0ac2a")
            .execute(&h.pool)
            .await?;
        let session = admitted.game_session_id;
        let actor = admitted.runtime_actor.ok_or("Prey actor")?;
        {
            let runtime = owner.runtime.lock().await;
            owner.states.spell_states.lock().await.load_stamina(&runtime, actor, session, 2520);
        }
        let owner_ref = &owner;
        let creature = selected.slots[0].selected.as_str();
        let tick = |now| async move {
            let runtime = owner_ref.runtime.lock().await;
            owner_ref.states.spell_states.lock().await.prey_activity(
                &runtime,
                actor,
                session,
                crate::gameplay_transport::prey::PreyActivity {
                    creature,
                    kind: oteryn_gameplay_progression::prey::PreyActivityKind::DealtDamage,
                    now,
                },
            );
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        tick(0).await?;
        tick(60_000_000).await?;
        sqlx::raw_sql(
            "CREATE FUNCTION fail_prey_checkpoint() RETURNS trigger LANGUAGE plpgsql AS $$
             BEGIN RAISE EXCEPTION 'injected periodic Prey write failure'; END $$;
             CREATE TRIGGER fail_prey_checkpoint BEFORE INSERT ON game_character_prey_receipts
             FOR EACH ROW EXECUTE FUNCTION fail_prey_checkpoint();",
        ).execute(&h.pool).await?;
        assert!(!owner.flush_prey(admitted.game_session_id).await);
        sqlx::query("DROP TRIGGER fail_prey_checkpoint ON game_character_prey_receipts")
            .execute(&h.pool).await?;
        tick(120_000_000).await?;
        let values = exchange(&owner, &mut admitted, &[(5, &reroll)]).await?;
        let rerolled = wire::decode_reply(&values[0].1).map_err(debug)?;
        assert_eq!(rerolled.slots[0].state, 1);
        assert_eq!(rerolled.slots[0].bonus, selected.slots[0].bonus);
        assert_eq!(rerolled.slots[0].grade, selected.slots[0].grade);
        assert_eq!(rerolled.slots[0].hunting_seconds, 0);
        assert_eq!(rerolled.slots[0].creatures.len(), 9);
        assert!(rerolled.slots[0].free_reroll_at > state.slots[0].free_reroll_at);
        let consumed: i64 = sqlx::query_scalar(
            "SELECT consumed_combat_seconds FROM game_character_prey_history WHERE slot=1 AND end_reason='CANCELLED'",
        ).fetch_one(&h.pool).await?;
        assert_eq!(consumed, 120, "reroll settles the retained minute and the next minute");
        // No coins or bank: paid reroll is refused and preserves its free deadline.
        assert_eq!(
            exchange(&owner, &mut admitted, &[(6, &reroll)]).await?[0].0,
            CommandStatus::Rejected
        );
        let index = rerolled.slots[0].creatures.len() - 1;
        let select_again = wire::encode_request(&wire::Request::Select {
            slot: 1,
            index: (index + 1) as u8,
        })
        .map_err(debug)?;
        let values = exchange(&owner, &mut admitted, &[(7, &select_again)]).await?;
        assert_eq!(values[0].0, CommandStatus::Accepted);
        let second_selection = wire::decode_reply(&values[0].1).map_err(debug)?;
        let second_started = selected_at(&h, 1).await?;
        // Real hunting clock: idle does not spend; two activity samples spend one minute.
        {
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            states.load_stamina(&runtime, deps.actor, admitted.game_session_id, 2520);
            // OWNER-DEVIATION PREY-DIFF, 2026-11-01: only this selected race spends time.
            let selected = wire::decode_reply(&values[0].1).map_err(debug)?;
            for now in [0, 60_000_000] {
                states.prey_activity(&runtime, deps.actor, admitted.game_session_id,
                    crate::gameplay_transport::prey::PreyActivity {
                        creature: &selected.slots[0].selected,
                        kind: oteryn_gameplay_progression::prey::PreyActivityKind::DealtDamage,
                        now,
                    });
            }
        }
        assert!(owner.flush_prey(admitted.game_session_id).await);
        let left: i32 =
            sqlx::query_scalar("SELECT hunting_s_left FROM game_character_prey_slots WHERE slot=1")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(left, 7140);
        // Drive the same server hunting tick to expiry; no wall/offline elapsed time is used.
        for minute in 2..=120 {
            let runtime = owner.runtime.lock().await;
            let selected = wire::decode_reply(&values[0].1).map_err(debug)?;
            owner.states.spell_states.lock().await.prey_activity(
                &runtime, deps.actor, admitted.game_session_id,
                crate::gameplay_transport::prey::PreyActivity {
                    creature: &selected.slots[0].selected,
                    kind: oteryn_gameplay_progression::prey::PreyActivityKind::DealtDamage,
                    now: minute * 60_000_000,
                },
            );
        }
        assert!(owner.flush_prey(admitted.game_session_id).await);
        let values = exchange(&owner, &mut admitted, &[(8, &query)]).await?;
        let expired = wire::decode_reply(&values[0].1).map_err(debug)?;
        assert_eq!(expired.slots[0].state, 1);
        assert_eq!(expired.slots[0].bonus, 0);
        assert!(expired.slots[0].selected.is_empty());
        assert_eq!(expired.slots[0].creatures.len(), 9);
        assert_history(&h, &second_selection.slots[0], &catalogue, second_started, "EXPIRED",
            HistoryCounters { consumed: 7200, free_rerolls: 1, ..HistoryCounters::default() }).await?;
        // Seed ordinary carried coins using the existing Item fixture convention. Only setup
        // uses the admin replication role; the command runs with every production trigger on.
        {
            let index = native.item_index().ok_or("items")?;
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            for (seed, key, quantity) in [
                (210, "oteryn:item.tibia.i2854", 1),
                (212, "oteryn:item.tibia.i3043", 2),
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
            sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)").bind(id(41).as_slice()).bind(id(210).as_slice()).bind(id(42).as_slice()).bind(id(214).as_slice()).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,encode($5,'hex')::uuid)").bind(id(41).as_slice()).bind(id(210).as_slice()).bind(id(212).as_slice()).bind(id(42).as_slice()).bind(id(215).as_slice()).execute(&mut *tx).await?;
            tx.commit().await?;
        }
        let values = exchange(&owner, &mut admitted, &[(9, &reroll)]).await?;
        assert_eq!(values[0].0, CommandStatus::Accepted);
        let paid = wire::decode_reply(&values[0].1).map_err(debug)?;
        assert_eq!(
            paid.slots[0].free_reroll_at,
            rerolled.slots[0].free_reroll_at
        );
        let fee: i64 = sqlx::query_scalar(
            "SELECT fee_gold_units FROM game_item_fee_burns WHERE cause_kind=12",
        )
        .fetch_one(&h.pool)
        .await?;
        let level:i64=sqlx::query_scalar("SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(fee, level * 200);
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(212).as_slice()).fetch_one(&h.pool).await?,1);
        // Obtain cards through actual Daily Reward commands; all ledger constraints stay on.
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
        owner.premium_coordinator = Some(&coordinator);
        let shrine = oteryn_protocol_oteryn::world_object::encode_use_intent(
            &oteryn_protocol_oteryn::world_object::WorldObjectTarget {
                placement: b"oteryn:placement/daily-reward-shrine".to_vec(),
                expected_revision: 0,
            },
        )
        .map_err(debug)?;
        for day in 1..=20 {
            if day > 1 { super::daily_reward_fixtures::epoch(&h, day).await?; }
            let (end, bytes) =
                super::daily_reward_fixtures::serve(&owner, &mut admitted, &[(2, &shrine), (oteryn_protocol_oteryn::daily_reward::COMMAND_TYPE_DAILY_REWARD_CLAIM, &[])])
                    .await?;
            let results = super::daily_reward_fixtures::results(&bytes)?;
            assert_eq!(
                results.last().and_then(|r| r.2.get(1)),
                Some(&1),
                "grant day {day}: {end}; {results:?}"
            );
        }
        assert_eq!(
            sqlx::query_scalar::<_, i16>("SELECT balance FROM game_account_prey_wildcards")
                .fetch_one(&h.pool)
                .await?,
            12
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM game_account_prey_wildcard_entries WHERE kind='SPEND'"
            )
            .fetch_one(&h.pool)
            .await?,
            0
        );
        // Hydra's newly qualified 16-entry loot table exceeds PREY-0 R4's seven-entry
        // budget. Keep that refusal separate from the empty-table selection below.
        assert!(native
            .reward_table()
            .row("oteryn:creature.hydra")
            .map_err(debug)?
            .loot_table
            .entries
            .len() > 7);
        // This exact source creature is prey-eligible but declares no corpse. Its explicit
        // physical-reward refusal is an empty PREY table, not a fabricated loot profile.
        const EMPTY_REWARD: &str = "oteryn:creature.moonspawn_juggernaut";
        assert_eq!(
            native.reward_table().row(EMPTY_REWARD).err(),
            Some(crate::content::creature_reward::NoSettlementReason::CorpseItemMissing),
        );
        let any = wire::encode_request(&wire::Request::SelectAny {
            slot: 1,
            creature: EMPTY_REWARD.into(),
        })
        .map_err(debug)?;
        let command = admitted.continuity.next_command_id;
        let values = exchange(&owner, &mut admitted, &[(command, &any)]).await?;
        assert_eq!(values[0].0, CommandStatus::Accepted);
        let chosen = wire::decode_reply(&values[0].1).map_err(debug)?;
        assert_eq!(chosen.slots[0].selected, EMPTY_REWARD);
        assert_eq!(chosen.wildcard_balance, 7);
        // Each expiry checkpoints the selected race's real activity, then debits atomically.
        let mut hunt_now = 121 * 60_000_000;
        let mut measured = chosen.slots[0].clone();
        let mut measured_at = selected_at(&h, 1).await?;
        let mut previous_wildcards = 5;
        let mut previous_gold_rerolls = 1;
        for (option, cost) in [(2, 5), (1, 1)] {
            let bytes = wire::encode_request(&wire::Request::SetOption { slot: 1, option })
                .map_err(debug)?;
            let command = admitted.continuity.next_command_id;
            assert_eq!(
                exchange(&owner, &mut admitted, &[(command, &bytes)]).await?[0].0,
                CommandStatus::Accepted
            );
            consume_120_minutes(&owner, deps.actor, admitted.game_session_id,
                EMPTY_REWARD, &mut hunt_now).await;
            let before: i16 = sqlx::query_scalar("SELECT balance FROM game_account_prey_wildcards")
                .fetch_one(&h.pool)
                .await?;
            assert!(owner.flush_prey(admitted.game_session_id).await);
            assert_eq!(
                sqlx::query_scalar::<_, i16>("SELECT balance FROM game_account_prey_wildcards")
                    .fetch_one(&h.pool)
                    .await?,
                before - cost
            );
            assert_history(&h, &measured, &catalogue, measured_at, "EXPIRED",
                HistoryCounters { consumed: 7200, wildcards: previous_wildcards,
                    gold_rerolls: previous_gold_rerolls, ..HistoryCounters::default() }).await?;
            let command = admitted.continuity.next_command_id;
            let values = exchange(&owner, &mut admitted, &[(command, &query)]).await?;
            let renewed = wire::decode_reply(&values[0].1).map_err(debug)?;
            assert_eq!(renewed.slots[0].state, 2);
            assert_eq!(renewed.slots[0].hunting_seconds, 7200);
            if option == 2 {
                assert_eq!(renewed.slots[0].bonus, chosen.slots[0].bonus);
                assert_eq!(renewed.slots[0].grade, chosen.slots[0].grade);
            }
            measured = renewed.slots[0].clone();
            measured_at = selected_at(&h, 1).await?;
            previous_wildcards = i64::from(cost);
            previous_gold_rerolls = 0;
        }
        let reroll_bonus =
            wire::encode_request(&wire::Request::BonusReroll { slot: 1 }).map_err(debug)?;
        let command = admitted.continuity.next_command_id;
        let values = exchange(&owner, &mut admitted, &[(command, &reroll_bonus)]).await?;
        assert_eq!(values[0].0, CommandStatus::Accepted);
        assert_history(&h, &measured, &catalogue, measured_at, "REPLACED",
            HistoryCounters { wildcards: previous_wildcards, ..HistoryCounters::default() }).await?;
        let bonus_selection = wire::decode_reply(&values[0].1).map_err(debug)?;
        let bonus_started = selected_at(&h, 1).await?;
        assert_eq!(
            sqlx::query_scalar::<_, i16>("SELECT balance FROM game_account_prey_wildcards")
                .fetch_one(&h.pool)
                .await?,
            0
        );
        let command = admitted.continuity.next_command_id;
        assert_eq!(
            exchange(&owner, &mut admitted, &[(command, &reroll_bonus)]).await?[0].0,
            CommandStatus::Rejected
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM game_account_prey_wildcard_entries WHERE kind='SPEND'"
            )
            .fetch_one(&h.pool)
            .await?,
            4
        );
        // The retained AUTO_REROLL now has no cards: expiry clears it and draws a list.
        consume_120_minutes(&owner, deps.actor, admitted.game_session_id,
            EMPTY_REWARD, &mut hunt_now).await;
        assert!(owner.flush_prey(admitted.game_session_id).await);
        let command = admitted.continuity.next_command_id;
        let values = exchange(&owner, &mut admitted, &[(command, &query)]).await?;
        let unfunded = wire::decode_reply(&values[0].1).map_err(debug)?;
        assert_eq!(unfunded.slots[0].state, 1);
        assert_eq!(unfunded.slots[0].option, 0);
        assert_history(&h, &bonus_selection.slots[0], &catalogue, bonus_started, "EXPIRED",
            HistoryCounters { consumed: 7200, wildcards: 1, ..HistoryCounters::default() }).await?;
        // Equip the death replacement bag and keep the old bag and coins inside it.
        // Only direct coins fund a fee.
        let mut bag = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *bag)
            .await?;
        let key = "oteryn:item.tibia.i2853";
        let revision = native
            .item_index()
            .and_then(|index| index.revision(key))
            .ok_or("bag revision")?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            crate::durability::item_fee_burn::test_support::item(72, key, revision, 1),
        ))
        .execute(&mut *bag)
        .await?;
        sqlx::query("UPDATE game_item_container_slots SET item_instance_id=encode($1,'hex')::uuid WHERE character_id=encode($2,'hex')::uuid")
            .bind(id(72).as_slice()).bind(id(41).as_slice()).execute(&mut *bag).await?;
        sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,uuidv7())")
            .bind(id(41).as_slice()).bind(id(72).as_slice()).bind(id(210).as_slice()).bind(id(42).as_slice()).execute(&mut *bag).await?;
        bag.commit().await?;
        let funds = 1_000_000_i64;
        super::guild_bank_fixtures::bank_seed::balance(&h, id(40), id(41), funds, 180).await?;
        let command = admitted.continuity.next_command_id;
        let paid = exchange(&owner, &mut admitted, &[(command, &reroll)]).await?;
        assert_eq!(
            paid[0].0,
            CommandStatus::Accepted,
            "the replacement bag allows bank funding"
        );
        let (balance, fee): (i64, i64) = sqlx::query_as(
            "SELECT balance, (SELECT fee_gold_units FROM game_character_prey_receipts
                WHERE fee_gold_units>0 ORDER BY committed_character_revision DESC LIMIT 1)
             FROM game_account_bank_balances",
        )
        .fetch_one(&h.pool)
        .await?;
        assert!(fee > 0);
        assert_eq!(balance, funds - fee);
        // Replay after later writes returns the original frozen result, without another write.
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_prey_receipts")
            .fetch_one(&h.pool)
            .await?;
        drop(owner);
        let mut restarted = deps.owner(&h, &authority);
        restarted.active_generation = generation.active();
        deps.initialize(&restarted).await;
        let mut replay = initial;
        let values = exchange(
            &restarted,
            &mut replay,
            &[(1, &query), (2, &locked), (3, &select)],
        )
        .await?;
        assert_eq!(values[2], (CommandStatus::Accepted, active_bytes));
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_prey_receipts")
                .fetch_one(&h.pool)
                .await?,
            count
        );
        let mut stale = initial;
        stale
            .item_fence
            .as_mut()
            .ok_or("stale fence")?
            .character_lease_generation += 1;
        assert!(matches!(
            restarted.prey_command(stale, 999, &reroll).await,
            crate::gameplay_transport::guild_intent::GuildReply::Rejected
        ));
        assert!(matches!(
            restarted.prey_command(initial, 3, &reroll).await,
            crate::gameplay_transport::guild_intent::GuildReply::Rejected
        ));
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_prey_receipts")
                .fetch_one(&h.pool)
                .await?,
            count
        );
        let mut legacy_owner = deps.owner(&h, &authority);
        legacy_owner.active_generation = generation.active();
        let mut unsupported = initial;
        unsupported.continuity.selected_capabilities =
            SelectedCapabilities::select(legacy_owner.offered_capabilities(), &[6])
                .ok_or("base")?;
        assert_eq!(
            exchange(&legacy_owner, &mut unsupported, &[(1, &query)]).await?[0].0,
            CommandStatus::Rejected
        );
        drop(legacy_owner);
        restarted.premium_coordinator = Some(&coordinator);
        // A real permanent Account+World fact unlocks slot 3; Premium alone only opens slot 2.
        sqlx::query("INSERT INTO game_account_prey_unlocks(account_id,world_id,unlock_kind,target,source,claiming_character_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'PREY_SLOT_PERMANENT',3,'STORE_CLAIM',encode($3,'hex')::uuid)").bind(id(40).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).execute(&h.pool).await?;
        assert!(restarted.admit_prey(replay).await);
        let command = replay.continuity.next_command_id;
        let bytes = exchange(&restarted, &mut replay, &[(command, &query)]).await?;
        let unlocked = wire::decode_reply(&bytes[0].1).map_err(debug)?;
        assert_eq!(
            unlocked.slots.iter().map(|s| s.state).collect::<Vec<_>>(),
            [1, 1, 1]
        );
        assert!(unlocked.slots.iter().all(|s| s.creatures.len() == 9));
        let keys: std::collections::BTreeSet<_> = unlocked
            .slots
            .iter()
            .flat_map(|s| s.creatures.iter())
            .collect();
        assert_eq!(keys.len(), 27);
        restarted.premium_coordinator = None;
        let command = replay.continuity.next_command_id;
        let bytes = exchange(&restarted, &mut replay, &[(command, &query)]).await?;
        let free = wire::decode_reply(&bytes[0].1).map_err(debug)?;
        assert_eq!(free.slots[1].state, 0);
        assert_eq!(free.slots[2].state, 1);
        drop(restarted);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        Ok(())
    })
}

async fn consume_120_minutes(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    creature: &str,
    now: &mut u64,
) {
    for _ in 0..=120 {
        *now += 60_000_000;
        let runtime = owner.runtime.lock().await;
        owner.states.spell_states.lock().await.prey_activity(&runtime, actor, session,
            crate::gameplay_transport::prey::PreyActivity {
                creature,
                kind: oteryn_gameplay_progression::prey::PreyActivityKind::DealtDamage,
                now: *now,
            });
    }
}

async fn verify_refusals(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    state: &wire::Reply,
    selected: bool,
) -> TestResult {
    use oteryn_protocol_oteryn::refusal_detail::{
        RefusalDetail as Reason, command_refusal_detail_selected, split_command_refusal_detail,
    };
    assert_eq!(
        command_refusal_detail_selected(admitted.continuity.selected_capabilities.as_slice()),
        selected
    );
    let slot = 1;
    let offered = wire::encode_request(&wire::Request::OfferedToday {
        slot,
        after: String::new(),
    })
    .map_err(debug)?;
    let offers = exchange(owner, admitted, &[(2, &offered)]).await?;
    assert_eq!(offers[0].0, CommandStatus::Accepted);
    let offer = wire::decode_reply(&offers[0].1)
        .map_err(debug)?
        .offered_today
        .into_iter()
        .find(|offer| offer.occupied_slot == 0)
        .ok_or("offered creature")?;
    let request = |expected_price_gold| wire::Request::PickAgain {
        slot,
        creature: offer.creature.clone(),
        expected_price_gold,
    };
    let expected = [
        Reason::SlotLocked,
        Reason::WrongSlotState,
        Reason::NotOffered,
        Reason::InsufficientPreyCards,
        Reason::QuoteChanged,
        Reason::InsufficientFunds,
        Reason::InvalidRequest,
    ];
    let mut payloads = [
        wire::Request::ListReroll { slot: 3 },
        wire::Request::BonusReroll { slot },
        wire::Request::Select {
            slot,
            index: u8::try_from(state.slots[0].creatures.len() + 1)?,
        },
        wire::Request::SetOption { slot, option: 2 },
        request(offer.price_gold + 1),
        request(offer.price_gold),
    ]
    .iter()
    .map(wire::encode_request)
    .collect::<Result<Vec<_>, _>>()
    .map_err(debug)?;
    payloads.push(vec![0xff]);
    let mut reasons = Vec::new();
    for (command, payload) in (3..).zip(&payloads) {
        let request = [(command, payload.as_slice())];
        let actual = exchange(owner, admitted, &request).await?;
        assert_eq!(actual[0].0, CommandStatus::Rejected);
        let replay = exchange(owner, admitted, &request).await?;
        assert_eq!(replay[0].0, CommandStatus::DuplicateReplay);
        assert_eq!(replay[0].1, actual[0].1, "retained refusal bytes");
        let (body, reason) = split_command_refusal_detail(&actual[0].1).map_err(debug)?;
        assert!(body.is_empty());
        reasons.push(reason);
    }
    let query = wire::encode_request(&wire::Request::Query).map_err(debug)?;
    let values = exchange(owner, admitted, &[(10, &query)]).await?;
    assert_eq!(
        values[0],
        (
            CommandStatus::Accepted,
            wire::encode_reply(state).map_err(debug)?
        )
    );
    let spends: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_prey_wildcard_entries WHERE kind='SPEND'",
    )
    .fetch_one(&h.pool)
    .await?;
    let fees: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_item_fee_burns WHERE cause_kind=12")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!((spends, fees), (0, 0));
    let invalid_tier = wire::encode_request(&wire::Request::SetTier {
        slot,
        tier: state.slots[0].allowed_tier + 1,
    })
    .map_err(debug)?;
    let results = exchange(owner, admitted, &[(11, &invalid_tier)]).await?;
    assert_eq!(results[0].0, CommandStatus::Accepted);
    assert_eq!(
        wire::decode_reply(&results[0].1).map_err(debug)?.status,
        wire::STATUS_INVALID_TIER
    );
    assert_eq!(
        exchange(owner, admitted, &[(11, &invalid_tier)]).await?[0],
        (CommandStatus::DuplicateReplay, results[0].1.clone())
    );
    sqlx::query("INSERT INTO game_account_prey_unlocks(account_id,world_id,unlock_kind,target,source,claiming_character_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'PREY_SLOT_PERMANENT',3,'STORE_CLAIM',encode($3,'hex')::uuid)")
        .bind(id(40).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).execute(&h.pool).await?;
    assert!(owner.admit_prey(*admitted).await);
    let select = wire::encode_request(&wire::Request::Select { slot, index: 1 }).map_err(debug)?;
    let results = exchange(owner, admitted, &[(12, &select)]).await?;
    assert_eq!(results[0].0, CommandStatus::Accepted);
    let active = wire::decode_reply(&results[0].1).map_err(debug)?;
    let duplicate = wire::encode_request(&wire::Request::SelectAny {
        slot: 3,
        creature: active.slots[0].selected.clone(),
    })
    .map_err(debug)?;
    let duplicate = exchange(owner, admitted, &[(13, &duplicate)]).await?;
    assert_eq!(duplicate[0].0, CommandStatus::Rejected);
    let (body, reason) = split_command_refusal_detail(&duplicate[0].1).map_err(debug)?;
    assert!(body.is_empty());
    reasons.push(reason);
    let expected: Vec<_> = expected
        .into_iter()
        .chain([Reason::AlreadySelected])
        .map(|reason| selected.then_some(reason))
        .collect();
    assert_eq!(reasons, expected, "Prey refusal reasons");
    let hunting_before = active.slots[0].hunting_seconds;
    {
        let runtime = owner.runtime.lock().await;
        let actor = admitted.runtime_actor.ok_or("Prey actor")?;
        let mut states = owner.states.spell_states.lock().await;
        states.load_stamina(&runtime, actor, admitted.game_session_id, 2520);
        for now in [0, 60_000_000] {
            states.prey_activity(&runtime, actor, admitted.game_session_id,
                crate::gameplay_transport::prey::PreyActivity {
                    creature: &active.slots[0].selected,
                    kind: oteryn_gameplay_progression::prey::PreyActivityKind::DealtDamage,
                    now,
                });
        }
    }
    let seconds_left = || sqlx::query_scalar::<_, i32>(
        "SELECT hunting_s_left FROM game_character_prey_slots WHERE slot=1",
    ).fetch_one(&h.pool);
    let command = admitted.continuity.next_command_id;
    // Slot two stays locked. Its refusal must leave slot one's checkpoint pending.
    let locked = wire::encode_request(&wire::Request::ListReroll { slot: 2 }).map_err(debug)?;
    let refused = exchange(owner, admitted, &[(command, &locked)]).await?;
    assert_eq!(refused[0].0, CommandStatus::Rejected);
    assert_eq!(
        split_command_refusal_detail(&refused[0].1).map_err(debug)?,
        (&[][..], selected.then_some(Reason::SlotLocked)),
    );
    assert_eq!(seconds_left().await?, i32::try_from(hunting_before)?);
    let paid_occurrence = crate::gameplay_transport::npc_trade_command::derived(
        b"prey:command:v1", admitted.game_session_id, 8,
    );
    let retained: (i64, i64) = sqlx::query_as(
        "SELECT fee_gold_units,wildcards_spent::bigint FROM game_character_prey_receipts
         WHERE occurrence=encode($1,'hex')::uuid",
    ).bind(paid_occurrence.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(retained, (0, 0), "the refused paid occurrence is durable");
    let viewed = exchange(owner, admitted, &[(command + 1, &query)]).await?;
    assert_eq!(viewed[0].0, CommandStatus::Accepted);
    let viewed = wire::decode_reply(&viewed[0].1).map_err(debug)?;
    assert_eq!(viewed.slots[0].hunting_seconds, hunting_before - 60);
    assert_eq!(seconds_left().await?, i32::try_from(hunting_before - 60)?);
    // Recreate the ingress ledger after slot three became available. Only its
    // durable refusal receipt can settle the original reroll occurrence now.
    owner.states.command_ingress.forget(admitted.game_session_id);
    admitted.continuity.next_command_id = 1;
    let retained = exchange(
        owner,
        admitted,
        &[(1, &query), (2, &offered), (3, &payloads[0])],
    )
    .await?;
    assert_eq!(retained[2].0, CommandStatus::Rejected);
    assert_eq!(
        split_command_refusal_detail(&retained[2].1).map_err(debug)?,
        (&[][..], selected.then_some(Reason::SlotLocked)),
    );
    Ok(())
}
