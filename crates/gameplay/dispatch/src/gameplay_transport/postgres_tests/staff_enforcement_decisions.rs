//! Staff decisions consume the real Enforcement store and admission owner.
use super::appearance_change_postgres_fixtures::observer_visibility_tests as observer;
use super::fixture::{Harness, debug, id, run};
use super::{TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::platform_streams::enforcement::staff::{
    StaffAction, StaffDecision, StaffDecisionError, StaffEffect, StaffEffectKind, decide,
};
use crate::foundation::fresh_admission_durability::FreshAdmissionDurableOutcomeV1;
use crate::gameplay_transport::canonical_uuid;

#[test]
fn staff_decisions_use_enforcement_and_platform_pending_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "staff enforcement test thread failed")??;
    Ok(())
}

async fn commit(
    harness: &Harness,
    input: StaffDecision<'_>,
    dry_run: bool,
) -> TestResult<StaffEffect> {
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_admin_agent")
        .execute(&mut *tx)
        .await?;
    let effect = decide(&mut tx, &input, dry_run).await.map_err(debug)?;
    tx.commit().await?;
    Ok(effect)
}

fn scenario() -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "staff_decisions", true, false).await?;
        let checked: TestResult = async {
            prepare_current_session(&harness).await?;
            harness.seed_pvp_target().await?;
            let character = canonical_uuid(&id(101));
            let (account, world): (String, String) = sqlx::query_as(
                "SELECT account_id::text, world_id::text FROM game_character_roots WHERE character_id=$1::uuid",
            )
            .bind(&character)
            .fetch_one(&harness.pool)
            .await?;
            let worlds = [world];
            let decision = |operation, sanction_id, sanction_revision, character, action| StaffDecision {
                operation_id: operation,
                sanction_id,
                sanction_revision,
                account: &account,
                character,
                worlds: &worlds,
                action,
            };

            let account_ban_id = canonical_uuid(&id(112));
            let account_ban = || decision(
                &account_ban_id, "platform account ban", 1, None,
                StaffAction::Ban { expires_at_ms: None },
            );
            let pending = commit(&harness, account_ban(), true).await?;
            assert_eq!(pending.kind, StaffEffectKind::PlatformPermanentBanPending);
            let preview_rows: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_platform_enforcement_streams WHERE sanction_stream_id=$1::uuid",
            )
            .bind(&pending.stream_id)
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(preview_rows, 0);
            assert_eq!(commit(&harness, account_ban(), false).await?, pending);
            let account_blocked: bool = sqlx::query_scalar(
                "SELECT game_admin_enforcement_banned($1::uuid, NULL)",
            )
            .bind(&account)
            .fetch_one(&harness.pool)
            .await?;
            assert!(!account_blocked);

            let warning_id = canonical_uuid(&id(113));
            let warning = commit(&harness, decision(
                &warning_id, "public warning", 2, Some(&character),
                StaffAction::Warning { message: "A staff member reviewed your report." },
            ), false).await?;
            assert_eq!(warning.kind, StaffEffectKind::WarningPending);

            let notation_id = canonical_uuid(&id(114));
            let notation = commit(&harness, decision(
                &notation_id, "private notation", 3, Some(&character), StaffAction::Notation,
            ), false).await?;
            assert_eq!(notation.kind, StaffEffectKind::NotationStored);

            let ban_id = canonical_uuid(&id(115));
            let expires_at_ms: i64 = sqlx::query_scalar("SELECT game_platform_enforcement_now_ms()+60000")
                .fetch_one(&harness.pool).await?;
            let ban = commit(&harness, decision(
                &ban_id, "character restriction", 4, Some(&character),
                StaffAction::Ban { expires_at_ms: Some(expires_at_ms) },
            ), false).await?;
            assert_eq!(ban.kind, StaffEffectKind::TemporaryBan);
            assert!(ban.sessions.is_empty());

            let store = FreshAdmissionStore::from_root(harness.root.clone());
            let admission = observer::prepare_peer_admission(&harness, 101, 110, 8, None).await?;
            assert_eq!(store.commit(&admission).await?, FreshAdmissionDurableOutcomeV1::RejectedStaleAuthority);

            let stale_id = canonical_uuid(&id(116));
            let mut tx = harness.pool.begin().await?;
            assert!(matches!(
                decide(&mut tx, &decision(&stale_id, "character restriction", 3, Some(&character), StaffAction::Unban), false).await,
                Err(StaffDecisionError::Stale)
            ));
            tx.rollback().await?;

            let unban_id = canonical_uuid(&id(117));
            let lifted = commit(&harness, decision(
                &unban_id, "character restriction", 5, Some(&character), StaffAction::Unban,
            ), false).await?;
            assert_eq!(lifted.kind, StaffEffectKind::Unbanned);
            assert_eq!(lifted.stream_id, ban.stream_id);
            assert!(matches!(store.commit(&admission).await?, FreshAdmissionDurableOutcomeV1::Committed(_)));

            acknowledge_warning(&harness, &warning.stream_id).await?;

            let lock_id = canonical_uuid(&id(118));
            let namelock = commit(&harness, decision(
                &lock_id, "name review", 6, Some(&character),
                StaffAction::Namelock { expires_at_ms: None },
            ), false).await?;
            assert_eq!(namelock.kind, StaffEffectKind::Namelocked);
            assert_eq!(namelock.sessions.len(), 1);
            assert_eq!(namelock.sessions[0].game_session_id, canonical_uuid(&id(110)));
            assert_eq!(namelock.sessions[0].generation, "1");
            let (blocked, revoked): (bool, bool) = sqlx::query_as(
                "SELECT game_admin_enforcement_banned($1::uuid,$2::uuid), game_security_session_revoked($3::uuid)",
            )
            .bind(&account)
            .bind(&character)
            .bind(canonical_uuid(&id(110)))
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!((blocked, revoked), (true, true));
            eprintln!("POSTGRES_ASSERTED staff_decisions_use_enforcement_and_platform_pending_postgres");
            Ok(())
        }
        .await;
        harness.cleanup().await?;
        checked
    })
}

