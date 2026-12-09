use super::e2e_mkt_rows;
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::planned_world_reset_fixtures::reset_fixture;
use super::*;
use crate::durability::DurabilityRoot;
use crate::foundation::{MessageType, RuntimeScopeRefV1, decode_wire_envelope};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmissionRefusal, ConnectionEnd, FreshAdmissionAuthority, LivenessPolicy, ResumeAttempt,
    admit_frame, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::read_frame;
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::server_save_countdown::{
    CAPABILITY_SERVER_SAVE_COUNTDOWN_V1, STATE_DOMAIN_SERVER_SAVE_COUNTDOWN, ServerSaveCountdown,
    decode_server_save_countdown,
};
use oteryn_protocol_oteryn::{decode_snapshot_chunk, decode_state_delta};

const DEADLINE: Duration = Duration::from_secs(15);
const SAVE: u32 = CAPABILITY_SERVER_SAVE_COUNTDOWN_V1;
const FIRST_RESET_AT: i64 = 1_774_756_800_000; // 2026-03-29 04:00:00 UTC.

#[test]
fn berlin_dst_save_publishes_five_ordered_notices_once() -> TestResult {
    run_countdown_case("berlin_dst_save_publishes_five_ordered_notices_once", false)
}

#[test]
fn busy_countdown_read_and_missing_capability_suppress_notices_without_moving_reset() -> TestResult
{
    run_countdown_case(
        "busy_countdown_read_and_missing_capability_suppress_notices_without_moving_reset",
        true,
    )
}

fn run_countdown_case(name: &'static str, busy: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                let harness =
                    Harness::create_with_admission_seed(admin, "w05a_live", true, false).await?;
                let result = scenario(&harness, busy).await;
                harness.cleanup().await?;
                result?;
                eprintln!("POSTGRES_CASE_COMPLETED {name}");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "live countdown scenario panicked")?
        .map_err(Into::into)
}

