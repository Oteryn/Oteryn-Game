use super::fixture::{Harness, debug, id, join_two, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{MovementLocalPosition, WorldId};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, IDLE_LIVENESS, LogoutReply,
    SessionContinuity, fresh_capability_selection, serve_admitted,
};
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use oteryn_protocol_oteryn::quick_loot as loot;
use oteryn_protocol_oteryn::{
    CommandStatus, MessageType, decode_snapshot_chunk, decode_wire_envelope,
};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

const POSITION: MovementLocalPosition = MovementLocalPosition {
    x: 7,
    y: 0,
    floor: 7,
};

#[test]
fn quick_loot_filters_are_restored_in_successor_join_snapshot() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("quick-loot-relog", scenario)
}

#[test]
fn quick_loot_food_to_gold_pouch_waits_for_relog_snapshot_postgres() -> TestResult {
    run_pouch_case(PouchCase::FreshSnapshot { contended: false })
}

#[test]
fn quick_loot_relog_snapshot_waits_for_premium_checkout() -> TestResult {
    run_pouch_case(PouchCase::FreshSnapshot { contended: true })
}

#[test]
fn quick_loot_food_to_gold_pouch_on_first_command_after_relog() -> TestResult {
    run_pouch_case(PouchCase::BusyHolder)
}

#[test]
fn quick_loot_pouch_relog_releases_on_one_logout_postgres() -> TestResult {
    run_pouch_case(PouchCase::Logout { reread: false })
}

#[test]
fn pouch_logout_returns_holder_to_next_character_read_postgres() -> TestResult {
    run_pouch_case(PouchCase::Logout { reread: true })
}

#[test]
fn unaccepted_fresh_join_releases_exact_controller_postgres() -> TestResult {
    run_pouch_case(PouchCase::Unaccepted)
}

#[derive(Clone, Copy)]
enum PouchCase {
    FreshSnapshot { contended: bool },
    BusyHolder,
    Logout { reread: bool },
    Unaccepted,
}

fn run_pouch_case(case: PouchCase) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("quick-loot-pouch-relog", move || {
        scenario_with_pouch(Some(case))
    })
}

fn scenario() -> TestResult {
    scenario_with_pouch(None)
}

