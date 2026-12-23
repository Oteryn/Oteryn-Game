//! ADM-01 namelock through durable enforcement, native login, and Character Services.
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::RecoverySource;
use super::preadmission_fixtures::{FrozenAdmissionClock, race_grant};
use super::{Dependencies, TestResult, maintain_ready};
use crate::durability::platform_streams::enforcement::{
    AdminDecision, AdminProfile, decide_admin_enforcement,
};
use crate::durability::platform_streams::enforcement_wire::{
    EnforcementResult, RuntimeEffect, State,
};
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
};
use crate::foundation::{
    AuthenticatedTransportRefV1, CharacterId, FoundationProtocolError, GameSessionId,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::canonical_uuid;
use crate::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession, ConnectionEnd, ConnectionIdentifiers, FirstEntryOutcome,
    admit_frame,
};
use crate::native_admission_source::character_commands::{Decision, Input};
use crate::native_admission_source::character_services_v2::CharacterCommandIntentV2;
use serde_json::{Value, json};
use tokio::io::AsyncReadExt;

#[derive(Clone, Copy)]
enum Case {
    Live,
    Rename,
    Revoke,
    Banned,
}

#[test]
fn namelock_apply_fences_the_admitted_session_and_persists_the_decision() -> TestResult {
    scenario("namelock_apply", Case::Live)
}

#[test]
fn namelock_login_stays_refused_until_a_valid_rename_commits_a_lift_receipt() -> TestResult {
    scenario("namelock_rename", Case::Rename)
}

#[test]
fn namelock_revoke_persists_a_lift_receipt_and_allows_login() -> TestResult {
    scenario("namelock_revoke", Case::Revoke)
}

#[test]
fn a_banned_namelocked_character_gets_the_plain_ban_refusal() -> TestResult {
    scenario("namelock_banned", Case::Banned)
}

