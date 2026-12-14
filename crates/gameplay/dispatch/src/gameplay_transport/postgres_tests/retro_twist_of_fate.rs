use super::fixture::{Harness, debug, id, run};
use super::hireling_store_fixtures::{FakePlatform, Ledger, purchase, serve, uuid};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::npc_purchase::{PurchaseOutcome, PurchaseRefusal, PurchaseService};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator;
use crate::native_admission_source::store::StoreClient;
use oteryn_protocol_oteryn::{CommandStatus, store as wire};
use std::sync::{Arc, Mutex};

const OFFER: &str = "store:blessing:twist_of_fate";

#[test]
fn f3s_retro_worlds_refuse_twist_of_fate_in_store() -> TestResult {
    retro_scenarios(false)
}

#[test]
fn f3s_retro_worlds_refuse_twist_of_fate_at_npc() -> TestResult {
    retro_scenarios(true)
}

fn retro_scenarios(npc: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("retro-twist-of-fate", move || {
        for world_type in [4_i16, 5] {
            scenario(world_type, npc)?;
        }
        Ok(())
    })
}

fn scenario(world_type: i16, npc: bool) -> TestResult {
    run(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "retro_twist", true, false).await?;
        let result: TestResult = async {
            prepare_current_session(&h).await?;
            sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
                .bind(id(42).as_slice()).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',$2,20,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'retro-twist-fixture')")
                .bind(id(42).as_slice()).bind(world_type).execute(&h.pool).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let deps = Dependencies::new()?;
            let mut owner = deps.owner(&h, &authority);
            deps.initialize(&owner).await;
            owner.runtime.lock().await.initialize_first_entry_position(deps.actor).map_err(debug)?;
            let mut admitted = deps.admitted;
            admitted.first_entry = FirstEntryOutcome::Positioned;
            let account: sqlx::types::Uuid = sqlx::query_scalar("SELECT account_id FROM game_character_roots")
                .fetch_one(&h.pool).await?;
            admitted.controller.as_mut().ok_or("controller")?.account_id = *account.as_bytes();

            if npc {
                use super::atelier_fixtures::fixture as atelier;
                atelier::eligible(&h.pool).await?;
                let mut request = atelier::prepare(&h).await?;
                // A previously held blessing satisfies Twist's ordinary prerequisite.
                let mut seed = h.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *seed).await?;
                sqlx::query("INSERT INTO game_character_blessings(character_id,blessing_key,provenance) VALUES(encode($1,'hex')::uuid,'oteryn:blessing.the_spiritual_shielding','fixture')")
                    .bind(id(41).as_slice()).execute(&mut *seed).await?;
                seed.commit().await?;
                let fence = owner.current_quest_fence(admitted.game_session_id).await
                    .map_err(|()| "quest fence")?.ok_or("active session")?;
                request.command = CommandRef::new(admitted.game_session_id, CommandId::new(99).map_err(debug)?);
                request.account = *account.as_bytes();
                request.npc_key = "oteryn:npc.quentin".into();
                request.service = PurchaseService::Blessing("oteryn:service.blessing.twist_of_fate".into());
                let gate = SpellPremiumCoordinator::new(Default::default(), None, None, Some(h.root.clone()));
                let outcome = owner.revision_sequencer.acquire(fence.character_id).await
                    .commit_npc_purchase(&h.root, &authority, &h.node, fence, request, &gate).await
                    .map_err(debug)?;
                assert!(matches!(outcome, PurchaseOutcome::Refused(PurchaseRefusal::NotEligible)), "{outcome:?}");
                assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_fee_burns").fetch_one(&h.pool).await?, 0);
            } else {
                let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                    .current_session(admitted.game_session_id).await?;
                admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
                admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                    &[OfferedCapability { id: wire::CAPABILITY_STORE_V1, requires: &[] }],
                    &[wire::CAPABILITY_STORE_V1],
                ).ok_or("Store capability")?;
                let ledger = Arc::new(Mutex::new(Ledger {
                    balance: 25,
                    world: uuid(admitted.world_id.as_bytes()),
                    ..Ledger::default()
                }));
                owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
                    Box::new(FakePlatform(ledger.clone())),
                    "oteryn-game/store-consumer".into(),
                ))));
                let page = wire::encode_catalogue_request(&wire::StoreCatalogueRequest {
                    category: "consumables.blessings".into(),
                    page_cursor: String::new(),
                }).map_err(debug)?;
                let (status, bytes) = serve(&owner, &mut admitted, (wire::COMMAND_TYPE_STORE_CATALOGUE_PAGE, page)).await?;
                assert_eq!(status, CommandStatus::Accepted);
                let page = wire::decode_catalogue_page(&bytes).map_err(debug)?;
                let result = purchase(&owner, &mut admitted, (wire::COMMAND_TYPE_STORE_PURCHASE,
                    wire::encode_purchase_request(&wire::StorePurchaseRequest {
                        purchase_request_id: id(79),
                        offer_key: OFFER.into(),
                        catalog_revision: page.catalog_revision,
                        price: 8,
                        currency: "TIBIA_COIN".into(),
                        requested_name: None,
                    }).map_err(debug)?,
                )).await?;
                assert_eq!(result.code, wire::StorePurchaseCode::OfferUnavailable);
                assert!(page.offers.iter().all(|offer| offer.offer_key != OFFER));
                assert_eq!(ledger.lock().map_err(|_| "ledger")?.calls, 0);
                assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM store_delivery_receipts").fetch_one(&h.pool).await?, 0);
            }
            Ok(())
        }.await;
        let clean = h.cleanup().await;
        result?;
        clean
    })
}

