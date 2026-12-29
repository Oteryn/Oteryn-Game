use std::time::Duration;

use oteryn_protocol_oteryn::cyclopedia_tracker::{
    CAPABILITY_CYCLOPEDIA_TRACKER_V1, COMMAND_TYPE_BESTIARY_TRACKER, TrackerAction, TrackerRequest,
    TrackerSnapshot,
};

use super::fixture::{Harness, debug};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::ConnectionGeneration;
use crate::gameplay_transport::connection::{AdmittedSession, FreshAdmissionAuthority};
use crate::gameplay_transport::{ComposedFreshAdmission, character_gameplay_fence};

const RAT: &str = "oteryn:creature.rat";
const BEAR: &str = "oteryn:creature.bear";

#[test]
fn bestiary_tracker_rejects_stale_generation_without_removing_membership() -> TestResult {
    refusal_case(
        "bestiary_tracker_rejects_stale_generation_without_removing_membership",
        async |owner, admitted, _| {
            let mut stale = admitted;
            let mut fence = stale.item_fence.ok_or("item fence")?;
            // Keep the local envelope and fence consistent so the durable generation check runs.
            fence.connection_generation = ConnectionGeneration::new(2).map_err(debug)?;
            stale.item_fence = Some(fence);
            stale.continuity.connection_generation = fence.connection_generation.get();
            assert_eq!(remove_rat(owner, stale).await, None);
            Ok(())
        },
    )
}

#[test]
fn bestiary_tracker_rejects_when_write_lane_is_unavailable() -> TestResult {
    refusal_case(
        "bestiary_tracker_rejects_when_write_lane_is_unavailable",
        async |owner, admitted, _| {
            let lane = owner.spell_lane.try_acquire().ok_or("hold write lane")?;
            let deadline = tokio::time::Instant::now() + Duration::from_millis(300);
            let reply = tokio::time::timeout(
                Duration::from_secs(5),
                crate::durability::with_holder_deadline(deadline, remove_rat(owner, admitted)),
            )
            .await?;
            assert_eq!(reply, None);
            drop(lane);
            Ok(())
        },
    )
}

#[test]
fn bestiary_tracker_rejects_failed_commit_and_retains_membership() -> TestResult {
    refusal_case(
        "bestiary_tracker_rejects_failed_commit_and_retains_membership",
        async |owner, admitted, harness| {
            // A deferred constraint trigger fails at commit, after DELETE and readback.
            sqlx::raw_sql(
                "CREATE FUNCTION deny_tracker_delete() RETURNS trigger LANGUAGE plpgsql AS
                 $$ BEGIN RAISE EXCEPTION 'tracker delete fixture rejects commit'; END $$;
                 CREATE CONSTRAINT TRIGGER deny_tracker_delete
                 AFTER DELETE ON game_character_cyclopedia_tracker
                 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
                 EXECUTE FUNCTION deny_tracker_delete();",
            )
            .execute(&harness.pool)
            .await?;
            assert_eq!(remove_rat(owner, admitted).await, None);
            Ok(())
        },
    )
}

