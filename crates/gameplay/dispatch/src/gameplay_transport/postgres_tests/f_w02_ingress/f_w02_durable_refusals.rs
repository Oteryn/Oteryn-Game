use super::super::TestResult;
use super::super::activity_runtime_fixtures::prepare_activity_fixture;
use super::super::fixture::{Harness, debug, id};
use crate::durability::activity_handoff::{
    ActivityEnterOutcome, ActivityHandoffOwner, ActivityRefusal,
};
use crate::foundation::RuntimeScopeRefV1;

const BOSS: &str = "oteryn:boss.w02_room";

#[test]
fn f_w02_room_refusals_preserve_leases_and_cooldowns() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_w02_room", true, false).await?;
        let (_evidence, mut request) = prepare_activity_fixture(&h).await?;
        install_boss_room(&h, &mut request).await?;
        let world = request.destination_scope.world_id();
        let participant = &request.participants[0];
        let character = participant.source.character_id;
        let original_admission = id(91);
        sqlx::query(
            "INSERT INTO game_character_boss_cooldowns
             VALUES(encode($1,'hex')::uuid,$2,$3,encode($4,'hex')::uuid,0)",
        )
        .bind(character.as_bytes().as_slice())
        .bind(BOSS)
        .bind(i64::MAX)
        .bind(original_admission.as_slice())
        .execute(&h.pool)
        .await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let owner = ActivityHandoffOwner::new(h.root.clone());

        let before = room_rows(&h).await?;
        assert_eq!((before.0, before.1), (0, 0));
        assert_eq!(before.4, vec![(i64::MAX, original_admission.to_vec())]);
        let mut outside = request.clone();
        outside.participants[0].source_position.cell.x -= 1;
        let mut stale_template = request.clone();
        stale_template.template_revision = "w02-stale-template".into();
        let mut full = request.clone();
        full.destination_scope = RuntimeScopeRefV1::instance(world, id(87)).map_err(debug)?;
        for (input, reason) in [
            (outside, ActivityRefusal::Position),
            (stale_template, ActivityRefusal::ContentChanged),
            (full, ActivityRefusal::NoCapacity),
            (request.clone(), ActivityRefusal::PartyCount),
            (request, ActivityRefusal::Cooldown),
        ] {
            if reason == ActivityRefusal::Cooldown {
                sqlx::query(
                    "UPDATE game_boss_room_catalogue SET minimum_players=1 WHERE boss_key=$1",
                )
                .bind(BOSS)
                .execute(&h.pool)
                .await?;
            }
            super::super::maintain_ready(&h.root).await?;
            assert_eq!(
                owner.enter_boss_room(&authority, &h.node, input).await?,
                ActivityEnterOutcome::Refused(reason),
            );
            assert_eq!(room_rows(&h).await?, before);
        }
        drop(authority);
        drop(seal);
        h.cleanup().await
    })?;
    eprintln!("POSTGRES_CASE_COMPLETED f_w02_room_refusals_preserve_leases_and_cooldowns");
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
struct RoomRows(i64, i64, i64, i64, Vec<(i64, Vec<u8>)>);

async fn room_rows(h: &Harness) -> TestResult<RoomRows> {
    let (groups, rooms, leases, positions) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_activity_handoff_groups),
                (SELECT count(*) FROM game_boss_room_activities),
                (SELECT count(*) FROM game_durability_session_use_memberships),
                (SELECT count(*) FROM game_character_last_positions)",
    )
    .fetch_one(&h.pool)
    .await?;
    let cooldowns = sqlx::query_as(
        "SELECT available_at, uuid_send(admission) FROM game_character_boss_cooldowns
         WHERE boss_key=$1 ORDER BY character_id",
    )
    .bind(BOSS)
    .fetch_all(&h.pool)
    .await?;
    Ok(RoomRows(groups, rooms, leases, positions, cooldowns))
}

