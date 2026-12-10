use super::prey_fixtures::exchange;
use super::*;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_protocol_oteryn::{
    CommandStatus, prey as wire,
    refusal_detail::{
        CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail,
        append_command_refusal_detail,
    },
};

use crate::gameplay_transport::guild_intent::GuildReply;
use std::sync::atomic::Ordering;

#[derive(Clone, Copy)]
enum Fault {
    Malformed,
    BeyondList,
    KillDrain,
    Lane,
    TimerCheckpoint,
    PreyStore,
}

#[test]
fn malformed_prey_command_leaves_slots_and_fees_unchanged() -> TestResult {
    refusal_case(
        "malformed_prey_command_leaves_slots_and_fees_unchanged",
        Fault::Malformed,
    )
}

#[test]
fn prey_selection_beyond_the_current_list_leaves_slots_and_fees_unchanged() -> TestResult {
    refusal_case(
        "prey_selection_beyond_the_current_list_leaves_slots_and_fees_unchanged",
        Fault::BeyondList,
    )
}

#[test]
fn prey_refuses_selection_when_the_kill_drain_is_unavailable() -> TestResult {
    refusal_case(
        "prey_refuses_selection_when_the_kill_drain_is_unavailable",
        Fault::KillDrain,
    )
}

#[test]
fn prey_refuses_selection_when_the_spell_lane_cannot_be_acquired() -> TestResult {
    refusal_case(
        "prey_refuses_selection_when_the_spell_lane_cannot_be_acquired",
        Fault::Lane,
    )
}

#[test]
fn prey_refuses_reroll_when_pending_hunting_time_cannot_flush() -> TestResult {
    refusal_case(
        "prey_refuses_reroll_when_pending_hunting_time_cannot_flush",
        Fault::TimerCheckpoint,
    )
}

#[test]
fn prey_reports_unavailable_when_the_postgres_receipt_store_is_unavailable() -> TestResult {
    refusal_case(
        "prey_reports_unavailable_when_the_postgres_receipt_store_is_unavailable",
        Fault::PreyStore,
    )
}

