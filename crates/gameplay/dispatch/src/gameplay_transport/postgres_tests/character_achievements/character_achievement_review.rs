use super::*;
use crate::durability::DurabilityError;
use crate::foundation::admission_authority_publication::GameSessionUseAuthorizationErrorV1;
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{
        AdmissionRefusal, AdmittedSession, ConnectionEnd, FreshAdmissionAttempt, IDLE_LIVENESS,
        serve_admitted,
    },
    tcp_tls::{read_frame, write_frame},
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, MessageType,
    cyclopedia_character::achievements::{
        CAPABILITY_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER_V1 as FILTER_CAP,
        COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER as FILTER,
    },
    decode_command_result, decode_wire_envelope, encode_client_command,
};

#[test]
fn retained_character_replies_check_current_consent() -> TestResult {
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("character-replay-consent", || {
        scenario(ReviewCase::Replay)
    })
}

#[test]
fn greenhorn_counts_for_each_character_on_an_account() -> TestResult {
    super::super::kill_reward_e2e_fixtures::scenario_thread::run(
        "character-greenhorn-credit",
        || scenario(ReviewCase::Credit),
    )
}

fn completed(target: u8) -> Vec<u8> {
    let mut bytes = vec![0, 0];
    bytes.extend_from_slice(&id(target));
    bytes
}

pub(super) async fn replay(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    mut id_no: u64,
) -> TestResult {
    use super::super::cyclopedia_fixtures::support::exchange_frame;
    for (command, payload) in [
        (FILTER, completed(60)),
        (
            TAB,
            AchievementRequest {
                page: 0,
                target: Some(id(60)),
            }
            .encode(),
        ),
        (
            oteryn_protocol_oteryn::cyclopedia_character::COMMAND_TYPE_CYCLOPEDIA_BADGES,
            oteryn_protocol_oteryn::cyclopedia_character::badge_visibility::Request::Query(Some(
                id(60),
            ))
            .encode(),
        ),
    ] {
        let first = exchange_frame(owner, admitted, id_no, command, &payload).await?;
        let first = decode_wire_envelope(&first)?;
        let first_result = decode_command_result(first.payload())?;
        assert_eq!(first_result.status, CommandStatus::Accepted);
        if command == oteryn_protocol_oteryn::cyclopedia_character::COMMAND_TYPE_CYCLOPEDIA_BADGES {
            oteryn_protocol_oteryn::cyclopedia_character::badge_visibility::Reply::decode(
                first_result.payload,
            )
            .map_err(debug)?;
        } else {
            assert_eq!(
                AchievementPage::decode(first_result.payload)
                    .map_err(debug)?
                    .character,
                id(60),
            );
        }

        // Replacement bytes are never part of the retained command's identity.
        let allowed = exchange_frame(owner, admitted, id_no, FILTER, &[0, 0]).await?;
        let allowed = decode_wire_envelope(&allowed)?;
        let allowed_result = decode_command_result(allowed.payload())?;
        assert_eq!(allowed_result.status, CommandStatus::DuplicateReplay);
        assert_eq!(allowed_result.payload, first_result.payload);
        set_consent(h, 1).await?;
        let denied = exchange_frame(owner, admitted, id_no, command, &payload).await?;
        let denied = decode_wire_envelope(&denied)?;
        let denied_result = decode_command_result(denied.payload())?;
        assert_eq!(
            denied_result.status,
            CommandStatus::DuplicateReplay,
            "revoked consent for command {command}"
        );
        assert!(denied_result.payload.is_empty());
        assert!(denied.server_sequence() > allowed.server_sequence());
        assert_eq!(admitted.continuity.next_command_id, id_no + 1);
        set_consent(h, 2).await?;
        id_no += 1;
    }
    Ok(())
}