async fn install_boss_room(
    h: &Harness,
    request: &mut crate::durability::activity_handoff::ActivityEnterRequest,
) -> TestResult {
    request.activity_key = BOSS.into();
    let world = request.destination_scope.world_id();
    let pin = request.destination_content;
    let participant = &request.participants[0];
    let cell = |p: crate::durability::character_last_position::LastPositionCell| serde_json::json!({"x": p.x, "y": p.y, "floor": p.floor});
    let pad = participant.source_position.cell;
    let entry = participant.destination_cell;
    let extra_pad = crate::durability::character_last_position::LastPositionCell {
        x: pad.x + 1,
        ..pad
    };
    let extra_entry = crate::durability::character_last_position::LastPositionCell {
        x: entry.x + 1,
        ..entry
    };
    sqlx::query(
            "INSERT INTO game_boss_room_catalogue
            (boss_key,content_revision,boss_creature_key,minimum_players,maximum_players,
             minimum_level,cooldown_seconds,time_limit_seconds,lever_positions,room_template_key,
             reward_key,enabled,template_revision,entry_positions,exit_position,boss_position,after_kill_seconds)
             VALUES($1,$2,'fixture:w02_boss',2,2,1,20,60,$3,'fixture:w02_room',
                    'fixture:w02_reward',true,$4,$5,$6,$7,1)",
        ).bind(BOSS).bind(&request.content_revision)
         .bind(serde_json::json!([cell(pad), cell(extra_pad)]))
         .bind(&request.template_revision)
         .bind(serde_json::json!([cell(entry), cell(extra_entry)]))
         .bind(cell(participant.exit_position.cell)).bind(cell(extra_entry))
         .execute(&h.pool).await?;
    sqlx::query(
        "INSERT INTO game_world_reset_epochs
             (world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,
              frame_digest,calendar,calendar_revision,activated_at,reset_month)
             VALUES(encode($1,'hex')::uuid,0,$2,'w02-fixture',$2,$3,$4,
                    'TIBIA_SERVER_SAVE_BERLIN_06',1,clock_timestamp(),'2026-10')",
    )
    .bind(world.as_bytes().as_slice())
    .bind(pin.server_artifact_digest.as_slice())
    .bind([0x44_u8; 32].as_slice())
    .bind(pin.coordinate_frame_digest.as_slice())
    .execute(&h.pool)
    .await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,0)")
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    Ok(())
}

