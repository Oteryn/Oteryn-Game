use super::boss_activity_fixtures::{exchange, exchange_command, issue_content_and_reset};
use super::fixture::{Harness, debug};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session};
use super::soul_war_fixtures::current;
use super::srx3_activity_source_fixture::{SourceScene, install_scene, prepare_player};
use super::{TestResult, reset};
use crate::content::bosses::activity_template::{
    PinnedActivitySourceRoom as Room, captured_boss_levers,
};
use crate::durability::activity_handoff::{ActivityRefusal, ActivityReturnReason};
use crate::foundation::{MovementLocalPosition, RuntimeScopeRefV1};
use crate::gameplay_transport::connection::{ControlLossResult, FreshAdmissionAuthority};
use crate::gameplay_transport::native_activity::NativeActivityOutcome;
use oteryn_protocol_oteryn::boss_encounter as wire;
use std::time::Duration;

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
            (Room::Bakragore, "oteryn:creature.bakragore"),
        ] {
            disconnect_and_resume(&admin, source, boss).await?;
        }
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w11_final_instances_resume_in_place_and_fence_the_disconnected_generation"
        );
        Ok(())
    })
}

async fn disconnect_and_resume(admin: &str, source: Room, boss: &str) -> TestResult {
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

    let clock = h
        .root
        .scoped_test_quest_clock(i64::try_from(deadline.div_ceil(1000))?)?;
    let view = owner
        .resolve_runtime_view(resumed)
        .await
        .map_err(|_| "resolve final Instance runtime")?
        .ok_or("final Instance owner")?;
    let rejected = view
        .return_native_activity(
            before,
            before.continuity.next_command_id,
            ActivityReturnReason::Timeout,
        )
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
        "{boss}: stale timeout left the current participant in the room"
    );

    let (_, reply, barrier) = exchange_command(
        &owner,
        &mut resumed,
        boss,
        true,
        wire::COMMAND_TYPE_BOSS_TIMEOUT,
    )
    .await?;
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
    assert_eq!(
        writes,
        (1, 0),
        "{boss}: one timeout return and no victory reward"
    );
    drop(view);
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}