async fn scenario(harness: &Harness, busy: bool) -> TestResult {
    let recovery = if busy {
        prepare_current_session(harness).await?;
        None
    } else {
        let source = RecoverySource::start(harness).await?;
        prepare_owned_session(harness).await?;
        Some(source)
    };
    let deps = Dependencies::new()?;
    let world = deps.admitted.world_id;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let owner = deps.owner(harness, &authority);
    deps.initialize(&owner).await;
    owner
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(
        FreshAdmissionStore::from_root(harness.root.clone())
            .current_session(admitted.game_session_id)
            .await?,
    );
    owner.states.command_ingress.admit(admitted.game_session_id);
    select(&owner, &mut admitted, &[SAVE])?;
    let (_, pin) = crate::content::native_gameplay::test_support::activated_with_loot_tables(
        world,
        Some(include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )),
    );
    let room = pin.qualified_room();
    let server = room.compiled().server_digest();
    let client = room.compiled().client_digest();
    let frame = room.frame_binding().digest();
    sqlx::query("INSERT INTO game_control_scope_grants(control_role,world_id,channel_id,operation) VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(world.as_bytes().as_slice()).bind(owner.channel_id.as_bytes().as_slice())
        .execute(&harness.pool).await?;
    assert!(
        harness
            .root
            .record_content_activation(
                &crate::durability::content_activation::ContentActivationRequest {
                    world_id: world,
                    channel_id: owner.channel_id,
                    activation_sequence: 1,
                    previous_sequence: None,
                    server_artifact_digest: server,
                    client_artifact_digest: client,
                    frame_binding_digest: frame,
                }
            )
            .await?
    );
    e2e_mkt_rows::initialize_reset(harness, room).await?;

    // Only the countdown's independent, single-holder root sees the controlled clock.
    let clock = install_clock(harness).await?;
    let mut countdown = owner.clone();
    countdown.root = &clock;

    // TibiaWiki Server Save (https://tibia.fandom.com/wiki/Server_Save) specifies
    // a fixed local save time with the corresponding UTC shift at daylight saving.
    // The local Oteryn calendar is 06:00 Europe/Berlin.
    set_clock(harness, "2026-03-28 05:00:00+00").await?;
    let plan = clock
        .planned_world_reset(world)
        .await?
        .ok_or("planned reset across DST")?;
    let at = FIRST_RESET_AT;
    assert_eq!(plan.reset_at_unix_ms, at);
    assert_eq!(
        plan.reset_at_unix_ms - plan.database_now_unix_ms,
        23 * 3_600_000
    );
    set_clock(harness, "2026-03-29 03:54:59+00").await?;
    let stop = CancellationToken::new();
    let mut polling = std::pin::pin!(countdown.run_server_save_countdown(&stop));
    tokio::select! {
        result = wait_initial_read(harness) => result?,
        () = &mut polling => return Err("countdown stopped before its first read".into()),
    }

    let check = async {
        // Crystal 201189f8 data/scripts/globalevents/global_server_save.lua:22-34,42-51.
        let mut last_applied = admitted.continuity.server_sequence;
        for (minutes, instant) in [
            (5, "2026-03-29 03:55:00+00"),
            (4, "2026-03-29 03:56:00+00"),
            (3, "2026-03-29 03:57:00+00"),
            (2, "2026-03-29 03:58:00+00"),
            (1, "2026-03-29 03:59:00+00"),
        ] {
            let expected = ServerSaveCountdown {
                ending_epoch: 0,
                minutes_remaining: minutes,
            };
            set_clock(harness, instant).await?;
            wait_due(&owner, Some(expected)).await?;
            let due = owner.server_save_countdown().ok_or("published countdown")?;
            assert_eq!(due.reset_at_unix_ms, at);
            let frames = probe(&owner, &mut admitted).await?;
            let revision = u64::from(5 - minutes);
            assert_eq!(
                frames,
                (vec![revision], vec![(revision, revision + 1, expected)])
            );
            assert_eq!(admitted.continuity.server_save_sent, Some((at, minutes)));
            if minutes > 1 {
                last_applied = admitted.continuity.server_sequence;
            }
            if busy {
                let mut unsupported = deps.admitted;
                unsupported.first_entry = admitted.first_entry;
                unsupported.item_fence = admitted.item_fence;
                select(&owner, &mut unsupported, &[])?;
                assert_eq!(probe(&owner, &mut unsupported).await?, (vec![], vec![]));
                let holder = crate::gameplay_transport::fixture_checkout(clock.checkout_ready())?;
                wait_due(&owner, None).await?;
                assert_eq!(probe(&owner, &mut admitted).await?, (vec![1], vec![]));
                drop(holder);
                wait_due(&owner, Some(expected)).await?;
                assert_eq!(
                    owner
                        .server_save_countdown()
                        .ok_or("restored countdown")?
                        .reset_at_unix_ms,
                    at
                );
                assert_eq!(probe(&owner, &mut admitted).await?, (vec![1], vec![]));
                assert_eq!(harness.root.active_world_reset_epoch(world).await?, Some(0));
                return Ok::<_, Box<dyn std::error::Error>>(None);
            }
        }
        set_clock(harness, "2026-03-29 04:00:00+00").await?;
        let reset = e2e_mkt_rows::publish_reset(harness, room).await?;
        wait_due(&owner, None).await?;
        assert_eq!(probe(&owner, &mut admitted).await?, (vec![5], vec![]));

        assert_eq!(
            harness
                .root
                .finish_world_reset(&authority, &harness.node, &reset, room, room)
                .await
                .map_err(debug)?,
            None
        );
        let successor = fixture::registered_node(&harness.root, 2).await?;
        reset_fixture::replace(harness, world, owner.channel_id, &successor).await?;
        harness
            .root
            .revoke_node_registration(harness.node.fact())
            .await
            .map_err(debug)?;
        assert_eq!(
            harness
                .root
                .finish_world_reset(&authority, &successor, &reset, room, room)
                .await
                .map_err(debug)?,
            Some(1)
        );
        let store = FreshAdmissionStore::from_root(harness.root.clone());
        assert_eq!(
            store
                .current_session(admitted.game_session_id)
                .await?
                .session_state(),
            crate::foundation::GameSessionState::Terminal
        );
        assert_eq!(harness.root.active_world_event_epoch(world).await?, Some(1));

        // The peer lost the final notice. Trying to resume from its last applied
        // sequence cannot regain the terminal epoch-zero session.
        assert!(last_applied < admitted.continuity.server_sequence);
        let token = RecoverySource::token(92)?;
        let result = owner
            .resume(ResumeAttempt {
                game_session_id: admitted.game_session_id,
                recovery_material: token.as_bytes(),
                transport: crate::foundation::AuthenticatedTransportRefV1::decode(&[92; 16])
                    .map_err(debug)?,
                last_applied_server_sequence: last_applied,
                supported_capabilities: &[SAVE],
            })
            .await;
        assert!(
            matches!(result, Err(AdmissionRefusal::Rejected)),
            "{result:?}"
        );

        Ok(Some(successor))
    };
    let successor = tokio::select! {
        result = check => result?,
        () = &mut polling => return Err("countdown stopped before the assertions".into()),
    };
    stop.cancel();
    polling.await;
    if let (Some(successor), Some(recovery)) = (successor, recovery.as_ref()) {
        admit_next_epoch(harness, &authority, &successor, room, recovery, &clock).await?;
    }
    Ok(())
}