#[test]
fn f3s_unknown_legacy_twist_of_fate_stays_pending_and_keeps_reservation_in_retro() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    transfer_scenario(
        admin,
        "retro_twist_journal",
        InterruptedCheckout::Legacy(LegacyCheckout::Pending),
    )
}

#[test]
fn same_second_transfer_leaves_checkout_world_null() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    transfer_scenario(
        admin,
        "retro_twist_same_second",
        InterruptedCheckout::Legacy(LegacyCheckout::SameSecond),
    )
}

#[test]
fn checkout_before_first_transfer_backfills_creation_world() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    transfer_scenario(
        admin,
        "retro_twist_before_transfer",
        InterruptedCheckout::Legacy(LegacyCheckout::BeforeFirstTransfer),
    )
}

#[test]
fn retro_resolves_sent_twist_of_fate_by_platform_outcome() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    transfer_scenario(admin.clone(), "retro_paid_twist", InterruptedCheckout::Paid)?;
    transfer_scenario(admin, "retro_unfunded_twist", InterruptedCheckout::Unfunded)
}

#[test]
fn retro_backfills_paid_twist_of_fate_checkout_after_world_transfer() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    transfer_scenario(
        admin,
        "retro_backfill_twist",
        InterruptedCheckout::PaidAfterTransfer,
    )
}

#[test]
fn retro_keeps_paid_same_second_twist_of_fate_pending_with_reservation() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    transfer_scenario(
        admin,
        "retro_paid_twist_same_second",
        InterruptedCheckout::PaidSameSecondTransfer,
    )
}

fn transfer_scenario(
    admin: String,
    tag: &'static str,
    interruption: InterruptedCheckout,
) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run(tag, move || {
        run(async move |_| {
            let h = Harness::create_with_admission_seed(admin, tag, true, false).await?;
            let result = recover_after_world_transfer(&h, interruption).await;
            let cleanup = h.cleanup().await;
            result.and(cleanup)
        })
    })
}

struct LoseTwistAnswer(super::store_fixtures::FakePlatform);

