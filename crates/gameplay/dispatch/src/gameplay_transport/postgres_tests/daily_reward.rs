//! DAILY-1: admitted session -> literal wire -> atomic Inbox/claim -> result/reload.
use super::daily_reward_fixtures::{epoch, results, serve, serve_from};

use super::*;
#[path = "daily_reward/effects.rs"]
mod effects;
#[path = "daily_reward/picker.rs"]
mod picker;
#[path = "daily_reward/promotion.rs"]
mod promotion;
#[path = "daily_reward/returner.rs"]
mod returner;
use super::targuna_tasks;
use oteryn_gameplay_quests::quest::committed_actions::CommittedAction;

use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    PRODUCTION_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority,
};
use oteryn_protocol_oteryn::daily_reward as wire;
use sha2::{Digest, Sha256};

/// A rebuilt owner has a fresh SessionCommands directory, so the session starts again at
/// CommandId 1. Command 4's original claim bytes then reach DAILY itself, whose durable
/// receipt for that CommandId settles them.
async fn replay_claim(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    initial: AdmittedSession,
    claim: &[u8],
) -> TestResult<(Vec<u8>, AdmittedSession)> {
    let mut fresh = initial;
    let (end, output) = serve(
        owner,
        &mut fresh,
        &[
            (wire::COMMAND_TYPE_DAILY_REWARD_QUERY, &[]),
            (wire::COMMAND_TYPE_DAILY_REWARD_QUERY, &[]),
            (wire::COMMAND_TYPE_DAILY_REWARD_QUERY, &[]),
            (wire::COMMAND_TYPE_DAILY_REWARD_CLAIM, claim),
        ],
    )
    .await?;
    let values = results(&output)?;
    assert_eq!(values.len(), 4, "{end}; {values:?}");
    assert_eq!(values[3].0, 4);
    Ok((values[3].2.clone(), fresh))
}

async fn unrelated_custody_event(h: &Harness) -> TestResult {
    // Exercise the actual deferred trigger on an unrelated item. The fixture
    // table adds no item authority, and must work with or without daily bindings.
    sqlx::raw_sql(
        "BEGIN; \
         CREATE TEMP TABLE daily_fixture_custody(item_instance_id uuid) ON COMMIT DROP; \
         CREATE CONSTRAINT TRIGGER daily_fixture_custody \
           AFTER INSERT ON daily_fixture_custody DEFERRABLE INITIALLY DEFERRED \
           FOR EACH ROW EXECUTE FUNCTION game_daily_reward_custody_guard(); \
         INSERT INTO daily_fixture_custody VALUES('00000000-0000-0000-0000-000000000001'); \
         COMMIT;",
    )
    .execute(&h.pool)
    .await?;
    Ok(())
}

#[test]
fn daily_reward_remote_dispatch_spends_one_token_and_replays() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    extended_daily_scenario(4)
}

#[test]
fn daily_claim_route_distinguishes_pending_action_control_loss_and_stale_authority() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    extended_daily_scenario(5)
}

#[test]
fn targuna_daily_reward_task_credits_only_committed_claim() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    extended_daily_scenario(6)
}

async fn refusal_case(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use crate::foundation::CommandStatus;
    use oteryn_protocol_oteryn::refusal_detail::{RefusalDetail, split_command_refusal_detail};
    let shrine = oteryn_protocol_oteryn::world_object::encode_use_intent(
        &oteryn_protocol_oteryn::world_object::WorldObjectTarget {
            placement: b"oteryn:placement/daily-reward-shrine".to_vec(),
            expected_revision: 0,
        },
    ).map_err(debug)?;
    let (_, output) = serve(owner, admitted, &[(2, &shrine)]).await?;
    assert_eq!(results(&output)?[0].1, CommandStatus::Accepted);
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    owner.states.spell_states.lock().await.enchanting_pending.push((actor, session));
    let claims = [(354, &[][..]), (6321, &[][..])];
    let (_, output) = serve(owner, admitted, &claims).await?;
    for (_, status, payload) in results(&output)? {
        assert_eq!((status, payload.as_slice()), (CommandStatus::Rejected, &[8, 7][..]));
    }
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        &crate::gameplay_transport::daily_reward::offered(
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES, true,
        ),
        &[1, 66, 182, 580, 744],
    ).ok_or("daily refusal selection")?;
    let first = admitted.continuity.next_command_id;
    let (_, output) = serve(owner, admitted, &claims).await?;
    let selected = results(&output)?;
    assert_eq!(selected.len(), 2);
    for (_, status, payload) in &selected {
        assert_eq!(*status, CommandStatus::Rejected);
        assert_eq!(split_command_refusal_detail(payload).map_err(debug)?, (&[8, 7][..], Some(RefusalDetail::PendingAction)));
    }
    owner.states.spell_states.lock().await.enchanting_pending.retain(|entry| *entry != (actor, session));
    let (_, output) = serve_from(owner, admitted, first + 1, &claims[1..]).await?;
    let replay = results(&output)?;
    assert_eq!(replay.len(), 1);
    assert_eq!(replay[0].1, CommandStatus::DuplicateReplay);
    assert_eq!(replay[0].2, selected[1].2);
    sqlx::query("INSERT INTO game_character_daily_reward_access (character_id, tokens) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&harness.pool).await?;
    let stale_generation = crate::foundation::ConnectionGeneration::new(
        admitted.continuity.connection_generation + 1,
    ).map_err(debug)?;
    let (_, output) = crate::gameplay_transport::daily_reward::DAILY_CLAIM_WRITE_GENERATION
        .scope(stale_generation, serve(owner, admitted, &claims))
        .await?;
    let stale = results(&output)?;
    assert_eq!(stale.len(), 2);
    for (_, status, payload) in stale {
        assert_eq!(status, CommandStatus::Rejected);
        assert_eq!(split_command_refusal_detail(&payload).map_err(debug)?, (&[8, 7][..], Some(RefusalDetail::AuthorityChanged)));
    }

    owner.runtime.lock().await.record_control_loss(
        actor, session, oteryn_gameplay_entities::ControlLossMark { epoch: 1, grace_deadline: i64::MAX }
    ).map_err(debug)?;
    // A connection starting after control loss disconnects before it can route
    // a claim. Drive the same dispatch and owner with the already-admitted actor.
    use crate::gameplay_transport::{connection::UseCommand, daily_reward};
    let command = UseCommand {
        game_session_id: session,
        command_id: admitted.continuity.next_command_id,
        item_fence: admitted.item_fence,
    };
    let mut control = Vec::new();
    for kind in [wire::COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM, wire::COMMAND_TYPE_DAILY_REWARD_REMOTE_QUERY] {
        let payload = daily_reward::dispatch(
            owner, actor, command, kind, &[], admitted.continuity.selected_capabilities.as_slice(),
        ).await;
        control.push(daily_reward::result(kind, payload));
    }
    owner.runtime.lock().await.restore_control(actor, session, 1).map_err(debug)?;
    assert_eq!(control[0].0, CommandStatus::Rejected);
    assert_eq!(split_command_refusal_detail(&control[0].1).map_err(debug)?, (&[8, 7][..], Some(RefusalDetail::NoPlayerControl)));
    assert_eq!(control[1], (CommandStatus::Rejected, vec![]));
    let tokens: i64 = sqlx::query_scalar("SELECT tokens FROM game_character_daily_reward_access")
        .fetch_one(&harness.pool).await?;
    assert_eq!(tokens, 1);
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_daily_reward_claims")
        .fetch_one(&harness.pool).await?;
    assert_eq!(receipts, 0);
    let (_, output) = serve(owner, admitted, &[(6321, &[])]).await?;
    let committed = results(&output)?;
    assert_eq!(committed[0].1, CommandStatus::Accepted);
    assert_eq!(committed[0].2.get(..4), Some(&[8, 1, 18, 16][..]));
    assert_eq!(committed[0].2.len(), wire::MAX_DAILY_REWARD_RESULT_BYTES);
    eprintln!("DAILY-REFUSAL POSTGRES_CASE_COMPLETED");
    Ok(())
}