#[test]
fn f_w02_lost_boss_entry_reply_and_reconnect_keep_one_group_handoff() -> TestResult {
    use super::super::activity_runtime_fixtures::transport;
    use super::super::house_transfer_fixtures::RecoverySource;
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::durability::recovery_evidence_composition::RecoveryEvidenceSubject;
    use crate::foundation::fnd04_verifier::fresh_grant_signing_key_id;
    use crate::gameplay_transport::item_fence_of;
    use std::sync::Arc;

    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_w02_group", true, false).await?;
        let (evidence, mut request) = prepare_activity_fixture(&h).await?;
        install_boss_room(&h, &mut request).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let owner = ActivityHandoffOwner::new(h.root.clone());
        let store = FreshAdmissionStore::from_root(h.root.clone());
        let friend = super::super::house_transfer_fixtures::create_other_house_owner(
            &h,
            &authority,
            &evidence.evidence,
        )
        .await?;
        // This fixture admits an existing session without the normal first-play
        // progression initializer. Seed the second character at its starting level.
        let seeded = sqlx::query(
            "INSERT INTO game_character_progression_state
             (character_id,character_revision,level,total_experience,profile_revision,ruleset_revision,
              content_revision,simulation_revision,evidence_revision,declaration_revision,
              policy_revision,reward_revision)
             SELECT character_id,character_revision,1,0,profile_revision,ruleset_revision,
                    content_revision,'simulation-1','evidence-1','declaration-1','policy-1','reward-1'
             FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
        ).bind(friend.as_slice()).execute(&h.pool).await?;
        assert_eq!(seeded.rows_affected(), 1);
        let friend_session = super::super::activity_deadline_paging_fixtures::admit_created_member(
            &h,
            &evidence.evidence,
            1,
            friend,
        )
        .await?;
        let mut member = request.participants[0].clone();
        member.source = item_fence_of(store.current_session_at(friend_session).await?.0)
            .ok_or("second source fence")?;
        member.source_position.cell.x += 1;
        member.source_position.vitals =
            crate::durability::character_last_position::LastVitals::new(12, 3);
        member.destination_cell.x += 1;
        member.destination_game_session_id = super::super::activity_runtime_fixtures::session(91)?;
        member.destination_transport = Some(transport(91)?);
        request.participants.push(member);
        for participant in &request.participants {
            let account: String = sqlx::query_scalar(
                "SELECT account_id::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
            ).bind(participant.source.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
            evidence
                .evidence
                .refresh_account(&h.root, &h.node, &account)
                .await
                .map_err(debug)?;
        }
        super::super::maintain_ready(&h.root).await?;

        // Lose the first reply at the caller boundary and replay the original
        // intent with the original source generation and immutable request.
        let initial = owner
            .enter_boss_room(&authority, &h.node, request.clone())
            .await?;
        assert!(
            matches!(initial, ActivityEnterOutcome::Entered(_)),
            "initial group entry: {initial:?}"
        );
        let before_retry = room_rows(&h).await?;
        let ActivityEnterOutcome::Replayed(receipt) = owner
            .enter_boss_room(&authority, &h.node, request.clone())
            .await?
        else {
            return Err("lost boss entry reply did not replay".into());
        };
        assert_eq!(receipt.handoff_id, request.handoff_id);
        assert_eq!(receipt.participants.len(), 2);
        assert_eq!(
            (before_retry.0, before_retry.1, before_retry.4.len()),
            (1, 1, 2)
        );
        assert!(
            before_retry
                .4
                .iter()
                .all(|(_, handoff)| handoff == &request.handoff_id)
        );
        assert_eq!(room_rows(&h).await?, before_retry);
        let mut claimed = request.clone();
        claimed.command_id += 1;
        assert_eq!(
            owner.enter_boss_room(&authority, &h.node, claimed).await?,
            ActivityEnterOutcome::Refused(ActivityRefusal::NoCapacity),
        );
        assert_eq!(room_rows(&h).await?, before_retry);

        for participant in &request.participants {
            let saved: (i32, i32) = sqlx::query_as(
                "SELECT saved_health,saved_mana FROM game_activity_runtime_placements
                 WHERE handoff_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid",
            )
            .bind(request.handoff_id.as_slice())
            .bind(participant.source.character_id.as_bytes().as_slice())
            .fetch_one(&h.pool)
            .await?;
            let vitals = participant
                .source_position
                .vitals
                .ok_or("living source player")?;
            assert_eq!(
                saved,
                (
                    i32::try_from(vitals.health())?,
                    i32::try_from(vitals.mana())?
                )
            );
            for from in [
                participant.source.game_session_id,
                participant.destination_game_session_id,
            ] {
                let candidate = owner
                    .transfer_recovery(from)
                    .await?
                    .ok_or("retained boss handoff")?;
                assert_eq!(candidate.handoff_id, request.handoff_id);
                assert_eq!(candidate.source_session, participant.source.game_session_id);
                assert_eq!(
                    candidate.current_session,
                    participant.destination_game_session_id
                );
                assert_eq!(
                    candidate.lease_generation,
                    participant.source.character_lease_generation + 1
                );
                assert_eq!(candidate.destination_cell, participant.destination_cell);
                assert!(!candidate.started);
            }
        }
        let leader = &request.participants[0];
        let from_source = owner
            .transfer_recovery(leader.source.game_session_id)
            .await?
            .ok_or("source recovery")?;
        let from_destination = owner
            .transfer_recovery(leader.destination_game_session_id)
            .await?
            .ok_or("destination recovery")?;
        let reconnect = transport(92)?;
        let capabilities: crate::durability::fresh_admission::CurrentCapabilityCheck =
            Arc::new(|_, _, _| true);
        let token = RecoverySource::token(7)?;
        for candidate in [from_source, from_destination] {
            let key = fresh_grant_signing_key_id(&token).ok_or("credential signing key")?;
            evidence
                .evidence
                .refresh_recovery(&h.root, &h.node, &candidate.current.account_id, &key)
                .await
                .map_err(debug)?;
            let subject =
                RecoveryEvidenceSubject::new(&candidate.current.account_id, &key).map_err(debug)?;
            let claims = h
                .root
                .verify_registered_recovery(&h.node, &subject, &token, &candidate.current)
                .await
                .map_err(debug)?
                .map_err(debug)?;
            let recovered = owner
                .recover_transfer(
                    &authority,
                    &h.node,
                    candidate,
                    claims,
                    reconnect,
                    capabilities.clone(),
                )
                .await?;
            assert_eq!(
                recovered.current_session,
                leader.destination_game_session_id
            );
            assert_eq!(recovered.connection_generation, 2);
        }
        for (index, participant) in request.participants.iter().enumerate() {
            let current = store
                .current_session_at(participant.destination_game_session_id)
                .await?
                .0;
            assert_eq!(
                current.current_character_lease().generation(),
                participant.source.character_lease_generation + 1
            );
            assert_eq!(
                current.current_connection_generation().get(),
                if index == 0 { 2 } else { 1 }
            );
        }
        assert_eq!(room_rows(&h).await?, before_retry);
        let recoveries: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_activity_transfer_recoveries")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(recoveries, 1);
        let stale = crate::durability::item_transfer::CurrentCharacterItemFence {
            game_session_id: leader.destination_game_session_id,
            character_lease_generation: leader.source.character_lease_generation + 1,
            runtime_scope: request.destination_scope,
            scope_ownership_generation: request.destination_generation,
            connection_generation: crate::foundation::ConnectionGeneration::new(1)
                .map_err(debug)?,
            ..leader.source
        };
        assert!(matches!(
            owner.note_transfer_input(&h.node, stale, transport(90)?).await,
            Err(crate::durability::DurabilityError::SessionUseAuthorization(
                crate::foundation::admission_authority_publication::GameSessionUseAuthorizationErrorV1::StaleAuthority,
            ))
        ));
        drop(authority);
        drop(seal);
        h.cleanup().await
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED f_w02_lost_boss_entry_reply_and_reconnect_keep_one_group_handoff"
    );
    Ok(())
}