impl crate::native_admission_source::store::StoreTransport for LoseTwistAnswer {
    fn exchange<'a>(
        &'a mut self,
        operation: crate::native_admission_source::descriptor::Operation,
        body: &'a str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<
                        Vec<u8>,
                        crate::native_admission_source::store::TransportFailure,
                    >,
                > + Send
                + 'a,
        >,
    > {
        let answer = self.0.exchange(operation, body);
        Box::pin(async move {
            let bytes = answer.await?;
            if operation
                == crate::native_admission_source::descriptor::Operation::PurchaseStoreOfferV1
            {
                return Err(crate::native_admission_source::store::TransportFailure::Unavailable);
            }
            Ok(bytes)
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InterruptedCheckout {
    Legacy(LegacyCheckout),
    Paid,
    PaidAfterTransfer,
    PaidSameSecondTransfer,
    Unfunded,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LegacyCheckout {
    Pending,
    SameSecond,
    BeforeFirstTransfer,
}

async fn recover_after_world_transfer(h: &Harness, interruption: InterruptedCheckout) -> TestResult {
    use super::fresh_fixture::fresh::Source;
    use super::store_fixtures::{FakePlatform, Ledger};
    use crate::durability::admission_authority_guards::AdmissionGuardStore;
    use crate::durability::fresh_admission::{ExpiredLossReleaseV1, FreshAdmissionStore};
    use crate::durability::runtime_scope_assignment::{
        AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
        RuntimeScopeAssignmentWriter,
    };
    use crate::foundation::admission_authority_publication::{
        AdmissionAuthorityGuardKeyV1 as Key, AdmissionAuthorityGuardStateV1 as State,
        AdmissionAuthorityPublicationV1,
    };
    use crate::foundation::fresh_admission_durability::FreshAdmissionDurableOutcomeV1;
    use crate::foundation::{
        AuthenticatedTransportRefV1, CharacterId, GameSessionId, RuntimeScopeRefV1, WorldId,
    };
    use crate::gameplay_transport::{item_fence_of, store};
    use crate::native_admission_source::character_commands::{Decision, Input};

    super::house_transfer_fixtures::prepare_owned_session(h).await?;
    let now = super::chat_world_fixture::clock(h).await?;
    let _clock = super::preadmission_fixtures::FrozenAdmissionClock::install(h, now).await?;
    sqlx::raw_sql(
        "CREATE OR REPLACE FUNCTION game_character_service_now() RETURNS BIGINT
         LANGUAGE sql STABLE SET search_path=pg_catalog,public AS 'SELECT value FROM preadm_clock.instant';
         CREATE OR REPLACE FUNCTION game_character_service_projection_now() RETURNS BIGINT
         LANGUAGE sql STABLE SET search_path=pg_catalog,public AS 'SELECT value FROM preadm_clock.instant';",
    ).execute(&h.pool).await?;
    let deps = Dependencies::new()?;
    let mut admitted = deps.admitted;
    let from = admitted.world_id;
    let target = WorldId::decode(&id(80)).map_err(debug)?;
    let channel = admitted.channel_id;
    let scope = RuntimeScopeRefV1::channel(target, channel);
    let character = CharacterId::decode(&id(41)).map_err(debug)?;
    let account = uuid(&id(40));
    let db = FreshAdmissionStore::from_root(h.root.clone());

    sqlx::query(
        "INSERT INTO game_control_scope_grants(control_role,world_id,channel_id,operation)
         VALUES(session_user,$1::uuid,$2::uuid,1)",
    )
    .bind(uuid(target.as_bytes()))
    .bind(uuid(channel.as_bytes()))
    .execute(&h.pool)
    .await?;
    let writer = RuntimeScopeAssignmentWriter::open(h.root.clone(), "sequencer-writer")
        .await
        .map_err(debug)?;
    let assignment = writer
        .submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes([80; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            command: AssignmentCommand::Assign {
                scope,
                target: h.node.fact(),
            },
        })
        .await
        .map_err(debug)?;
    assert!(
        matches!(assignment, AssignmentOutcome::Committed(_)),
        "{assignment:?}"
    );

    let buy_after_transfer = matches!(
        interruption,
        InterruptedCheckout::PaidAfterTransfer | InterruptedCheckout::PaidSameSecondTransfer
    );
    let legacy = matches!(interruption, InterruptedCheckout::Legacy(_));
    let unresolved_legacy = matches!(
        interruption,
        InterruptedCheckout::Legacy(LegacyCheckout::Pending)
            | InterruptedCheckout::PaidSameSecondTransfer
    );
    let target_kind = if buy_after_transfer { 2 } else { 4 };
    for (world, kind) in [(from, 2_i16), (target, target_kind)] {
        sqlx::query(
            "INSERT INTO game_control_field_policy_grants VALUES(session_user,$1::uuid,'policy-1')",
        )
        .bind(uuid(world.as_bytes()))
        .execute(&h.pool)
        .await?;
        sqlx::query(
            "INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity)
             VALUES($1::uuid,'policy-1',$2,20,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'retro-twist-journal')",
        ).bind(uuid(world.as_bytes())).bind(kind).execute(&h.pool).await?;
    }
    let mut runtime = Source::new(now)?;
    runtime
        .rows
        .retain(|row| matches!(row.key, Key::Runtime(_)));
    runtime.rows.first_mut().ok_or("runtime publication")?.key = Key::Runtime(scope);
    h.root
        .publish_runtime_readiness(
            &h.node,
            &AdmissionAuthorityPublicationV1::prepare(&runtime, now).map_err(debug)?,
        )
        .await
        .map_err(debug)?;

    let source =
        super::house_transfer_fixtures::RecoverySource::start_at(h, Some(now as u64)).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    admitted.item_fence = item_fence_of(db.current_session(admitted.game_session_id).await?);
    let ledger = Arc::new(Mutex::new(Ledger {
        balance: if interruption == InterruptedCheckout::Unfunded {
            0
        } else {
            25
        },
        world: uuid(if buy_after_transfer || legacy {
            target.as_bytes()
        } else {
            from.as_bytes()
        }),
        fail_before_debit: interruption == InterruptedCheckout::Unfunded,
        unit_kind_override: Some("COSMETIC"),
        ..Ledger::default()
    }));
    owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
        Box::new(LoseTwistAnswer(FakePlatform(ledger.clone()))),
        "oteryn-game/store-consumer".into(),
    ))));
    let request = wire::encode_purchase_request(&wire::StorePurchaseRequest {
        purchase_request_id: id(79),
        offer_key: OFFER.into(),
        catalog_revision: store::active_catalogue_revision().into(),
        price: 8,
        currency: "TIBIA_COIN".into(),
        requested_name: None,
    })
    .map_err(debug)?;
    let sent = || async {
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM store_purchase_requests WHERE purchase_request_id=$1 AND state=1 AND answer IS NULL)",
        ).bind(sqlx::types::Uuid::from_bytes(id(79))).fetch_one(&h.pool).await
    };
    if legacy {
        use crate::durability::store::PurchaseRequest;
        use oteryn_gameplay_economy::store as rules;

        let binding = rules::PurchaseStoreOffer {
            purchase_request_id: rules::PurchaseRequestId::from_bytes(id(79)).map_err(debug)?,
            account_id: crate::domain::AccountId::from_bytes(id(40)).map_err(debug)?,
            character_id: crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?,
            offer_key: OFFER.into(),
            catalog_revision: store::active_catalogue_revision().into(),
            price: 8,
            currency: rules::CurrencyKind::TibiaCoin,
        };
        h.root
            .record_purchase_request(PurchaseRequest {
                purchase_request_id: id(79),
                account_id: id(40),
                character_id: id(41),
                binding: binding.binding_digest().into(),
            })
            .await
            .map_err(debug)?;
    } else if !buy_after_transfer {
        assert_eq!(
            store::execute(
                &owner,
                admitted,
                1,
                wire::COMMAND_TYPE_STORE_PURCHASE,
                &request
            )
            .await
            .0,
            CommandStatus::Rejected,
        );
        if interruption == InterruptedCheckout::Paid {
            assert_eq!(ledger.lock().map_err(|_| "ledger")?.debits.as_slice(), [8]);
        }
    }
    assert_eq!(sent().await?, !buy_after_transfer);
    let transport = admitted.controller.ok_or("source controller")?.transport;
    assert!(matches!(
        db.release_logout_session(admitted.game_session_id, &account, transport)
            .await?,
        ExpiredLossReleaseV1::Released { .. }
    ));
    source
        .evidence
        .refresh_account(&h.root, &h.node, &account)
        .await
        .map_err(debug)?;

    let revision: String = sqlx::query_scalar(
        "SELECT character_revision::text FROM game_character_roots WHERE character_id=$1",
    )
    .bind(sqlx::types::Uuid::from_bytes(*character.as_bytes()))
    .fetch_one(&h.pool)
    .await?;
    let world_before: String = sqlx::query_scalar(
        "SELECT world_id::text FROM game_character_roots WHERE character_id=$1",
    )
    .bind(sqlx::types::Uuid::from_bytes(*character.as_bytes()))
    .fetch_one(&h.pool)
    .await?;
    let operation = uuid(&id(85));
    let character_text = uuid(character.as_bytes());
    let intent = format!(
        r#"{{"contract_version":2,"command":"TransferCharacterWorld","variant":"PLATFORM_USER_WORLD_TRANSFER","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"85","operation_id":"{operation}","character_id":"{character_text}","account_id":"{account}","expected_character_revision":"{revision}","expected_from_world_id":"{}","target_world_id":"{}","issued_at_source":"{now}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,
        uuid(&id(185)),
        uuid(from.as_bytes()),
        uuid(target.as_bytes()),
        now + 300,
    );
    let moved = h
        .root
        .decide_character_service(
            &authority,
            &h.node,
            "oteryn:character-authority:primary",
            ("TransferCharacterWorld", &operation, 85),
            Input::Intent(intent.as_bytes()),
        )
        .await;
    let command_disabled = !crate::native_admission_source::character_commands::character_service_command_enabled("TransferCharacterWorld");
    assert!(command_disabled);
    if command_disabled {
        assert!(
            matches!(&moved, Decision::Publish { result_code, .. } if result_code == "CHAR_CMD_UNSUPPORTED"),
            "disabled world transfer: {moved:?}"
        );
        let unchanged: (String, String) = sqlx::query_as(
            "SELECT world_id::text,character_revision::text FROM game_character_roots WHERE character_id=$1",
        )
        .bind(sqlx::types::Uuid::from_bytes(*character.as_bytes()))
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(unchanged, (world_before, revision));
        return Ok(());
    }
    assert!(
        matches!(&moved, Decision::Publish { result_code, .. } if result_code == "CHAR_CMD_OK"),
        "{moved:?}"
    );
    match interruption {
        InterruptedCheckout::Legacy(LegacyCheckout::SameSecond) => {
            assert_eq!(backfill_legacy_checkout(h, 0, None).await?, None);
            return Ok(());
        }
        InterruptedCheckout::Legacy(LegacyCheckout::BeforeFirstTransfer) => {
            let creation_world = sqlx::types::Uuid::from_bytes(*from.as_bytes());
            assert_eq!(
                backfill_legacy_checkout(h, -1, None).await?,
                Some(creation_world),
            );
            return Ok(());
        }
        _ => {}
    }

    let guards = AdmissionGuardStore::from_root(h.root.clone());
    let mut current = Source::new(now)?.current;
    current.world_id = target;
    let mut destination = Source::with_current(now, current)?;
    let keys: Vec<_> = destination.rows.iter().map(|row| row.key.clone()).collect();
    destination.rows = guards
        .load(&keys)
        .await
        .map_err(debug)?
        .into_iter()
        .collect::<Option<_>>()
        .ok_or("destination admission guards")?;
    for row in &destination.rows {
        if let State::Character {
            lease_generation, ..
        } = row.state
        {
            destination.current.character_lease_generation = lease_generation;
        }
    }
    let session = GameSessionId::decode(&id(110)).map_err(debug)?;
    let transport = AuthenticatedTransportRefV1::decode(&[8; 16]).map_err(debug)?;
    let login = destination.published_runtime_request(session, transport, [8; 32])?;
    let committed = db.commit(&login).await?;
    assert!(
        matches!(committed, FreshAdmissionDurableOutcomeV1::Committed(_)),
        "{committed:?}"
    );
    admitted.game_session_id = session;
    admitted.world_id = target;
    admitted.item_fence = item_fence_of(db.current_session(session).await?);
    admitted
        .controller
        .as_mut()
        .ok_or("destination controller")?
        .transport = transport;
    if buy_after_transfer {
        assert_eq!(
            store::execute(
                &owner,
                admitted,
                1,
                wire::COMMAND_TYPE_STORE_PURCHASE,
                &request,
            )
            .await
            .0,
            CommandStatus::Rejected,
        );
        assert!(sent().await?);
        assert_eq!(ledger.lock().map_err(|_| "ledger")?.debits.as_slice(), [8]);
        let checkout_world = sqlx::types::Uuid::from_bytes(*target.as_bytes());
        if unresolved_legacy {
            assert_eq!(backfill_legacy_checkout(h, 0, Some(checkout_world)).await?, None);
        } else {
            assert_eq!(
                backfill_legacy_checkout(h, 1, Some(checkout_world)).await?,
                Some(checkout_world),
            );
        }
    } else if interruption == InterruptedCheckout::Unfunded {
        ledger.lock().map_err(|_| "ledger")?.fail_before_debit = false;
    }
    if unresolved_legacy {
        let reserved = sqlx::query(
            "INSERT INTO game_store_item_reservations (purchase_request_id, character_id)
             SELECT purchase_request_id, character_id FROM store_purchase_requests
             WHERE purchase_request_id=$1 AND state=1 AND checkout_world_id IS NULL",
        ).bind(sqlx::types::Uuid::from_bytes(id(79))).execute(&h.pool).await?;
        assert_eq!(reserved.rows_affected(), 1);
    }
    owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
        Box::new(FakePlatform(ledger.clone())),
        "oteryn-game/store-consumer".into(),
    ))));
    let legacy_state = || async {
        sqlx::query_as::<_, (i16, bool, bool, bool)>(
            "SELECT p.state, p.answer IS NULL, p.checkout_world_id IS NULL,
                    EXISTS (SELECT 1 FROM game_store_item_reservations r
                            WHERE r.purchase_request_id=p.purchase_request_id)
             FROM store_purchase_requests p WHERE p.purchase_request_id=$1",
        ).bind(sqlx::types::Uuid::from_bytes(id(79))).fetch_one(&h.pool).await
    };
    let (status, bytes) = store::execute(
        &owner,
        admitted,
        2,
        wire::COMMAND_TYPE_STORE_PURCHASE,
        &request,
    )
    .await;
    assert_eq!(status, CommandStatus::Accepted);
    let code = wire::decode_purchase_result(&bytes).map_err(debug)?.code;
    if unresolved_legacy {
        assert_eq!(code, wire::StorePurchaseCode::OfferUnavailable);
        assert_eq!(legacy_state().await?, (1, true, true, true));
    } else {
        assert!(!sent().await?);
    }
    let replay = store::execute(
        &owner,
        admitted,
        3,
        wire::COMMAND_TYPE_STORE_PURCHASE,
        &request,
    )
    .await;
    assert_eq!(replay, (status, bytes));
    let copies: Option<i64> = sqlx::query_scalar(
        "SELECT copies FROM game_character_store_blessing_copies WHERE character_id=$1
           AND blessing_key='oteryn:blessing.twist_of_fate'",
    )
    .bind(sqlx::types::Uuid::from_bytes(*character.as_bytes()))
    .fetch_optional(&h.pool)
    .await?;
    if unresolved_legacy {
        assert_eq!(legacy_state().await?, (1, true, true, true));
        assert_eq!(copies, None);
    }
    let ledger = ledger.lock().map_err(|_| "ledger")?;
    match interruption {
        InterruptedCheckout::Paid | InterruptedCheckout::PaidAfterTransfer => {
            assert_eq!(code, wire::StorePurchaseCode::Accepted);
            assert_eq!(copies, Some(1));
            assert_eq!(ledger.debits.as_slice(), [8]);
            assert_eq!(ledger.balance, 17);
            assert_eq!(ledger.answers.len(), 1);
            assert_eq!(ledger.purchases, 2);
        }
        InterruptedCheckout::Unfunded => {
            assert_eq!(code, wire::StorePurchaseCode::InsufficientBalance);
            assert_eq!(copies, None);
            assert!(ledger.debits.is_empty());
            assert_eq!(ledger.balance, 0);
            assert_eq!(ledger.purchases, 1);
        }
        InterruptedCheckout::PaidSameSecondTransfer => {
            assert_eq!(ledger.debits.as_slice(), [8]);
            assert_eq!(ledger.balance, 17);
            assert_eq!(ledger.purchases, 1);
            assert_eq!(ledger.answers.len(), 1);
            assert!(ledger.answers.contains_key(&uuid(&id(79))));
        }
        InterruptedCheckout::Legacy(LegacyCheckout::Pending) => {
            assert!(ledger.debits.is_empty());
            assert_eq!(ledger.balance, 25);
            assert_eq!(ledger.purchases, 0);
            assert!(ledger.answers.is_empty());
        }
        InterruptedCheckout::Legacy(_) => return Err("migration-only case reached Store replay".into()),
    }
    Ok(())
}

