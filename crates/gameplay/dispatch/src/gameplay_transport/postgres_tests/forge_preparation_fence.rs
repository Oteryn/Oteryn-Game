use super::fixture::{Harness, debug, id};
use super::item_forge_fixtures::{
    pair_wire::inventory,
    recovery::fresh_login,
    support::{exchange, exchange_raw, forge_world, seed_dust, send_command, together},
};
use super::item_forge_fusion_fixtures::{fee, fixture::assets};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{GameSessionState, MovementLocalPosition, WorldId};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::last_position::AdmissionPosition;
use oteryn_protocol_oteryn::{CommandStatus, item_forge as wire};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[test]
fn forge_preparation_fence_active_owner_completes() -> TestResult {
    run(Case::ActiveOwner)
}

#[test]
fn forge_preparation_fence_legacy_reservation_refuses_new_login_without_charge() -> TestResult {
    run(Case::LegacyReservation)
}

#[test]
fn forge_preparation_fence_terminal_owner_allows_newer_session_recovery() -> TestResult {
    run(Case::TerminalOwner)
}

#[derive(Clone, Copy)]
enum Case {
    ActiveOwner,
    LegacyReservation,
    TerminalOwner,
}

fn run(case: Case) -> TestResult {
    run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "forge_preparation_fence", true, false)
            .await?;
        let result = exercise(&h, case).await;
        h.cleanup().await?;
        result
    })
}

async fn exercise(h: &Harness, case: Case) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let generation = controller.active().ok_or("active generation")?;
    let room = pin.qualified_room().clone();
    let frame_digest = pin.frame_binding().digest();
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let (channel_pin, cells) = forge_world(&pin, native)?;
    let deps = Dependencies::with_content(
        channel_pin,
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    let mut a = deps.admitted;
    initialize(h, &deps, &owner, &mut a).await?;
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let a_current = store.current_session(a.game_session_id).await?;
    let a_transport = a_current.current_transport().ok_or("A transport")?;
    let gameplay = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(|()| "A gameplay fence")?
        .ok_or("A active gameplay fence")?;
    assert!(owner.track_restored(
        a.game_session_id,
        deps.actor,
        &AdmissionPosition::FirstLogin,
        gameplay,
    ));

    sqlx::query("INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT DO NOTHING")
        .execute(&h.pool)
        .await?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice()).bind(frame_digest.as_slice())
        .execute(&h.pool).await?;
    super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    seed_dust(h, 1000, 1000).await?;
    let (request, bank_before) = fee::prepare(h).await?;
    let before = assets(h).await?;
    let request = prepare(h, &owner, &mut a, request).await?;
    assert_eq!(preparation(h, request).await?, (1, 1, 0));
    assert_eq!(assets(h).await?, before);

    if matches!(case, Case::LegacyReservation) {
        leave_legacy_reservation(h, request).await?;
        assert_eq!(preparation(h, request).await?, (0, 1, 0));
    }

    let incumbent = if !matches!(case, Case::ActiveOwner) {
        None
    } else {
        // The fixture logs A out to admit B, which also discards A's command
        // stream. Retain its real counters and reply for the rewind below.
        let restore_command_ingress = owner
            .states
            .command_ingress
            .retain_for_test(a.game_session_id)
            .ok_or("A command ingress snapshot")?;
        let mut connection = h.pool.acquire().await?;
        for (query, key) in [
            (
                "CREATE TEMP TABLE forge_incumbent_account_guard AS SELECT * FROM game_durability_admission_account_guards WHERE account_id=encode($1,'hex')::uuid",
                id(40),
            ),
            (
                "CREATE TEMP TABLE forge_incumbent_character_guard AS SELECT * FROM game_durability_admission_character_guards WHERE character_id=encode($1,'hex')::uuid",
                id(41),
            ),
        ] {
            sqlx::query(query)
                .bind(key.as_slice())
                .execute(&mut *connection)
                .await?;
        }
        Some((connection, restore_command_ingress))
    };
    let mut b = a;
    fresh_login(h, &owner, &deps, &mut b).await?;
    let b_current = store.current_session(b.game_session_id).await?;
    assert_eq!(
        b_current.current_character_lease().generation(),
        a_current.current_character_lease().generation() + 1
    );

    let payload = request.encode().ok_or("fusion request")?;
    if matches!(case, Case::LegacyReservation) {
        let (status, reply) = exchange_raw(&owner, &mut b, &payload).await?;
        let state = preparation(h, request).await?;
        let assets_unchanged = assets(h).await? == before;
        let actual = (status, reply.is_empty(), state, assets_unchanged);
        let expected = (CommandStatus::Rejected, true, (0, 1, 0), true);
        if actual != expected {
            return Err(format!("legacy reservation: expected {expected:?}, got {actual:?}").into());
        }
        eprintln!(
            "FORGE POSTGRES_CASE_COMPLETED legacy_reservation status={status:?} preparations={} work_units={} operations={} assets_unchanged={assets_unchanged}",
            state.0, state.1, state.2,
        );
        return Ok(());
    }

    overlap_sessions(h, a, a_transport).await?;
    let blocked = exchange_raw(&owner, &mut b, &payload).await?;
    assert_eq!(
        (
            blocked.0,
            blocked.1.is_empty(),
            preparation(h, request).await?,
            assets(h).await? == before
        ),
        (CommandStatus::Rejected, true, (1, 1, 0), true),
        "B's command must leave A's preparation, work allowance, coins and bank intact",
    );

    let recover_as_successor = matches!(case, Case::TerminalOwner);
    let completing = if recover_as_successor {
        sqlx::query("UPDATE game_durability_reconnect_sessions SET session_state=3,current_transport_ref=NULL WHERE game_session_id=encode($1,'hex')::uuid")
            .bind(a.game_session_id.as_bytes().as_slice()).execute(&h.pool).await?;
        assert_eq!(
            store
                .current_session(a.game_session_id)
                .await?
                .session_state(),
            GameSessionState::Terminal
        );
        &mut b
    } else {
        let (guards, restore_command_ingress) = incumbent.ok_or("A admission snapshot")?;
        restore_incumbent(h, &deps, &owner, &mut a, b, guards).await?;
        restore_command_ingress().ok_or("restore A command ingress")?;
        assert!(owner.states.command_ingress.resumable(&a));
        &mut a
    };
    let (status, reply) = exchange(&owner, completing, request).await?;
    assert_eq!(status, CommandStatus::Accepted);
    fee::assert_charge(h, request, bank_before, &reply).await?;
    eprintln!(
        "FORGE POSTGRES_CASE_COMPLETED overlap_status=Rejected completing_session={} operations=1 fee_burns=1 bank_debits=1",
        if recover_as_successor { "B" } else { "A" }
    );
    Ok(())
}

