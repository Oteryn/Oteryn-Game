use super::{
    Dependencies, TestResult,
    charm_progression_fixtures::seed,
    death_ml_loss_composed_fixtures::production_generation_with_pin,
    fixture::{Harness, debug, id, run},
    guild_wire_fixtures::exchange,
    house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session},
};
use crate::domain::bestiary::BestiaryRace;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    PRODUCTION_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority,
};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::charm::{CharmAssignDisposition, CharmUnlockDisposition};
use oteryn_protocol_oteryn::charm_progression::{
    self as wire, CharmProgressionAction, CharmProgressionOutcome, CharmProgressionReply,
    CharmRemoveDisposition,
};
use std::num::NonZeroU32;

async fn exchange_payload(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let ordinal = admitted.continuity.next_command_id;
    exchange(
        owner,
        admitted,
        ordinal,
        wire::COMMAND_TYPE_CHARM_PROGRESSION,
        payload,
    )
    .await
}

async fn reply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    action: CharmProgressionAction,
) -> TestResult<CharmProgressionReply> {
    let payload = wire::encode_charm_progression_request(&action).map_err(debug)?;
    let (status, bytes) = exchange_payload(owner, admitted, &payload).await?;
    assert_eq!(status, CommandStatus::Accepted, "{action:?}");
    wire::decode_charm_progression_reply(&bytes).map_err(debug)
}

#[test]
fn p01_reset_replays_after_lost_commit_ack_and_charges_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "paid reset scenario panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED p01_reset_replays_after_lost_commit_ack_and_charges_once");
    Ok(())
}

async fn reset_custody(harness: &Harness) -> TestResult<(i64, i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT balance FROM game_account_bank_balances),
                (SELECT count(*) FROM game_character_charm_receipts WHERE command_kind = 4),
                (SELECT COALESCE(sum(fee_gold_units), 0)::bigint FROM game_item_fee_burns),
                (SELECT count(*) FROM game_character_charm_unlocks),
                (SELECT count(*) FROM game_character_charm_assignments)",
    )
    .fetch_one(&harness.pool)
    .await?)
}