async fn backfill_legacy_checkout(
    h: &Harness,
    seconds_from_transfer: i32,
    recorded_world: Option<sqlx::types::Uuid>,
) -> TestResult<Option<sqlx::types::Uuid>> {
    let migration = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../apps/game-server/migrations/3571_store_checkout_world.sql"
    ));
    let (_, migration) = migration.split_once("-- Backfill legacy checkout Worlds.")
        .ok_or("migration backfill start")?;
    let (backfill, _) = migration.split_once("-- Extend the immutable purchase binding.")
        .ok_or("migration backfill end")?;
    let request = sqlx::types::Uuid::from_bytes(id(79));
    let mut tx = h.pool.begin().await?;
    // Model a legacy checkout with a deterministic fractional timestamp relative to the transfer.
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    let updated = sqlx::query(
        "UPDATE store_purchase_requests p
         SET checkout_world_id=NULL,
             created_at=to_timestamp(t.occurred_at) + $2::int * interval '1 second'
                        + interval '100 milliseconds'
         FROM game_character_world_transfers t
         WHERE p.purchase_request_id=$1 AND p.checkout_world_id IS NOT DISTINCT FROM $3::uuid
           AND t.character_id=p.character_id",
    ).bind(request).bind(seconds_from_transfer).bind(recorded_world).execute(&mut *tx).await?;
    assert_eq!(updated.rows_affected(), 1);
    if let Some(world) = recorded_world {
        // The interrupted paid checkout was authorized before this World became Retro.
        let updated = sqlx::query("UPDATE game_spell_field_world_policies
            SET world_type=4 WHERE world_id=$1 AND world_policy_revision='policy-1'")
            .bind(world).execute(&mut *tx).await?;
        assert_eq!(updated.rows_affected(), 1);
    }
    sqlx::query("SET LOCAL session_replication_role=origin").execute(&mut *tx).await?;
    sqlx::raw_sql(backfill).execute(&mut *tx).await?;
    let backfilled: Option<sqlx::types::Uuid> = sqlx::query_scalar(
        "SELECT checkout_world_id FROM store_purchase_requests WHERE purchase_request_id=$1",
    ).bind(request).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(backfilled)
}
