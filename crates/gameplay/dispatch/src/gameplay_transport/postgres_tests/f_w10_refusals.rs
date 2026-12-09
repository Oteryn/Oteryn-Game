use super::boss_encounter_fixtures::exchange_kind;
use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::RuntimeScopeRefV1;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::guild_intent::GuildReply;
use crate::gameplay_transport::item_fence_of;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::boss_encounter as boss;
use oteryn_protocol_oteryn::hazard::COMMAND_TYPE_HAZARD;

#[test]
fn f_w10_bad_levers_and_hazard_selections_leave_no_durable_writes() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(scenario)
}

async fn scenario(admin: String) -> TestResult {
    reset();
    let h = Harness::create_with_admission_seed(admin, "f_w10_refusals", true, false).await?;
    prepare_current_session(&h).await?;
    let deps = Dependencies::new()?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let owner = deps.owner(&h, &authority);
    deps.initialize(&owner).await;
    owner
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = item_fence_of(
        FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?
            .0,
    );
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[boss::CAPABILITY_BOSS_ENCOUNTER_V1],
    )
    .ok_or("boss capability")?;

    let query = admitted.continuity.next_command_id;
    assert_eq!(
        exchange_kind(&owner, &mut admitted, query, COMMAND_TYPE_HAZARD, &[]).await?,
        (CommandStatus::Accepted, vec![1, 1]),
    );
    let before = writes(&h).await?;
    assert_eq!(before, (0, 0, 0, 0));
    let primal_key = boss::encode_boss_key("oteryn:boss.the_primal_menace").map_err(debug)?;
    let unknown_key = boss::encode_boss_key("oteryn:boss.f_w10_unknown").map_err(debug)?;
    let unavailable = boss::encode_boss_activity_reply(&boss::BossActivityReply::Refused(
        boss::BossActivityRefusal::ContentUnavailable,
    ))
    .map_err(debug)?;
    for (kind, payload, expected) in [
        (boss::COMMAND_TYPE_BOSS_LEVER, &b"\x0a\x01"[..], &[][..]),
        (boss::COMMAND_TYPE_BOSS_LEVER, &unknown_key, &unavailable),
        (boss::COMMAND_TYPE_BOSS_LEVER, &primal_key, &unavailable),
        (COMMAND_TYPE_HAZARD, &[0], &[]),
        (COMMAND_TYPE_HAZARD, &[2], &[]),
    ] {
        let command = admitted.continuity.next_command_id;
        assert_eq!(
            exchange_kind(&owner, &mut admitted, command, kind, payload).await?,
            (CommandStatus::Rejected, expected.to_vec()),
            "command kind {kind}, payload {payload:?}",
        );
        assert_eq!(writes(&h).await?, before);
    }

    // Deliver against the real route with a fence from a different scope.
    // Keep the current admitted connection and actor to isolate scope validation.
    let mut stale = admitted;
    let fence = stale.item_fence.as_mut().ok_or("admitted fence")?;
    fence.runtime_scope =
        RuntimeScopeRefV1::instance(fence.runtime_scope.world_id(), id(88)).map_err(debug)?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        owner
            .boss_activity_wire(stale, command, boss::COMMAND_TYPE_BOSS_LEVER, &primal_key)
            .await,
        Some((CommandStatus::Rejected, Vec::new())),
    );
    assert!(matches!(
        owner
            .hazard_wire(stale, command, COMMAND_TYPE_HAZARD, &[1])
            .await,
        GuildReply::Rejected
    ));
    assert_eq!(writes(&h).await?, before);
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await?;
    println!(
        "POSTGRES_CASE_COMPLETED f_w10_bad_levers_and_hazard_selections_leave_no_durable_writes"
    );
    Ok(())
}

async fn writes(h: &Harness) -> TestResult<(i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_activity_handoff_groups),
                (SELECT count(*) FROM game_character_boss_cooldowns),
                (SELECT count(*) FROM game_character_hazard_receipts
                   WHERE character_id=encode($1,'hex')::uuid),
                (SELECT count(*) FROM game_character_hazard
                   WHERE character_id=encode($1,'hex')::uuid AND selected <> 1)",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?)
}