fn scenario(tag: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::journal_watchdog::run(tag, move |stage| {
        run(async move |admin| {
            let h = Harness::create_with_admission_seed(admin, tag, true, false).await?;
            let result: TestResult = async {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs();
                let _clock = FrozenAdmissionClock::install(&h, i64::try_from(now)?).await?;
                let source = RecoverySource::start_at(&h, Some(now)).await?;
                let mut runtime = super::fresh_fixture::fresh::Source::new(i64::try_from(now)?)?;
                runtime.rows.retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
                let publication = AdmissionAuthorityPublicationV1::prepare(&runtime, i64::try_from(now)?)
                    .map_err(debug)?;
                h.root.publish_runtime_readiness(&h.node, &publication).await.map_err(debug)?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                let account = canonical_uuid(&id(40));
                source.evidence.refresh_account(&h.root, &h.node, &account).await.map_err(debug)?;
                super::journal_inventory::runtime_role(&h.root).await?;
                let deps = Dependencies::new()?;
                let mut owner = deps.owner(&h, &authority);
                owner.evidence = &source.evidence;
                let token = race_grant(now)?;

                stage.set("apply decision");
                let live = if matches!(case, Case::Live) {
                    Some(require_entry(login(&owner, &token, 91).await?.0)?)
                } else {
                    None
                };
                let character = canonical_uuid(&id(41));
                let stream = canonical_uuid(&id(70));
                let worlds = [canonical_uuid(&id(42))];
                let mut command = AdminDecision {
                    operation: &canonical_uuid(&id(71)),
                    stream: &stream,
                    revision: 7,
                    prior: None,
                    profile: AdminProfile::Namelock,
                    account: Some(&account),
                    character: Some(&character),
                    worlds: &worlds,
                    start: Some(i64::try_from(now)? * 1000),
                    end: None,
                    mute: None,
                    binding_digest: "namelock-apply",
                };
                let (receipt, fenced) = decide(&h, &command).await?;
                assert_eq!(receipt.state, State::Applied);
                assert_eq!(receipt.accepted_decision_revision, 7);
                if let Some(live) = live {
                    assert_eq!(fenced, [canonical_uuid(live.game_session_id.as_bytes())]);
                    assert_eq!(receipt.runtime_effect, RuntimeEffect::OnlineApplied);
                    let revoked: bool = sqlx::query_scalar("SELECT game_security_session_revoked($1::uuid)")
                        .bind(&fenced[0]).fetch_one(&h.pool).await?;
                    assert!(revoked);
                    return Ok(());
                }
                assert!(fenced.is_empty());
                assert_eq!(receipt.runtime_effect, RuntimeEffect::OnNextAdmission);

                stage.set("refused native login");
                assert_refused(login(&owner, &token, 91).await?)?;
                let consumed: i64 = sqlx::query_scalar("SELECT count(*) FROM game_durability_fresh_admission_receipts")
                    .fetch_one(&h.pool).await?;
                assert_eq!(consumed, 0);

                match case {
                    Case::Rename => {
                        stage.set("offline Character Services rename");
                        let (original, revision): (String, String) = sqlx::query_as(
                            "SELECT name, character_revision::text FROM game_character_roots WHERE character_id=$1::uuid",
                        ).bind(&character).fetch_one(&h.pool).await?;
                        let mut intent: Value = serde_json::from_slice(include_bytes!(concat!(
                            env!("CARGO_MANIFEST_DIR"),
                            "/../../../docs/contracts/fixtures/character-services-v2/rename.json"
                        )))?;
                        intent["account_id"] = json!(account);
                        intent["character_id"] = json!(character);
                        intent["expected_character_revision"] = json!(revision);
                        intent["issued_at_source"] = json!(now.to_string());
                        intent["expires_at_source"] = json!((now + 120).to_string());
                        for (nonce, name, code) in [(72, original.as_str(), "CHAR_CMD_NAME_UNAVAILABLE"), (73, "Aldric Vale", "CHAR_CMD_OK")] {
                            let operation = canonical_uuid(&id(nonce));
                            intent["operation_id"] = json!(operation);
                            intent["issuer_decision_id"] = json!(canonical_uuid(&id(nonce + 100)));
                            intent["source_revision"] = json!(nonce.to_string());
                            intent["requested_name"] = json!(name);
                            maintain_ready(&h.root).await?;
                            let fields = [
                                "contract_version", "command", "variant", "issuer_authority",
                                "issuer_decision_id", "source_revision", "operation_id",
                                "character_id", "account_id", "expected_character_revision",
                                "requested_name", "issued_at_source", "expires_at_source",
                                "audience",
                            ].into_iter().map(|key| (key.into(), intent[key].clone())).collect();
                            let raw = CharacterCommandIntentV2::from_fields(fields)
                                .and_then(|intent| intent.encode()).map_err(debug)?;
                            let result = h.root.decide_character_service(
                                &authority, &h.node, "oteryn:character-authority:primary",
                                ("RenameCharacter", &operation, u64::from(nonce)), Input::Intent(&raw),
                            ).await;
                            assert!(matches!(result, Decision::Publish { ref result_code, .. } if result_code == code), "{result:?}");
                            if nonce == 72 {
                                assert_refused(login(&owner, &token, 91).await?)?;
                            } else {
                                let link: (i64, Vec<u8>) = sqlx::query_as(
                                    "SELECT n.decision_revision, r.receipt
                                     FROM game_enforcement_namelock_rename_receipts n
                                     JOIN game_character_service_receipts r ON r.operation_id=n.rename_operation_id
                                     WHERE n.sanction_stream_id=$1::uuid AND r.operation_id=$2::uuid",
                                ).bind(&stream).bind(&operation).fetch_one(&h.pool).await?;
                                assert!(matches!(result, Decision::Publish { receipt, .. } if link.0 == 7 && link.1 == receipt));
                            }
                        }
                    }
                    Case::Revoke => {
                        stage.set("explicit revoke");
                        let operation = canonical_uuid(&id(74));
                        command.operation = &operation;
                        command.revision = 9;
                        command.prior = Some(7);
                        command.start = None;
                        command.binding_digest = "namelock-revoke";
                        let (receipt, fenced) = decide(&h, &command).await?;
                        assert_eq!(receipt.state, State::Revoked);
                        assert_eq!(receipt.accepted_decision_revision, 9);
                        assert!(fenced.is_empty());
                    }
                    Case::Banned => {
                        stage.set("ban on top of the namelock");
                        let (operation, stream) = (canonical_uuid(&id(76)), canonical_uuid(&id(75)));
                        command.operation = &operation;
                        command.stream = &stream;
                        command.revision = 8;
                        command.profile = AdminProfile::BanCharacter;
                        command.end = Some((i64::try_from(now)? + 86_400) * 1000);
                        command.binding_digest = "character-ban";
                        let (receipt, _) = decide(&h, &command).await?;
                        assert_eq!(receipt.state, State::Applied);
                        // The ban answers before the grant is verified, as for any banned character.
                        let (result, _) = login(&owner, &token, 91).await?;
                        assert!(
                            matches!(result, Err(ConnectionEnd::AdmissionRefused(AdmissionRefusal::Rejected))),
                            "{:?}",
                            result.err()
                        );
                        return Ok(());
                    }
                    Case::Live => return Err("live case should stop after proving the fence".into()),
                }
                stage.set("login after lift");
                require_entry(login(&owner, &token, 91).await?.0)?;
                Ok(())
            }.await;
            stage.set("cleanup");
            let cleanup = h.cleanup().await;
            result?;
            cleanup
        })
    })
}

