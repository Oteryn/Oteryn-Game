use super::boss_activity_fixtures::{exchange, exchange_command, issue_content_and_reset};
use super::fixture::{Harness, debug};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session};
use super::soul_war_fixtures::{CapturedEndgameDeath, current, settle_captured_endgame_death};
use super::srx3_activity_source_fixture::{SourceScene, install_scene, prepare_player};
use super::{TestResult, reset};
use crate::content::bosses::activity_template::{
    PinnedActivitySourceRoom as Room, captured_boss_levers,
};
use crate::durability::activity_handoff::{ActivityRefusal, ActivityReturnReason};
use crate::foundation::{MovementLocalPosition, RuntimeScopeRefV1};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{
    AdmittedSession, ControlLossResult, FreshAdmissionAuthority,
};
use crate::gameplay_transport::native_activity::NativeActivityOutcome;
use oteryn_protocol_oteryn::boss_encounter as wire;
use std::time::Duration;

const BAKRAGORE: &str = "oteryn:creature.bakragore";
const OUTFIT: &str = "oteryn:appearance-grant/quest/rotten-blood/decaying-defender-base";

#[test]
fn f_w11_final_instances_resume_in_place_and_fence_the_disconnected_generation() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        for (source, boss) in [
            (
                Room::GoshnarsMegalomania,
                "oteryn:creature.goshnar_s_megalomania_purple",
            ),
            (Room::Bakragore, BAKRAGORE),
        ] {
            disconnect_and_resume(&admin, source, boss, false).await?;
        }
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w11_final_instances_resume_in_place_and_fence_the_disconnected_generation"
        );
        Ok(())
    })
}

#[test]
fn f_w11_bakragore_defeat_replays_after_reconnect_without_granting_another_outfit() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        disconnect_and_resume(&admin, Room::Bakragore, BAKRAGORE, true).await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w11_bakragore_defeat_replays_after_reconnect_without_granting_another_outfit"
        );
        Ok(())
    })
}

