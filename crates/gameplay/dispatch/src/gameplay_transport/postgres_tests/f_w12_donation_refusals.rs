use super::antidup::totals;
use super::cyclopedia_fixtures::support;
use super::fixture::{Harness, debug};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session};
use super::nx4_npc_presence_fixtures::with_harness;
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition, NodeId};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::guild_intent::GuildReply;
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, cyclopedia as wire, decode_wire_envelope,
    encode_client_command,
};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

#[test]
fn invalid_outside_stale_and_overflowing_donations_preserve_durable_value() -> TestResult {
    postgres_case(Case::Refusals)
}

#[test]
fn successor_replays_unread_donation_ack_and_fences_predecessor() -> TestResult {
    postgres_case(Case::LostAck)
}

#[test]
fn concurrent_selection_and_donation_preserve_winning_epoch_balance() -> TestResult {
    postgres_case(Case::SelectionRace)
}

#[test]
fn discovery_speed_boundaries_change_the_routed_step_wait() -> TestResult {
    postgres_case(Case::Speed)
}

#[derive(Clone, Copy)]
enum Case {
    Refusals,
    LostAck,
    SelectionRace,
    Speed,
}

impl Case {
    fn name(self) -> &'static str {
        match self {
            Self::Refusals => {
                "invalid_outside_stale_and_overflowing_donations_preserve_durable_value"
            }
            Self::LostAck => "successor_replays_unread_donation_ack_and_fences_predecessor",
            Self::Speed => "discovery_speed_boundaries_change_the_routed_step_wait",
            Self::SelectionRace => {
                "concurrent_selection_and_donation_preserve_winning_epoch_balance"
            }
        }
    }
}

fn postgres_case(case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(case.name(), move || scenario(case))
}

fn donation(amount: u32) -> [u8; 9] {
    let mut payload = [4, 1, 0, 0, 0, 0, 0, 0, 0];
    payload[5..].copy_from_slice(&amount.to_le_bytes());
    payload
}

async fn pool(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT pool FROM game_world_cyclopedia WHERE area_id=1")
            .fetch_one(&h.pool)
            .await?,
    )
}

fn scenario(case: Case) -> TestResult {
    reset();
    with_harness("f_w12_donation_refusals", true, async |h| {
        let recovery = if matches!(case, Case::LostAck) {
            let source = RecoverySource::start(h).await?;
            prepare_owned_session(h).await?;
            Some(source)
        } else {
            prepare_current_session(h).await?;
            None
        };
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, activation_pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let generation = controller.active().ok_or("active generation")?;
        let world = support::world_with_subareas(&deps, generation, matches!(case, Case::Speed))?;
        let cells = world
            .movement_cells(activation_pin.qualified_room().movement_cells())
            .map_err(debug)?;
        support::seed(h, world.base().digest()).await?;
        // Map-only seed digests are replaced by the actual runtime's artifacts for STEP.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE game_world_reset_epochs SET server_digest=$1,client_digest=$2,frame_digest=$3",
        )
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(activation_pin.frame_binding().digest().as_slice())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        let combat_room = activation_pin
            .qualified_room()
            .bundle_view(
                cells.clone(),
                activation_pin.frame_binding().digest(),
                world.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: 1,
                    y: 0,
                    floor: 7,
                },
            )
            .ok_or("Cyclopedia combat room")?;
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            activation_pin.frame_binding().digest(),
            world.map_revision_digest(),
            (1, 0, 7),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            NodeId::decode(&super::fixture::id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            4,
            pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(h, &authority);
        owner.movement_cells = (&cells).into();
        owner.rooms = crate::gameplay_transport::composed_test_owner::test_rooms(None, Some(&combat_room));
        owner.active_generation = Some(generation);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        deps.initialize(&owner).await;
        assert!(
            owner.cyclopedia_available(),
            "authored area must be admitted"
        );
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?
                .0;
        owner
            .runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                deps.admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        let offers = crate::gameplay_transport::cyclopedia::offered(
            owner.offered_capabilities(),
            owner.cyclopedia_available(),
        );
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(&offers, &[4, 6, 57]).ok_or("capability selection")?;

        let command = admitted.continuity.next_command_id;
        let (status, _) = support::exchange(
            &owner,
            &mut admitted,
            command,
            wire::COMMAND_TYPE_CYCLOPEDIA_QUERY,
            &[],
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        match case {
            Case::Refusals => verify_refusals(h, &owner, &deps, admitted).await?,
            Case::LostAck => replay_after_lost_ack(h, &owner, admitted).await?,
            Case::SelectionRace => {
                selection_and_donation_preserve_winning_epoch(h, &mut owner, admitted).await?
            }
            Case::Speed => {
                sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
                    .bind(super::fixture::id(42).as_slice()).bind(super::fixture::id(43).as_slice())
                    .execute(&h.pool).await?;
                sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                    .bind(super::fixture::id(42).as_slice()).bind(super::fixture::id(43).as_slice())
                    .bind(generation.identity().server_artifact_digest().as_slice())
                    .bind(generation.identity().client_artifact_digest().as_slice())
                    .bind(activation_pin.frame_binding().digest().as_slice())
                    .execute(&h.pool).await?;
                let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
                h.root
                    .initialize_admission_equipment(
                        &authority,
                        &h.node,
                        &admitted.item_fence.ok_or("item fence")?,
                        generation.identity().server_artifact_digest(),
                        fresh.operation(),
                    )
                    .await
                    .map_err(debug)?;
                verify_speed_and_record_frames(h, &mut owner, &deps, admitted).await?;
            }
        }
        eprintln!("POSTGRES_CASE_COMPLETED {}", case.name());
        Ok(())
    })
}

