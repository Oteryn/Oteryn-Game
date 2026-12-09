use super::super::appearance_change_postgres_fixtures::observer_visibility_tests as observer;
use super::super::fixture::{Harness, debug, id, run};
use super::super::staff_fixtures::{Signing, canonical, hex, sha};
use super::super::store_fixtures::serve;
use super::super::{Dependencies, TestResult, prepare_current_session};
use super::f_s12_report_reconnect::exchange;
use crate::durability::staff::rules;
use crate::foundation::{CharacterId, CharacterLease, CommandStatus, GameSessionId};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
    staff::test_clock,
};
use oteryn_protocol_oteryn::{staff, staff_tools as wire};

#[test]
fn signed_staff_mute_returns_the_original_result_on_retry_and_applies_once() -> TestResult {
    run_case(
        "signed_staff_mute_returns_the_original_result_on_retry_and_applies_once",
        Case::Apply,
    )
}

#[test]
fn unsigned_wrong_issuer_expired_wrong_scope_and_invalid_duration_are_refused() -> TestResult {
    run_case(
        "unsigned_wrong_issuer_expired_wrong_scope_and_invalid_duration_are_refused",
        Case::InvalidProof,
    )
}

#[test]
fn signed_mute_of_an_offline_target_is_audited_without_a_sanction() -> TestResult {
    run_case(
        "signed_mute_of_an_offline_target_is_audited_without_a_sanction",
        Case::OfflineTarget,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Apply,
    InvalidProof,
    OfflineTarget,
}

fn run_case(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "staff scenario panicked")??;
    println!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(case: Case) -> TestResult {
    run(async |admin| {
        let signing = Signing::new()?;
        let harness =
            Harness::create_with_admission_seed(admin, "f_s12_staff", true, false).await?;
        prepare_current_session(&harness).await?;
        harness.seed_pvp_target().await?;
        if case != Case::OfflineTarget {
            observer::admit(&harness).await?;
        }
        signing.bootstrap(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&harness, &authority);
        deps.initialize(&owner).await;
        let mut issuer = deps.admitted;
        issuer.first_entry = FirstEntryOutcome::Positioned;
        let fence = owner
            .current_quest_fence(issuer.game_session_id)
            .await
            .map_err(|_| "staff issuer fence")?
            .ok_or("missing issuer fence")?
            .item_fence();
        issuer.item_fence = Some(fence);
        issuer.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[staff::CAPABILITY_STAFF_V1, wire::CAPABILITY_STAFF_TOOLS_V1],
        )
        .ok_or("staff selection")?;
        {
            let mut runtime = owner.runtime.lock().await;
            let lease = CharacterLease::new(
                CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?;
            runtime
                .bind_attacker_lease(deps.actor, issuer.game_session_id, lease)
                .map_err(debug)?;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
        }
        let target = GameSessionId::decode(&id(110)).map_err(debug)?;
        let now = u64::try_from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_millis(),
        )?;
        test_clock::set(Some((now, now)));

        let inspect = signing.request(
            2,
            &signing.config.newest_activation_sha256,
            91,
            now,
            rules::Action::Inspect {
                character_id: hex(&id(41)),
            },
        );
        let envelope = signing.sign(&canonical(&inspect)?, false)?;
        let command = wire::COMMAND_TYPE_STAFF_TOOLS_REQUEST;
        if case != Case::InvalidProof {
            let result = serve(
                &owner,
                &mut issuer,
                &[(command, staff::encode_envelope(&envelope)?)],
            )
            .await?;
            let [(status, bytes)] = result.as_slice() else {
                return Err("missing staff group binding result".into());
            };
            assert_eq!(*status, CommandStatus::Accepted);
            assert_eq!(wire::decode_reply(bytes)?.result.code, staff::StaffCode::Ok);
            // Crystal 201189f8, data/XML/groups.xml:116 and data/scripts/talkactions/god/mute.lua:32.
            assert_eq!(
                harness
                    .root
                    .staff_live_status(&authority, owner.holder, fence)
                    .await?
                    .group,
                6
            );
            let mute = signing.request(
                3,
                &sha(&envelope.canonical),
                92,
                now,
                rules::Action::Mute {
                    character_id: hex(&id(101)),
                    duration_ms: "60000".into(),
                },
            );
            let payload = staff::encode_envelope(&signing.sign(&canonical(&mute)?, false)?)?;
            if case == Case::OfflineTarget {
                let response = serve(&owner, &mut issuer, &[(command, payload)]).await?;
                let [(status, bytes)] = response.as_slice() else {
                    return Err("missing signed offline target refusal".into());
                };
                assert_eq!(*status, CommandStatus::Accepted);
                let result = wire::decode_reply(bytes)?.result;
                assert_eq!(
                    (result.code, result.disposition, result.control_seq),
                    (staff::StaffCode::TargetNotInChannel, 2, 3),
                );
                let audit: (String, Vec<u8>) = sqlx::query_as(
                    "SELECT o.target_character_id::text, o.outcome
                     FROM game_staff_operations o JOIN game_staff_action_outbox a
                     USING (environment, operation_id)
                     WHERE o.operation_id=$1::uuid",
                )
                .bind(&mute.operation_id)
                .fetch_one(&harness.pool)
                .await?;
                assert_eq!(audit.0.replace('-', ""), hex(&id(101)));
                assert_eq!(audit.1, staff::encode_result(&result)?);
            } else {
                assert!(!owner.staff_muted(target).await);
                // Disconnect after the server processes the request. Discard the first
                // result at the peer and send the identical signed intent on a new stream.
                let request = oteryn_protocol_oteryn::ClientCommandValue {
                    command_id: issuer.continuity.next_command_id,
                    command_type: command,
                    payload: &payload,
                };
                (issuer, _) = exchange(&owner, issuer, &request, false).await?;
                let stored: (Vec<u8>, i64, i64) = sqlx::query_as(
                    "SELECT o.outcome, s.starts_at_ms, s.ends_at_ms
                     FROM game_staff_operations o JOIN game_character_sanctions s
                     ON s.environment=o.environment AND s.sanction_id=o.operation_id
                     WHERE o.operation_id=$1::uuid AND s.character_id=$2::uuid",
                )
                .bind(&mute.operation_id)
                .bind(hex(&id(101)))
                .fetch_one(&harness.pool)
                .await?;
                assert_eq!(stored.2 - stored.1, 60_000);
                let replay = serve(&owner, &mut issuer, &[(command, payload)]).await?;
                let [(status, bytes)] = replay.as_slice() else {
                    return Err("missing signed staff replay result".into());
                };
                assert_eq!(*status, CommandStatus::Accepted);
                let reply = wire::decode_reply(bytes)?;
                assert_eq!(reply.result.code, staff::StaffCode::Ok);
                assert_eq!(reply.result.disposition, 1);
                assert_eq!(staff::encode_result(&reply.result)?, stored.0);
                assert!(owner.staff_muted(target).await);
                assert!(!owner.staff_muted(issuer.game_session_id).await);
            }
        } else {
            let mut ordinary = issuer;
            ordinary.game_session_id = target;
            ordinary.runtime_actor = Some(observer::initialize(&deps, &owner).await?);
            ordinary.controller = None;
            let ordinary_fence = owner
                .current_quest_fence(target)
                .await
                .map_err(|_| "ordinary player fence")?
                .ok_or("missing ordinary player fence")?
                .item_fence();
            ordinary.item_fence = Some(ordinary_fence);
            ordinary.continuity.connection_generation = ordinary_fence.connection_generation.get();
            assert_eq!(
                harness
                    .root
                    .staff_live_status(&authority, owner.holder, ordinary_fence)
                    .await?
                    .group,
                0,
            );
            assert_eq!(
                serve(
                    &owner,
                    &mut ordinary,
                    &[(command, staff::encode_envelope(&envelope)?)],
                )
                .await?,
                [(CommandStatus::Rejected, Vec::new())],
                "negotiating staff tools did not let an ordinary player use another character's proof",
            );

            let mut expired = inspect.clone();
            expired.issued_at = (now - 600_001).to_string();
            let mut wrong_scope = inspect.clone();
            wrong_scope.channel_id = hex(&id(44));
            let mut invalid_duration = inspect;
            invalid_duration.action = rules::Action::Mute {
                character_id: hex(&id(101)),
                duration_ms: "0".into(),
            };
            let mut invalid_signature = envelope;
            invalid_signature.signature[0] ^= 1;
            let requests = [
                invalid_signature,
                signing.sign(&canonical(&expired)?, false)?,
                signing.sign(&canonical(&wrong_scope)?, false)?,
                signing.sign(&canonical(&invalid_duration)?, false)?,
            ];
            for (label, envelope) in ["unsigned", "expired", "wrong scope", "zero duration"]
                .into_iter()
                .zip(requests)
            {
                assert_eq!(
                    serve(
                        &owner,
                        &mut issuer,
                        &[(command, staff::encode_envelope(&envelope)?)]
                    )
                    .await?,
                    [(CommandStatus::Rejected, Vec::new())],
                    "{label}",
                );
            }
        }
        let writes: (i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_staff_operations),
                    (SELECT count(*) FROM game_staff_action_outbox),
                    (SELECT count(*) FROM game_character_sanctions)",
        )
        .fetch_one(&harness.pool)
        .await?;
        let expected = match case {
            Case::Apply => (2, 2, 1),
            Case::InvalidProof => (0, 0, 0),
            Case::OfflineTarget => (2, 2, 0),
        };
        assert_eq!(writes, expected);
        test_clock::set(None);
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}
