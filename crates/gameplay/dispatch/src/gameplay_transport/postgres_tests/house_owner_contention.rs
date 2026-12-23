use super::house_transfer_fixtures::{
    RecoverySource, TRANSFER_TEST_HOUSE as HOUSE, create_other_house_owner,
    initialize_transfer_source, prepare_owned_session, prepare_transfer_scene,
};
use super::*;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};

#[test]
fn house_collision_wait_leaves_unrelated_channel_step_live() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario(Case::Step)
}

#[test]
fn house_hireling_read_wait_leaves_runtime_available() -> TestResult {
    scenario(Case::Hireling)
}

#[test]
fn superseded_house_bootstrap_preserves_npc_bank_chat_and_trade() -> TestResult {
    scenario(Case::Superseded)
}

#[test]
fn house_entry_asks_platform_once_while_the_holder_is_busy_postgres() -> TestResult {
    scenario(Case::BusyEvidence)
}

enum Case {
    Step,
    Hireling,
    Superseded,
    BusyEvidence,
}

fn scenario(case: Case) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("house-owner-contention", move || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "house_owner_locks", true, false)
                .await?;
            let result = exercise(&h, case).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn exercise(h: &Harness, case: Case) -> TestResult {
    let evidence = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let (content, cells, deps) = prepare_transfer_scene(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = content.active();
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    let source =
        initialize_transfer_source(h, &owner, &deps, cells.scope().generation_digest).await?;
    let mut body = vec![8, 1, 18, HOUSE.len() as u8];
    body.extend_from_slice(HOUSE.as_bytes());
    if matches!(case, Case::BusyEvidence) {
        return enter_with_a_busy_holder(h, &owner, source, &body).await;
    }
    let inside = owner
        .house_transfer(source, 1, &body)
        .await
        .into_result().map_err(|_| "House handoff outcome")?
        .0
        .ok_or("House handoff")?;
    let actor = inside.runtime_actor.ok_or("House actor")?;

    if matches!(case, Case::Superseded) {
        return check_stale_transport(&owner, inside).await;
    }
    if matches!(case, Case::Hireling) {
        let mut blocker = h.pool.begin().await?;
        let pid = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *blocker)
            .await?;
        sqlx::query("LOCK TABLE game_house_hirelings IN ACCESS EXCLUSIVE MODE")
            .execute(&mut *blocker)
            .await?;
        let mut read = std::pin::pin!(crate::gameplay_transport::hireling::refresh(
            &owner,
            actor,
            UseCommand {
                game_session_id: inside.game_session_id,
                command_id: 1,
                item_fence: inside.item_fence,
            },
        ));
        wait_while_blocked(h, pid, read.as_mut()).await?;
        assert!(
            owner.runtime.try_lock().is_ok(),
            "hireling SQL held the runtime mutex"
        );
        blocker.rollback().await?;
        assert_eq!(
            read.await,
            Some(false),
            "the empty hireling projection was published"
        );
        return Ok(());
    }

    let other = create_other_house_owner(h, &authority, &evidence.evidence).await?;
    let session = super::activity_deadline_paging_fixtures::admit_created_member(
        h,
        &evidence.evidence,
        1,
        other,
    )
    .await?;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    super::full_world_support::publish_pvp_field_policy(h, current.current_runtime_scope()).await?;
    let channel_origin = MovementLocalPosition {
        x: 32304,
        y: 32804,
        floor: 7,
    };
    let other_actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        // The House fixture keeps the first three tiles of this row as open Channel grass.
        runtime
            .initialize_pinned_test_position(
                actor,
                MovementLocalPosition {
                    x: channel_origin.x + 1,
                    ..channel_origin
                },
            )
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        actor
    };
    deps.initialize_player(&owner, other_actor, session).await;

    // Finish the Channel's first movement and its publications before timing
    // the contention probe. The measured East step starts on the same grass tile.
    let (warmup, _) = owner.paced_step(other_actor, session, StepDirection::West).await;
    assert_eq!(warmup.disposition, StepDisposition::Moved);
    assert!(owner.settle_step_publications(other_actor, session).await);
    assert_eq!(
        super::full_world_support::position(&owner, other_actor).await?,
        channel_origin,
    );

    let mut blocker = h.pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:house-items:'||encode($1,'hex')::uuid::text||':'||$2,0))")
        .bind(inside.world_id.as_bytes().as_slice()).bind(HOUSE)
        .execute(&mut *blocker).await?;
    let signals = std::sync::Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
    let mut step = std::pin::pin!(
        crate::gameplay_transport::house_transfer::HOUSE_STEP_BUSY.scope(
            signals.clone(),
            owner.house_paced_step(actor, inside.game_session_id, StepDirection::East),
        )
    );
    // The collision read uses pg_try_advisory_xact_lock. Its notification
    // proves the specific lock miss and that the semantic pass returned.
    tokio::select! {
        _ = step.as_mut() => return Err("House STEP ended before trying its occupied lock".into()),
        result = tokio::time::timeout(crate::durability::DB_PASS_DEADLINE, signals.0.notified()) => {
            result.map_err(|error| format!("House STEP did not report its collision lock miss: {error}"))?;
        }
    }
    let (reply, _) = tokio::time::timeout(
        Duration::from_millis(750),
        owner.paced_step(other_actor, session, StepDirection::East),
    )
    .await
    .map_err(|error| format!("unrelated Channel STEP stalled while the House lock was held: {error}"))?;
    assert_eq!(reply.disposition, StepDisposition::Moved);
    blocker.rollback().await?;
    assert_eq!(step.await.0.disposition, StepDisposition::Moved);
    Ok(())
}