async fn verify_refusals(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    mut admitted: AdmittedSession,
) -> TestResult {
    let original = totals(&h.pool).await?;
    assert_eq!(pool(h).await?, 0);
    for amount in [0, 10_000_001, u32::MAX] {
        let command = admitted.continuity.next_command_id;
        let refused = support::exchange(
            owner,
            &mut admitted,
            command,
            wire::COMMAND_TYPE_CYCLOPEDIA_INTENT,
            &donation(amount),
        )
        .await?;
        assert_eq!(
            refused,
            (CommandStatus::Rejected, vec![]),
            "amount {amount}"
        );
        assert_eq!(totals(&h.pool).await?, original);
        assert_eq!(pool(h).await?, 0);
    }

    // The fixture's row 8 has walkable tiles outside the admitted area mask.
    for destination in [8, 0] {
        place_at(
            owner,
            deps,
            MovementLocalPosition {
                x: 20,
                y: destination,
                floor: 7,
            },
        )
        .await?;
        if destination == 8 {
            let command = admitted.continuity.next_command_id;
            let refused = support::exchange(
                owner,
                &mut admitted,
                command,
                wire::COMMAND_TYPE_CYCLOPEDIA_INTENT,
                &donation(15),
            )
            .await?;
            assert_eq!(refused, (CommandStatus::Rejected, vec![]), "outside area");
            assert_eq!(totals(&h.pool).await?, original);
            assert_eq!(pool(h).await?, 0);
        }
    }

    // Seed an already selected epoch so the next valid fee would overflow the pool.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_world_cyclopedia SET pool=$1 WHERE area_id=1")
        .bind(i64::MAX)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    assert!(
        matches!(
            owner
                .cyclopedia_command(
                    admitted,
                    admitted.continuity.next_command_id,
                    wire::COMMAND_TYPE_CYCLOPEDIA_INTENT,
                    &donation(15)
                )
                .await,
            GuildReply::Unavailable
        ),
        "overflow must never acknowledge a fee"
    );
    assert_eq!(totals(&h.pool).await?, original);
    assert_eq!(pool(h).await?, i64::MAX);

    sqlx::query("INSERT INTO game_world_reset_epochs SELECT world_id,1,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month FROM game_world_reset_epochs WHERE reset_epoch=0").execute(&h.pool).await?;
    sqlx::query("UPDATE game_world_reset_active SET reset_epoch=1")
        .execute(&h.pool)
        .await?;
    let command = admitted.continuity.next_command_id;
    let refused = support::exchange(
        owner,
        &mut admitted,
        command,
        wire::COMMAND_TYPE_CYCLOPEDIA_INTENT,
        &donation(15),
    )
    .await?;
    assert_eq!(refused, (CommandStatus::Rejected, vec![]), "stale epoch");
    assert_eq!(totals(&h.pool).await?, original);
    assert_eq!(pool(h).await?, i64::MAX);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_fee_burns WHERE cause_kind=4")
            .fetch_one(&h.pool)
            .await?,
        0
    );
    Ok(())
}