async fn remove_rat(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> Option<TrackerSnapshot> {
    change(owner, admitted, TrackerAction::Remove, RAT).await
}

fn refusal_case(
    name: &'static str,
    refuse: impl AsyncFnOnce(
        &ComposedFreshAdmission<'_, '_, '_>,
        AdmittedSession,
        &Harness,
    ) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    tracker_case(name, false, async move |owner, admitted, harness| {
        let before = change(owner, admitted, TrackerAction::Add, RAT)
            .await
            .ok_or("initial tracker add")?;
        assert_eq!(before.entries.len(), 1);
        assert_eq!(before.entries[0].creature_key, RAT);

        refuse(owner, admitted, harness).await?;
        super::maintain_ready(owner.root).await?;

        let after = owner
            .cyclopedia_tracker(
                admitted,
                COMMAND_TYPE_BESTIARY_TRACKER,
                TrackerRequest::Read,
            )
            .await?;
        assert_eq!(after.as_ref(), Some(&before));
        let keys: Vec<String> = sqlx::query_scalar(
            "SELECT creature_key FROM game_character_cyclopedia_tracker WHERE tracker_kind = 1",
        )
        .fetch_all(&harness.pool)
        .await?;
        assert_eq!(keys, [RAT]);

        Ok(())
    })
}

fn tracker_case(
    name: &'static str,
    recover: bool,
    exercise: impl AsyncFnOnce(
        &ComposedFreshAdmission<'_, '_, '_>,
        AdmittedSession,
        &Harness,
    ) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async(async move |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "f_p22a_tracker", recover, false).await?;
        let recovery = if recover {
            let source = super::house_transfer_fixtures::RecoverySource::start(&harness).await?;
            super::house_transfer_fixtures::prepare_owned_session(&harness).await?;
            Some(source)
        } else {
            prepare_current_session(&harness).await?;
            None
        };
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let (controller, _) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                deps.admitted.world_id,
                None,
            );
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(controller.active().ok_or("active content")?);
        let mut admitted = deps.admitted;
        if let Some(source) = &recovery {
            owner.evidence = &source.evidence;
            deps.initialize(&owner).await;
            deps.runtime
                .lock()
                .await
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            admitted.first_entry =
                crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
            admitted.continuity.selected_capabilities =
                crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                    crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                    &[CAPABILITY_CYCLOPEDIA_TRACKER_V1],
                )
                .ok_or("tracker capability")?;
            owner.states.command_ingress.admit(admitted.game_session_id);
        }
        admitted.item_fence = Some(
            character_gameplay_fence::current(&owner, admitted.game_session_id, false)
                .await
                .ok_or("current item fence")?
                .item_fence(),
        );
        exercise(&owner, admitted, &harness).await?;

        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

#[test]
fn bestiary_tracker_preserves_donor_thresholds_name_order_and_fifty_entry_cap() -> TestResult {
    tracker_case(
        "bestiary_tracker_preserves_donor_thresholds_name_order_and_fifty_entry_cap",
        false,
        async |owner, admitted, _| {
            // Crystal 201189f8, src/server/network/protocol/protocolgame.cpp:3197-3200
            // serializes the first, second and final unlocks in that order. Its tracker
            // set has no display order; Oteryn's tracker v1 Snapshot contract sorts by key.
            let expected = [
                ("oteryn:creature.bear", [25, 250, 500]), // data-global/monster/mammals/bear.lua:17-22
                // data-global/monster/quests/soul_war/normal_monsters/brachiodemon.lua:17-22
                ("oteryn:creature.brachiodemon", [200, 2000, 5000]),
                ("oteryn:creature.demon", [100, 1000, 2500]), // data-global/monster/demons/demon.lua:17-22
                ("oteryn:creature.dragon", [50, 500, 1000]), // data-global/monster/dragons/dragon.lua:22-27
                ("oteryn:creature.midnight_panther", [2, 3, 5]), // data-global/monster/magicals/midnight_panther.lua:17-22
                (RAT, [10, 100, 250]), // data-global/monster/mammals/rat.lua:21-26
            ];
            for (key, _) in expected.into_iter().rev() {
                change(owner, admitted, TrackerAction::Add, key)
                    .await
                    .ok_or_else(|| format!("tracker add refused for {key}"))?;
            }
            let actual = read_tracker(owner, admitted).await?;
            assert_eq!(
                actual
                    .entries
                    .iter()
                    .map(|entry| (entry.creature_key.as_str(), entry.thresholds))
                    .collect::<Vec<_>>(),
                expected
            );

            // https://tibia.fandom.com/wiki/Cyclopedia#Bestiary (revision 1150704).
            const CAP: usize = 50;
            let native = owner
                .active_generation
                .and_then(|generation| generation.native_gameplay())
                .ok_or("native creature data")?;
            let candidates: Vec<_> = native
                .creature_profiles()
                .records
                .iter()
                .map(|record| record.profile.target.key.as_str())
                .filter(|key| !expected.iter().any(|(used, _)| used == key))
                .filter(|key| {
                    owner.reward_table().row(key).is_ok_and(|row| {
                        row.race
                            .as_ref()
                            .is_some_and(|race| race.kill_thresholds().len() == 3)
                    })
                })
                .take(CAP - expected.len() + 1)
                .collect();
            assert_eq!(candidates.len(), CAP - expected.len() + 1);
            let (overflow, fill) = candidates.split_last().ok_or("cap candidates")?;
            for key in fill {
                change(owner, admitted, TrackerAction::Add, key)
                    .await
                    .ok_or_else(|| format!("tracker add refused before the cap for {key}"))?;
            }
            let full = read_tracker(owner, admitted).await?;
            assert_eq!(full.entries.len(), CAP);
            assert!(
                change(owner, admitted, TrackerAction::Add, overflow)
                    .await
                    .is_none()
            );
            assert_eq!(read_tracker(owner, admitted).await?, full);
            Ok(())
        },
    )
}