/// The entry is the first to ask Platform here, and the fixture gives revision 2 to the first
/// question. The holder comes back within the command window, so the entry succeeds.
async fn enter_with_a_busy_holder(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    source: AdmittedSession,
    body: &[u8],
) -> TestResult {
    let held = super::house_transfer_fixtures::hold_holder(&h.root, Duration::from_millis(600))?;
    let started = tokio::time::Instant::now();
    let inside = owner
        .house_transfer(source, 1, body)
        .await
        .into_result()
        .map_err(|_| "House handoff outcome")?
        .0;
    assert!(inside.is_some(), "the entry waits for the returned holder");
    assert!(
        started.elapsed() >= Duration::from_millis(500),
        "the acceptance must have met the busy holder"
    );
    held.await??;
    let revisions: Vec<String> = sqlx::query_scalar(
        "SELECT source_revision::text FROM game_durability_native_source_floors \
         WHERE operation='ReadAccountSecurityV1'",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(revisions, ["2"], "one question to Platform");
    Ok(())
}

async fn wait_while_blocked<T>(
    h: &Harness,
    blocker: i32,
    mut operation: std::pin::Pin<&mut impl std::future::Future<Output = T>>,
) -> TestResult {
    tokio::select! {
        _ = operation.as_mut() => Err("operation ended before blocking in PostgreSQL".into()),
        result = tokio::time::timeout(crate::durability::DB_PASS_DEADLINE, awaiting_blocker(h, blocker)) => {
            result??;
            Ok(())
        }
    }
}

async fn awaiting_blocker(h: &Harness, blocker: i32) -> TestResult {
    loop {
        let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE NOT granted AND $1=ANY(pg_blocking_pids(pid)))",
            ).bind(blocker).fetch_one(&h.pool).await?;
        if waiting {
            return Ok(());
        }
        tokio::task::yield_now().await;
    }
}