fn scenario() -> TestResult {
    run(async |admin| {
        let harness = Harness::create_with_admission_seed(admin, "p01_reset", true, false).await?;
        let recovery = RecoverySource::start(&harness).await?;
        prepare_owned_session(&harness).await?;
        let races = crate::gameplay_transport::charm_progression::canonical_races()
            .ok_or("canonical Bestiary")?;
        let completed: Vec<&BestiaryRace> = races
            .iter()
            .filter(|race| race.final_kill_threshold() == 5000)
            .take(3)
            .collect();
        assert_eq!(completed.len(), 3);
        seed(&harness, &completed).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (generation, pin) = production_generation_with_pin(world, "content-1")?;
        let room = pin.qualified_room().clone();
        let (channel_pin, _, _, _) = pin.into_channel_parts();
        let dependencies = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = dependencies.owner(&harness, &authority);
        owner.evidence = &recovery.evidence;
        owner.active_generation = generation.active();
        dependencies.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(dependencies.actor)
            .map_err(debug)?;
        let current = crate::gameplay_transport::character_gameplay_fence::current(
            &owner,
            dependencies.admitted.game_session_id,
            false,
        )
        .await
        .ok_or("current fence")?;
        let mut admitted = dependencies.admitted;
        admitted.item_fence = Some(current.item_fence());
        admitted.first_entry = FirstEntryOutcome::Positioned;
        owner
            .runtime
            .lock()
            .await
            .bind_attacker_lease(
                dependencies.actor,
                admitted.game_session_id,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(current.character_id.as_bytes())
                        .map_err(debug)?,
                    current.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        let offer = crate::gameplay_transport::charm_progression::offered(
            PRODUCTION_OFFERED_CAPABILITIES,
            owner.charm_progression_available(),
        );
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            &offer,
            &[1, wire::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1],
        )
        .ok_or("selection")?;

        use crate::gameplay_transport::connection::{
            ConnectionEnd, ControlLossResult, IDLE_LIVENESS, serve_admitted,
        };
        use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
        use oteryn_protocol_oteryn::{
            ClientCommandValue, MessageType, decode_wire_envelope, encode_client_command,
        };
        use std::time::Duration;

        let clean = reply(&owner, &mut admitted, CharmProgressionAction::Query).await?;
        assert_eq!(clean.charms.charm_points_available, 300);
        let dodge_key = "oteryn:charm.dodge";
        let index = owner
            .imported_charms
            .catalogue()
            .definitions()
            .position(|definition| definition.key.as_str() == dodge_key)
            .ok_or("Dodge catalogue entry")?;
        let dodge = NonZeroU32::new(u32::try_from(index + 1)?).ok_or("Dodge wire ID")?;
        let race = clean.bestiary.first().ok_or("completed race")?.race;
        // Exercise the one-time waiver before the paid reset scenario.
        let unlocked = reply(
            &owner,
            &mut admitted,
            CharmProgressionAction::Unlock {
                charm: dodge,
                expected_stage: 0,
            },
        )
        .await?;
        assert_eq!(
            unlocked.outcome,
            CharmProgressionOutcome::Unlock(CharmUnlockDisposition::Unlocked)
        );
        let free = reply(&owner, &mut admitted, CharmProgressionAction::ResetAll).await?;
        assert_eq!(
            free.outcome,
            CharmProgressionOutcome::ResetAll(CharmRemoveDisposition::Removed)
        );
        assert_eq!(free.fee_gold, 0);
        assert_eq!(free.charms, clean.charms);
        let unlocked = reply(
            &owner,
            &mut admitted,
            CharmProgressionAction::Unlock {
                charm: dodge,
                expected_stage: 0,
            },
        )
        .await?;
        assert_eq!(
            unlocked.outcome,
            CharmProgressionOutcome::Unlock(CharmUnlockDisposition::Unlocked)
        );
        let assigned = reply(
            &owner,
            &mut admitted,
            CharmProgressionAction::Assign { charm: dodge, race },
        )
        .await?;
        assert_eq!(
            assigned.outcome,
            CharmProgressionOutcome::Assign(CharmAssignDisposition::Assigned)
        );
        assert_eq!(assigned.charms.charm_points_available, 60);

        let payload = wire::encode_charm_progression_request(&CharmProgressionAction::ResetAll)
            .map_err(debug)?;
        let ordinal = admitted.continuity.next_command_id;
        let frame = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id: ordinal,
                command_type: wire::COMMAND_TYPE_CHARM_PROGRESSION,
                payload: &payload,
            },
        )
        .map_err(debug)?;
        let (level, gold): (i64, i64) = sqlx::query_as(
            "SELECT (SELECT level FROM game_character_progression_state),
                    (SELECT balance FROM game_account_bank_balances)",
        )
        .fetch_one(&harness.pool)
        .await?;
        // Tibia news #8140: https://www.tibia.com/news/?subtopic=newsarchive&id=8140
        let fee = 100_000 + 11_000 * (level - 100).max(0);

        let mut lock = harness.pool.begin().await?;
        sqlx::query("LOCK TABLE game_character_charm_receipts IN SHARE MODE")
            .execute(&mut *lock)
            .await?;
        let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *lock)
            .await?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let mut serving =
            Box::pin(async { serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await });
        let mut driving = Box::pin(async {
            loop {
                let frame = read_frame(&mut client).await?;
                if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                    == MessageType::SnapshotCommit
                {
                    break;
                }
            }
            write_frame(&mut client, &frame).await?;
            loop {
                let writing: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM pg_stat_activity
                       WHERE datname = current_database() AND $1 = ANY(pg_blocking_pids(pid))
                         AND query LIKE 'INSERT INTO game_character_charm_receipts%')",
                )
                .bind(blocker)
                .fetch_one(&harness.pool)
                .await?;
                if writing {
                    return Ok::<_, Box<dyn std::error::Error>>(());
                }
                tokio::task::yield_now().await;
            }
        });
        tokio::time::timeout(Duration::from_secs(15), async {
            tokio::select! {
                end = &mut serving => Err(format!("server closed before the reset write: {end:?}").into()),
                ready = &mut driving => ready,
            }
        }).await??;
        drop(driving);
        drop(client);
        lock.rollback().await?;
        let (end, stalled) = tokio::time::timeout(
            Duration::from_secs(30),
            crate::durability::with_stalled_commit_response(serving),
        )
        .await?;
        assert!(
            stalled,
            "the real SQL COMMIT succeeded before withholding the response"
        );
        let (ConnectionEnd::AdmittedThenDisconnected(lost)
        | ConnectionEnd::AdmittedThenClosed(lost, _)) = end
        else {
            return Err(
                format!("unexpected end after the lost reset acknowledgement: {end:?}").into(),
            );
        };

        let committed = reset_custody(&harness).await?;
        assert_eq!(committed, (gold - fee + 5, 2, fee, 0, 0));
        super::maintain_ready(owner.root).await?;
        let loss = owner.lose_control(lost, Duration::ZERO, None).await;
        assert_eq!(loss, ControlLossResult::Recorded);
        let token = RecoverySource::token(81)?;
        let mut resumed = resume_same_session(
            &owner,
            lost.game_session_id,
            &token,
            81,
            lost.continuity.selected_capabilities.as_slice(),
        )
        .await?;
        assert_eq!(
            resumed.continuity.connection_generation,
            lost.continuity.connection_generation + 1
        );
        let (status, bytes) = exchange(
            &owner,
            &mut resumed,
            ordinal,
            wire::COMMAND_TYPE_CHARM_PROGRESSION,
            &payload,
        )
        .await
        .map_err(|error| format!("replayed reset exchange: {error}"))?;
        assert_eq!(status, CommandStatus::DuplicateReplay);
        let expected = CharmProgressionReply {
            outcome: CharmProgressionOutcome::ResetAll(CharmRemoveDisposition::Removed),
            fee_gold: u64::try_from(fee)?,
            ..clean
        };
        assert_eq!(
            wire::decode_charm_progression_reply(&bytes).map_err(|error| format!(
                "replayed reset reply of {} bytes: {error:?}",
                bytes.len()
            ))?,
            expected
        );
        assert_eq!(reset_custody(&harness).await?, committed);

        let request = wire::encode_charm_progression_request(&CharmProgressionAction::Unlock {
            charm: dodge,
            expected_stage: 0,
        })
        .map_err(debug)?;
        let (status, unlocked_bytes) = exchange_payload(&owner, &mut resumed, &request)
            .await
            .map_err(|error| format!("unlock after reset exchange: {error}"))?;
        assert_eq!(status, CommandStatus::Accepted);
        let unlocked = wire::decode_charm_progression_reply(&unlocked_bytes).map_err(debug)?;
        assert_eq!(
            unlocked.outcome,
            CharmProgressionOutcome::Unlock(CharmUnlockDisposition::Unlocked)
        );
        assert_eq!(unlocked.charms.charm_points_available, 60);
        assert!(
            unlocked
                .charms
                .charms
                .iter()
                .all(|charm| charm.assigned_race.is_none())
        );

        let request = wire::encode_charm_progression_request(&CharmProgressionAction::Query)
            .map_err(debug)?;
        let (status, query_bytes) = exchange_payload(&owner, &mut resumed, &request)
            .await
            .map_err(|error| format!("query after reset exchange: {error}"))?;
        assert_eq!(status, CommandStatus::Accepted);
        let reloaded = wire::decode_charm_progression_reply(&query_bytes).map_err(debug)?;
        assert_eq!(reloaded.outcome, CharmProgressionOutcome::Query);
        assert_eq!(reloaded.charms, unlocked.charms);
        assert_eq!(reloaded.bestiary, unlocked.bestiary);
        if let Some(dir) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
            let dir = std::path::PathBuf::from(dir);
            std::fs::write(dir.join("p01-paid-reset.bin"), bytes)?;
            std::fs::write(dir.join("p01-next-unlock.bin"), unlocked_bytes)?;
            std::fs::write(dir.join("p01-reconnect-query.bin"), query_bytes)?;
        }
        Ok(())
    })
}