async fn leave_legacy_reservation(h: &Harness, request: wire::Request) -> TestResult {
    // Migration 3617 added the command evidence. Remove only that fixture row
    // to reproduce the pre-3617 state with its spent work unit and frozen pair.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let removed = sqlx::query(
        "DELETE FROM game_forge_prepared_commands
         WHERE character_id=encode($1,'hex')::uuid AND occurrence_id=encode($2,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .bind(request.occurrence.as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(removed.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}

async fn overlap_sessions(
    h: &Harness,
    a: AdmittedSession,
    a_transport: crate::foundation::AuthenticatedTransportRefV1,
) -> TestResult {
    let store = FreshAdmissionStore::from_root(h.root.clone());
    // Fresh admission correctly enforces one nonterminal session. Re-create the
    // overlap in this isolated database with B still holding the current lease.
    // The Forge route and all of its write checks run normally.
    for query in [
        "DROP INDEX game_durability_one_nonterminal_session_per_character",
        "DROP INDEX game_durability_one_nonterminal_session_per_account",
    ] {
        sqlx::query(query).execute(&h.pool).await?;
    }
    sqlx::query("UPDATE game_durability_reconnect_sessions SET session_state=2,current_transport_ref=$2 WHERE game_session_id=encode($1,'hex')::uuid")
        .bind(a.game_session_id.as_bytes().as_slice())
        .bind(a_transport.to_bytes().as_slice()).execute(&h.pool).await?;
    assert_eq!(
        store
            .current_session(a.game_session_id)
            .await?
            .session_state(),
        GameSessionState::Active
    );
    Ok(())
}

async fn restore_incumbent(
    h: &Harness,
    deps: &Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    b: AdmittedSession,
    mut incumbent: sqlx::pool::PoolConnection<sqlx::Postgres>,
) -> TestResult {
    // Rewind the fixture's admission projections and history to A's lease.
    // Forge rows are untouched, and A's retry runs with the normal checks.
    let mut tx = sqlx::Acquire::begin(&mut incumbent).await?;
    sqlx::query("UPDATE game_durability_reconnect_sessions SET session_state=3,current_transport_ref=NULL WHERE game_session_id=encode($1,'hex')::uuid")
            .bind(b.game_session_id.as_bytes().as_slice()).execute(&mut *tx).await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM game_durability_admission_guard_history newer
        USING game_durability_admission_guard_history saved
        WHERE newer.guard_key=saved.guard_key AND newer.publication_revision>saved.publication_revision
          AND saved.change_json IN (SELECT change_json FROM forge_incumbent_account_guard
                                    UNION ALL SELECT change_json FROM forge_incumbent_character_guard)")
        .execute(&mut *tx).await?;
    sqlx::query("SET LOCAL session_replication_role=origin")
        .execute(&mut *tx)
        .await?;
    for query in [
        "DELETE FROM game_durability_admission_account_guards g USING forge_incumbent_account_guard saved WHERE g.account_id=saved.account_id",
        "DELETE FROM game_durability_admission_character_guards g USING forge_incumbent_character_guard saved WHERE g.character_id=saved.character_id",
        "INSERT INTO game_durability_admission_account_guards SELECT * FROM forge_incumbent_account_guard",
        "INSERT INTO game_durability_admission_character_guards SELECT * FROM forge_incumbent_character_guard",
    ] {
        assert_eq!(
            sqlx::query(query).execute(&mut *tx).await?.rows_affected(),
            1
        );
    }
    tx.commit().await?;
    a.runtime_actor = Some({
        let mut runtime = deps.runtime.lock().await;
        let reservation = runtime
            .reserve_fresh_session(a.game_session_id)
            .map_err(debug)?;
        runtime.commit_fresh_session(reservation).map_err(debug)?
    });
    initialize(h, deps, owner, a).await?;
    Ok(())
}

async fn initialize(
    h: &Harness,
    deps: &Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    let session = admitted.game_session_id;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let actor = admitted.runtime_actor.ok_or("Forge actor")?;
    deps.runtime
        .lock()
        .await
        .bind_attacker_lease(actor, session, current.current_character_lease())
        .map_err(debug)?;
    deps.initialize_player(owner, actor, session).await;
    position(deps, *admitted).await?;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[4, 6, 12, 14, 152])
            .ok_or("forge capabilities")?;
    Ok(())
}

async fn position(deps: &Dependencies, admitted: AdmittedSession) -> TestResult {
    deps.runtime
        .lock()
        .await
        .initialize_pinned_test_position(
            admitted.runtime_actor.ok_or("Forge position actor")?,
            MovementLocalPosition {
                x: 7,
                y: 0,
                floor: 7,
            },
        )
        .map_err(debug)?;
    Ok(())
}

async fn preparation(h: &Harness, request: wire::Request) -> TestResult<(i64, i16, i64)> {
    Ok(sqlx::query_as("SELECT
        (SELECT count(*) FROM game_forge_prepared_commands p WHERE (p.character_id,p.occurrence_id)=(r.character_id,r.occurrence_id)),
        r.work_units_used,
        (SELECT count(*) FROM game_forge_operations o WHERE (o.character_id,o.occurrence_id)=(r.character_id,r.occurrence_id))
        FROM game_forge_reservations r WHERE r.character_id=encode($1,'hex')::uuid AND r.occurrence_id=encode($2,'hex')::uuid")
        .bind(id(41).as_slice()).bind(request.occurrence.as_slice()).fetch_one(&h.pool).await?)
}

async fn prepare(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    mut request: wire::Request,
) -> TestResult<wire::Request> {
    // Make effects fail after committing A's real preparation.
    sqlx::query("ALTER TABLE game_forge_operations ADD CONSTRAINT forge_test_stop_effects CHECK(false) NOT VALID")
        .execute(&h.pool).await?;
    let current = *admitted;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, current, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let driving = async {
        let shown = inventory(&mut client).await?;
        // Three newer coin stacks precede donor and receiver.
        request.first_item = Some(shown.entries.get(4).ok_or("shown receiver")?.handle);
        request.second_item = Some(shown.entries.get(3).ok_or("shown donor")?.handle);
        let payload = request.encode().ok_or("fusion request")?;
        let (status, bytes) = send_command(
            &mut client,
            current.continuity.connection_generation,
            current.continuity.next_command_id,
            wire::COMMAND_TYPE_ITEM_FORGE,
            &payload,
        )
        .await?;
        client.shutdown().await?;
        client.read_to_end(&mut Vec::new()).await?;
        Ok::<_, Box<dyn std::error::Error>>((status, bytes))
    };
    let (end, reply) =
        tokio::time::timeout(Duration::from_secs(45), together(serving, driving)).await?;
    sqlx::query("ALTER TABLE game_forge_operations DROP CONSTRAINT forge_test_stop_effects")
        .execute(&h.pool)
        .await?;
    let (status, bytes) = reply?;
    assert_eq!(
        status,
        CommandStatus::Rejected,
        "preparation reply: {bytes:?}"
    );
    let ConnectionEnd::AdmittedThenDisconnected(next) = end else {
        return Err(super::item_forge_fixtures::support::server_end_summary(&end).into());
    };
    *admitted = next;
    Ok(request)
}