fn scenario_with_pouch(case: Option<PouchCase>) -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "quick_loot_relog", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let active = controller.active().ok_or("active Item generation")?;
        let frame = pin.frame_binding().digest();
        let room = pin.qualified_room().clone();
        let deps = Dependencies::with_content(
            pin.into_channel_pin(),
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        deps.runtime
            .lock()
            .await
            .initialize_pinned_test_position(deps.actor, POSITION)
            .map_err(debug)?;
        let premium = match case {
            Some(case) => Some(pouch_premium(&h, case).await?),
            None => None,
        };
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        deps.initialize(&owner).await;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(active.identity().server_artifact_digest().as_slice())
            .bind(active.identity().client_artifact_digest().as_slice()).bind(frame.as_slice())
            .execute(&h.pool).await?;

        let store = FreshAdmissionStore::from_root(h.root.clone());
        let mut admitted = deps.admitted;
        let current = store.current_session(admitted.game_session_id).await?;
        deps.runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        admitted.item_fence = item_fence_of(current);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let legacy_support = [4, 6, loot::CAPABILITY_QUICK_LOOT_V1];
        let snapshot_support = [
            4,
            6,
            loot::CAPABILITY_QUICK_LOOT_V1,
            loot::CAPABILITY_QUICK_LOOT_FILTER_SNAPSHOT_V1,
        ];
        let legacy = fresh_capability_selection(&owner, &legacy_support)
            .await
            .ok_or("legacy selection")?;
        let negotiated = fresh_capability_selection(&owner, &snapshot_support)
            .await
            .ok_or("filter snapshot selection")?;
        let missing_prerequisite = fresh_capability_selection(
            &owner,
            &[4, 6, loot::CAPABILITY_QUICK_LOOT_FILTER_SNAPSHOT_V1],
        )
        .await
        .ok_or("selection without Quick Loot")?;
        assert_eq!(legacy.as_slice(), legacy_support);
        assert_eq!(negotiated.as_slice(), snapshot_support);
        assert!(!missing_prerequisite.contains(loot::CAPABILITY_QUICK_LOOT_FILTER_SNAPSHOT_V1));
        assert!(legacy.resumable_with(&snapshot_support));
        assert_eq!(legacy.as_slice(), legacy_support);
        assert!(!negotiated.resumable_with(&legacy_support));
        admitted.continuity.selected_capabilities = legacy;
        let item_index = active
            .native_gameplay()
            .and_then(|native| native.item_index())
            .ok_or("Item index")?;
        let item_ref = |key| {
            let revision = item_index.revision(key).ok_or("fixture Item revision")?;
            item_index
                .definition_ref("Item", key, revision)
                .ok_or("fixture Item reference")
        };
        let skipped = item_ref("oteryn:item.tibia.i3031")?;
        let accepted = item_ref("oteryn:item.tibia.i2854")?;
        let mut commands = Vec::new();
        for (mode, definition) in [
            (loot::QuickLootFilterMode::Skip, skipped),
            (loot::QuickLootFilterMode::Accept, accepted),
        ] {
            let payload = loot::encode_quick_loot_request(&loot::QuickLootRequest {
                action: loot::QuickLootAction::FilterAdd,
                corpse: None,
                category: None,
                recipient: None,
                recipient_id: None,
                fallback_to_main: false,
                filter_mode: Some(mode),
                filter_definition_ref: Some(definition.get()),
            })
            .map_err(debug)?;
            commands.push((loot::COMMAND_TYPE_QUICK_LOOT, payload));
        }
        let (replies, _) = super::parameter_spell_fixtures::exchange(
            &owner,
            &mut admitted,
            &commands,
            false,
            false,
        )
        .await?;
        assert_eq!(
            replies,
            [
                (CommandStatus::Accepted, Vec::new()),
                (CommandStatus::Accepted, Vec::new())
            ]
        );
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "logout fence unavailable")?
            .ok_or("logout fence")?;
        assert!(owner.track_restored(
            admitted.game_session_id,
            deps.actor,
            &AdmissionPosition::FirstLogin,
            fence
        ));
        assert_eq!(
            owner.logout_session(admitted).await,
            LogoutReply::Result(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
        );

        let successor = super::full_world_support::relogin(&h).await?;
        let current = store.current_session(successor).await?;
        let actor = {
            let mut runtime = deps.runtime.lock().await;
            let reservation = runtime.reserve_fresh_session(successor).map_err(debug)?;
            let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .initialize_pinned_test_position(actor, POSITION)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(actor, successor, current.current_character_lease())
                .map_err(debug)?;
            actor
        };
        let mut binding = admitted.controller.ok_or("initial controller")?;
        binding.transport = current.current_transport().ok_or("successor transport")?;
        let mut relogged = AdmittedSession {
            game_session_id: successor,
            runtime_actor: Some(actor),
            item_fence: item_fence_of(current),
            controller: Some(binding),
            continuity: SessionContinuity {
                selected_capabilities: legacy,
                ..SessionContinuity::FRESH
            },
            ..admitted
        };
        if let (Some(case), Some(premium)) = (case, premium.as_ref()) {
            owner.premium_coordinator = Some(premium);
            let result = pouch_after_relog(&h, &mut owner, &mut relogged, case).await;
            drop(owner);
            drop(authority);
            drop(seal);
            let cleanup = h.cleanup().await;
            result?;
            return cleanup;
        }
        let legacy_frames = join_domains(&owner, relogged).await?;
        relogged.continuity.selected_capabilities = negotiated;
        let mut projected_frames = join_domains(&owner, relogged).await?;
        let snapshot = projected_frames
            .iter()
            .position(|domain| domain.0 == loot::STATE_DOMAIN_QUICK_LOOT);
        assert!(
            snapshot.is_some(),
            "successor join must carry the saved quick-loot filters"
        );
        let snapshot = projected_frames.remove(snapshot.ok_or("quick-loot filter snapshot")?);
        assert_eq!(snapshot.2, loot::SNAPSHOT_TYPE_QUICK_LOOT_FILTERS_V1);
        assert_eq!(
            projected_frames, legacy_frames,
            "legacy domain payloads must match byte for byte"
        );
        assert!(
            !legacy_frames
                .iter()
                .any(|domain| domain.0 == loot::STATE_DOMAIN_QUICK_LOOT)
        );
        assert_eq!(
            loot::decode_quick_loot_filter_snapshot(&snapshot.3).map_err(debug)?,
            loot::QuickLootFilterSnapshot {
                active_mode: loot::QuickLootFilterMode::Accept,
                skipped_definition_refs: [skipped.get()].into(),
                accepted_definition_refs: [accepted.get()].into(),
            },
        );
        eprintln!(
            "POSTGRES_CASE_COMPLETED quick_loot_filters_are_restored_in_successor_join_snapshot"
        );
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

type SnapshotDomain = (u32, u64, u32, Vec<u8>);

async fn join_domains(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<Vec<SnapshotDomain>> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async move { serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await };
    let reading = async move {
        let mut rows = Vec::new();
        loop {
            let frame = super::item_look_fixtures::read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            match envelope.message_type() {
                MessageType::SnapshotChunk => {
                    let (_, domains) = decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
                    rows.extend(domains.into_iter().map(|domain| {
                        (
                            domain.domain_id,
                            domain.revision,
                            domain.snapshot_type,
                            domain.payload.to_vec(),
                        )
                    }));
                }
                MessageType::SnapshotCommit => break,
                _ => {}
            }
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(rows)
    };
    let (end, domains) =
        tokio::time::timeout(Duration::from_secs(45), join_two(serving, reading)).await?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "join ended with {end:?}"
    );
    domains
}

#[test]
fn premium_snapshot_reuses_validated_response_after_busy_holder_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("premium-checkout", || {
        run(async |admin| {
            use super::premium_test_producer::producer::{ProducerRequest, snapshot};
            use crate::premium::{IngestOutcome, PremiumConsumer, client::fresh_nonce};
            use std::{future::Future as _, task::Poll};

            let h = Harness::create_with_admission_seed(admin, "premium_checkout", false, false)
                .await?;
            let result: TestResult = async {
                let consumer = PremiumConsumer::default();
                let nonce = fresh_nonce().ok_or("snapshot nonce")?;
                let response = snapshot(&ProducerRequest {
                    account_id: crate::gameplay_transport::canonical_uuid(&id(40)),
                    nonce: nonce.clone(),
                }, 7, &[]);
                let holder = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
                let mut ingest = std::pin::pin!(consumer.ingest(&h.root, id(40), &nonce, &response));
                let early = std::future::poll_fn(|cx| Poll::Ready(ingest.as_mut().poll(cx))).await;
                assert!(early.is_pending(), "snapshot checkout returned while the holder was busy: {early:?}");
                holder.run(|_, _| Box::pin(async { Ok(()) })).await?;
                assert_eq!(ingest.await, IngestOutcome::Accepted);
                let record = h.root.load_premium_fence(id(40)).await?;
                assert_eq!(record.fence.ok_or("durable Premium fence")?.latest.authority_revision, 7);
                eprintln!("POSTGRES_CASE_COMPLETED premium_snapshot_reuses_validated_response_after_busy_holder_postgres");
                Ok(())
            }.await;
            let cleanup = h.cleanup().await;
            result?;
            cleanup
        })
    })
}