async fn decide(
    h: &Harness,
    command: &AdminDecision<'_>,
) -> TestResult<(EnforcementResult, Vec<String>)> {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_admin_agent")
        .execute(&mut *tx)
        .await?;
    let (receipt, fenced) = decide_admin_enforcement(&mut tx, command)
        .await
        .map_err(debug)?;
    tx.commit().await?;
    let raw: Vec<u8> = sqlx::query_scalar(
        "SELECT result_bytes FROM game_platform_enforcement_receipts WHERE operation_id=$1::uuid",
    )
    .bind(command.operation)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(EnforcementResult::parse(&raw), Some(receipt.clone()));
    let stored: (String, i64) = sqlx::query_as(
        "SELECT profile, decision_revision FROM game_platform_enforcement_streams WHERE sanction_stream_id=$1::uuid",
    ).bind(command.stream).fetch_one(&h.pool).await?;
    let profile = if command.profile == AdminProfile::Namelock {
        "NAMELOCK"
    } else {
        "BAN_CHARACTER"
    };
    assert_eq!(stored, (profile.into(), command.revision));
    Ok((receipt, fenced))
}

struct Identifiers(u8);

impl ConnectionIdentifiers for Identifiers {
    fn game_session_id(&self) -> Option<GameSessionId> {
        GameSessionId::decode(&id(self.0)).ok()
    }

    fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
        AuthenticatedTransportRefV1::decode(&[self.0; 16]).ok()
    }
}

async fn login(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    token: &str,
    nonce: u8,
) -> TestResult<(Result<AdmittedSession, ConnectionEnd>, Vec<u8>)> {
    maintain_ready(owner.root).await?;
    let frame = oteryn_protocol_oteryn::encode_client_bootstrap(
        &oteryn_protocol_oteryn::ClientBootstrapValue {
            schema_revision: 1,
            character_id: CharacterId::decode(&id(41)).map_err(debug)?,
            admission_material: token.as_bytes(),
            client_build_id: "namelock-test",
            supported_capabilities: &[],
        },
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let result = admit_frame(&mut server, &frame, owner, &Identifiers(nonce)).await;
    drop(server);
    let mut bytes = Vec::new();
    client.read_to_end(&mut bytes).await?;
    Ok((result, bytes))
}

fn require_entry(result: Result<AdmittedSession, ConnectionEnd>) -> TestResult<AdmittedSession> {
    let admitted = result.map_err(debug)?;
    assert!(matches!(
        admitted.first_entry,
        FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
    ));
    Ok(admitted)
}

fn assert_refused(
    (result, bytes): (Result<AdmittedSession, ConnectionEnd>, Vec<u8>),
) -> TestResult {
    let code = FoundationProtocolError::AdmissionGrantSecurityStateRevoked;
    assert!(
        matches!(result, Err(ConnectionEnd::AdmissionRefused(AdmissionRefusal::Classified(actual))) if actual == code)
    );
    let frame = oteryn_protocol_oteryn::encode_protocol_error(code, 0).map_err(debug)?;
    let length = u32::try_from(frame.len())?.to_be_bytes();
    assert_eq!(bytes, [length.as_slice(), frame.as_slice()].concat());
    Ok(())
}