async fn check_stale_transport(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    inside: AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::bank_npc::{
        BankConfirmation, BankDialogueContext, BankNpcOperation,
    };
    use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
    use crate::gameplay_transport::connection::{
        AdmissionRefusal, FreshAdmissionAttempt, IDLE_LIVENESS, ResumeAttempt, serve_admitted,
    };
    use crate::gameplay_transport::npc_command::PendingBank;
    use oteryn_protocol_oteryn::chat::ChatRoomSet;
    use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

    struct Bootstrap<'a, 'r, 'c, 's> {
        owner: &'a ComposedFreshAdmission<'r, 'c, 's>,
        original: AdmittedSession,
        checked_chat: Cell<bool>,
        read: tokio::sync::Notify,
        resume: tokio::sync::Notify,
    }

    impl FreshAdmissionAuthority for Bootstrap<'_, '_, '_, '_> {
        async fn admit(
            &self,
            _: FreshAdmissionAttempt<'_>,
        ) -> Result<AdmittedSession, AdmissionRefusal> {
            Err(AdmissionRefusal::Rejected)
        }
        async fn house_scope_ack(
            &self,
            _admitted: AdmittedSession,
        ) -> Result<Option<(u64, Vec<u8>)>, ()> {
            let ack = self.owner.house_scope_ack(self.original).await?;
            self.read.notify_one();
            self.resume.notified().await;
            Ok(ack)
        }
        async fn observe(
            &self,
            actor: ExactActorRef,
        ) -> Option<crate::gameplay_transport::WorldSpatialObservation> {
            self.owner.observe(actor).await
        }
        async fn prepare_snapshot_chat(
            &self,
            actor: ExactActorRef,
            admitted: AdmittedSession,
            chat: bool,
            npc: bool,
        ) -> Result<ChatRoomSet, AdmissionRefusal> {
            self.checked_chat.set(true);
            self.owner
                .prepare_snapshot_chat(actor, admitted, chat, npc)
                .await
        }
    }

    let actor = inside.runtime_actor.ok_or("House resident")?;
    let session = inside.game_session_id;
    let mut stale = inside;
    // Exercise the snapshot adapter with NPC and Hireling domains. The real
    // native recovery below still consumes the original durable selection.
    let caps = [
        3,
        86,
        oteryn_protocol_oteryn::hireling::CAPABILITY_HIRELING_V1,
    ];
    stale.continuity.selected_capabilities = SelectedCapabilities::select(
        &caps.map(|id| OfferedCapability { id, requires: &[] }),
        &caps,
    )
    .ok_or("fixture selection")?;
    owner
        .prepare_snapshot_chat(actor, stale, false, true)
        .await
        .map_err(debug)?;
    let boot = Bootstrap {
        owner,
        original: inside,
        checked_chat: Cell::new(false),
        read: Default::default(),
        resume: Default::default(),
    };
    let (mut server, _peer) = tokio::io::duplex(1 << 20);
    let mut serving = std::pin::pin!(serve_admitted(&mut server, stale, &boot, IDLE_LIVENESS));
    tokio::select! {
        _ = serving.as_mut() => return Err("bootstrap ended before the House acknowledgement".into()),
        result = tokio::time::timeout(Duration::from_secs(2), boot.read.notified()) => result?,
    }

    let recover = |session, transport, capabilities, token: String| async move {
        owner
            .resume(ResumeAttempt {
                game_session_id: session,
                recovery_material: token.as_bytes(),
                last_applied_server_sequence: 0,
                supported_capabilities: capabilities,
                transport: crate::foundation::AuthenticatedTransportRefV1::decode(&[transport; 16])
                    .map_err(debug)?,
            })
            .await
            .map_err(debug)
    };
    let replacement = recover(
        session,
        8,
        inside.continuity.selected_capabilities.as_slice(),
        RecoverySource::token(7)?,
    )
    .await?;
    assert_eq!(
        replacement.continuity.connection_generation,
        inside.continuity.connection_generation + 1
    );
    owner
        .prepare_snapshot_chat(actor, replacement, false, true)
        .await
        .map_err(debug)?;
    assert!(
        owner
            .states
            .chat
            .converse(session, |focus| *focus = Some(actor))
            .is_some()
    );
    owner.states.chat.guild.bind(replacement);
    owner.states.chat.party.bind(replacement);
    let fence = replacement.item_fence.ok_or("successor fence")?;
    let confirmation = BankConfirmation::new(
        BankNpcOperation::Deposit(1),
        BankDialogueContext {
            session,
            character: fence.character_id,
            world: crate::domain::WorldId::from_bytes(*inside.world_id.as_bytes())?,
            npc: EntityRef {
                identity: actor.placement_identity(),
                generation: 1,
            },
            conversation_revision: owner
                .states
                .chat
                .npc_conversation_generation(session)
                .ok_or("focus generation")?,
        },
        owner.owner_now().get() / 1000,
    )
    .map_err(debug)?;
    assert!(owner.states.npc_conversations.prompt_bank(
        session,
        PendingBank {
            confirmation,
            fence,
            node_id: *owner.holder.fact().node_id().as_bytes(),
            node_revision: owner.holder.fact().registration_revision(),
            catalogue_revision: 1,
            coins: None,
        }
    ));

    boot.resume.notify_one();
    tokio::time::timeout(Duration::from_secs(2), serving.as_mut()).await?;
    assert!(
        boot.checked_chat.get(),
        "the stale stream reached snapshot chat"
    );
    assert!(
        owner
            .prepare_snapshot_chat(actor, stale, true, false)
            .await
            .is_err()
    );
    assert_eq!(owner.states.chat.engaged(session), Some(actor));
    assert!(owner.states.npc_conversations.take_bank(session).is_some());
    assert!(owner.states.chat.guild.matches(&replacement));
    assert!(owner.states.chat.party.matches(&replacement));

    // Trade is owned by the Channel. Exercise the same replacement race on the
    // Channel destination of a real House exit before it has received input.
    let mut exit = vec![8, 2, 18, HOUSE.len() as u8];
    exit.extend_from_slice(HOUSE.as_bytes());
    let outside = owner
        .house_transfer(replacement, 1, &exit)
        .await
        .into_result().map_err(|_| "House exit outcome")?
        .0
        .ok_or("House exit")?;
    let session = outside.game_session_id;
    let latest = recover(
        session,
        10,
        outside.continuity.selected_capabilities.as_slice(),
        RecoverySource::token(9)?,
    )
    .await?;
    owner
        .player_trade_open(latest)
        .await
        .ok_or("open successor trade")?;
    {
        let runtime = owner.runtime.lock().await;
        owner
            .states
            .player_trades
            .fixture_open_offer(&runtime, session, id(29), owner.owner_now().get() / 1000)
            .ok_or("live successor trade offer")?;
    }
    assert!(owner.player_trade_open(outside).await.is_none());
    assert!(owner.snapshot_player_trade(outside).await.is_none());
    assert!(owner.snapshot_player_trade(latest).await.is_some());
    assert!(owner.states.player_trades.open(session));
    Ok(())
}