async fn pouch_after_relog(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    case: PouchCase,
) -> TestResult {
    use crate::gameplay_transport::connection::{
        FreshAdmissionAuthority, GraceExpiryResult, UseCommand,
    };

    let pouch = id(71);
    let key = "oteryn:item.tibia.i23721";
    let revision = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.revision(key))
        .ok_or("Gold Pouch revision")?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
                 VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,1,1,encode($1,'hex')::uuid)")
        .bind(pouch.as_slice()).bind(id(42).as_slice()).bind(key).bind(revision)
        .execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_character_inbox_locations(character_id,item_instance_id,world_id,ordinal)
                 VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1)")
        .bind(id(41).as_slice()).bind(pouch.as_slice()).bind(id(42).as_slice())
        .execute(&mut *tx).await?;
    tx.commit().await?;

    let actor = admitted.runtime_actor.ok_or("successor actor")?;
    owner.admit_progression_session(admitted).await;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "successor quest fence unavailable")?
        .ok_or("successor quest fence")?;
    assert!(owner.track_restored(
        admitted.game_session_id,
        actor,
        &AdmissionPosition::FirstLogin,
        fence
    ));
    admitted.continuity.selected_capabilities = fresh_capability_selection(
        owner,
        &[
            4,
            6,
            loot::CAPABILITY_QUICK_LOOT_V1,
            loot::CAPABILITY_QUICK_LOOT_DESTINATIONS_V1,
        ],
    )
    .await
    .ok_or("Quick Loot destination selection")?;

    let request = loot::QuickLootRequest {
        action: loot::QuickLootAction::AssignLoot,
        corpse: None,
        category: matches!(
            case,
            PouchCase::FreshSnapshot { .. } | PouchCase::BusyHolder
        )
        .then_some(loot::QuickLootCategory::Food),
        recipient: Some(loot::QuickLootRecipient::GoldPouch),
        recipient_id: Some(pouch),
        fallback_to_main: true,
        filter_mode: None,
        filter_definition_ref: None,
    };
    let payload = loot::encode_quick_loot_request(&request).map_err(debug)?;
    let kind = request.action.command_type();
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: admitted.continuity.next_command_id,
        item_fence: admitted.item_fence,
    };

    if let PouchCase::FreshSnapshot { contended } = case {
        return assign_after_snapshot(h, owner, admitted, kind, payload, contended).await;
    }
    owner.admit_premium(id(40), admitted.game_session_id);
    let assign = owner.quick_loot_destinations(*admitted, command, (kind, &payload), Some(request));
    let reply = if matches!(case, PouchCase::BusyHolder) {
        let holder = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
        let mut assign = std::pin::pin!(assign);
        let early = std::future::poll_fn(|cx| {
            use std::future::Future as _;
            std::task::Poll::Ready(assign.as_mut().poll(cx))
        })
        .await;
        assert!(
            early.is_pending(),
            "first assignment returned with the holder busy: {early:?}"
        );
        holder.run(|_, _| Box::pin(async { Ok(()) })).await?;
        assign.await
    } else {
        assign.await
    };
    assert_eq!(reply, Some((CommandStatus::Accepted, Vec::new())));
    match case {
        PouchCase::Unaccepted => assert_eq!(
            owner.release_unaccepted_join(*admitted).await,
            GraceExpiryResult::Released,
        ),
        PouchCase::Logout { reread } => {
            use crate::gameplay_transport::composed_admission::{
                CONDITION_RELEASE_PROBE, HolderCheckoutProbe,
            };
            let probe = std::sync::Arc::new(HolderCheckoutProbe::default());
            let release = CONDITION_RELEASE_PROBE.scope(
                std::cell::Cell::new(Some(probe.clone())),
                owner.logout_session(*admitted),
            );
            let (reply, holder) = tokio::time::timeout(Duration::from_secs(10), async {
                tokio::join!(release, probe.contend_until_waiting(&h.root))
            })
            .await?;
            holder?;
            assert_eq!(
                reply,
                LogoutReply::Result(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
            );
            if reread {
                let character = admitted
                    .item_fence
                    .ok_or("successor item fence")?
                    .character_id;
                let current = h
                    .root
                    .read_current_character(owner.character, character)
                    .await
                    .map_err(debug)?;
                assert_eq!(current.character_id, character);
                assert!(
                    h.root
                        .observe_current_gameplay_fence(
                            owner.character,
                            admitted.game_session_id,
                            true,
                        )
                        .await
                        .map_err(debug)?
                        .is_none()
                );
            }
        }
        PouchCase::BusyHolder | PouchCase::FreshSnapshot { .. } => return Ok(()),
    }
    let store = FreshAdmissionStore::from_root(h.root.clone());
    assert_eq!(
        store
            .current_session(admitted.game_session_id)
            .await?
            .session_state(),
        crate::foundation::GameSessionState::Terminal,
    );
    assert!(
        owner
            .runtime
            .lock()
            .await
            .player_control_facts(actor, admitted.game_session_id)
            .is_err()
    );
    eprintln!("POSTGRES_CASE_COMPLETED quick_loot_pouch_release");
    Ok(())
}