#[test]
fn f_w02_timeout_and_defeat_share_one_terminal_return_after_reconnect() -> TestResult {
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("w02-terminal", || {
        for defeat_first in [true, false] {
            super::super::nx4_npc_presence_fixtures::with_harness(
                "f_w02_terminal_race",
                true,
                async |h| {
                    terminal_order(h, defeat_first).await?;
                    eprintln!(
                        "POSTGRES_CASE_COMPLETED f_w02_terminal_order defeat_first={defeat_first}"
                    );
                    Ok(())
                },
            )?;
        }
        Ok(())
    })
}

async fn terminal_order(h: &Harness, defeat_first: bool) -> TestResult {
    use super::super::activity_runtime_fixtures::{session, transport};
    use crate::durability::activity_handoff::{
        ActivityReturnOutcome, ActivityReturnReason, ActivityReturnRequest,
        boss_room::BossDefeatOccurrence,
    };
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::gameplay_transport::item_fence_of;

    let (_evidence, mut request) = prepare_activity_fixture(h).await?;
    install_boss_room(h, &mut request).await?;
    sqlx::query("UPDATE game_boss_room_catalogue SET minimum_players=1 WHERE boss_key=$1")
        .bind(BOSS)
        .execute(&h.pool)
        .await?;
    let clock: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    h.root.set_test_quest_clock(clock)?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let owner = ActivityHandoffOwner::new(h.root.clone());
    super::super::maintain_ready(&h.root).await?;
    let ActivityEnterOutcome::Entered(entry) = owner
        .enter_boss_room(&authority, &h.node, request.clone())
        .await?
    else {
        return Err("terminal race failed to open its boss room".into());
    };
    let participant = &request.participants[0];
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let source = item_fence_of(
        store
            .current_session_at(participant.destination_game_session_id)
            .await?
            .0,
    )
    .ok_or("Instance source fence")?;
    let origin = owner
        .read_return_placement(&authority, &h.node, source)
        .await?
        .ok_or("terminal race return position")?;
    let timeout = ActivityReturnRequest {
        return_id: id(96),
        handoff_id: entry.handoff_id,
        command_id: Some(1),
        source,
        destination_game_session_id: session(97)?,
        destination_transport: Some(transport(97)?),
        destination_generation: origin.destination_generation,
        reason: ActivityReturnReason::Timeout,
        current_vitals: participant.source_position.vitals,
        current_rest: participant.source_position.rest,
    };
    let death = id(98);
    // The defeat occurred in time, and both return paths are due at this clock value.
    let minted = clock * 1_000;
    let deadline = (entry.deadline_unix_ms + 999) / 1_000;
    assert_eq!(h.root.advance_test_quest_clock(deadline - clock)?, deadline);
    let defeat_root = h.independent_root()?;
    assert!(defeat_root.maintain_ready_once().await?);
    let defeat_authority = defeat_root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let defeat_owner = ActivityHandoffOwner::new(defeat_root.clone());
    super::super::maintain_ready(&h.root).await?;
    let record_defeat = || {
        defeat_owner.record_boss_defeat(
            &defeat_authority,
            &h.node,
            request.destination_scope,
            request.destination_generation,
            BossDefeatOccurrence {
                boss_key: "fixture:w02_boss",
                death,
                minted_unix_ms: minted,
            },
        )
    };
    let read_terminal = || async {
        sqlx::query_as::<_, (i16, Option<Vec<u8>>, i64)>(
            "SELECT state, uuid_send(defeat_id), (SELECT count(*) FROM game_activity_runtime_returns)
             FROM game_boss_room_activities WHERE admission=encode($1,'hex')::uuid",
        )
        .bind(entry.handoff_id.as_slice())
        .fetch_one(&h.pool)
        .await
    };
    let returned = if defeat_first {
        assert!(record_defeat().await?);
        assert_eq!(read_terminal().await?, (2, Some(death.to_vec()), 0));
        assert_eq!(
            owner
                .return_participant(&authority, &h.node, timeout.clone())
                .await?,
            ActivityReturnOutcome::Refused(ActivityRefusal::NotDue)
        );
        let mut won = timeout;
        won.reason = ActivityReturnReason::Defeated;
        let ActivityReturnOutcome::Returned(returned) =
            owner.return_participant(&authority, &h.node, won).await?
        else {
            return Err("committed defeat did not open the return".into());
        };
        returned
    } else {
        let ActivityReturnOutcome::Returned(returned) = owner
            .return_participant(&authority, &h.node, timeout)
            .await?
        else {
            return Err("timeout did not commit the only return".into());
        };
        assert_eq!(read_terminal().await?, (4, None, 1));
        // The compatibility result also handles unrelated or late events.
        record_defeat().await?;
        returned
    };
    assert_eq!(returned.exit_cell, participant.exit_position.cell);
    assert_eq!(
        returned.destination_lease_generation,
        participant.source.character_lease_generation + 2
    );
    for from in [source.game_session_id, returned.destination_game_session_id] {
        let recovered = owner
            .transfer_recovery(from)
            .await?
            .ok_or("retained return for reconnect")?;
        assert_eq!(
            recovered.current_session,
            returned.destination_game_session_id
        );
        assert_eq!(recovered.return_id, Some(returned.return_id));
    }
    assert_eq!(
        read_terminal().await?,
        (4, defeat_first.then(|| death.to_vec()), 1)
    );
    assert_eq!(room_rows(h).await?.4.len(), 1);
    Ok(())
}
