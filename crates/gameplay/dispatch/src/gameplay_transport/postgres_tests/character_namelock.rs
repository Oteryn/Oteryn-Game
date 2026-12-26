//! ADM-01 namelock through durable enforcement, native login, and Character Services.
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::RecoverySource;
use super::preadmission_fixtures::{FrozenAdmissionClock, race_grant};
use super::{Dependencies, TestResult, maintain_ready};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::platform_streams::enforcement::{
    AdminDecision, AdminProfile, decide_admin_enforcement,
};
use crate::durability::platform_streams::enforcement_wire::{
    EnforcementResult, RuntimeEffect, State,
};
use crate::durability::store::{
    StoreCharacterService, StoreServiceEffect, StoreServiceOffer, StoreServicePresence,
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
use crate::native_admission_source::store::service::{ServiceCode, ServiceIntent};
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
                        stage.set("unbound portal rename");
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
                        // The portal rename has no trusted purchase, so fresh execution is off
                        // (`character_service_command_enabled`). It lifts nothing.
                        for (nonce, name) in [(72, original.as_str()), (73, "Aldric Vale")] {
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
                            assert!(matches!(result, Decision::Publish { ref result_code, .. } if result_code == "CHAR_CMD_UNSUPPORTED"), "{result:?}");
                            assert_refused(login(&owner, &token, 91).await?)?;
                        }
                        stage.set("paid Store rename");
                        for (nonce, name, code) in [
                            (80, original.as_str(), ServiceCode::NameUnavailable),
                            (90, "Aldric Vale", ServiceCode::Ok),
                        ] {
                            let operation = paid_rename(&h, &authority, nonce, name, code).await?;
                            let lifts: Vec<(i64, String)> = sqlx::query_as(
                                "SELECT n.decision_revision, n.store_operation_id::text
                                 FROM game_enforcement_namelock_rename_receipts n
                                 JOIN store_delivery_receipts r ON r.operation_id=n.store_operation_id
                                 WHERE n.sanction_stream_id=$1::uuid AND n.rename_operation_id IS NULL",
                            ).bind(&stream).fetch_all(&h.pool).await?;
                            let stored: String = sqlx::query_scalar(
                                "SELECT name FROM game_character_roots WHERE character_id=$1::uuid",
                            ).bind(&character).fetch_one(&h.pool).await?;
                            if code == ServiceCode::Ok {
                                assert_eq!(lifts, [(7, operation)]);
                                assert_eq!(stored, name);
                            } else {
                                assert!(lifts.is_empty(), "{lifts:?}");
                                assert_eq!(stored, original);
                                assert_refused(login(&owner, &token, 91).await?)?;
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

/// One accepted Store purchase of a rename, decided offline as the Store worker does. The
/// writers of the purchase journal are proven by the Store cases. Returns the operation.
pub(super) async fn paid_rename(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    seed: u8,
    name: &str,
    code: ServiceCode,
) -> TestResult<String> {
    const OFFER: &str = "store:character-name-change";
    const QUOTE: &[u8] = b"quote-of-this-buyer";
    let [purchase, operation, entitlement, order] =
        [0, 1, 2, 3].map(|offset| canonical_uuid(&id(seed + offset)));
    let (account, character) = (canonical_uuid(&id(40)), canonical_uuid(&id(41)));
    let world = canonical_uuid(&id(42));
    let catalogue = "1".repeat(64);
    let binding = StoreCharacterService::Rename(name.into())
        .purchase_binding(QUOTE)
        .ok_or("rename binding")?;
    let answer =
        format!(r#"{{"result":"ACCEPTED","order_id":"{order}","operation_ids":["{operation}"]}}"#);
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO store_purchase_requests
             (purchase_request_id,account_id,character_id,binding_digest,state,answer)
         VALUES ($1::uuid,$2::uuid,$3::uuid,sha256($4),2,convert_to($5,'UTF8'))",
    )
    .bind(&purchase)
    .bind(&account)
    .bind(&character)
    .bind(&binding)
    .bind(&answer)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_store_purchase_history
             (purchase_request_id,account_id,character_id,order_id,offer_key,catalog_revision,
              price,currency,purchased_at_ms)
         VALUES ($1::uuid,$2::uuid,$3::uuid,$4::uuid,$5,$6,250,'TIBIA_COIN',1)",
    )
    .bind(&purchase)
    .bind(&account)
    .bind(&character)
    .bind(&order)
    .bind(OFFER)
    .bind(&catalogue)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_store_character_service_reservations
             (purchase_request_id,character_id,world_id,requested_name)
         VALUES ($1::uuid,$2::uuid,$3::uuid,$4)",
    )
    .bind(&purchase)
    .bind(&character)
    .bind(&world)
    .bind(name)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let raw = format!(
        concat!(
            r#"{{"contract_version":1,"operation_kind":"DELIVER","#,
            r#""issuer_authority":"OTERYN_PLATFORM_STORE_AUTHORITY","source_revision":"{seed}","#,
            r#""operation_id":"{operation}","order_id":"{order}","#,
            r#""purchase_request_id":"{purchase}","entitlement_id":"{entitlement}","#,
            r#""account_id":"{account}","character_id":"{character}","world_id":"{world}","#,
            r#""product_id":"oteryn.store.character_service","product_version":"1","#,
            r#""unit_kind":"SERVICE","catalog_revision":"{catalogue}","offer_key":"{offer}","#,
            r#""grant_key":"{offer}","grant_revision":"1","quantity":1,"#,
            r#""issued_at_source":"1792756810","audience":"OTERYN_GAME_STORE"}}"#,
        ),
        seed = seed,
        operation = operation,
        order = order,
        purchase = purchase,
        entitlement = entitlement,
        account = account,
        character = character,
        world = world,
        catalogue = catalogue,
        offer = OFFER,
    );
    let intent = ServiceIntent::decode(raw.as_bytes()).map_err(debug)?;
    maintain_ready(&h.root).await?;
    let decision = h
        .root
        .decide_store_service(
            authority,
            "oteryn-game/store-consumer",
            &intent,
            Some(StoreServiceOffer {
                effect: StoreServiceEffect::CharacterRename,
                quote_binding: QUOTE.to_vec(),
                price: 250,
            }),
            StoreServicePresence::Worker,
        )
        .await
        .map_err(debug)?
        .map_err(debug)?;
    assert_eq!((decision.code, decision.fresh), (code, true));
    Ok(operation)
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

pub(super) async fn login(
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

pub(super) fn require_entry(
    result: Result<AdmittedSession, ConnectionEnd>,
) -> TestResult<AdmittedSession> {
    let admitted = result.map_err(debug)?;
    assert!(matches!(
        admitted.first_entry,
        FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
    ));
    Ok(admitted)
}

pub(super) fn assert_refused(
    (result, bytes): (Result<AdmittedSession, ConnectionEnd>, Vec<u8>),
) -> TestResult {
    let code = FoundationProtocolError::AdmissionCharacterNameLocked;
    assert!(
        matches!(result, Err(ConnectionEnd::AdmissionRefused(AdmissionRefusal::Classified(actual))) if actual == code)
    );
    let frame = oteryn_protocol_oteryn::encode_protocol_error(code, 0).map_err(debug)?;
    let length = u32::try_from(frame.len())?.to_be_bytes();
    assert_eq!(bytes, [length.as_slice(), frame.as_slice()].concat());
    Ok(())
}