async fn pouch_premium(
    h: &Harness,
    case: PouchCase,
) -> TestResult<crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator> {
    use crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator;

    let (consumer, mut clock, mut activation, _) =
        crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
    let consumer = if matches!(case, PouchCase::FreshSnapshot { .. }) {
        clock = std::sync::Arc::new(SnapshotClock);
        activation.switch_over_us = SNAPSHOT_ISSUED_US;
        Default::default()
    } else {
        consumer
    };
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation.clone()),
        Some(h.root.clone()),
    );
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await?;

    Ok(premium)
}

async fn assign_after_snapshot(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    kind: u32,
    payload: Vec<u8>,
    contended: bool,
) -> TestResult {
    use super::premium_test_producer::producer::{Reply, TestPki, TestProducer, snapshot};
    use crate::premium::{
        client::{PremiumClientConfig, PremiumSnapshotClient},
        refresh::PremiumRefresher,
    };
    use std::sync::Arc;
    use tokio::sync::Notify;

    let pki = TestPki::new();
    let requested = Arc::new(Notify::new());
    let respond = Arc::new(Notify::new());
    let producer = TestProducer::start(&pki, {
        let requested = Arc::clone(&requested);
        let respond = Arc::clone(&respond);
        move |request| {
            requested.notify_one();
            Reply::json(snapshot(request, 7, &[])).after_notification(Arc::clone(&respond))
        }
    })
    .await;
    let client = PremiumSnapshotClient::new(&PremiumClientConfig {
        origin: producer.origin.clone(),
        identity_pem: pki.client_identity_pem.into_bytes(),
        platform_ca_pem: pki.ca_pem.into_bytes(),
    })
    .map_err(debug)?;
    let premium = owner.premium_coordinator.ok_or("successor Premium coordinator")?;
    owner.premium = PremiumRefresher::new(premium.consumer(), h.root.clone(), Some(client));
    owner.admit_premium(id(40), admitted.game_session_id);
    tokio::time::timeout(Duration::from_secs(5), requested.notified()).await?;
    let commands = [(kind, payload)];
    let mut assign = std::pin::pin!(super::parameter_spell_fixtures::exchange(
        owner, admitted, &commands, false, false,
    ));
    if let Ok(early) = tokio::time::timeout(Duration::from_secs(2), &mut assign).await {
        return Err(format!(
            "first assignment completed before Premium arrived: {:?}",
            early?
        )
        .into());
    }
    if contended {
        let blocked = h.root.probe_premium_checkout_for_test();
        let holder = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
        respond.notify_one();
        tokio::time::timeout(Duration::from_secs(4), blocked.notified()).await?;
        holder.run(|_, _| Box::pin(async { Ok(()) })).await?;
    } else {
        respond.notify_one();
    }
    let (replies, _) = tokio::time::timeout(Duration::from_secs(8), assign).await??;
    assert_eq!(replies, [(CommandStatus::Accepted, Vec::new())]);
    assert_eq!(producer.requests().len(), 1);
    eprintln!(
        "POSTGRES_CASE_COMPLETED quick_loot_food_to_gold_pouch_waits_for_relog_snapshot_postgres"
    );
    Ok(())
}

const SNAPSHOT_ISSUED_US: i64 = 1_790_769_600_000_000;
struct SnapshotClock;
impl crate::gameplay_transport::spell_premium_coordinator::clock_registration::Registered
    for SnapshotClock
{
}
impl crate::gameplay_transport::spell_premium_coordinator::RegisteredPremiumClock
    for SnapshotClock
{
    fn read_current_window(&self) -> Option<crate::premium::TrustedNow> {
        crate::premium::TrustedNow::new(SNAPSHOT_ISSUED_US + 60_000_000, 0)
    }
}