async fn place_at(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    target: MovementLocalPosition,
) -> TestResult {
    let mut runtime = owner.runtime.lock().await;
    let mut movement = runtime.borrow_movement_position();
    let mut position = movement.read(deps.actor).map_err(debug)?;
    while position.position() != target {
        let at = position.position();
        let next = if at.x != target.x {
            MovementLocalPosition {
                x: at.x + (target.x - at.x).signum(),
                ..at
            }
        } else {
            MovementLocalPosition {
                y: at.y + (target.y - at.y).signum(),
                ..at
            }
        };
        position = movement.commit_cardinal(position, next).map_err(debug)?;
    }
    Ok(())
}

async fn discard_donation_reply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<AdmittedSession> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let command = admitted.continuity.next_command_id;
    let serving = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
    let driving = async {
        loop {
            let frame = read_frame(&mut client).await?;
            let header = decode_wire_envelope(&frame).map_err(debug)?;
            if header.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        let frame = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id: command,
                command_type: wire::COMMAND_TYPE_CYCLOPEDIA_INTENT,
                payload: &donation(15),
            },
        )
        .map_err(debug)?;
        write_frame(&mut client, &frame).await?;
        // Half-close writes while keeping the read buffer alive. The application never
        // reads the donation acknowledgement from this transport.
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, submitted) = tokio::time::timeout(
        Duration::from_secs(30),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    submitted?;
    let ConnectionEnd::AdmittedThenDisconnected(current) = end else {
        return Err(format!("donation transport ended as {end:?}").into());
    };
    assert_eq!(current.continuity.next_command_id, command + 1);
    Ok(current)
}

async fn replay_after_lost_ack(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    before: AdmittedSession,
) -> TestResult {
    let command = before.continuity.next_command_id;
    let disconnected = discard_donation_reply(owner, before).await?;
    let stored: Vec<u8> = sqlx::query_scalar(
        "SELECT result FROM game_character_cyclopedia_receipts WHERE command_id=$1",
    )
    .bind(i64::try_from(command)?)
    .fetch_one(&h.pool)
    .await?;
    let committed = wire::decode_retained_result(&stored).map_err(debug)?;
    assert_eq!((committed.code, committed.pool), (0, 15));
    assert_eq!(pool(h).await?, 15);
    let once = totals(&h.pool).await?;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT balance FROM game_account_bank_balances")
            .fetch_one(&h.pool)
            .await?,
        990
    );

    assert_eq!(
        owner
            .lose_control_for_cause(disconnected, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    let token = RecoverySource::token(83)?;
    let mut successor = resume_same_session(
        owner,
        disconnected.game_session_id,
        &token,
        83,
        disconnected.continuity.selected_capabilities.as_slice(),
    )
    .await?;
    assert_eq!(
        successor.continuity.connection_generation,
        before.continuity.connection_generation + 1
    );
    assert_eq!(successor.continuity.next_command_id, command + 1);

    assert!(
        matches!(
            owner
                .cyclopedia_command(
                    disconnected,
                    command + 1,
                    wire::COMMAND_TYPE_CYCLOPEDIA_INTENT,
                    &donation(15)
                )
                .await,
            GuildReply::Rejected
        ),
        "the predecessor cannot charge after the successor takes over"
    );
    let (status, bytes) = support::exchange(
        owner,
        &mut successor,
        command,
        wire::COMMAND_TYPE_CYCLOPEDIA_INTENT,
        &donation(15),
    )
    .await?;
    assert_eq!(status, CommandStatus::DuplicateReplay);
    assert_eq!(wire::decode_result(&bytes).map_err(debug)?, committed);
    assert_eq!(totals(&h.pool).await?, once);
    assert_eq!(pool(h).await?, 15);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_fee_burns WHERE cause_kind=4")
            .fetch_one(&h.pool)
            .await?,
        1
    );
    Ok(())
}