async fn disconnect_and_resume(
    admin: &str,
    source: Room,
    boss: &str,
    replay_victory: bool,
) -> TestResult {
    reset();
    let [x, y, z] = captured_boss_levers()
        .map_err(debug)?
        .into_iter()
        .find(|candidate| candidate.creature_key.as_deref() == Some(boss))
        .and_then(|candidate| candidate.lever_positions.first().copied())
        .ok_or("final source staging pad")?;
    let scene = SourceScene::new(
        source,
        MovementLocalPosition {
            x,
            y,
            floor: i16::try_from(z)?,
        },
    )?;
    let deps = scene.dependencies()?;
    let h =
        Harness::create_with_admission_seed(admin.to_owned(), "f_w11_final_resume", false, false)
            .await?;
    let evidence = RecoverySource::start(&h).await?;
    prepare_owned_session(&h).await?;
    issue_content_and_reset(&h, &scene.pin).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut owner = deps.owner(&h, &authority);
    owner.evidence = &evidence.evidence;
    install_scene(&mut owner, &scene, source)?;
    let supported = [
        4,
        6,
        7,
        10,
        11,
        12,
        15,
        17,
        18,
        23,
        30,
        92,
        wire::CAPABILITY_BOSS_ENCOUNTER_V1,
        385,
    ];
    let mut admitted = deps.admitted;
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::connection::fresh_capability_selection(&owner, &supported)
            .await
            .ok_or("native final instance capabilities")?;
    prepare_player(&h, &owner, &mut admitted, 1999).await?;
    let origin = current(&owner, admitted.game_session_id).await?;

    // Import the preceding victories. The real lever owns the final admission,
    // and the real recovery and return owners write all subsequent state.
    let mut prior = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *prior)
        .await?;
    let character = origin.character_id.as_bytes().as_slice();
    if source == Room::GoshnarsMegalomania {
        sqlx::query(
            "INSERT INTO game_character_soul_war(character_id,teleport_access,defeated_bosses,first_taint_at)
             VALUES(encode($1,'hex')::uuid,true,31,floor(extract(epoch FROM transaction_timestamp()))::bigint)",
        ).bind(character).execute(&mut *prior).await?;
    } else {
        sqlx::query(
            "INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision)
             SELECT character_id,$2,'oteryn:quest/rotten-blood',4,character_revision
             FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
        ).bind(character)
            .bind(oteryn_gameplay_quests::quest::rotten_blood::ACCESS_TRACK)
            .execute(&mut *prior).await?;
        sqlx::query(
            "INSERT INTO game_character_rotten_blood(character_id,child_flags)
             VALUES(encode($1,'hex')::uuid,15)",
        )
        .bind(character)
        .execute(&mut *prior)
        .await?;
    }
    prior.commit().await?;

    let instance = super::activity_runtime_fixtures::allocate_ready_instance(&h, 218).await?;
    let (_, reply, barrier) = exchange(&owner, &mut admitted, boss, true).await?;
    let wire::BossActivityReply::Accepted {
        deadline_unix_ms: Some(deadline),
        ..
    } = reply
    else {
        return Err(format!("{boss}: missing final room deadline: {reply:?}").into());
    };
    assert!(barrier.is_some());
    assert_eq!(
        admitted.item_fence.ok_or("Instance fence")?.runtime_scope,
        instance
    );
    let RuntimeScopeRefV1::Instance { instance_id, .. } = instance else {
        return Err("expected the allocated final Instance".into());
    };
    let death = if replay_victory {
        assert_eq!(outfit_rows(&h).await?, (0, 0));
        let death = settle_bakragore_victory(&h, &mut owner, &admitted, character).await?;
        assert_eq!(outfit_rows(&h).await?, (1, 1));
        Some(death)
    } else {
        None
    };
    let before = admitted;
    assert_eq!(
        owner.lose_control(before, Duration::ZERO, None).await,
        ControlLossResult::Recorded,
    );
    let token = RecoverySource::token(206)?;
    let mut resumed =
        resume_same_session(&owner, before.game_session_id, &token, 206, &supported).await?;
    assert_eq!(resumed.game_session_id, before.game_session_id);
    assert_eq!(resumed.runtime_actor, before.runtime_actor);
    assert_eq!(
        resumed.continuity.connection_generation,
        before.continuity.connection_generation + 1
    );
    assert_eq!(
        resumed
            .item_fence
            .ok_or("resumed instance fence")?
            .runtime_scope,
        instance
    );

    let view = owner
        .resolve_runtime_view(resumed)
        .await
        .map_err(|_| "resolve final Instance runtime")?
        .ok_or("final Instance owner")?;
    let (reason, command, deadline) = if let Some(death) = death {
        let fence = current(&view, resumed.game_session_id).await?;
        settle_captured_endgame_death(&view, &h.pool, resumed.game_session_id, &death).await?;
        assert_eq!(current(&view, resumed.game_session_id).await?, fence);
        assert_eq!(outfit_rows(&h).await?, (1, 1));
        let due: i64 = sqlx::query_scalar(
            "SELECT exit_deadline FROM game_boss_room_activities
             WHERE instance_id=encode($1,'hex')::uuid AND state=2",
        )
        .bind(instance_id.as_slice())
        .fetch_one(&h.pool)
        .await?;
        (
            ActivityReturnReason::Defeated,
            wire::COMMAND_TYPE_BOSS_DEFEATED,
            u64::try_from(due)?,
        )
    } else {
        (
            ActivityReturnReason::Timeout,
            wire::COMMAND_TYPE_BOSS_TIMEOUT,
            deadline,
        )
    };
    let clock = h
        .root
        .scoped_test_quest_clock(i64::try_from(deadline.div_ceil(1000))?)?;
    let rejected = view
        .return_native_activity(before, before.continuity.next_command_id, reason)
        .await;
    assert_eq!(
        rejected,
        Ok(NativeActivityOutcome::Refused(
            ActivityRefusal::AuthorityRejected
        ))
    );
    let returned: Option<i64> = sqlx::query_scalar(
        "SELECT p.returned_at FROM game_boss_room_participants p
         JOIN game_boss_room_activities a USING(admission)
         WHERE a.instance_id=encode($1,'hex')::uuid AND p.character_id=encode($2,'hex')::uuid",
    )
    .bind(instance_id.as_slice())
    .bind(character)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        returned, None,
        "{boss}: stale return left the current participant in the room"
    );

    let (_, reply, barrier) = exchange_command(&owner, &mut resumed, boss, true, command).await?;
    drop(clock);
    assert!(matches!(
        reply,
        wire::BossActivityReply::Accepted {
            deadline_unix_ms: None,
            ..
        }
    ));
    assert!(barrier.is_some());
    assert_eq!(
        resumed.item_fence.ok_or("returned fence")?.runtime_scope,
        origin.runtime_scope
    );
    let writes: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_activity_runtime_returns),
                (SELECT count(*) FROM game_boss_room_reward_receipts)",
    )
    .fetch_one(&h.pool)
    .await?;
    if replay_victory {
        assert_eq!(writes.0, 1, "one return after victory");
        assert_eq!(outfit_rows(&h).await?, (1, 1));
    } else {
        assert_eq!(
            writes,
            (1, 0),
            "{boss}: one timeout return and no victory reward"
        );
    }
    drop(view);
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