async fn change(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    action: TrackerAction,
    creature_key: &str,
) -> Option<TrackerSnapshot> {
    owner
        .cyclopedia_tracker(
            admitted,
            COMMAND_TYPE_BESTIARY_TRACKER,
            TrackerRequest::Change {
                action,
                creature_key: creature_key.to_owned(),
            },
        )
        .await
        .ok()
        .flatten()
}

async fn read_tracker(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<TrackerSnapshot> {
    owner
        .cyclopedia_tracker(
            admitted,
            COMMAND_TYPE_BESTIARY_TRACKER,
            TrackerRequest::Read,
        )
        .await?
        .ok_or_else(|| "read Bestiary tracker".into())
}

#[test]
fn bestiary_tracker_replays_add_and_remove_after_commit_ack_is_lost() -> TestResult {
    tracker_case(
        "bestiary_tracker_replays_add_and_remove_after_commit_ack_is_lost",
        true,
        replay_after_lost_ack,
    )
}

async fn replay_after_lost_ack(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    harness: &Harness,
) -> TestResult {
    use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
    use crate::gameplay_transport::connection::{
        ConnectionEnd, ControlLossResult, IDLE_LIVENESS, serve_admitted,
    };

    let row = owner.reward_table().row(RAT).map_err(debug)?;
    let race = row.race.as_ref().ok_or("rat Bestiary race")?;
    super::charm_progression_fixtures::seed(harness, &[race]).await?;
    let original = change(owner, admitted, TrackerAction::Add, BEAR)
        .await
        .ok_or("track bear before disconnect")?;
    assert_eq!(original.entries.len(), 1);
    assert_eq!(original.entries[0].creature_key, BEAR);
    super::maintain_ready(owner.root).await?;

    // This table records actual committed row changes, including across transactions.
    sqlx::raw_sql(
        "CREATE TABLE tracker_changes (operation text NOT NULL);
         CREATE FUNCTION record_tracker_change() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER
         SET search_path = pg_catalog, public AS
         $$ BEGIN INSERT INTO public.tracker_changes VALUES (TG_OP); RETURN NULL; END $$;
         CREATE TRIGGER tracker_changes AFTER INSERT OR UPDATE OR DELETE ON game_character_cyclopedia_tracker
         FOR EACH ROW EXECUTE FUNCTION record_tracker_change();",
    )
    .execute(&harness.pool)
    .await?;

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serve = async {
        let result = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        result
    };
    let cut_after_commit = async {
        assert_eq!(join_bestiary(&mut client).await?, original);
        send_tracker_change(&mut client, admitted, 0, TrackerAction::Add).await?;
        // Do not read the result. The audit row becomes visible only after the add commits.
        loop {
            if tracker_changes(harness).await? == ["INSERT"] {
                drop(client);
                return TestResult::Ok(());
            }
            tokio::task::yield_now().await;
        }
    };
    let command = crate::foundation::CommandRef::new(
        admitted.game_session_id,
        crate::foundation::CommandId::new(admitted.continuity.next_command_id).map_err(debug)?,
    );
    let (ended, reached) = crate::durability::with_store_commit_ack_loss_at(
        "durability/cyclopedia_tracker.rs",
        crate::durability::observe_store_command_commit(
            command,
            |_| {},
            tokio::time::timeout(
                Duration::from_secs(30),
                super::fixture::join_two(serve, cut_after_commit),
            ),
        ),
    )
    .await;
    assert!(reached, "lost the tracker write COMMIT acknowledgment");
    let (ended, cut) = ended?;
    cut?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = ended else {
        return Err(format!("expected disconnected tracker transport, got {ended:?}").into());
    };
    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    super::maintain_ready(owner.root).await?;
    let resumed = resume_same_session(
        owner,
        lost.game_session_id,
        &RecoverySource::token(81)?,
        81,
        &[CAPABILITY_CYCLOPEDIA_TRACKER_V1],
    )
    .await?;
    assert_eq!(resumed.game_session_id, lost.game_session_id);
    assert_eq!(
        resumed.continuity.connection_generation,
        lost.continuity.connection_generation + 1
    );
    assert!(remove_rat(owner, lost).await.is_none());
    assert_eq!(tracker_changes(harness).await?, ["INSERT"]);
    super::maintain_ready(owner.root).await?;

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serve = async {
        let result = serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS).await;
        drop(server);
        result
    };
    let replay = async {
        let retained = join_bestiary(&mut client).await?;
        assert_eq!(retained.entries.len(), 2);
        assert_eq!(retained.entries[0], original.entries[0]);
        assert_eq!(retained.entries[1].creature_key, RAT);
        assert_eq!(retained.entries[1].kill_count, 250);
        assert!(retained.entries[1].completed);
        for (offset, action) in [
            TrackerAction::Add,
            TrackerAction::Remove,
            TrackerAction::Remove,
        ]
        .into_iter()
        .enumerate()
        {
            let id =
                send_tracker_change(&mut client, resumed, u64::try_from(offset)?, action).await?;
            let reply = read_tracker_reply(&mut client, id).await?;
            if action == TrackerAction::Add {
                assert_eq!(reply, retained);
                assert_eq!(tracker_changes(harness).await?, ["INSERT"]);
            } else {
                assert_eq!(reply, original);
                assert_eq!(tracker_changes(harness).await?, ["INSERT", "DELETE"]);
            }
        }
        drop(client);
        TestResult::Ok(())
    };
    let (ended, replayed) = tokio::time::timeout(
        Duration::from_secs(30),
        super::fixture::join_two(serve, replay),
    )
    .await?;
    replayed?;
    assert!(matches!(ended, ConnectionEnd::AdmittedThenDisconnected(_)));
    Ok(())
}