async fn acknowledge_warning(harness: &Harness, stream: &str) -> TestResult {
    use super::Dependencies;
    use crate::foundation::GameSessionId;
    use crate::gameplay_transport::{
        capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
        connection::{FirstEntryOutcome, FreshAdmissionAuthority},
        server_modal::ServerModalOutcome,
    };
    use oteryn_protocol_oteryn::{
        server_modal::{
            Answer, CAPABILITY_SERVER_MODAL_V1, COMMAND_TYPE_SERVER_MODAL_ANSWER,
            COMMAND_TYPE_SERVER_MODAL_QUERY, Reply,
        },
        zones_nologout::CAPABILITY_ZONES_NOLOGOUT_V1,
    };

    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let dependencies = Dependencies::new()?;
    let owner = dependencies.owner(harness, &authority);
    dependencies.initialize(&owner).await;
    let game_session_id = GameSessionId::decode(&id(110)).map_err(debug)?;
    let fence = owner
        .current_quest_fence(game_session_id)
        .await
        .map_err(|_| "warning session fence")?
        .ok_or("warning session fence")?
        .item_fence();

    let actor = {
        let mut runtime = dependencies.runtime.lock().await;
        let reservation = runtime
            .reserve_fresh_session(game_session_id)
            .map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        let lease = crate::foundation::CharacterLease::new(
            crate::foundation::CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
            fence.character_lease_generation,
        )
        .map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, game_session_id, lease)
            .map_err(debug)?;
        actor
    };
    dependencies
        .initialize_player(&owner, actor, game_session_id)
        .await;
    let mut admitted = dependencies.admitted;
    admitted.game_session_id = game_session_id;
    admitted.item_fence = Some(fence);
    admitted.runtime_actor = Some(actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.connection_generation = fence.connection_generation.get();
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[CAPABILITY_ZONES_NOLOGOUT_V1, CAPABILITY_SERVER_MODAL_V1],
    )
    .ok_or("warning modal capability")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_SERVER_MODAL_V1)
    );
    assert!(owner.server_messages_joined(admitted));

    harness.root.await_ready().await?;
    let pending = harness
        .root
        .next_staff_warning(owner.character, owner.holder, fence)
        .await?
        .ok_or("pending staff warning")?;
    assert_eq!(pending.stream_id, stream);
    harness.root.await_ready().await?;
    let Some(ServerModalOutcome::Reply(dialog)) = owner
        .server_modal_page(admitted, 1, COMMAND_TYPE_SERVER_MODAL_QUERY, &[])
        .await
    else {
        return Err("warning dialog was not offered".into());
    };
    let Reply::Dialog(dialog) = Reply::decode(&dialog)? else {
        return Err("warning dialog body".into());
    };
    assert_eq!(dialog.message, "A staff member reviewed your report.");
    let state: String = sqlx::query_scalar(
        "SELECT state FROM game_platform_enforcement_streams WHERE sanction_stream_id=$1::uuid",
    )
    .bind(stream)
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(state, "PENDING");

    let answer = Answer {
        dialog_id: dialog.id,
        button_id: 1,
        choice_id: None,
    };
    let payload = answer.encode()?;
    for command in [2, 3] {
        harness.root.await_ready().await?;
        let Some(ServerModalOutcome::Reply(receipt)) = owner
            .server_modal_page(
                admitted,
                command,
                COMMAND_TYPE_SERVER_MODAL_ANSWER,
                &payload,
            )
            .await
        else {
            return Err("warning answer was not acknowledged".into());
        };
        assert_eq!(Reply::decode(&receipt)?, Reply::Answered(answer));
    }
    let state: String = sqlx::query_scalar(
        "SELECT state FROM game_platform_enforcement_streams WHERE sanction_stream_id=$1::uuid",
    )
    .bind(stream)
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(state, "ACTIVE");
    owner.server_messages_left(admitted);
    Ok(())
}