async fn admit_next_epoch(
    harness: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    node: &crate::durability::runtime_scope_assignment::NodeIncarnationProof,
    room: &crate::content::QualifiedNativeEntryRoom,
    recovery: &RecoverySource,
    clock: &DurabilityRoot,
) -> TestResult {
    use crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities;
    use oteryn_protocol_oteryn as wire;

    let deps = Dependencies::new()?;
    let mut owner = deps.owner_from(&harness.root, node, authority);
    let scope = RuntimeScopeRefV1::channel(owner.world_id, owner.channel_id);
    let current = harness
        .root
        .read_runtime_scope_assignment(scope)
        .await
        .map_err(debug)?
        .ok_or("replacement assignment")?;
    assert_eq!(current.holder, Some(node.fact()));
    assert_eq!(current.ownership_generation, 2);
    let issuance = harness
        .root
        .read_current_content_activation(owner.world_id, owner.channel_id)
        .await?
        .ok_or("reset content issuance")?;
    let start = room.entry_start();
    let pin = ChannelContentPin::from_activation(
        owner.world_id,
        issuance.activation_sequence,
        issuance.server_artifact_digest,
        issuance.client_artifact_digest,
        issuance.frame_binding_digest,
        room.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let runtime = Mutex::new(
        ChannelRuntimeV1::from_committed_assignment(
            owner.world_id,
            owner.channel_id,
            node.fact().node_id(),
            node.fact().registration_revision(),
            current.ownership_generation,
            current.source_revision,
            &current.decision_identity,
            2,
            pin,
        )
        .map_err(debug)?,
    );
    owner.runtime = (&runtime).into();
    owner.movement_cells = room.movement_cells().into();
    owner.evidence = &recovery.evidence;
    owner.reset_epoch = harness
        .root
        .active_world_event_epoch(owner.world_id)
        .await?
        .ok_or("active reset epoch")?;
    owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
        &[],
        scope,
        current.ownership_generation,
        "policy-1",
        owner.offered_capabilities(),
    )
    .map_err(debug)?;
    harness
        .root
        .claim_native_admission_source_custody(node)
        .await?;
    e2e_mkt_rows::publish_scope_ready(harness, node, scope, current.ownership_generation).await?;

    // A restarted countdown observes the plan before its first warning opens.
    set_clock(harness, "2026-03-30 03:54:59+00").await?;
    let mut countdown = owner.clone();
    countdown.root = clock;
    let stop = CancellationToken::new();
    let mut polling = std::pin::pin!(countdown.run_server_save_countdown(&stop));
    let check = async {
        wait_initial_read(harness).await?;
        let token = RecoverySource::fresh_token_for_generation(93, id(40), id(41), 2)?;
        let bootstrap = wire::encode_client_bootstrap(&wire::ClientBootstrapValue {
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&id(41)).map_err(debug)?,
            admission_material: token.as_bytes(),
            client_build_id: "w05a-reset-fresh",
            supported_capabilities: &[SAVE],
        })?;
        let (mut server, mut peer) = tokio::io::duplex(1 << 20);
        let mut admitted = admit_frame(
            &mut server,
            &bootstrap,
            &owner,
            &crate::gameplay_transport::SecureIdentifiers,
        )
        .await
        .map_err(debug)?;
        let reply = read_frame(&mut peer).await?;
        let envelope = decode_wire_envelope(&reply).map_err(debug)?;
        assert_eq!(envelope.message_type(), MessageType::ServerAccepted);
        let accepted = wire::decode_server_accepted(envelope.payload()).map_err(debug)?;
        assert_eq!(accepted.game_session_id, admitted.game_session_id);
        assert_eq!(accepted.selected_capabilities, [SAVE]);
        assert_ne!(admitted.game_session_id, deps.admitted.game_session_id);
        assert_eq!(admitted.continuity.server_save_sent, None);
        assert_eq!(owner.server_save_countdown(), None);

        set_clock(harness, "2026-03-30 03:55:00+00").await?;
        let next = ServerSaveCountdown {
            ending_epoch: 1,
            minutes_remaining: 5,
        };
        wait_due(&owner, Some(next)).await?;
        assert_eq!(
            owner
                .server_save_countdown()
                .ok_or("next countdown")?
                .reset_at_unix_ms,
            FIRST_RESET_AT + 86_400_000,
        );
        assert_eq!(
            probe_stream(&owner, &mut admitted, server, peer).await?,
            (vec![0], vec![(0, 1, next)]),
        );
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    tokio::select! {
        result = check => result?,
        () = &mut polling => return Err("replacement countdown stopped before admission".into()),
    }
    stop.cancel();
    polling.await;
    Ok(())
}