async fn selection_and_donation_preserve_winning_epoch(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
) -> TestResult {
    use oteryn_protocol_oteryn::cyclopedia::decode_result;

    // The preceding day's pool needs fifteen gold to cross the selection threshold.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_world_cyclopedia SET pool=9999995 WHERE area_id=1")
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let command = admitted.continuity.next_command_id;
    let (status, bytes) = support::exchange_inventory(
        owner,
        &mut admitted,
        command,
        wire::COMMAND_TYPE_CYCLOPEDIA_INTENT,
        &donation(15),
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    let paid = decode_result(&bytes).map_err(debug)?;
    assert_eq!((paid.code, paid.pool, paid.epoch), (0, 10_000_010, 0));
    let charged = totals(&h.pool).await?;

    sqlx::query("INSERT INTO game_world_reset_epochs SELECT world_id,1,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month FROM game_world_reset_epochs WHERE reset_epoch=0").execute(&h.pool).await?;
    sqlx::query("UPDATE game_world_reset_active SET reset_epoch=1")
        .execute(&h.pool)
        .await?;
    owner.reset_epoch = 1;

    // Both callers start before either completes. Donation also prepares the epoch
    // if it wins the lane, so both possible orders must give the same result.
    let command = admitted.continuity.next_command_id;
    let payload = donation(15);
    let session = admitted.game_session_id;
    let (selection, reply) = tokio::join!(
        async {
            let budget =
                crate::gameplay_transport::AdmissionRetryBudget::for_root(&session, &h.root);
            budget
                .retry_until(async || owner.initialize_cyclopedia_respawn().await.is_ok())
                .await
        },
        support::exchange(
            owner,
            &mut admitted,
            command,
            wire::COMMAND_TYPE_CYCLOPEDIA_INTENT,
            &payload
        ),
    );
    assert!(selection, "the World startup must finish selection");
    let (status, bytes) = reply?;
    assert_eq!(status, CommandStatus::Accepted);
    let map = decode_result(&bytes).map_err(debug)?;
    assert_eq!(
        (map.code, map.pool, map.epoch, map.improved),
        (7, 10, 1, true)
    );
    let winner: (i64, i64) = sqlx::query_as(
        "SELECT area_id,pool_before FROM game_world_cyclopedia_epochs WHERE epoch=1 AND donation_winner",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(winner, (1, 10_000_010));
    assert_eq!(pool(h).await?, 10);
    assert_eq!(totals(&h.pool).await?, charged);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_fee_burns WHERE cause_kind=4")
            .fetch_one(&h.pool)
            .await?,
        1
    );
    Ok(())
}

async fn verify_speed_and_record_frames(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    mut admitted: AdmittedSession,
) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};

    // Tibia news 8834 gives the +100 to +195 speed envelope.
    // https://www.tibia.com/news/?id=8834&subtopic=newsarchive
    // The owner interpolation in content/cyclopedia/discovery-speed.json floors
    // intermediate increments. This fixture has two regions with subareas, but region 4's
    // only subarea has no admitted tile: `cyclopedia::discoverable_subareas` keeps it out of
    // the roster (#4078), so region 1 alone is the whole roster and earns the maximum.
    // The STEP waits use 150-speed test terrain and Canary 04b83b51
    // creature.hpp:76-78,1061-1067 (the source cited by step_speed_v1.json).
    for (completed, bonus, wait_ms) in [(0, 0u16, 550), (1, 195, 250), (2, 195, 250)] {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        let progress = serde_json::json!({
            "legacy": {"discovered": false, "exploration": null},
            "subareas": {
                "2": {"discovered": completed >= 1, "exploration": null},
                "3": {"discovered": completed >= 1, "exploration": null},
                "5": {"discovered": completed == 2, "exploration": null}
            }
        });
        sqlx::query("UPDATE game_character_cyclopedia SET progress=$1")
            .bind(progress)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        let command = admitted.continuity.next_command_id;
        let (status, bytes) = support::exchange(
            owner,
            &mut admitted,
            command,
            wire::COMMAND_TYPE_CYCLOPEDIA_SPEED_QUERY,
            &[],
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(bytes, bonus.to_le_bytes());

        place_at(
            owner,
            deps,
            MovementLocalPosition {
                x: 20,
                y: 7,
                floor: 7,
            },
        )
        .await?;
        owner.clock_origin -= Duration::from_secs(2);
        deps.initialize(owner).await;
        super::maintain_ready(owner.root).await?;
        let (step, actual_wait) =
            crate::gameplay_transport::connection::regression_routed_step_with_wait(
                owner,
                admitted,
                deps.actor,
                StepDirection::East,
            )
            .await?;
        assert_eq!(step.disposition, StepDisposition::Moved);
        assert_eq!(actual_wait, wait_ms, "completed regions: {completed}");
    }

    let mut fence = crate::gameplay_transport::character_gameplay_fence::current(
        owner,
        admitted.game_session_id,
        false,
    )
    .await
    .ok_or("current gameplay fence")?;
    let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
    fence.expected_character_revision = slot
        .cursor(owner.root, owner.character)
        .await
        .map_err(debug)?;
    // Two completed regions out of three: 100 + floor(95 / 2) = 147.
    let midpoint = owner
        .root
        .read_cyclopedia_speed(
            owner.character,
            owner.holder,
            fence,
            &[(1, 2), (1, 3), (4, 5), (6, 6)],
            Some(1),
        )
        .await
        .map_err(debug)?;
    assert_eq!(midpoint, (147, 147));
    let outside = owner
        .root
        .read_cyclopedia_speed(
            owner.character,
            owner.holder,
            fence,
            &[(1, 2), (1, 3), (4, 5), (6, 6)],
            None,
        )
        .await
        .map_err(debug)?;
    assert_eq!(outside, (147, 0));
    drop(slot);

    for (label, kind, payload) in [
        ("exploration", wire::COMMAND_TYPE_CYCLOPEDIA_QUERY, vec![]),
        ("speed", wire::COMMAND_TYPE_CYCLOPEDIA_SPEED_QUERY, vec![]),
        (
            "donation",
            wire::COMMAND_TYPE_CYCLOPEDIA_INTENT,
            donation(15).to_vec(),
        ),
        (
            "reset",
            wire::COMMAND_TYPE_CYCLOPEDIA_INTENT,
            vec![2, 1, 0, 0, 0, 0, 0, 0, 0],
        ),
        (
            "reset_speed",
            wire::COMMAND_TYPE_CYCLOPEDIA_SPEED_QUERY,
            vec![],
        ),
    ] {
        let command = admitted.continuity.next_command_id;
        let frame = support::exchange_frame(owner, &mut admitted, command, kind, &payload).await?;
        let header = decode_wire_envelope(&frame).map_err(debug)?;
        let result =
            oteryn_protocol_oteryn::decode_command_result(header.payload()).map_err(debug)?;
        assert_eq!(result.status, CommandStatus::Accepted);
        if kind == wire::COMMAND_TYPE_CYCLOPEDIA_SPEED_QUERY {
            assert_eq!(
                result.payload,
                if label == "speed" { 195u16 } else { 0u16 }.to_le_bytes()
            );
        } else {
            let map = wire::decode_result(result.payload).map_err(debug)?;
            assert_eq!(map.code, 0, "{label}");
            assert_eq!(map.pool, if label == "exploration" { 0 } else { 15 });
            assert_eq!(map.discovered, label != "reset");
        }
        eprintln!("POSTGRES_W12_FRAME {label} {frame:02x?}");
    }
    Ok(())
}