async fn remote_case(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    targuna: bool,
) -> TestResult {
    use crate::foundation::CommandStatus;
    if targuna {
        targuna_tasks::start(&harness.pool, owner, admitted).await?;
    }
    let selected = admitted.continuity.selected_capabilities;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        &crate::gameplay_transport::daily_reward::offered(PRODUCTION_OFFERED_CAPABILITIES, true),
        &[1, wire::CAPABILITY_DAILY_REWARD_V2],
    )
    .ok_or("base daily capability")?;
    let (_, output) = serve(owner, admitted, &[(6322, &[])]).await?;
    let legacy = results(&output)?;
    assert_eq!(
        (legacy[0].1, legacy[0].2.as_slice()),
        (CommandStatus::Rejected, &[][..])
    );
    admitted.continuity.selected_capabilities = selected;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    {
        let mut runtime = owner.runtime.lock().await;
        let mut positions = runtime.borrow_movement_position();
        let mut current = positions.read(actor).map_err(debug)?;
        for _ in 0..2 {
            let mut next = current.position();
            next.x += 1;
            current = positions.commit_cardinal(current, next).map_err(debug)?;
        }
        assert!(current.position().x.abs_diff(0) > 1);
    }
    let (_, output) = serve(owner, admitted, &[(6322, &[]), (6321, &[])]).await?;
    let values = results(&output)?;
    assert_eq!(values[0].1, CommandStatus::Accepted);
    assert!(values[0].2.ends_with(&[56, 0, 64, 0]));
    assert_eq!(
        (values[1].1, values[1].2.as_slice()),
        (CommandStatus::Rejected, [8, 4].as_slice())
    );

    sqlx::query("INSERT INTO game_character_daily_reward_access (character_id, tokens) VALUES(encode($1,'hex')::uuid,2)")
        .bind(id(41).as_slice()).execute(&harness.pool).await?;
    sqlx::raw_sql(
        "CREATE FUNCTION remote_claim_fail() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
           RAISE EXCEPTION 'remote claim commit failure';
         END $$;
         CREATE CONSTRAINT TRIGGER remote_claim_fail AFTER INSERT ON game_character_daily_reward_lines
         DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION remote_claim_fail()"
    ).execute(&harness.pool).await?;
    let (_, output) = serve(owner, admitted, &[(6321, &[]), (6322, &[])]).await?;
    let values = results(&output)?;
    assert_eq!(values[0].1, CommandStatus::Rejected);
    assert!(values[1].2.ends_with(&[56, 1, 64, 2]));
    if targuna {
        targuna_tasks::assert_task(&harness.pool, CommittedAction::DailyReward, None).await?;
    }
    sqlx::raw_sql("DROP TRIGGER remote_claim_fail ON game_character_daily_reward_lines; DROP FUNCTION remote_claim_fail()")
        .execute(&harness.pool).await?;
    let (_, output) = serve(owner, admitted, &[(6322, &[])]).await?;
    assert!(results(&output)?[0].2.ends_with(&[56, 1, 64, 2]));
    let command = crate::gameplay_transport::connection::UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: admitted.continuity.next_command_id,
        item_fence: admitted.item_fence,
    };
    let reference = crate::foundation::CommandRef::new(
        command.game_session_id,
        crate::foundation::CommandId::new(command.command_id).map_err(debug)?,
    );
    let capabilities = admitted.continuity.selected_capabilities.to_vec();
    // Scope the fault to the claim route, after the connection's join writes.
    let (reply, lost) = super::holder_wait_fixtures::lose_commit_reply(
        owner.root,
        reference,
        crate::gameplay_transport::daily_reward::dispatch(owner, actor, command, 6321, &[], &capabilities),
    )
    .await?;
    assert!(lost, "the daily claim committed before losing its reply");
    let (status, reply) = crate::gameplay_transport::daily_reward::result(6321, reply);
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(reply.get(1), Some(&1));
    let (_, output) = serve(owner, admitted, &[(6321, &[]), (6322, &[])]).await?;
    let values = results(&output)?;
    assert_eq!(values[0].2, [8, 2]);
    assert!(values[1].2.ends_with(&[56, 0, 64, 1]));
    let binding: Vec<u8> =
        sqlx::query_scalar("SELECT request_binding FROM game_character_daily_reward_claims")
            .fetch_one(&harness.pool)
            .await?;
    let legacy_remote_binding: [u8; 32] =
        Sha256::digest(b"oteryn:daily-reward:v2\0oteryn:daily-rewards.r3\0remote").into();
    assert_eq!(binding, legacy_remote_binding);
    let (_, output) = serve(
        owner,
        admitted,
        &[(wire::COMMAND_TYPE_DAILY_REWARD_CLAIM, &[])],
    )
    .await?;
    assert_eq!(results(&output)?[0].2, [8, 6]);

    let tokens: i64 = sqlx::query_scalar("SELECT tokens FROM game_character_daily_reward_access WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice()).fetch_one(&harness.pool).await?;
    assert_eq!(tokens, 1);
    if targuna {
        targuna_tasks::assert_task(&harness.pool, CommittedAction::DailyReward, Some(command.command_id)).await?;
    }
    Ok(())
}