fn refusal_case(name: &'static str, fault: Fault) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(fault).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Prey refusal scenario panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(fault: Fault) -> TestResult {
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "prey_refusal", true, false).await?;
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
        let mut owner = deps.owner(&h, &authority);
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
        let base_offered = if matches!(fault, Fault::TimerCheckpoint) {
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES
        } else {
            crate::gameplay_transport::capabilities::PRODUCTION_OFFERED_CAPABILITIES
        };
        let offered = crate::gameplay_transport::prey::offered(base_offered, true);
        let mut supported = vec![1, 6, wire::CAPABILITY_PREY_V1];
        if matches!(fault, Fault::TimerCheckpoint) {
            supported.extend([
                CAPABILITY_REFUSAL_DETAIL_V1,
                CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
            ]);
        }
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(&offered, &supported).ok_or("Prey capability")?;
        sqlx::query("UPDATE game_prey_decision_root SET secret=$1")
            .bind([0xA9_u8; 32].as_slice())
            .execute(&h.pool)
            .await?;
        assert!(owner.admit_prey(admitted).await);
        let query = wire::encode_request(&wire::Request::Query).map_err(debug)?;
        let before = exchange(&owner, &mut admitted, &[(1, &query)]).await?;
        assert_eq!(before[0].0, CommandStatus::Accepted);
        let reply = wire::decode_reply(&before[0].1).map_err(debug)?;
        assert_eq!(reply.slots[0].state, 1);
        assert!(!reply.slots[0].creatures.is_empty());
        let select =
            wire::encode_request(&wire::Request::Select { slot: 1, index: 1 }).map_err(debug)?;
        if matches!(fault, Fault::TimerCheckpoint) {
            let selected = exchange(&owner, &mut admitted, &[(2, &select)]).await?;
            assert_eq!(selected[0].0, CommandStatus::Accepted);
            let active = wire::decode_reply(&selected[0].1).map_err(debug)?;
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            states.load_stamina(&runtime, deps.actor, admitted.game_session_id, 2520);
            let kind = if active.slots[0].bonus == 2 {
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
                        creature: &active.slots[0].selected,
                        kind,
                        now,
                    },
                );
            }
        }
        let sql = "SELECT to_jsonb(slot) FROM game_character_prey_slots AS slot ORDER BY slot.slot";
        let saved: Vec<sqlx::types::JsonValue> = sqlx::query_scalar(sql).fetch_all(&h.pool).await?;
        match fault {
            Fault::Malformed | Fault::BeyondList => {
                let payload = if matches!(fault, Fault::Malformed) {
                    vec![0x80]
                } else {
                    wire::encode_request(&wire::Request::Select {
                        slot: 1,
                        index: u8::try_from(reply.slots[0].creatures.len() + 1)?,
                    })
                    .map_err(debug)?
                };
                let next = admitted.continuity.next_command_id;
                let refused = exchange(
                    &owner,
                    &mut admitted,
                    &[(next, &payload), (next + 1, &query)],
                )
                .await?;
                assert_eq!(refused[0], (CommandStatus::Rejected, Vec::new()));
                assert_eq!(refused[1], before[0]);
            }
            Fault::Lane => {
                assert!(
                    owner
                        .states
                        .boss_achievement_reconciled
                        .load(Ordering::Acquire)
                );
                let permit = owner.spell_lane.try_acquire().ok_or("hold spell lane")?;
                let outcome = crate::durability::with_holder_deadline(
                    tokio::time::Instant::now(),
                    owner.prey_command(admitted, 3, &select),
                )
                .await;
                drop(permit);
                assert!(matches!(outcome, GuildReply::Rejected), "{outcome:?}");
            }
            Fault::KillDrain => {
                owner
                    .states
                    .boss_achievement_reconciled
                    .store(false, Ordering::Release);
                // Make only the drain's PostgreSQL dependency unavailable in this fixture database.
                sqlx::query(
                    "ALTER TABLE game_boss_death_achievement_pending RENAME TO p03_unavailable",
                )
                .execute(&h.pool)
                .await?;
                let outcome = owner.prey_command(admitted, 3, &select).await;
                sqlx::query(
                    "ALTER TABLE p03_unavailable RENAME TO game_boss_death_achievement_pending",
                )
                .execute(&h.pool)
                .await?;
                assert!(matches!(outcome, GuildReply::Rejected), "{outcome:?}");
            }
            Fault::TimerCheckpoint => {
                // Leave receipt reads available. The accrued minute now names a stale
                // selection, so only the checkpoint's identity check can refuse it.
                let mut creature = String::from("oteryn:creature.stale_prey_fixture");
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .swap_prey_selection_for_test(admitted.game_session_id, 1, &mut creature)
                    .ok_or("live Prey selection")?;
                let payload =
                    wire::encode_request(&wire::Request::ListReroll { slot: 1 }).map_err(debug)?;
                let next = admitted.continuity.next_command_id;
                let refused = exchange(&owner, &mut admitted, &[(next, &payload)]).await?;

                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .swap_prey_selection_for_test(admitted.game_session_id, 1, &mut creature)
                    .ok_or("restore the live Prey selection")?;
                let mut expected = Vec::new();
                append_command_refusal_detail(
                    &mut expected,
                    admitted.continuity.selected_capabilities.as_slice(),
                    RefusalDetail::ReplayConflict,
                );
                assert!(!expected.is_empty(), "negotiated refusal detail");
                assert_eq!(refused, [(CommandStatus::Rejected, expected)]);
            }
            Fault::PreyStore => {
                sqlx::query("ALTER TABLE game_character_prey_receipts RENAME TO p03_unavailable")
                    .execute(&h.pool)
                    .await?;
                let outcome = owner.prey_command(admitted, 3, &select).await;
                sqlx::query("ALTER TABLE p03_unavailable RENAME TO game_character_prey_receipts")
                    .execute(&h.pool)
                    .await?;
                assert!(matches!(outcome, GuildReply::Unavailable), "{outcome:?}");
            }
        }
        let persisted: Vec<sqlx::types::JsonValue> =
            sqlx::query_scalar(sql).fetch_all(&h.pool).await?;
        assert_eq!(persisted, saved);
        let fees: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_item_fee_burns WHERE cause_kind=12")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(fees, 0);
        if matches!(fault, Fault::TimerCheckpoint) {
            assert!(owner.flush_prey(admitted.game_session_id).await);
            let seconds: i32 = sqlx::query_scalar(
                "SELECT hunting_s_left FROM game_character_prey_slots WHERE slot=1",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(
                seconds, 7140,
                "the refused reroll retains the pending minute"
            );
        }
        Ok(())
    })
}