async fn settle_bakragore_victory(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    character: &[u8],
) -> TestResult<CapturedEndgameDeath<Vec<u8>>> {
    use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};

    let player = admitted.runtime_actor.ok_or("Bakragore Instance player")?;
    // Crystal's first Think starts inside the 11-tile wake range. The pinned
    // arrival is 13 tiles from Bakragore, so approach using ordinary movement.
    for _ in 0..2 {
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(Duration::from_secs(1))
            .ok_or("Bakragore approach clock")?;
        let view = owner
            .resolve_runtime_view(*admitted)
            .await
            .map_err(|_| "resolve Bakragore Instance runtime")?
            .ok_or("Bakragore Instance owner")?;
        let (step, _) = view
            .ordinary_paced_step(
                player,
                admitted.game_session_id,
                StepDirection::North,
                None,
                None,
            )
            .await;
        assert_eq!(step.disposition, StepDisposition::Moved);
    }
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("Bakragore first Think clock")?;
    let view = owner
        .resolve_runtime_view(*admitted)
        .await
        .map_err(|_| "resolve Bakragore Instance runtime")?
        .ok_or("Bakragore Instance owner")?;
    view.refresh_quest_session(admitted.game_session_id, false)
        .await;
    assert!(
        view.refresh_source_party_presence(
            admitted.runtime_actor.ok_or("Bakragore Instance player")?,
            admitted.game_session_id,
        )
        .await
    );
    super::srx3_activity_source_fixture::drive_native_cycle(&view).await?;
    {
        let runtime = view.runtime.lock().await;
        let boss = runtime
            .current_live_creature_census()
            .map_err(debug)?
            .into_iter()
            .find(|actor| runtime.matches_live_creature_identity(*actor, BAKRAGORE.as_bytes()))
            .ok_or("admitted Bakragore")?;
        // Current Tibia Bakragore reports 660,000 HP and 15,000,000 XP.
        // https://tibia.fandom.com/wiki/Bakragore
        assert_eq!(
            runtime.companion_snapshot(boss).map_err(debug)?.health,
            660_000
        );
    }
    super::srx3_rotten_death_fixtures::exercise(h, owner, admitted, BAKRAGORE, true, 0, false)
        .await?;
    let (death_key, raw_xp, ms, us, occurrence): (Vec<u8>, i64, i64, String, Vec<u8>) =
        sqlx::query_as(
            "SELECT p.death_key,p.base_xp,p.death_at_ms,p.death_at_us::text,
                    uuid_send(m.reward_occurrence_id)
             FROM game_party_kill_xp_receipts p JOIN game_party_kill_xp_members m USING(death_key)
             WHERE p.creature_key=$1 AND m.character_id=encode($2,'hex')::uuid",
        )
        .bind(BAKRAGORE)
        .bind(character)
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(raw_xp, 15_000_000);
    Ok(CapturedEndgameDeath {
        death_key,
        occurrence: occurrence
            .try_into()
            .map_err(|_| "native reward occurrence width")?,
        creature: BAKRAGORE.into(),
        raw_xp,
        death_at_ms: u64::try_from(ms)?,
        death_at_us: us.parse()?,
        damaged: true,
    })
}

async fn outfit_rows(h: &Harness) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_account_appearance_unlocks WHERE unlock_key=$1),
                (SELECT count(*) FROM game_account_appearance_unlock_receipts WHERE unlock_key=$1)",
    )
    .bind(OUTFIT)
    .fetch_one(&h.pool)
    .await?)
}