fn select(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    caps: &[u32],
) -> TestResult {
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), caps)
            .ok_or("countdown selection")?;
    Ok(())
}

async fn install_clock(harness: &Harness) -> TestResult<DurabilityRoot> {
    sqlx::raw_sql(
        "CREATE SCHEMA w05a_clock;
         CREATE TABLE w05a_clock.instant (value timestamptz NOT NULL, observed boolean NOT NULL DEFAULT false);
         INSERT INTO w05a_clock.instant(value) VALUES ('2026-03-28 05:00:00+00');
         CREATE FUNCTION w05a_clock.clock_timestamp() RETURNS timestamptz
         LANGUAGE sql VOLATILE AS $$ UPDATE w05a_clock.instant SET observed=true RETURNING value $$;",
    ).execute(&harness.pool).await?;
    let root = harness.independent_root()?;
    assert!(root.maintain_ready_once().await?);
    let mut holder = crate::gameplay_transport::fixture_checkout(root.checkout_ready())?;
    sqlx::query("SET search_path TO w05a_clock, pg_catalog, public")
        .execute(&mut *holder)
        .await?;
    drop(holder);
    root.await_ready().await?;
    Ok(root)
}

async fn set_clock(harness: &Harness, time: &str) -> TestResult {
    sqlx::query("UPDATE w05a_clock.instant SET value=$1::text::timestamptz,observed=false")
        .bind(time)
        .execute(&harness.pool)
        .await?;
    Ok(())
}

async fn wait_initial_read(harness: &Harness) -> TestResult {
    tokio::time::timeout(DEADLINE, async {
        loop {
            if sqlx::query_scalar::<_, bool>("SELECT observed FROM w05a_clock.instant")
                .fetch_one(&harness.pool)
                .await?
            {
                return Ok::<(), sqlx::Error>(());
            }
            tokio::task::yield_now().await;
        }
    })
    .await??;
    Ok(())
}

async fn wait_due(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    expected: Option<ServerSaveCountdown>,
) -> TestResult {
    tokio::time::timeout(DEADLINE, async {
        while owner.server_save_countdown().map(|due| due.notice) != expected {
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| {
        format!(
            "expected countdown {expected:?}, got {:?}",
            owner.server_save_countdown()
        )
    })?;
    Ok(())
}

type WireCountdown = (Vec<u64>, Vec<(u64, u64, ServerSaveCountdown)>);

async fn probe(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult<WireCountdown> {
    let (server, peer) = tokio::io::duplex(1 << 20);
    probe_stream(owner, admitted, server, peer).await
}

async fn probe_stream(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    mut server: tokio::io::DuplexStream,
    mut peer: tokio::io::DuplexStream,
) -> TestResult<WireCountdown> {
    let end = tokio::time::timeout(
        DEADLINE,
        serve_admitted(
            &mut server,
            *admitted,
            owner,
            LivenessPolicy {
                interval: Duration::from_millis(250),
                missed_limit: 3,
            },
        ),
    )
    .await?;
    *admitted = match end {
        ConnectionEnd::AdmittedThenControlLost(served) => served,
        other => return Err(format!("countdown probe ended {other:?}").into()),
    };
    drop(server);
    let (mut snapshots, mut deltas) = (Vec::new(), Vec::new());
    loop {
        let frame = match read_frame(&mut peer).await {
            Ok(frame) => frame,
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(error) => return Err(error.into()),
        };
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            MessageType::SnapshotChunk => {
                let (_, domains) = decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
                for domain in domains {
                    if domain.domain_id == STATE_DOMAIN_SERVER_SAVE_COUNTDOWN {
                        snapshots.push(domain.revision);
                    }
                }
            }
            MessageType::StateDelta => {
                let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                if delta.domain_id == STATE_DOMAIN_SERVER_SAVE_COUNTDOWN {
                    deltas.push((
                        delta.base_revision,
                        delta.new_revision,
                        decode_server_save_countdown(delta.payload).map_err(debug)?,
                    ));
                }
            }
            _ => {}
        }
    }
    Ok((snapshots, deltas))
}