#[test]
fn daily_reward_details_dispatch_reports_berlin_reset_boundary() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    extended_daily_scenario(3)
}

#[test]
fn shrine_without_requirement_returns_typed_refusal_keeps_session() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    extended_daily_scenario(5)
}

async fn shrine_refusal_while_holder_busy(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use crate::foundation::{CommandStatus, MessageType, decode_wire_envelope};
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use tokio::io::AsyncWriteExt;

    let (mut server, mut client) = tokio::io::duplex(1 << 16);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let driving = async {
        loop {
            let frame = read_frame(&mut client).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        owner.root.await_ready().await?;
        let mut holder = crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready())?;
        let command = |id, kind| {
            oteryn_protocol_oteryn::encode_client_command(
                admitted.continuity.connection_generation,
                &oteryn_protocol_oteryn::ClientCommandValue {
                    command_id: id,
                    command_type: kind,
                    payload: &[],
                },
            )
            .map_err(debug)
        };
        eprintln!("PG_EXECUTED shrine_without_requirement_returns_typed_refusal_keeps_session");
        write_frame(
            &mut client,
            &command(1, wire::COMMAND_TYPE_DAILY_REWARD_CLAIM)?,
        )
        .await?;
        let claim = read_frame(&mut client).await?;
        holder
            .return_to_pool_observed_until(
                std::time::Instant::now() + crate::durability::DB_PASS_DEADLINE,
            )
            .await;
        owner.root.await_ready().await?;
        let claim = decode_wire_envelope(&claim).map_err(debug)?;
        assert_eq!(claim.message_type(), MessageType::CommandResult);
        let claim =
            oteryn_protocol_oteryn::decode_command_result(claim.payload()).map_err(debug)?;
        assert_eq!(
            (claim.command_id, claim.status, claim.payload),
            (1, CommandStatus::Rejected, &[8, 4][..])
        );

        write_frame(
            &mut client,
            &command(2, wire::COMMAND_TYPE_DAILY_REWARD_QUERY)?,
        )
        .await?;
        let query = read_frame(&mut client).await?;
        let query = decode_wire_envelope(&query).map_err(debug)?;
        assert_eq!(query.message_type(), MessageType::CommandResult);
        let query =
            oteryn_protocol_oteryn::decode_command_result(query.payload()).map_err(debug)?;
        assert_eq!(
            (query.command_id, query.status),
            (2, CommandStatus::Accepted)
        );
        client.shutdown().await?;
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let (end, driven) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        tokio::join!(serving, driving)
    })
    .await?;
    driven?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(ended) if ended.continuity.next_command_id == 3)
    );
    Ok(())
}

fn extended_daily_scenario(mode: u8) -> TestResult {
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || scenario_mode(false, mode).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "extended daily reward PostgreSQL scenario panicked")?
        .map_err(Into::into)
}

async fn reset_boundary_case(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    let (_, output) = serve(owner, admitted, &[(738, &[]), (6323, &[])]).await?;
    let values = results(&output)?;
    let legacy = &values[0].2;
    let extended = &values[1].2;
    assert_eq!(values[1].1, crate::foundation::CommandStatus::Accepted);
    assert_eq!(&legacy[..4], b"DRD1");
    assert_eq!(&extended[..4], b"DRD2");
    assert_eq!(&extended[4..legacy.len()], &legacy[4..]);
    // 2026-10-25 10:00 Berlin is 09:00 UTC after the DST transition.
    assert_eq!(
        &extended[legacy.len()..],
        &1_792_918_800_000_i64.to_le_bytes()
    );
    Ok(())
}

#[test]
fn daily_reward_real_dispatch_delivers_replays_reloads_and_orders_thirty_days() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario(false).map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "DAILY e2e panicked")?
        .map_err(Into::into)
}
#[test]
fn daily_reward_premium_effects_real_dispatch_claim_kill_and_expiry() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario(true).map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "DAILYFX premium e2e panicked")?
        .map_err(Into::into)
}
fn scenario(premium: bool) -> TestResult {
    scenario_feature(premium, false)
}