async fn set_consent(h: &Harness, consent: i16) -> TestResult {
    sqlx::query(
        "UPDATE game_vip_consents SET consent=$2 WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(60).as_slice())
    .bind(consent)
    .execute(&h.pool)
    .await?;
    Ok(())
}

pub(super) async fn credit(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: u64,
) -> TestResult {
    use super::super::cyclopedia_fixtures::support::exchange;
    // Greenhorn's two distinct arena runs each write a grant request. The account fact
    // belongs to the first run, which is how the production account writer deduplicates points.
    let mut tx = h.pool.begin().await?;
    let revision = match owner.achievements.lookup("oteryn:achievement/greenhorn") {
        crate::durability::account_achievement::AchievementCatalogueLookup::Earnable {
            revision,
        } => revision,
        other => return Err(format!("Greenhorn catalogue fixture: {other:?}").into()),
    };
    for (target, earned_at) in [(60, 1000_i64), (62, 2000)] {
        sqlx::query("INSERT INTO game_account_achievement_grant_requests
            (source_kind, source_event_id, achievement_key, achievement_revision, account_id, character_id, earned_at)
            VALUES ('oteryn:svargrond-arena', $1, 'oteryn:achievement/greenhorn', $2,
                encode($3,'hex')::uuid, encode($4,'hex')::uuid, $5)")
            .bind(id(target).as_slice())
            .bind(&revision)
            .bind(id(61).as_slice())
            .bind(id(target).as_slice())
            .bind(earned_at)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("INSERT INTO game_account_achievements (account_id,achievement_key,source_kind,source_event_id)
        VALUES (encode($1,'hex')::uuid,'oteryn:achievement/greenhorn','oteryn:svargrond-arena',$2)")
        .bind(id(61).as_slice()).bind(id(60).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_vip_entries(account_id,world_id,character_id,entry_no)
        SELECT account_id,world_id,encode($2,'hex')::uuid,2 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice()).bind(id(62).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_vip_consents(account_id,world_id,inviter_character_id,character_id,consent,invite_expires_at)
        SELECT account_id,world_id,character_id,encode($2,'hex')::uuid,2,now()+interval '1 day'
        FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice()).bind(id(62).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    for (command, target, earned_at) in [(command, 60, 1000), (command + 1, 62, 2000)] {
        let (status, payload) =
            exchange(owner, admitted, command, FILTER, &completed(target)).await?;
        assert_eq!(status, CommandStatus::Accepted);
        let page = AchievementPage::decode(&payload).map_err(debug)?;
        assert_eq!(page.character, id(target));
        assert_eq!(
            page.page
                .rows
                .iter()
                .find(|row| row.key == "oteryn:achievement/greenhorn")
                .map(|row| row.earned_at),
            Some(earned_at),
            "Greenhorn for Character {target}"
        );
    }
    Ok(())
}

#[test]
fn stale_activity_generation_ends_superseded_control_without_a_result() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("character-stale-activity", || {
        run(async |admin| {
            use super::super::{
                activity_runtime_fixtures::{enter_fixture, transport},
                house_transfer_fixtures::RecoverySource,
            };
            use crate::durability::activity_handoff::ActivityHandoffOwner;
            use crate::durability::recovery_evidence_composition::RecoveryEvidenceSubject;
            use crate::foundation::fnd04_verifier::fresh_grant_signing_key_id;
            let h = Harness::create_with_admission_seed(
                admin,
                "char_filter_stale_activity",
                true,
                false,
            )
            .await?;
            let entered = enter_fixture(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let activities = ActivityHandoffOwner::new(h.root.clone());
            let candidate = activities
                .transfer_recovery(entered.fence.game_session_id)
                .await?
                .ok_or("activity candidate")?;
            let token = RecoverySource::token(7)?;
            let key = fresh_grant_signing_key_id(&token).ok_or("fixture signing key")?;
            entered
                .evidence
                .evidence
                .refresh_recovery(&h.root, &h.node, &candidate.current.account_id, &key)
                .await
                .map_err(debug)?;
            let subject =
                RecoveryEvidenceSubject::new(&candidate.current.account_id, &key).map_err(debug)?;
            let facts = h
                .root
                .verify_registered_recovery(&h.node, &subject, &token, &candidate.current)
                .await
                .map_err(debug)?
                .map_err(debug)?;
            let recovered = activities
                .recover_transfer(
                    &authority,
                    &h.node,
                    candidate,
                    facts,
                    transport(91)?,
                    std::sync::Arc::new(|_, _, _| true),
                )
                .await?;
            assert_eq!(
                recovered.connection_generation,
                entered.fence.connection_generation.get() + 1
            );

            let deps = Dependencies::new()?;
            let owner = deps.owner(&h, &authority);
            let mut stale = deps.admitted;
            stale.game_session_id = entered.fence.game_session_id;
            stale.item_fence = Some(entered.fence);
            // The probe owns the actor observation. Give it the same tagged
            // Instance identity as its durable predecessor, so it takes the
            // regular snapshot path instead of the House custody handshake.
            let instance_actor = crate::foundation::ActorRef::from_scoped_owner_parts(
                entered.fence.runtime_scope,
                entered.fence.scope_ownership_generation,
                deps.actor.0.actor_local_id,
                deps.actor.0.actor_local_generation,
            );
            stale.runtime_actor = Some(crate::foundation::ExactActorRef(instance_actor));
            stale
                .controller
                .as_mut()
                .ok_or("fixture controller")?
                .transport = transport(90)?;
            let activity_cap = oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1;
            stale.continuity.selected_capabilities =
                SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[activity_cap])
                    .ok_or("activity selection")?;
            assert!(
                stale
                    .continuity
                    .selected_capabilities
                    .contains(activity_cap)
            );
            assert!(matches!(
                owner.activity_transfer_input(stale).await,
                Err(DurabilityError::SessionUseAuthorization(
                    GameSessionUseAuthorizationErrorV1::StaleAuthority,
                ))
            ));
            eprintln!("POSTGRES_STARTED stale_activity_generation_ends_superseded_control_without_a_result");

            let probe = StaleActivityGuard {
                owner: &owner,
                stale,
                guard_calls: std::cell::Cell::new(0),
                commands: Default::default(),
            };
            let mut admitted = stale;
            admitted.first_entry = FirstEntryOutcome::Positioned;
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[CAP, FILTER_CAP])
                    .ok_or("filter selection")?;
            assert!(
                admitted
                    .continuity
                    .selected_capabilities
                    .contains(FILTER_CAP)
            );
            let (mut server, mut client) = tokio::io::duplex(4096);
            let serving = async {
                let end = serve_admitted(&mut server, admitted, &probe, IDLE_LIVENESS).await;
                drop(server);
                end
            };
            let driving = async {
                loop {
                    let frame = read_frame(&mut client).await?;
                    let envelope = decode_wire_envelope(&frame)?;
                    if envelope.message_type() == MessageType::SnapshotCommit {
                        break;
                    }
                }
                let cmd = encode_client_command(
                    1,
                    &ClientCommandValue {
                        command_id: 1,
                        command_type: FILTER,
                        payload: &[0, 0],
                    },
                )?;
                write_frame(&mut client, &cmd).await?;
                loop {
                    match read_frame(&mut client).await {
                        Ok(frame) => assert_ne!(
                            decode_wire_envelope(&frame)?.message_type(),
                            MessageType::CommandResult,
                        ),
                        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
                            return Ok::<_, Box<dyn std::error::Error>>(());
                        }
                        Err(error) => return Err(error.into()),
                    }
                }
            };
            let (end, result) = tokio::time::timeout(std::time::Duration::from_secs(15), async {
                tokio::join!(serving, driving)
            })
            .await?;
            result?;
            let ConnectionEnd::AdmittedThenControlLost(ended) = end else {
                return Err(format!("expected loss of superseded control, got {end:?}").into());
            };
            // Staging reserves the ordinal before checking the transfer guard.
            assert_eq!(ended.continuity.next_command_id, 2);
            assert_eq!(probe.guard_calls.get(), 1);
            eprintln!("POSTGRES_EXECUTED stale_activity_generation_ends_superseded_control_without_a_result");
            drop(owner);
            drop(seal);
            h.cleanup().await
        })
    })
}

struct StaleActivityGuard<'a, A> {
    owner: &'a A,
    stale: AdmittedSession,
    guard_calls: std::cell::Cell<usize>,
    commands: crate::gameplay_transport::session_ingress::SessionCommands,
}

impl<A: FreshAdmissionAuthority> FreshAdmissionAuthority for StaleActivityGuard<'_, A> {
    fn session_commands(
        &self,
    ) -> Option<&crate::gameplay_transport::session_ingress::SessionCommands> {
        Some(&self.commands)
    }

    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(
        &self,
        _: crate::foundation::ExactActorRef,
    ) -> Option<crate::gameplay_transport::WorldSpatialObservation> {
        Some(crate::gameplay_transport::WorldSpatialObservation {
            content_generation: [1; 32],
            actor_position: oteryn_protocol_oteryn::world_spatial::ActorPosition {
                x: 0,
                y: 0,
                floor: 0,
            },
        })
    }

    async fn activity_transfer_input(
        &self,
        _: AdmittedSession,
    ) -> Result<(), crate::durability::DurabilityError> {
        self.guard_calls.set(self.guard_calls.get() + 1);
        let result = self.owner.activity_transfer_input(self.stale).await;
        assert!(matches!(
            result,
            Err(DurabilityError::SessionUseAuthorization(
                GameSessionUseAuthorizationErrorV1::StaleAuthority,
            ))
        ));
        eprintln!("POSTGRES_STALE_ACTIVITY_GUARD_RAN");
        result
    }

    async fn cyclopedia_character_command(
        &self,
        _: AdmittedSession,
        _: u64,
        _: u32,
        _: &[u8],
    ) -> Result<Vec<u8>, ()> {
        Ok(vec![1])
    }
}