async fn tracker_changes(harness: &Harness) -> TestResult<Vec<String>> {
    Ok(
        sqlx::query_scalar("SELECT operation FROM tracker_changes ORDER BY operation DESC")
            .fetch_all(&harness.pool)
            .await?,
    )
}

async fn join_bestiary(client: &mut tokio::io::DuplexStream) -> TestResult<TrackerSnapshot> {
    use crate::gameplay_transport::tcp_tls::read_frame;
    use oteryn_protocol_oteryn::cyclopedia_tracker::{
        STATE_DOMAIN_CYCLOPEDIA_TRACKER, decode_domain_snapshot,
    };
    use oteryn_protocol_oteryn::{MessageType, decode_snapshot_chunk, decode_wire_envelope};

    let mut bestiary = None;
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        match envelope.message_type() {
            MessageType::SnapshotChunk => {
                let (_, domains) = decode_snapshot_chunk(envelope.payload())?;
                if let Some(domain) = domains
                    .iter()
                    .find(|domain| domain.domain_id == STATE_DOMAIN_CYCLOPEDIA_TRACKER)
                {
                    let (tracker, _) =
                        decode_domain_snapshot(domain.payload).ok_or("tracker snapshot")?;
                    bestiary = Some(tracker);
                }
            }
            MessageType::SnapshotCommit => {
                return bestiary.ok_or_else(|| "join missed Bestiary".into());
            }
            _ => {}
        }
    }
}

async fn send_tracker_change(
    client: &mut tokio::io::DuplexStream,
    admitted: AdmittedSession,
    offset: u64,
    action: TrackerAction,
) -> TestResult<u64> {
    use crate::gameplay_transport::tcp_tls::write_frame;
    use oteryn_protocol_oteryn::{
        ClientCommandValue, cyclopedia_tracker::encode_request, encode_client_command,
    };

    let command_id = admitted.continuity.next_command_id + offset;
    let payload = encode_request(&TrackerRequest::Change {
        action,
        creature_key: RAT.to_owned(),
    })
    .ok_or("tracker action")?;
    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id,
            command_type: COMMAND_TYPE_BESTIARY_TRACKER,
            payload: &payload,
        },
    )?;
    write_frame(client, &frame).await?;
    Ok(command_id)
}

async fn read_tracker_reply(
    client: &mut tokio::io::DuplexStream,
    id: u64,
) -> TestResult<TrackerSnapshot> {
    use crate::gameplay_transport::tcp_tls::read_frame;
    use oteryn_protocol_oteryn::{
        MessageType, cyclopedia_tracker::decode_snapshot, decode_command_result,
        decode_wire_envelope,
    };

    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload())?;
            assert_eq!(result.command_id, id);
            assert_eq!(result.status, crate::foundation::CommandStatus::Accepted);
            return decode_snapshot(result.payload)
                .ok_or_else(|| "Bestiary command response".into());
        }
    }
}