fn scenario_feature(premium: bool, picked: bool) -> TestResult {
    scenario_mode(premium, if picked { 1 } else { 0 })
}
fn scenario_mode(premium: bool, mode: u8) -> TestResult {
    run(async |admin| {
        // Let real progression admission initialize the XP row from the active content;
        // the harness's synthetic level-50 row has unrelated policy revisions.
        let mut harness =
            Harness::create_with_admission_seed(admin, "daily_dispatch", false, false).await?;
        prepare_current_session(&harness).await?;
        if mode == 2 {
            returner::seed_history(&harness).await?;
        }
        let database: String = sqlx::query_scalar("SELECT current_database()")
            .fetch_one(&harness.pool)
            .await?;
        let version: String = sqlx::query_scalar("SHOW server_version_num")
            .fetch_one(&harness.pool)
            .await?;
        eprintln!("DAILY-DISPATCH-PG database={database} server_version_num={version}");
        // Keep the real custody proof, but reject any invocation for an unbound
        // item. This also checks every subsequent native MINT in this scenario.
        sqlx::raw_sql(
            "CREATE TABLE daily_fixture_custody_proofs(item_instance_id uuid NOT NULL); \
             ALTER FUNCTION game_daily_reward_bound_custody(uuid) RENAME TO daily_fixture_bound_custody; \
             CREATE FUNCTION game_daily_reward_bound_custody(p_item uuid) RETURNS void \
             LANGUAGE plpgsql AS $$ BEGIN \
               IF NOT EXISTS(SELECT 1 FROM public.game_item_bindings WHERE item_instance_id=p_item) THEN \
                 RAISE EXCEPTION 'DAILY custody proof visited an unbound item'; \
               END IF; \
               INSERT INTO public.daily_fixture_custody_proofs VALUES(p_item); \
               PERFORM public.daily_fixture_bound_custody(p_item); \
             END $$; \
             REVOKE ALL ON FUNCTION game_daily_reward_bound_custody(uuid) FROM PUBLIC;",
        )
        .execute(&harness.pool)
        .await?;
        unrelated_custody_event(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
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
        let dependencies = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let (consumer, clock, activation, _) =
            crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
        harness
            .root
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
                Some(harness.root.clone()),
            );
        let mut owner = dependencies.owner(&harness, &authority);
        if premium {
            owner.premium_coordinator = Some(&coordinator);
        }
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
        assert!(
            owner.daily_reward_available(),
            "the shipped native profile supports DAILY"
        );
        let offer = crate::gameplay_transport::daily_reward::offered(
            PRODUCTION_OFFERED_CAPABILITIES,
            owner.daily_reward_available(),
        );
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            &offer,
            &[
                1,
                wire::CAPABILITY_DAILY_REWARD_V2,
                wire::CAPABILITY_DAILY_REWARD_ACCESS_V1,
            ],
        )
        .ok_or("selection")?;
        assert!(
            admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_DAILY_REWARD_V2)
        );
        if mode == 4 {
            // A negotiated remote wall must not present an unavailable reset as a wall.
            let (_, output) = serve(&owner, &mut admitted, &[(6322, &[])]).await?;
            let result = results(&output)?;
            assert_eq!(
                result,
                [(1, crate::foundation::CommandStatus::Rejected, Vec::new())]
            );
        }
        if matches!(mode, promotion::MODE | promotion::LEGACY_MODE) {
            let result = promotion::claim_promoted_day_seven(
                &harness, &authority, &owner, &mut admitted, mode == promotion::LEGACY_MODE,
            ).await;
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            return result;
        }
        epoch(&harness, 1).await?;
        if mode == 5 {
            let result = shrine_refusal_while_holder_busy(&owner, admitted).await;
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            return result;
        }

        if mode == 3 {
            epoch(&harness, 24).await?;
            let result = reset_boundary_case(&owner, &mut admitted).await;
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            return result;
        }
        if mode == 6 {
            let (server, client, frame) = {
                let runtime = owner.runtime.lock().await;
                let pin = runtime.content_pin();
                (pin.server_artifact_digest(), pin.client_artifact_digest(), pin.frame_binding_digest())
            };
            sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(server.as_slice())
                .bind(client.as_slice()).bind(frame.as_slice()).execute(&harness.pool).await?;
        }
        if matches!(mode, 4..=6) {
            let result = if matches!(mode, 4 | 6) {
                remote_case(&harness, &owner, &mut admitted, mode == 6).await
            } else {
                refusal_case(&harness, &owner, &mut admitted).await
            };
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            return result;
        }
        // A real Store delivery owns this row; seed its durable effect before the
        // real daily dispatch so the claim must run beside it, never extend it.
        // The expiry pass advances this clock explicitly. A slow 30-day dispatch
        // loop must not consume the Store boost's five minutes of fixture time.
        sqlx::raw_sql("CREATE OR REPLACE FUNCTION game_daily_effect_now() RETURNS timestamptz LANGUAGE sql VOLATILE AS $$ SELECT TIMESTAMPTZ '2026-10-22 08:00:00+00' $$")
            .execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_character_store_xp_boosts(operation_id,character_id,world_id,starts_at,expires_at,percent) VALUES(game_character_uuid_v7(),encode($1,'hex')::uuid,encode($2,'hex')::uuid,game_daily_effect_now(),game_daily_effect_now()+interval '5 minutes',50)")
            .bind(id(41).as_slice()).bind(id(42).as_slice()).execute(&harness.pool).await?;
        let potion = Vec::<u8>::new();
        let shrine = oteryn_protocol_oteryn::world_object::encode_use_intent(
            &oteryn_protocol_oteryn::world_object::WorldObjectTarget {
                placement: b"oteryn:placement/daily-reward-shrine".to_vec(),
                expected_revision: 0,
            },
        )
        .map_err(debug)?;
        if mode == 2 {
            returner::case(&harness, &owner, &mut admitted).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            return Ok(());
        }
        if mode == 1 {
            picker::case(&harness, &owner, &mut admitted, &shrine).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            return Ok(());
        }
        let initial = admitted;
        assert_eq!(initial.continuity.next_command_id, 1);
        let (end, output) = serve(
            &owner,
            &mut admitted,
            &[
                (wire::COMMAND_TYPE_DAILY_REWARD_QUERY, &[]),
                (wire::COMMAND_TYPE_DAILY_REWARD_CLAIM, &potion),
                (2, &shrine),
                (wire::COMMAND_TYPE_DAILY_REWARD_CLAIM, &potion),
                (wire::COMMAND_TYPE_DAILY_REWARD_QUERY, &[]),
                (wire::COMMAND_TYPE_DAILY_REWARD_CLAIM, &potion),
            ],
        )
        .await?;
        let values = results(&output)?;
        assert_eq!(values.len(), 6, "{end}; {values:?}");
        assert_eq!(values[1].2, [8, 4], "no shrine opened; {values:?}");
        assert_eq!(values[3].2.first(), Some(&8), "{values:?}");
        assert_eq!(values[3].2.get(1), Some(&1), "{values:?}");
        assert_eq!(values[3].2.len(), 20);
        let first_id = values[3].2[4..20].to_vec();
        assert_eq!(values[5].2, [8, 2]);
        let receipt: (i64,i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM game_character_daily_reward_claims),(SELECT count(*) FROM game_character_daily_reward_lines),(SELECT count(*) FROM game_item_bindings),(SELECT count(*) FROM game_item_character_inbox_locations)").fetch_one(&harness.pool).await?;
        assert_eq!(receipt, (1, 1, 0, 0));
        let binding: Vec<u8> =
            sqlx::query_scalar("SELECT request_binding FROM game_character_daily_reward_claims")
                .fetch_one(&harness.pool)
                .await?;
        let legacy_shrine_binding: [u8; 32] =
            Sha256::digest(b"oteryn:daily-reward:v2\0oteryn:daily-rewards.r3").into();
        assert_eq!(binding, legacy_shrine_binding);
        // Adding a line later still has to match the frozen zero-token specification.
        let mut tx = harness.pool.begin().await?;
        let line = sqlx::query(
            "INSERT INTO game_character_daily_reward_lines
                (claim_id,line,kind,quantity,status,delivering_transaction_id)
             VALUES(encode($1,'hex')::uuid,1,'BOUNTY_REROLL',1,'DELIVERED',encode($1,'hex')::uuid)",
        )
        .bind(first_id.as_slice())
        .execute(&mut *tx)
        .await?;
        assert_eq!(line.rows_affected(), 1);
        let error = tx
            .commit()
            .await
            .err()
            .ok_or("a zero-token receipt must reject a later bounty token line")?;
        let error = error
            .as_database_error()
            .ok_or("expected line guard error")?;
        assert_eq!(error.code().as_deref(), Some("23514"));
        assert_eq!(
            error.message(),
            "daily bounty token line differs from frozen claim"
        );
        // Recreate the pre-0913 pending scroll shape inside a rollback-only transaction and
        // exercise the migration backfill before restoring its CHECKs.
        let mut legacy = harness.pool.begin().await?;
        sqlx::raw_sql("ALTER TABLE game_character_daily_reward_lines DROP CONSTRAINT daily_reward_item_definition; ALTER TABLE game_character_daily_reward_lines DROP CONSTRAINT daily_reward_item_instance; ALTER TABLE game_character_daily_reward_lines DISABLE TRIGGER daily_reward_lines_immutable")
            .execute(&mut *legacy).await?;
        sqlx::query("INSERT INTO game_character_daily_reward_lines(claim_id,line,kind,quantity,status) VALUES(encode($1,'hex')::uuid,19,'TEMPLE_SCROLL',1,'PENDING')")
            .bind(first_id.as_slice()).execute(&mut *legacy).await?;
        sqlx::query("UPDATE game_character_daily_reward_lines SET definition='oteryn:item.tibia.i25718' WHERE kind='TEMPLE_SCROLL' AND status='PENDING' AND definition IS NULL")
            .execute(&mut *legacy).await?;
        let backfilled: bool = sqlx::query_scalar("SELECT definition='oteryn:item.tibia.i25718' FROM game_character_daily_reward_lines WHERE claim_id=encode($1,'hex')::uuid AND line=19")
            .bind(first_id.as_slice()).fetch_one(&mut *legacy).await?;
        assert!(backfilled);
        legacy.rollback().await?;
        let proof_seen: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM daily_fixture_custody_proofs JOIN game_item_bindings USING(item_instance_id))",
        )
        .fetch_one(&harness.pool)
        .await?;
        assert!(
            !proof_seen,
            "currency grants must not fabricate item custody"
        );
        unrelated_custody_event(&harness).await?;
        let quantity:i64=sqlx::query_scalar("SELECT amount::bigint FROM game_character_cosmetic_token_entries WHERE claim_id=encode($1,'hex')::uuid").bind(&first_id).fetch_one(&harness.pool).await?;
        assert_eq!(quantity, if premium { 4 } else { 2 });
        // Same-session new connection bytes settle a lost acknowledgement: the retained
        // result replays and the reserved CommandId never becomes a second claim.
        let last = admitted.continuity.next_command_id - 1;
        let (end, output) = serve_from(
            &owner,
            &mut admitted,
            last,
            &[(wire::COMMAND_TYPE_DAILY_REWARD_CLAIM, &potion)],
        )
        .await?;
        assert_eq!(
            results(&output)?,
            [(
                last,
                crate::foundation::CommandStatus::DuplicateReplay,
                values[5].2.clone()
            )],
            "{end}"
        );
        // A lost acknowledgement of the claim itself, after the session directory is gone.
        let mut rebuilt = dependencies.owner(&harness, &authority);
        rebuilt.active_generation = generation.active();
        dependencies.initialize(&rebuilt).await;
        assert_eq!(replay_claim(&rebuilt, initial, &potion).await?.0, [8, 2]);
        drop(rebuilt);
        // No selected capability: no DAILY payload and no additional durable row.
        let selected = admitted.continuity.selected_capabilities;
        let mut legacy = admitted;
        legacy.continuity.selected_capabilities = SelectedCapabilities::NONE;
        let (_, output) = serve(
            &owner,
            &mut legacy,
            &[(wire::COMMAND_TYPE_DAILY_REWARD_CLAIM, &potion)],
        )
        .await?;
        assert!(
            results(&output)?
                .iter()
                .all(|r| r.1 == crate::foundation::CommandStatus::Rejected && r.2.is_empty())
        );
        admitted = legacy;
        admitted.continuity.selected_capabilities = selected;
        let count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_character_daily_reward_claims")
                .fetch_one(&harness.pool)
                .await?;
        assert_eq!(count, 1);
        for day in 2..=30 {
            epoch(&harness, day).await?;
            let picks = Vec::<u8>::new();
            if matches!(day, 3 | 7) {
                // Fail after all effect writes. The enclosing claim transaction must roll back.
                let mint_before: (i64,i64,i64,i64,i64,i64) = sqlx::query_as("SELECT (SELECT count(*) FROM game_item_instances),(SELECT count(*) FROM game_item_bindings),(SELECT count(*) FROM game_reward_claim_inbox_mint_reservations),(SELECT count(*) FROM game_reward_claim_inbox_mint_receipts),(SELECT count(*) FROM game_item_audit_outbox),(SELECT coalesce(sum(next_ordinal),0)::bigint FROM game_character_inbox_counters)")
                    .fetch_one(&harness.pool).await?;
                sqlx::raw_sql("CREATE FUNCTION dailyfx_fail() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'DAILYFX injected failure'; END $$; CREATE CONSTRAINT TRIGGER dailyfx_fail AFTER INSERT ON game_character_daily_reward_lines DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION dailyfx_fail()")
                    .execute(&harness.pool).await?;
                let (_, output) = serve(
                    &owner,
                    &mut admitted,
                    &[
                        (2, &shrine),
                        (wire::COMMAND_TYPE_DAILY_REWARD_CLAIM, &picks),
                    ],
                )
                .await?;
                assert_ne!(results(&output)?.last().and_then(|r| r.2.get(1)), Some(&1));
                let claims: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_daily_reward_claims WHERE reset_epoch=$1::text::numeric")
                    .bind(day.to_string()).fetch_one(&harness.pool).await?;
                assert_eq!(claims, 0);
                let entries: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM game_account_prey_wildcard_entries")
                        .fetch_one(&harness.pool)
                        .await?;
                assert_eq!(entries, if day == 3 { 1 } else { 2 });
                let mint_after: (i64,i64,i64,i64,i64,i64) = sqlx::query_as("SELECT (SELECT count(*) FROM game_item_instances),(SELECT count(*) FROM game_item_bindings),(SELECT count(*) FROM game_reward_claim_inbox_mint_reservations),(SELECT count(*) FROM game_reward_claim_inbox_mint_receipts),(SELECT count(*) FROM game_item_audit_outbox),(SELECT coalesce(sum(next_ordinal),0)::bigint FROM game_character_inbox_counters)")
                    .fetch_one(&harness.pool).await?;
                assert_eq!(
                    mint_after, mint_before,
                    "failed claim must roll back the entire native mint"
                );
                sqlx::raw_sql("DROP TRIGGER dailyfx_fail ON game_character_daily_reward_lines; DROP FUNCTION dailyfx_fail()")
                    .execute(&harness.pool).await?;
            }
            let (end, output) = serve(
                &owner,
                &mut admitted,
                &[
                    (2, &shrine),
                    (wire::COMMAND_TYPE_DAILY_REWARD_CLAIM, &picks),
                ],
            )
            .await?;
            let values = results(&output)?;
            assert_eq!(
                values.last().and_then(|r| r.2.get(1)),
                Some(&1),
                "day {day}: {end}; {values:?}"
            );
            if matches!(day, 3 | 7) {
                let (_, output) = serve(
                    &owner,
                    &mut admitted,
                    &[(wire::COMMAND_TYPE_DAILY_REWARD_CLAIM, &picks)],
                )
                .await?;
                assert_eq!(
                    results(&output)?.last().map(|r| r.2.as_slice()),
                    Some([8, 2].as_slice())
                );
            }
        }
        let lines:Vec<(i16,String,i32,String,Option<i32>)>=sqlx::query_as("SELECT c.lane_day,l.kind,l.quantity,l.status,l.charges FROM game_character_daily_reward_lines l JOIN game_character_daily_reward_claims c ON c.transaction_id=l.claim_id ORDER BY c.reset_epoch,l.line").fetch_all(&harness.pool).await?;
        let mut expected = Vec::new();
        // WU26-07: thirty consecutive claims walk the seven-day cycle four times and two days.
        for claim in 1..=30 {
            let day = oteryn_gameplay_progression::daily_reward::cycle_day(claim);
            let reward = oteryn_gameplay_progression::daily_reward::reward_for_day(day, premium)
                .ok_or("day")?;
            for (kind, amount) in [
                ("BOUNTY_REROLL", reward.bounty_reroll_tokens),
                ("COSMETIC_TOKEN", reward.cosmetic_tokens),
                ("TEMPLE_SCROLL", reward.temple_teleport_scrolls),
                ("PREY_WILDCARD", reward.prey_wildcards),
                ("XP_BOOST", reward.xp_boost_minutes),
            ] {
                if amount > 0 {
                    expected.push((
                        i16::from(day),
                        kind.to_string(),
                        i32::from(amount),
                        "DELIVERED".to_string(),
                        None,
                    ));
                }
            }
        }
        assert_eq!(lines, expected);
        let scrolls: Vec<(String, i64)> = sqlx::query_as("SELECT i.definition_production_key,i.quantity FROM game_item_instances i JOIN game_item_character_inbox_locations l USING(item_instance_id,world_id) WHERE i.definition_production_key='oteryn:item.tibia.i25718'")
            .fetch_all(&harness.pool).await?;
        assert!(
            !scrolls.is_empty(),
            "daily temple scroll reaches the production Inbox owner"
        );
        assert!(
            scrolls
                .iter()
                .all(|row| row == &("oteryn:item.tibia.i25718".to_string(), 1))
        );
        let scroll_count = i64::try_from(
            expected
                .iter()
                .filter(|line| line.1 == "TEMPLE_SCROLL")
                .count(),
        )?;
        assert_eq!(i64::try_from(scrolls.len())?, scroll_count);
        let proven_mints: i64 = sqlx::query_scalar("SELECT count(*) FROM game_reward_claim_inbox_mint_receipts r JOIN game_character_daily_reward_claims c USING(transaction_id) JOIN game_item_audit_outbox a USING(transaction_id,event_id) WHERE a.envelope_sha256=r.envelope_sha256")
            .fetch_one(&harness.pool).await?;
        assert_eq!(
            usize::try_from(proven_mints)?,
            scrolls.len(),
            "every scroll has a native mint receipt and audit"
        );
        let balance: (i16,i64) = sqlx::query_as("SELECT balance,(SELECT count(*) FROM game_account_prey_wildcard_entries) FROM game_account_prey_wildcards").fetch_one(&harness.pool).await?;
        assert_eq!(balance, (if premium { 18 } else { 9 }, 9));
        let tokens: (i64,i64,i64) = sqlx::query_as("SELECT (SELECT balance FROM game_character_cosmetic_tokens),coalesce((SELECT balance FROM game_character_bounty_reroll_tokens),0),(SELECT count(*) FROM game_character_bounty_reroll_token_entries)").fetch_one(&harness.pool).await?;
        let total = (1..=30)
            .map(oteryn_gameplay_progression::daily_reward::cycle_day)
            .filter_map(|d| oteryn_gameplay_progression::daily_reward::reward_for_day(d, premium))
            .map(|r| i64::from(r.cosmetic_tokens))
            .sum::<i64>();
        // Only the Bounty Task Board issues the daily reroll token.
        assert_eq!(tokens, (total, 0, 0));
        let flags: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_daily_reward_claims WHERE premium=$1",
        )
        .bind(premium)
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(flags, 30);
        let minutes: i32 = sqlx::query_scalar("SELECT max(extract(epoch FROM (effect_expires_at-effect_started_at))/60)::integer FROM game_character_daily_reward_lines WHERE kind='XP_BOOST'").fetch_one(&harness.pool).await?;
        assert_eq!(minutes, 30);
        // Winter Update 2026: each daily boost starts at its claim, while the Store boost
        // is still running, and the Store timer is untouched.
        let beside: (bool, i64) = sqlx::query_as("SELECT bool_and(l.effect_started_at=s.starts_at AND l.effect_started_at<s.expires_at),(SELECT count(*) FROM game_character_store_xp_boosts) FROM game_character_daily_reward_lines l,game_character_store_xp_boosts s WHERE l.kind='XP_BOOST'")
            .fetch_one(&harness.pool).await?;
        assert_eq!(
            beside,
            (true, 1),
            "daily_xp_boost_no_longer_extends_store_timer"
        );
        // New composed owners reload the saved grant; no in-memory boost flag is carried over.
        effects::kills_before_and_at_expiry(&harness, &authority, premium, None).await?;
        let state: (i16, i32) =
            sqlx::query_as("SELECT lane_day,streak FROM game_character_daily_rewards")
                .fetch_one(&harness.pool)
                .await?;
        assert_eq!(state, (3, 30), "claim 30 is cycle day 2");
        // Rebuild the composed owner and replay an OLD command after later epochs.
        let mut rebuilt = dependencies.owner(&harness, &authority);
        rebuilt.active_generation = generation.active();
        dependencies.initialize(&rebuilt).await;
        assert_eq!(replay_claim(&rebuilt, initial, &potion).await?.0, [8, 2]);
        drop(rebuilt);
        let count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_character_daily_reward_claims")
                .fetch_one(&harness.pool)
                .await?;
        assert_eq!(count, 30);
        epoch(&harness, 32).await?;
        let gap: [(u32, &[u8]); 2] = [
            (2, &shrine),
            (wire::COMMAND_TYPE_DAILY_REWARD_CLAIM, &potion),
        ];
        let (_, output) = serve(&owner, &mut admitted, &gap).await?;
        assert_eq!(results(&output)?.last().and_then(|r| r.2.get(1)), Some(&1));
        let jokers:(i16,i32,i16)=sqlx::query_as("SELECT j.jokers,s.streak,c.jokers_spent FROM game_account_daily_reward_jokers j JOIN game_character_daily_rewards s USING(world_id) JOIN game_character_daily_reward_claims c ON c.character_id=s.character_id AND c.reset_epoch=s.last_claim_epoch").fetch_one(&harness.pool).await?;
        assert_eq!(jokers, (1, 31, 1));
        // A deferred proof failure AFTER all reward writes rolls back every value row.
        let before_balances = ledger_snapshot(&harness).await?;
        epoch(&harness, 33).await?;
        sqlx::raw_sql("CREATE FUNCTION daily_fixture_fail() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'injected DAILY line failure'; END $$; CREATE CONSTRAINT TRIGGER daily_fixture_fail AFTER INSERT ON game_character_daily_reward_lines DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION daily_fixture_fail()")
            .execute(&harness.pool).await?;
        let retry: [(u32, &[u8]); 2] = [
            (2, &shrine),
            (wire::COMMAND_TYPE_DAILY_REWARD_CLAIM, &potion),
        ];
        let (_, output) = serve(&owner, &mut admitted, &retry).await?;
        assert_ne!(results(&output)?.last().and_then(|r| r.2.get(1)), Some(&1));
        let rollback:(i64,i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM game_character_daily_reward_claims),(SELECT count(*) FROM game_character_daily_reward_lines),(SELECT count(*) FROM game_item_bindings),(SELECT count(*) FROM game_item_character_inbox_locations)").fetch_one(&harness.pool).await?;
        // Crystal 201189f8 data/modules/scripts/daily_reward/daily_reward.lua:499-513
        // delivers items into the Inbox. The completed cycle's scroll bindings and
        // locations must survive this later rollback; the old zero counts predated P09.
        // WU26-07: the joker-covered claim 31 is cycle day 3, which delivers one more scroll.
        assert_eq!(
            rollback,
            (
                31,
                i64::try_from(expected.len())? + 1,
                scroll_count + 1,
                scroll_count + 1
            )
        );
        assert_eq!(ledger_snapshot(&harness).await?, before_balances);
        sqlx::query("DROP TRIGGER daily_fixture_fail ON game_character_daily_reward_lines")
            .execute(&harness.pool)
            .await?;
        // The refused claim is terminal for its CommandId; the client retries as new commands.
        let (end, output) = serve(&owner, &mut admitted, &retry).await?;
        let retried = results(&output)?;
        assert_eq!(
            retried.last().and_then(|r| r.2.get(1)),
            Some(&1),
            "retry end={end}; results={retried:?}"
        );

        epoch(&harness, 34).await?;
        let (_, output) = serve(
            &owner,
            &mut admitted,
            &[
                (wire::COMMAND_TYPE_DAILY_REWARD_CLAIM, &[255]),
                (wire::COMMAND_TYPE_DAILY_REWARD_CLAIM, &[10, 0]),
            ],
        )
        .await?;
        assert_eq!(
            results(&output)?
                .iter()
                .map(|r| r.2.clone())
                .collect::<Vec<_>>(),
            [vec![8, 3], vec![8, 3]]
        );
        let mut stale = admitted;
        let stale_command = stale.continuity.next_command_id;
        let mut stale_fence = stale.item_fence.ok_or("fence")?;
        stale_fence.connection_generation =
            crate::foundation::ConnectionGeneration::new(99).map_err(debug)?;
        stale.item_fence = Some(stale_fence);
        let refused = crate::gameplay_transport::daily_reward::dispatch(
            &owner,
            dependencies.actor,
            crate::gameplay_transport::connection::UseCommand {
                game_session_id: stale.game_session_id,
                command_id: stale_command,
                item_fence: stale.item_fence,
            },
            wire::COMMAND_TYPE_DAILY_REWARD_CLAIM,
            &[],
            stale.continuity.selected_capabilities.as_slice(),
        )
        .await;
        assert_eq!(refused, Some(vec![8, 5]));
        let (_, output) = serve(
            &owner,
            &mut stale,
            &[(wire::COMMAND_TYPE_DAILY_REWARD_CLAIM, &[])],
        )
        .await?;
        assert!(
            results(&output)?.is_empty(),
            "the connection drops a stale generation before command ingress"
        );
        drop(owner);
        drop(authority);
        drop(seal);
        harness.restart_appearance_root().await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut restarted = dependencies.owner(&harness, &authority);
        restarted.active_generation = generation.active();
        dependencies.initialize(&restarted).await;
        let (replayed, mut resumed) = replay_claim(&restarted, initial, &potion).await?;
        assert_eq!(replayed.get(1), Some(&2));
        let count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_character_daily_reward_claims")
                .fetch_one(&harness.pool)
                .await?;
        assert_eq!(count, 32);
        // Claim-time status is resolved again: this reconstructed owner has no
        // current Premium source, even if the earlier grant was Premium.
        // Carry the replay connection's complete continuity, including the server
        // sequence retained by SessionCommands, into this same-session continuation.
        let (end, output) = serve(
            &restarted,
            &mut resumed,
            &[
                (2, &shrine),
                (wire::COMMAND_TYPE_DAILY_REWARD_CLAIM, &[]),
                (wire::COMMAND_TYPE_DAILY_REWARD_CLAIM, &[]),
            ],
        )
        .await?;
        let values = results(&output)?;
        assert_eq!(values.len(), 3, "resumed DAILY: {end}; {values:?}");
        assert_eq!(values[1].2.get(1), Some(&1));
        assert_eq!(values[2].2, [8, 2]);
        let latest: (i16, bool) = sqlx::query_as("SELECT p.balance,(SELECT premium FROM game_character_daily_reward_claims ORDER BY reset_epoch DESC LIMIT 1) FROM game_account_prey_wildcards p").fetch_one(&harness.pool).await?;
        // WU26-07: the later claims are cycle days 3, 4 and 5, none with Prey Wildcards.
        assert_eq!(latest, (if premium { 18 } else { 9 }, false));
        // An uncovered gap must preview the actual fallback claim, not the saved lane.
        epoch(&harness, 37).await?;
        let (_, output) = serve(
            &restarted,
            &mut resumed,
            &[(wire::COMMAND_TYPE_DAILY_REWARD_QUERY, &[])],
        )
        .await?;
        assert_eq!(&results(&output)?[0].2[..2], &[8, 1]);
        let (_, output) = serve(
            &restarted,
            &mut resumed,
            &[(2, &shrine), (wire::COMMAND_TYPE_DAILY_REWARD_CLAIM, &[])],
        )
        .await?;
        assert_eq!(results(&output)?.last().and_then(|r| r.2.get(1)), Some(&1));
        let fallback: (i16, i32) =
            sqlx::query_as("SELECT lane_day,streak FROM game_character_daily_rewards")
                .fetch_one(&harness.pool)
                .await?;
        assert_eq!(fallback, (2, 1));
        let (_, output) = serve(
            &restarted,
            &mut resumed,
            &[(wire::details::COMMAND_TYPE, &[])],
        )
        .await?;
        let rows = results(&output)?;
        assert_eq!(rows[0].1, crate::foundation::CommandStatus::Accepted);
        let details = wire::details::Details::decode(&rows[0].2).map_err(debug)?;
        assert_eq!(details.epoch, 37);
        assert_eq!(details.history.iter().flatten().count(), 30);
        assert_eq!(
            details.history[0].ok_or("missing durable history")?.epoch,
            37
        );
        assert!(details.history.iter().flatten().all(|r| r.own_character));
        assert_eq!(details.days[0].free.cosmetic_tokens, 2);
        assert_eq!(details.days[0].premium.cosmetic_tokens, 4);
        assert!(
            details
                .days
                .iter()
                .all(|day| day.free.bounty_tokens == 0 && day.premium.bounty_tokens == 0)
        );
        // WU26-07: the seven-day cycle fills days 1..7; the remaining DRD1 slots stay zero.
        assert!(
            details.days[7..]
                .iter()
                .all(|day| *day == wire::details::Day::default())
        );
        let (_, output) = serve(
            &restarted,
            &mut resumed,
            &[(wire::details::COMMAND_TYPE, b"invalid")],
        )
        .await?;
        assert_eq!(
            results(&output)?[0].1,
            crate::foundation::CommandStatus::Rejected
        );
        for table in [
            "game_character_cosmetic_token_entries",
            "game_character_bounty_reroll_token_entries",
        ] {
            let privileges: (bool,bool,bool) = sqlx::query_as("SELECT has_table_privilege('oteryn_game_runtime',$1,'SELECT,INSERT'),has_table_privilege('oteryn_game_runtime',$1,'UPDATE,DELETE'),has_table_privilege('oteryn_game_control',$1,'SELECT')")
                .bind(table).fetch_one(&harness.pool).await?;
            assert_eq!(privileges, (true, false, true));
        }
        drop(restarted);
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        eprintln!("DAILY-DISPATCH-PG cleanup database={database}");
        Ok(())
    })
}

async fn ledger_snapshot(h: &Harness) -> TestResult<(i64, i64, i64, i64, i64, i64)> {
    Ok(sqlx::query_as("SELECT (SELECT balance FROM game_character_cosmetic_tokens),coalesce((SELECT balance FROM game_character_bounty_reroll_tokens),0),(SELECT balance::bigint FROM game_account_prey_wildcards),(SELECT count(*) FROM game_character_cosmetic_token_entries),(SELECT count(*) FROM game_character_bounty_reroll_token_entries),(SELECT count(*) FROM game_account_prey_wildcard_entries)")
        .fetch_one(&h.pool).await?)
}
