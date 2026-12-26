use super::fixture::{Harness, debug, id};
use super::store_fixtures::{FakePlatform, Ledger, sha256};
use super::{TestResult, fresh_fixture::fresh::Source};
use crate::durability::admission_authority_guards::AdmissionGuardStore;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::character_last_position::{
    FinalLastPosition, LastPositionCell, LastPositionRecord, LastPositionWrite,
};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::fresh_admission::{ExpiredLossReleaseV1, FreshAdmissionStore};
use crate::durability::fresh_admission_composition::FreshAdmissionSubject;
use crate::durability::runtime_scope_assignment::{
    AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
    RuntimeScopeAssignmentWriter,
};
use crate::durability::store::{
    PreyStoreProduct, PurchaseRequest, PurchaseRequestState, StoreDurabilityError,
};
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1 as Key, AdmissionAuthorityGuardStateV1 as State,
    AdmissionAuthorityPublicationV1,
};
use crate::foundation::fresh_admission_durability::FreshAdmissionDurableOutcomeV1;
use crate::foundation::{
    AuthenticatedTransportRefV1, ChannelId, CharacterId, GameSessionId, GameSessionState,
    RuntimeScopeRefV1, WorldId,
};
use crate::gameplay_transport::canonical_uuid as uuid;
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::store::{StorePlatform, execute};
use crate::native_admission_source::character_commands::{Decision, Input};
use crate::native_admission_source::store::StoreClient;
use oteryn_gameplay_economy::store as rules;
use oteryn_protocol_oteryn::{CommandStatus, store as wire};
use std::sync::{Arc, Mutex};

const COMMAND: &str = "TransferCharacterWorld";
const CHARM_OFFER: &str = "store:charm-expansion";
const SLOT_OFFER: &str = "store:permanent-prey-slot";
const SLOT_BINDING: &str = "world transfer Permanent Prey Slot binding";
const SLOT_ANSWER: &str = r#"{"order_id":"01890a5d-ac96-774b-bcce-b302099a8057","operation_ids":["01890a5d-ac96-774b-bcce-b302099a8058"],"result":"ACCEPTED"}"#;

#[derive(Clone, Copy)]
enum Case {
    Position,
    Store,
    PreyReplay,
    PendingPrey,
    PendingCharm,
    PendingSlot,
    SlotStays,
    RefusedPrey,
    SlotReplay,
    CharmReplay,
    RefusedCharm,
    RefusedSlot,
    Gameplay,
}

#[test]
fn world_transfer_disposition_destination_login_save_and_logout() -> TestResult {
    run(Case::Position)
}

#[test]
fn world_transfer_disposition_character_bound_store_purchases() -> TestResult {
    run(Case::Store)
}

#[test]
fn world_transfer_disposition_replays_fulfilled_prey_purchase_without_second_debit() -> TestResult {
    run(Case::PreyReplay)
}

#[test]
fn world_transfer_disposition_replays_permanent_slot_and_linked_retry_from_destination() -> TestResult {
    run(Case::SlotReplay)
}

#[test]
fn world_transfer_disposition_replays_charm_expansion_after_lost_answer_retry() -> TestResult {
    run(Case::CharmReplay)
}

#[test]
fn world_transfer_disposition_admits_after_charm_refusal_without_separate_release() -> TestResult {
    run(Case::RefusedCharm)
}

#[test]
fn world_transfer_disposition_admits_after_permanent_slot_refusal() -> TestResult {
    run(Case::RefusedSlot)
}

#[test]
fn world_transfer_disposition_refuses_unfulfilled_expansions() -> TestResult {
    run(Case::PendingPrey)?;
    run(Case::PendingCharm)
}

#[test]
fn world_transfer_disposition_refuses_pending_slot_beside_owned_expansion() -> TestResult {
    run(Case::PendingSlot)
}

#[test]
fn world_transfer_disposition_keeps_permanent_slot_in_its_world() -> TestResult {
    run(Case::SlotStays)
}

#[test]
fn world_transfer_disposition_admits_after_refusal_without_separate_release() -> TestResult {
    run(Case::RefusedPrey)
}

#[test]
fn world_transfer_disposition_pvp_and_task_board() -> TestResult {
    run(Case::Gameplay)
}

fn run(case: Case) -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::journal_watchdog::run("world-transfer-disposition", move |stage| {
        super::fixture::run(async move |_| {
            let h = if matches!(case, Case::Store) {
                Harness::create_appearance(admin, "transfer_disposition").await?
            } else {
                Harness::create_with_admission_seed(admin, "transfer_disposition", true, false)
                    .await?
            };
            stage.set("World transfer and destination session");
            let result = exercise(&h, case).await;
            let cleanup = h.cleanup().await;
            result.and(cleanup)
        })
    })
}

async fn exercise(h: &Harness, case: Case) -> TestResult {
    let now = super::chat_world_fixture::clock(h).await?;
    let _clock = super::preadmission_fixtures::FrozenAdmissionClock::install(h, now).await?;
    sqlx::raw_sql(
        "CREATE OR REPLACE FUNCTION game_character_service_now() RETURNS BIGINT
         LANGUAGE sql STABLE SET search_path=pg_catalog,public AS 'SELECT value FROM preadm_clock.instant';
         CREATE OR REPLACE FUNCTION game_character_service_projection_now() RETURNS BIGINT
         LANGUAGE sql STABLE SET search_path=pg_catalog,public AS 'SELECT value FROM preadm_clock.instant';",
    )
    .execute(&h.pool)
    .await?;
    let world = WorldId::decode(&id(80)).map_err(debug)?;
    let from = WorldId::decode(&id(42)).map_err(debug)?;
    let channel = ChannelId::decode(&id(43)).map_err(debug)?;
    let character = CharacterId::decode(&id(41)).map_err(debug)?;
    let account = uuid(&id(40));
    let scope = RuntimeScopeRefV1::channel(world, channel);
    sqlx::query(
        "INSERT INTO game_control_scope_grants(control_role,world_id,channel_id,operation)
         VALUES(session_user,$1::uuid,$2::uuid,1)",
    )
    .bind(uuid(world.as_bytes()))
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
    for w in [from, world] {
        publish_world(h, now, w, channel).await?;
    }

    let source =
        super::house_transfer_fixtures::RecoverySource::start_at(h, Some(now as u64)).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    source
        .evidence
        .refresh_fresh_admission(&h.root, &h.node, &account, "house-fresh")
        .await
        .map_err(debug)?;
    h.root
        .publish_fresh_admission_sources(
            &authority,
            &h.node,
            &FreshAdmissionSubject {
                account_id: account.clone(),
                character_id: character,
                world_id: from,
                channel_id: channel,
                signing_key_id: "house-fresh".into(),
            },
            now,
        )
        .await
        .map_err(debug)?;
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let prey = if matches!(case, Case::PreyReplay) {
        let source_scope = RuntimeScopeRefV1::channel(from, channel);
        let (fence, transport) =
            admit(h, &store, now, &account, character, source_scope, Some(51)).await?;
        let request = reserve_prey(h, &authority, fence).await?;
        let platform_ledger = Arc::new(Mutex::new(Ledger {
            balance: request.price * 2,
            world: uuid(from.as_bytes()),
            ..Ledger::default()
        }));
        let platform = Arc::new(tokio::sync::Mutex::new(StoreClient::new(
            Box::new(FakePlatform(Arc::clone(&platform_ledger))),
            "oteryn-game/store-consumer".into(),
        )));
        let payload = wire::encode_purchase_request(&request).map_err(debug)?;
        let accepted = buy_prey(h, &authority, fence, transport, &platform, &payload).await?;
        assert_eq!(accepted.code, wire::StorePurchaseCode::Accepted);
        assert_eq!(accepted.order_id, Some(id(121)));
        assert_eq!(accepted.operation_id, Some(id(101)));
        let outcome = store
            .release_logout_session(fence.game_session_id, &account, transport)
            .await
            .map_err(debug)?;
        assert!(
            matches!(outcome, ExpiredLossReleaseV1::Released { .. }),
            "{outcome:?}"
        );
        Some((platform, platform_ledger, payload, accepted, request.price))
    } else if matches!(case, Case::SlotReplay) {
        // Buy through the real Store command with the active Platform quote. The first
        // answer is lost after the debit; a replacement ID links to and completes it.
        let source_scope = RuntimeScopeRefV1::channel(from, channel);
        let (fence, transport) =
            admit(h, &store, now, &account, character, source_scope, Some(51)).await?;
        let (revision, price) = slot_quote()?;
        let mut request = wire::StorePurchaseRequest {
            purchase_request_id: id(230),
            offer_key: SLOT_OFFER.into(),
            catalog_revision: revision,
            price,
            currency: "TIBIA_COIN".into(),
            requested_name: None,
        };
        let platform_ledger = Arc::new(Mutex::new(Ledger {
            balance: price * 2,
            world: uuid(from.as_bytes()),
            enforce_active_import: true,
            malformed: true,
            ..Ledger::default()
        }));
        let platform = Arc::new(tokio::sync::Mutex::new(StoreClient::new(
            Box::new(FakePlatform(Arc::clone(&platform_ledger))),
            "oteryn-game/store-consumer".into(),
        )));
        let original = wire::encode_purchase_request(&request).map_err(debug)?;
        let lost = store_command(h, &authority, fence, transport, &platform, &original).await?;
        assert_eq!(lost, (CommandStatus::Rejected, Vec::new()));
        platform_ledger.lock().map_err(debug)?.malformed = false;
        request.purchase_request_id = id(231);
        let replacement = wire::encode_purchase_request(&request).map_err(debug)?;
        let accepted = buy_prey(h, &authority, fence, transport, &platform, &replacement).await?;
        assert_eq!(accepted.code, wire::StorePurchaseCode::Accepted);
        assert_eq!(accepted.operation_id, Some(id(101)));
        let linked: String = sqlx::query_scalar(
            "SELECT world_id::text FROM game_store_purchase_retries WHERE retry_id=$1::uuid",
        )
        .bind(uuid(&id(231)))
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(linked, uuid(from.as_bytes()));
        let outcome = store
            .release_logout_session(fence.game_session_id, &account, transport)
            .await
            .map_err(debug)?;
        assert!(
            matches!(outcome, ExpiredLossReleaseV1::Released { .. }),
            "{outcome:?}"
        );
        Some((platform, platform_ledger, original, accepted, price))
    } else if matches!(case, Case::CharmReplay) {
        // The first answer is lost after the debit; the same request retries the
        // retained reservation and Platform replays its one order.
        let source_scope = RuntimeScopeRefV1::channel(from, channel);
        let (fence, transport) =
            admit(h, &store, now, &account, character, source_scope, Some(51)).await?;
        let request = wire::StorePurchaseRequest {
            purchase_request_id: id(230),
            offer_key: CHARM_OFFER.into(),
            catalog_revision: crate::gameplay_transport::store::active_catalogue_revision().into(),
            price: 450,
            currency: "TIBIA_COIN".into(),
            requested_name: None,
        };
        let platform_ledger = Arc::new(Mutex::new(Ledger {
            balance: 900,
            world: uuid(from.as_bytes()),
            malformed: true,
            ..Ledger::default()
        }));
        let platform = Arc::new(tokio::sync::Mutex::new(StoreClient::new(
            Box::new(FakePlatform(Arc::clone(&platform_ledger))),
            "oteryn-game/store-consumer".into(),
        )));
        let payload = wire::encode_purchase_request(&request).map_err(debug)?;
        let lost = store_command(h, &authority, fence, transport, &platform, &payload).await?;
        assert_eq!(lost, (CommandStatus::Rejected, Vec::new()));
        platform_ledger.lock().map_err(debug)?.malformed = false;
        let accepted = buy_prey(h, &authority, fence, transport, &platform, &payload).await?;
        assert_eq!(accepted.code, wire::StorePurchaseCode::Accepted);
        let outcome = store
            .release_logout_session(fence.game_session_id, &account, transport)
            .await
            .map_err(debug)?;
        assert!(
            matches!(outcome, ExpiredLossReleaseV1::Released { .. }),
            "{outcome:?}"
        );
        Some((platform, platform_ledger, payload, accepted, request.price))
    } else if matches!(case, Case::RefusedCharm) {
        // The definitive refusal releases the Charm reservation with its answer.
        let source_scope = RuntimeScopeRefV1::channel(from, channel);
        let (fence, transport) =
            admit(h, &store, now, &account, character, source_scope, Some(51)).await?;
        let journal = PurchaseRequest {
            purchase_request_id: id(230),
            account_id: id(40),
            character_id: *fence.character_id.as_bytes(),
            binding: b"world transfer Charm refusal".to_vec(),
        };
        h.root
            .record_purchase_request(journal.clone())
            .await
            .map_err(debug)?;
        assert!(
            h.root
                .reserve_charm_expansion_purchase(&authority, &h.node, fence, journal.clone())
                .await
                .map_err(debug)?
        );
        let refusal = br#"{"order_id":null,"operation_ids":[],"result":"INSUFFICIENT_BALANCE"}"#;
        h.root
            .record_store_answer_with_history(journal, refusal.to_vec(), None)
            .await
            .map_err(debug)?;
        let outcome = store
            .release_logout_session(fence.game_session_id, &account, transport)
            .await
            .map_err(debug)?;
        assert!(
            matches!(outcome, ExpiredLossReleaseV1::Released { .. }),
            "{outcome:?}"
        );
        None
    } else if matches!(case, Case::RefusedPrey | Case::RefusedSlot) {
        // The definitive refusal releases the reservation in its own transaction;
        // the later separate release is never run here.
        let source_scope = RuntimeScopeRefV1::channel(from, channel);
        let (fence, transport) =
            admit(h, &store, now, &account, character, source_scope, Some(51)).await?;
        let product = if matches!(case, Case::RefusedSlot) {
            PreyStoreProduct::PermanentSlot
        } else {
            PreyStoreProduct::ListExpansion
        };
        let (_, journal) = reserve_prey_journal(h, &authority, fence, product).await?;
        let refusal = br#"{"order_id":null,"operation_ids":[],"result":"INSUFFICIENT_BALANCE"}"#;
        h.root
            .record_store_answer_with_history(journal, refusal.to_vec(), None)
            .await
            .map_err(debug)?;
        let outcome = store
            .release_logout_session(fence.game_session_id, &account, transport)
            .await
            .map_err(debug)?;
        assert!(
            matches!(outcome, ExpiredLossReleaseV1::Released { .. }),
            "{outcome:?}"
        );
        None
    } else {
        seed(h, case).await?;
        None
    };

    let operation = uuid(&id(85));
    let character_text = uuid(character.as_bytes());
    let revision: String = sqlx::query_scalar(
        "SELECT character_revision::text FROM game_character_roots WHERE character_id=$1::uuid",
    )
    .bind(&character_text)
    .fetch_one(&h.pool)
    .await?;
    let intent = format!(
        r#"{{"contract_version":2,"command":"{COMMAND}","variant":"PLATFORM_USER_WORLD_TRANSFER","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"{}","source_revision":"85","operation_id":"{operation}","character_id":"{character_text}","account_id":"{account}","expected_character_revision":"{revision}","expected_from_world_id":"{}","target_world_id":"{}","issued_at_source":"{now}","expires_at_source":"{}","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}}"#,
        uuid(&id(185)),
        uuid(from.as_bytes()),
        uuid(world.as_bytes()),
        now + 300,
    );
    super::journal_inventory::runtime_role(&h.root).await?;
    let outcome = h
        .root
        .decide_character_service(
            &authority,
            &h.node,
            "oteryn:character-authority:primary",
            (COMMAND, &operation, 85),
            Input::Intent(intent.as_bytes()),
        )
        .await;
    let command_disabled = !crate::native_admission_source::character_commands::character_service_command_enabled(COMMAND);
    assert!(command_disabled);
    if command_disabled {
        assert!(
            matches!(&outcome, Decision::Publish { result_code, .. } if result_code == "CHAR_CMD_UNSUPPORTED"),
            "disabled world transfer: {outcome:?}"
        );
        let stored: (String, String) = sqlx::query_as(
            "SELECT world_id::text,character_revision::text FROM game_character_roots
             WHERE character_id=$1::uuid",
        )
        .bind(&character_text)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(stored, (uuid(from.as_bytes()), revision));
        return Ok(());
    }
    if matches!(
        case,
        Case::PendingPrey | Case::PendingCharm | Case::PendingSlot
    ) {
        assert!(
            matches!(&outcome, Decision::Publish { result_code, .. }
                if result_code == "CHAR_CMD_CHARACTER_NOT_TRANSFERABLE"),
            "unfulfilled expansion: {outcome:?}",
        );
        let stored: (String, String) = sqlx::query_as(
            "SELECT world_id::text,character_revision::text FROM game_character_roots
             WHERE character_id=$1::uuid",
        )
        .bind(&character_text)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(stored, (uuid(from.as_bytes()), revision));
        if matches!(case, Case::PendingSlot) {
            let refused = direct_disposition(h, &character_text, &uuid(world.as_bytes())).await?;
            assert!(
                refused.contains("every Prey Store purchase resolved"),
                "{refused}"
            );
        }
        return Ok(());
    }
    assert!(
        matches!(&outcome, Decision::Publish { result_code, .. } if result_code == "CHAR_CMD_OK"),
        "World transfer: {outcome:?}"
    );

    let (fence, transport) = admit(h, &store, now, &account, character, scope, None).await?;
    let domain_character = fence.character_id;
    match case {
        Case::Position => {
            let position = LastPositionRecord {
                world_id: world,
                cell: LastPositionCell {
                    x: 100,
                    y: 120,
                    floor: 7,
                },
                coordinate_frame_digest: [1; 32],
                map_revision_digest: [2; 32],
                server_artifact_digest: [3; 32],
                vitals: None,
                rest: None,
            };
            assert_eq!(
                h.root
                    .write_character_last_position(&authority, &h.node, fence, 1, position)
                    .await
                    .map_err(debug)?,
                LastPositionWrite::Written
            );
            let final_position = LastPositionRecord {
                cell: LastPositionCell {
                    x: 101,
                    ..position.cell
                },
                ..position
            };
            let result = store
                .with_final_position(FinalLastPosition {
                    record: final_position,
                    write_sequence: 2,
                })
                .release_logout_session(fence.game_session_id, &account, transport)
                .await
                .map_err(debug)?;
            assert!(
                matches!(result, ExpiredLossReleaseV1::Released { .. }),
                "{result:?}"
            );
            let session = store
                .current_session(fence.game_session_id)
                .await
                .map_err(debug)?;
            assert_eq!(session.session_state(), GameSessionState::Terminal);
            let stored: (String, i32, String) = sqlx::query_as(
                "SELECT world_id::text,tile_x,write_sequence::text FROM game_character_last_positions
                 WHERE character_id=$1::uuid",
            ).bind(&character_text).fetch_one(&h.pool).await?;
            assert_eq!(
                stored,
                (uuid(world.as_bytes()), final_position.cell.x, "2".into())
            );
        }
        Case::Store => {
            let tokens = h
                .root
                .read_cosmetic_token_balance(&authority, &h.node, fence)
                .await
                .map_err(debug)?;
            assert_eq!(tokens, 5);
            let grant_key = "store:outfit:field-surgeon".to_owned();
            let appearance = h
                .root
                .read_current_character_appearance_state(
                    &authority,
                    &h.node,
                    fence,
                    vec![grant_key.clone()],
                )
                .await
                .map_err(debug)?;
            assert!(appearance.earned.iter().any(|(key, _)| key == &grant_key));
            assert!(
                h.root
                    .prey_list_expansion_owned(&authority, domain_character)
                    .await
                    .map_err(debug)?
            );
            let bindings: (String, String, bool) = sqlx::query_as(
                "SELECT (SELECT world_id::text FROM game_character_prey_expansions WHERE character_id=$1::uuid),
                        (SELECT world_id::text FROM game_prey_expansion_purchases WHERE character_id=$1::uuid),
                        EXISTS(SELECT 1 FROM game_character_charm_expansions WHERE character_id=$1::uuid)",
            ).bind(&character_text).fetch_one(&h.pool).await?;
            assert_eq!(
                bindings,
                (uuid(world.as_bytes()), uuid(world.as_bytes()), true)
            );
            let operation: sqlx::types::Uuid = sqlx::query_scalar(
                "SELECT operation_id FROM store_delivery_receipts
                 WHERE character_id=$1::uuid AND entitlement_key='charm-expansion'",
            )
            .bind(&character_text)
            .fetch_one(&h.pool)
            .await?;
            let charm = h
                .root
                .grant_charm_expansion(
                    &authority,
                    &h.node,
                    fence,
                    *operation.as_bytes(),
                    crate::durability::store::DeliveryIdentity {
                        account_id: id(40),
                        character_id: *character.as_bytes(),
                        world_id: *world.as_bytes(),
                        fulfilment_unit_id: "charm-transfer".into(),
                    },
                )
                .await
                .map_err(debug)?;
            assert_eq!(charm.world_id, uuid(from.as_bytes()));
            assert_eq!(charm.decided_at, "1");
            let observed_at: i64 = sqlx::query_scalar(
                "SELECT observed_at FROM game_character_service_outbox WHERE character_id=$1::uuid",
            )
            .bind(&character_text)
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(observed_at, now, "service projection time is in seconds");
        }
        Case::PreyReplay => {
            let (platform, ledger, payload, accepted, price) =
                prey.ok_or("source Prey purchase")?;
            refuse_customized(h, &authority, fence, transport, &platform, &payload).await?;
            let replay = buy_prey(h, &authority, fence, transport, &platform, &payload).await?;
            assert_eq!(replay, accepted);
            let receipt_worlds: Vec<String> = sqlx::query_scalar(
                "SELECT world_id::text FROM store_delivery_receipts
                 WHERE character_id=$1::uuid AND entitlement_key='prey-list-expansion'",
            )
            .bind(&character_text)
            .fetch_all(&h.pool)
            .await?;
            assert_eq!(receipt_worlds, [uuid(from.as_bytes())]);
            let ledger = ledger.lock().map_err(debug)?;
            assert_eq!(ledger.purchases, 1);
            assert_eq!(ledger.debits, [price]);
            assert_eq!(ledger.balance, price);
            assert_eq!(ledger.receipts, 2);
        }
        Case::Gameplay => {
            use crate::durability::quest_state::QuestCause;
            use crate::durability::task_board::{TaskBoardCatalogue, TaskBoardCommand};
            use crate::foundation::{CommandId, CommandRef};
            use oteryn_gameplay_quests::quest::task_board::full::TaskBoardAction;
            let content: String = sqlx::query_scalar(
                "SELECT content_revision FROM game_character_roots WHERE character_id=$1::uuid",
            )
            .bind(&character_text)
            .fetch_one(&h.pool)
            .await?;
            let board = h
                .root
                .commit_task_board(
                    &authority,
                    &h.node,
                    fence,
                    TaskBoardCommand {
                        cause: QuestCause::Command(CommandRef::new(
                            fence.game_session_id,
                            CommandId::new(1).map_err(debug)?,
                        )),
                        action: TaskBoardAction::Query,
                        payload_binding: vec![0],
                    },
                    std::sync::Arc::new(TaskBoardCatalogue {
                        content_generation: None,
                        creatures: Vec::new(),
                        gameplay_content_revision: content.clone(),
                        progression: None,
                        content_revision: content,
                        items: Default::default(),
                        cosmetics: None,
                    }),
                    None,
                )
                .await
                .map_err(debug)?;
            assert!(board.refusal.is_none(), "{board:?}");
            assert!(board.view.data.expansion);
            use crate::durability::pvp_state::{PvpDeadlineKinds, PvpWriteAhead};
            h.root
                .write_ahead_pvp_deadlines(
                    &authority,
                    &h.node,
                    fence,
                    vec![PvpWriteAhead {
                        character_id: domain_character,
                        kinds: PvpDeadlineKinds {
                            logout_block: true,
                            ..Default::default()
                        },
                    }],
                )
                .await
                .map_err(debug)?;
            let pvp = h
                .root
                .read_pvp_state(&authority, &h.node, fence)
                .await
                .map_err(debug)?
                .ok_or("destination PvP state")?;
            assert!(pvp.adventurer_forfeited);
            assert!(pvp.readmission_clock.has_running_lock());
        }
        Case::SlotReplay => {
            let (platform, ledger, original, accepted, price) =
                prey.ok_or("source Permanent Prey Slot purchase")?;
            // The original request replays its retained answer through the Store command.
            refuse_customized(h, &authority, fence, transport, &platform, &original).await?;
            let replayed = buy_prey(h, &authority, fence, transport, &platform, &original).await?;
            assert_eq!(replayed, accepted, "original request from the destination");
            // The linked replacement ID resumes from its original's retained state.
            let mut request = wire::decode_purchase_request(&original).map_err(debug)?;
            request.purchase_request_id = id(231);
            let replacement = wire::encode_purchase_request(&request).map_err(debug)?;
            refuse_customized(h, &authority, fence, transport, &platform, &replacement).await?;
            let replayed = buy_prey(h, &authority, fence, transport, &platform, &replacement).await?;
            assert_eq!(replayed, accepted, "linked replacement ID from the destination");
            // An unlinked lookup finds nothing to resume in the destination World.
            assert!(
                h.root
                    .pending_prey_store_purchase(
                        id(40),
                        *domain_character.as_bytes(),
                        *world.as_bytes(),
                        PreyStoreProduct::PermanentSlot,
                        false,
                    )
                    .await
                    .map_err(debug)?
                    .is_none()
            );
            let stored: (i64, i64, i64, i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM game_account_prey_unlocks WHERE world_id=$1::uuid AND target=3),
                        (SELECT count(*) FROM game_account_prey_unlocks WHERE world_id=$2::uuid),
                        (SELECT count(*) FROM game_prey_expansion_purchases WHERE world_id=$2::uuid),
                        (SELECT count(*) FROM game_store_service_decisions WHERE outcome='COMMITTED' AND offer_key='store:permanent-prey-slot'),
                        (SELECT count(*) FROM game_store_purchase_retries WHERE world_id=$2::uuid)",
            )
            .bind(uuid(from.as_bytes()))
            .bind(uuid(world.as_bytes()))
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(stored, (1, 0, 0, 1, 0));
            let ledger = ledger.lock().map_err(debug)?;
            assert_eq!(ledger.debits, [price]);
            assert_eq!(ledger.balance, price);
        }
        Case::CharmReplay => {
            let (platform, ledger, payload, accepted, price) =
                prey.ok_or("source Charm expansion purchase")?;
            refuse_customized(h, &authority, fence, transport, &platform, &payload).await?;
            let replayed = buy_prey(h, &authority, fence, transport, &platform, &payload).await?;
            assert_eq!(replayed, accepted, "Charm expansion from the destination");
            let stored: (i64, i64, Option<String>, Option<String>) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM game_character_charm_expansions),
                        (SELECT count(*) FROM game_store_service_decisions WHERE outcome='COMMITTED' AND offer_key='store:charm-expansion'),
                        (SELECT max(world_id::text) FROM game_store_service_decisions WHERE outcome='COMMITTED' AND offer_key='store:charm-expansion'),
                        (SELECT max(world_id::text) FROM game_charm_expansion_purchases)",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(
                stored,
                (
                    1,
                    1,
                    Some(uuid(from.as_bytes())),
                    Some(uuid(world.as_bytes()))
                )
            );
            let ledger = ledger.lock().map_err(debug)?;
            assert_eq!(ledger.debits, [price]);
        }
        Case::RefusedCharm => {
            let reserved: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_charm_expansion_purchases")
                    .fetch_one(&h.pool)
                    .await?;
            assert_eq!(reserved, 0);
        }
        Case::SlotStays => {
            let stored: (Option<String>, i64, i64) = sqlx::query_as(
                "SELECT (SELECT world_id::text FROM game_prey_expansion_purchases WHERE slot_account_id IS NOT NULL),
                        (SELECT count(*) FROM game_account_prey_unlocks WHERE world_id=$1::uuid AND target=3),
                        (SELECT count(*) FROM game_account_prey_unlocks WHERE world_id=$2::uuid)",
            )
            .bind(uuid(from.as_bytes()))
            .bind(uuid(world.as_bytes()))
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(stored, (Some(uuid(from.as_bytes())), 1, 0));
            // The buyer replays the original request from the destination World.
            let journal = |account: [u8; 16], binding: &[u8]| PurchaseRequest {
                purchase_request_id: id(232),
                account_id: account,
                character_id: *domain_character.as_bytes(),
                binding: binding.to_vec(),
            };
            let replay = |request| {
                h.root.read_prey_store_purchase(
                    &authority,
                    &h.node,
                    fence,
                    request,
                    PreyStoreProduct::PermanentSlot,
                )
            };
            let replayed = replay(journal(id(40), SLOT_BINDING.as_bytes()))
                .await
                .map_err(debug)?;
            assert!(
                matches!(&replayed, Some(PurchaseRequestState::Answered(answer))
                    if answer.as_slice() == SLOT_ANSWER.as_bytes()),
                "{replayed:?}"
            );
            for other in [journal(id(40), b"other payload"), journal(id(44), SLOT_BINDING.as_bytes())] {
                let refused = replay(other).await;
                assert!(
                    matches!(refused, Err(StoreDurabilityError::ConflictingBinding)),
                    "{refused:?}"
                );
            }
            let after: (Option<String>, i64, i64, i64) = sqlx::query_as(
                "SELECT (SELECT world_id::text FROM game_prey_expansion_purchases WHERE slot_account_id IS NOT NULL),
                        (SELECT count(*) FROM game_account_prey_unlocks WHERE world_id=$1::uuid AND target=3),
                        (SELECT count(*) FROM game_account_prey_unlocks WHERE world_id=$2::uuid),
                        (SELECT count(*) FROM game_store_service_decisions WHERE outcome='COMMITTED' AND offer_key='store:permanent-prey-slot')",
            )
            .bind(uuid(from.as_bytes()))
            .bind(uuid(world.as_bytes()))
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(after, (Some(uuid(from.as_bytes())), 1, 0, 1));
        }
        Case::RefusedPrey | Case::RefusedSlot => {
            let reserved: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_prey_expansion_purchases")
                    .fetch_one(&h.pool)
                    .await?;
            assert_eq!(reserved, 0);
        }
        Case::PendingPrey | Case::PendingCharm | Case::PendingSlot => {
            return Err("unfinished expansion admitted".into());
        }
    }
    Ok(())
}

/// Run the World disposition trigger on its own, past the transfer-row proof, and
/// return the database refusal.
async fn direct_disposition(h: &Harness, character: &str, to: &str) -> TestResult<String> {
    let mut tx = h.pool.begin().await?;
    sqlx::raw_sql(
        "SET LOCAL session_replication_role = replica;
         ALTER TABLE game_character_roots ENABLE ALWAYS TRIGGER game_character_world_transfer_dispose;
         CREATE OR REPLACE FUNCTION game_character_world_transfer_rekeys(p_character UUID, p_from UUID, p_to UUID)
         RETURNS BOOLEAN LANGUAGE sql STABLE SET search_path=pg_catalog,public,pg_temp AS 'SELECT true';",
    )
    .execute(&mut *tx)
    .await?;
    let refused = sqlx::query("UPDATE game_character_roots SET world_id=$2::uuid WHERE character_id=$1::uuid")
        .bind(character)
        .bind(to)
        .execute(&mut *tx)
        .await
        .err()
        .ok_or("direct disposition admitted a pending Prey Store purchase")?;
    tx.rollback().await?;
    Ok(refused.to_string())
}

async fn publish_world(h: &Harness, now: i64, world: WorldId, channel: ChannelId) -> TestResult {
    let mut publisher = Source::new(now)?;
    publisher
        .rows
        .retain(|row| matches!(row.key, Key::Runtime(_)));
    let row = publisher.rows.first_mut().ok_or("runtime row")?;
    row.key = Key::Runtime(RuntimeScopeRefV1::channel(world, channel));
    let State::Runtime {
        world_policy_revision,
        ..
    } = &row.state
    else {
        return Err("runtime state".into());
    };
    sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,$1::uuid,$2)")
        .bind(uuid(world.as_bytes()))
        .bind(world_policy_revision)
        .execute(&h.pool)
        .await?;
    sqlx::query(
        "INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity)
         VALUES($1::uuid,$2,2,20,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'world-transfer-disposition')",
    ).bind(uuid(world.as_bytes())).bind(world_policy_revision).execute(&h.pool).await?;
    let publication = AdmissionAuthorityPublicationV1::prepare(&publisher, now).map_err(debug)?;
    h.root
        .publish_runtime_readiness(&h.node, &publication)
        .await
        .map_err(debug)?;
    Ok(())
}

async fn admit(
    h: &Harness,
    store: &FreshAdmissionStore,
    now: i64,
    account: &str,
    character: CharacterId,
    scope: RuntimeScopeRefV1,
    session_seed: Option<u8>,
) -> TestResult<(CurrentCharacterGameplayFence, AuthenticatedTransportRefV1)> {
    let keys = [
        Key::Account {
            account_id: account.into(),
        },
        Key::Character(character),
        Key::Runtime(scope),
    ];
    let guards = AdmissionGuardStore::from_root(h.root.clone());
    let rows = guards
        .load(&keys)
        .await
        .map_err(debug)?
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or("destination guards")?;
    let State::Character {
        lease_generation, ..
    } = rows[1].state
    else {
        return Err("character guard".into());
    };
    let mut current = Source::new(now)?.current;
    current.account_id = account.into();
    current.character_id = character;
    current.world_id = scope.world_id();
    current.channel_id = scope.channel_id().ok_or("channel scope")?;
    current.character_lease_generation = lease_generation;
    let mut source = Source::with_current(now, current)?;
    source
        .rows
        .retain(|row| matches!(row.key, Key::SigningTrust { .. }));
    let signing = AdmissionAuthorityPublicationV1::prepare(&source, now).map_err(debug)?;
    guards.publish(&signing).await.map_err(debug)?;
    source.rows.splice(..0, rows);
    let session = GameSessionId::decode(&id(session_seed.unwrap_or(50))).map_err(debug)?;
    let transport =
        AuthenticatedTransportRefV1::decode(&[session_seed.unwrap_or(9); 16]).map_err(debug)?;
    let request = source.request_with_nonce(
        session,
        transport,
        Some((account, &uuid(character.as_bytes()))),
        now,
        session_seed.map(|seed| [seed; 32]),
    )?;
    let outcome = store.commit(&request).await.map_err(debug)?;
    assert!(
        matches!(outcome, FreshAdmissionDurableOutcomeV1::Committed(_)),
        "World login: {outcome:?}"
    );
    let current = store.current_session(session).await.map_err(debug)?;
    let revision: String = sqlx::query_scalar(
        "SELECT character_revision::text FROM game_character_roots WHERE character_id=$1::uuid",
    )
    .bind(uuid(character.as_bytes()))
    .fetch_one(&h.pool)
    .await?;
    Ok((
        CurrentCharacterGameplayFence {
            character_id: crate::domain::CharacterId::from_bytes(*character.as_bytes())
                .map_err(debug)?,
            game_session_id: session,
            connection_generation: current.current_connection_generation(),
            character_lease_generation: current.current_character_lease().generation(),
            runtime_scope: current.current_runtime_scope(),
            scope_ownership_generation: current.current_scope_generation(),
            expected_character_revision: crate::domain::CharacterRevision::new(revision.parse()?)
                .map_err(debug)?,
        },
        transport,
    ))
}

async fn reserve_prey(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    fence: CurrentCharacterGameplayFence,
) -> TestResult<wire::StorePurchaseRequest> {
    Ok(reserve_prey_journal(h, authority, fence, PreyStoreProduct::ListExpansion)
        .await?
        .0)
}

async fn reserve_prey_journal(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    fence: CurrentCharacterGameplayFence,
    product: PreyStoreProduct,
) -> TestResult<(wire::StorePurchaseRequest, PurchaseRequest)> {
    // Start after quote validation because the live catalogue disables this offer.
    // The journal is still unanswered, so the Store command must debit and deliver.
    let request = wire::StorePurchaseRequest {
        purchase_request_id: id(230),
        offer_key: match product {
            PreyStoreProduct::ListExpansion => "store:prey-list-expansion".into(),
            PreyStoreProduct::PermanentSlot => SLOT_OFFER.into(),
        },
        catalog_revision: sha256(b"world transfer Prey test catalogue"),
        price: 37,
        currency: "TIBIA_COIN".into(),
        requested_name: None,
    };
    let account = id(40);
    let binding = rules::PurchaseStoreOffer {
        purchase_request_id: rules::PurchaseRequestId::from_bytes(request.purchase_request_id)
            .map_err(debug)?,
        account_id: crate::domain::AccountId::from_bytes(account).map_err(debug)?,
        character_id: fence.character_id,
        offer_key: request.offer_key.clone(),
        catalog_revision: request.catalog_revision.clone(),
        price: request.price,
        currency: rules::CurrencyKind::TibiaCoin,
    };
    let journal = PurchaseRequest {
        purchase_request_id: request.purchase_request_id,
        account_id: account,
        character_id: *fence.character_id.as_bytes(),
        binding: binding.binding_digest().to_vec(),
    };
    h.root
        .record_purchase_request(journal.clone())
        .await
        .map_err(debug)?;
    assert!(
        h.root
            .reserve_prey_store_purchase(authority, &h.node, fence, journal.clone(), product)
            .await
            .map_err(debug)?
    );
    Ok((request, journal))
}

async fn buy_prey(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    fence: CurrentCharacterGameplayFence,
    transport: AuthenticatedTransportRefV1,
    platform: &StorePlatform,
    payload: &[u8],
) -> TestResult<wire::StorePurchaseResult> {
    let (status, bytes) = store_command(h, authority, fence, transport, platform, payload).await?;
    if status != CommandStatus::Accepted {
        return Err(format!(
            "Prey purchase rejected in World {}: {status:?}",
            uuid(fence.runtime_scope.world_id().as_bytes())
        )
        .into());
    }
    wire::decode_purchase_result(&bytes).map_err(debug)
}

/// Store V1 rejects inapplicable Hireling customization on a replay as on a first request,
/// before any retained answer; the following replay proves nothing changed.
async fn refuse_customized(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    fence: CurrentCharacterGameplayFence,
    transport: AuthenticatedTransportRefV1,
    platform: &StorePlatform,
    payload: &[u8],
) -> TestResult {
    let request = wire::decode_purchase_request(payload).map_err(debug)?;
    let customization = wire::StoreHirelingCustomization {
        hireling_id: None,
        name: Some("Lumi".into()),
        sex: Some(1),
    };
    let customized =
        wire::encode_hireling_purchase_request(&request, &customization).map_err(debug)?;
    let refused = store_command(h, authority, fence, transport, platform, &customized).await?;
    assert_eq!(
        refused,
        (CommandStatus::Rejected, Vec::new()),
        "customized replay of {}",
        request.offer_key
    );
    Ok(())
}

fn slot_quote() -> TestResult<(String, u64)> {
    let active = include_str!("../../../../../../rulesets/economy/store/platform-catalogue.json");
    let doc: serde_json::Value = serde_json::from_str(active)?;
    let row = doc["offers"]
        .as_array()
        .ok_or("Platform offers")?
        .iter()
        .find(|row| row["offer_key"] == SLOT_OFFER && row["purchasable"] == true)
        .ok_or("Permanent Prey Slot Platform quote")?;
    let price = row["unit_price"].as_str().ok_or("unit price")?.parse()?;
    Ok((sha256(active.as_bytes()), price))
}

async fn store_command(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    fence: CurrentCharacterGameplayFence,
    transport: AuthenticatedTransportRefV1,
    platform: &StorePlatform,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let world = fence.runtime_scope.world_id();
    let (generation, _) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let deps = super::Dependencies::new()?;
    let mut owner = deps.owner(h, authority);
    owner.world_id = world;
    owner.active_generation = generation.active();
    owner.store = Some(Arc::clone(platform));
    let admitted = super::AdmittedSession {
        world_id: world,
        game_session_id: fence.game_session_id,
        controller: Some(super::ControllerBinding {
            transport,
            account_id: id(40),
        }),
        item_fence: Some(fence.item_fence()),
        runtime_actor: None,
        first_entry: FirstEntryOutcome::Positioned,
        ..deps.admitted
    };
    Ok(execute(
        &owner,
        admitted,
        1,
        wire::COMMAND_TYPE_STORE_PURCHASE,
        payload,
    )
    .await)
}

async fn seed(h: &Harness, case: Case) -> TestResult {
    let character = uuid(&id(41));
    let world = uuid(&id(42));
    if matches!(case, Case::Position) {
        sqlx::query(
            "INSERT INTO game_character_last_positions
             (character_id,world_id,tile_x,tile_y,tile_floor,coordinate_frame_digest,map_revision_digest,
              server_artifact_digest,character_lease_generation,write_sequence)
             VALUES ($1::uuid,$2::uuid,10,10,7,decode(repeat('01',32),'hex'),decode(repeat('02',32),'hex'),
                     decode(repeat('03',32),'hex'),1,1)",
        ).bind(&character).bind(&world).execute(&h.pool).await?;
        return Ok(());
    }

    let pending = match case {
        Case::PendingPrey => Some(
            "INSERT INTO game_prey_expansion_purchases(character_id,purchase_id,world_id)
            SELECT character_id,$1,world_id FROM game_character_roots",
        ),
        Case::PendingCharm => Some(
            "INSERT INTO game_charm_expansion_purchases(character_id,purchase_id,world_id)
            SELECT character_id,$1,world_id FROM game_character_roots",
        ),
        _ => None,
    };
    if matches!(case, Case::PendingSlot) {
        // A delivered List Expansion must not hide a pending Permanent Slot debit.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await?;
        sqlx::raw_sql(
            "INSERT INTO store_purchase_requests(purchase_request_id,account_id,character_id,binding_digest,state)
             SELECT p,account_id,character_id,decode(repeat('01',32),'hex'),1
             FROM game_character_roots CROSS JOIN unnest(ARRAY[uuidv7(),uuidv7()]) p;
             WITH buyer AS (SELECT character_id,world_id,account_id FROM game_character_roots),
             purchases AS (
                 SELECT purchase_request_id AS id, row_number() OVER (ORDER BY purchase_request_id) AS n
                 FROM store_purchase_requests
             ), prey AS (
                 INSERT INTO game_prey_expansion_purchases(character_id,purchase_id,world_id)
                 SELECT character_id,id,world_id FROM buyer,purchases WHERE n=1 RETURNING *
             ), prey_delivery AS (
                 INSERT INTO game_prey_expansion_deliveries(operation_id,character_id,world_id,occurrence,fulfilment_unit_id)
                 SELECT purchase_id,character_id,world_id,purchase_id,'prey-transfer' FROM prey RETURNING *
             ), prey_expansion AS (
                 INSERT INTO game_character_prey_expansions(character_id,world_id,delivery_operation_id)
                 SELECT character_id,world_id,operation_id FROM prey_delivery
             )
             INSERT INTO game_prey_expansion_purchases(character_id,purchase_id,world_id,slot_account_id)
             SELECT character_id,id,world_id,account_id FROM buyer,purchases WHERE n=2;",
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        return Ok(());
    }
    if let Some(reservation) = pending {
        let purchase: sqlx::types::Uuid = sqlx::query_scalar(
            "INSERT INTO store_purchase_requests(purchase_request_id,account_id,character_id,binding_digest,state)
             SELECT uuidv7(),account_id,character_id,decode(repeat('01',32),'hex'),1 FROM game_character_roots
             RETURNING purchase_request_id",
        ).fetch_one(&h.pool).await?;
        sqlx::query(reservation)
            .bind(purchase)
            .execute(&h.pool)
            .await?;
        return Ok(());
    }

    // Load already-committed gameplay rows, then run the transfer and subsequent
    // gameplay with all database guards enabled.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    match case {
        Case::Store => {
            sqlx::raw_sql(
                "INSERT INTO store_purchase_requests(purchase_request_id,account_id,character_id,binding_digest,state,answer)
                 SELECT p,account_id,character_id,decode(repeat('01',32),'hex'),2,convert_to('{}','UTF8')
                 FROM game_character_roots CROSS JOIN unnest(ARRAY[uuidv7(),uuidv7(),uuidv7()]) p;
                 WITH buyer AS (SELECT character_id,world_id,account_id FROM game_character_roots),
                 purchases AS (
                     SELECT purchase_request_id AS id, row_number() OVER (ORDER BY purchase_request_id) AS n
                     FROM store_purchase_requests
                 ), prey AS (
                     INSERT INTO game_prey_expansion_purchases(character_id,purchase_id,world_id)
                     SELECT character_id,id,world_id FROM buyer,purchases WHERE n=1 RETURNING *
                 ), prey_delivery AS (
                     INSERT INTO game_prey_expansion_deliveries(operation_id,character_id,world_id,occurrence,fulfilment_unit_id)
                     SELECT purchase_id,character_id,world_id,purchase_id,'prey-transfer' FROM prey RETURNING *
                 ), prey_expansion AS (
                     INSERT INTO game_character_prey_expansions(character_id,world_id,delivery_operation_id)
                     SELECT character_id,world_id,operation_id FROM prey_delivery
                 ), charm AS (
                     INSERT INTO game_charm_expansion_purchases(character_id,purchase_id,world_id)
                     SELECT character_id,id,world_id FROM buyer,purchases WHERE n=2 RETURNING *
                 ), charm_expansion AS (
                     INSERT INTO game_character_charm_expansions(character_id)
                     SELECT character_id FROM charm
                 ), charm_receipt AS (
                     INSERT INTO store_delivery_receipts(operation_id,account_id,character_id,world_id,
                         fulfilment_unit_id,result,recovery_generation,decided_at,receipt,entitlement_key,purchase_request_id)
                     SELECT operation.id,buyer.account_id,charm.character_id,charm.world_id,'charm-transfer','COMMITTED',1,1,
                         convert_to(jsonb_build_object(
                             'operation_id',operation.id,'account_id',buyer.account_id,'character_id',charm.character_id,
                             'world_id',charm.world_id,'fulfilment_unit_id','charm-transfer','result','COMMITTED',
                             'recovery_generation','1','decided_at','1'
                         )::text,'UTF8'),'charm-expansion',purchase_id
                     FROM charm,buyer,(SELECT uuidv7() AS id) operation
                 ), first_credit AS (
                     INSERT INTO game_character_cosmetic_token_entries(claim_id,character_id,world_id,amount,balance_before,balance_after)
                     SELECT uuidv7(),character_id,world_id,6,0,6 FROM buyer RETURNING *
                 ), earned AS (
                     INSERT INTO game_character_cosmetic_token_entries(claim_id,character_id,world_id,previous_claim_id,amount,balance_before,balance_after)
                     SELECT uuidv7(),character_id,world_id,claim_id,4,balance_after,10 FROM first_credit RETURNING *
                 ), balance AS (
                     INSERT INTO game_character_cosmetic_tokens(character_id,world_id,balance,last_claim_id)
                     SELECT character_id,world_id,balance_after,claim_id FROM earned
                 ), spent AS (
                     INSERT INTO game_cosmetic_token_purchases(purchase_id,character_id,world_id,price,spent_before,spent_after)
                     SELECT id,character_id,world_id,5,0,5 FROM buyer,purchases WHERE n=3 RETURNING *
                 ), spend_balance AS (
                     INSERT INTO game_character_cosmetic_token_spends(character_id,world_id,spent,last_purchase_id)
                     SELECT character_id,world_id,spent_after,purchase_id FROM spent
                 )
                 INSERT INTO game_character_store_cosmetics(character_id,world_id,offer_key,purchase_id,operation_id)
                 SELECT character_id,world_id,'store:outfit:field-surgeon',purchase_id,purchase_id FROM spent;",
            ).execute(&mut *tx).await?;
        }
        Case::Gameplay => {
            let body = oteryn_gameplay_quests::quest::task_board::full::TaskBoardData {
                expansion: true,
                ..Default::default()
            };
            sqlx::query(
                "INSERT INTO game_character_task_boards(character_id,world_id,body,committed_character_revision,cause_id,cause_ordinal)
                 VALUES ($1::uuid,$2::uuid,$3,2,uuidv7(),1)",
            ).bind(&character).bind(&world).bind(serde_json::to_value(body)?).execute(&mut *tx).await?;
            sqlx::query(
                "INSERT INTO game_character_pvp_state(character_id,world_id,adventurer_forfeited)
                 VALUES ($1::uuid,$2::uuid,true)",
            )
            .bind(&character)
            .bind(&world)
            .execute(&mut *tx)
            .await?;
            let dest = uuid(&id(80));
            sqlx::query(
                "INSERT INTO game_world_reset_epochs
                 (world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,
                  calendar,calendar_revision,activated_at,reset_month)
                 SELECT $1::uuid,0,d,'taskboard-transfer-test',d,d,d,'TIBIA_SERVER_SAVE_BERLIN_06',1,
                        statement_timestamp(),to_char(statement_timestamp(),'YYYY-MM')
                 FROM (SELECT decode(repeat('01',32),'hex') AS d) content",
            ).bind(&dest).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_world_reset_active VALUES ($1::uuid,0)")
                .bind(&dest)
                .execute(&mut *tx)
                .await?;
        }
        Case::SlotStays => {
            // The accepted answer and its receipt are what a later replay returns.
            // Only constants are formatted into this statement.
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                "WITH buyer AS (SELECT character_id,world_id,account_id FROM game_character_roots),
                 purchase AS (
                     INSERT INTO store_purchase_requests(purchase_request_id,account_id,character_id,binding_digest,state,answer)
                     SELECT '{}'::uuid,account_id,character_id,sha256('{SLOT_BINDING}'::bytea),2,convert_to('{SLOT_ANSWER}','UTF8')
                     FROM buyer RETURNING purchase_request_id AS id
                 ), slot AS (
                     INSERT INTO game_prey_expansion_purchases(character_id,purchase_id,world_id,slot_account_id)
                     SELECT character_id,id,world_id,account_id FROM buyer,purchase RETURNING *
                 ), receipt AS (
                     INSERT INTO store_delivery_receipts(operation_id,account_id,character_id,world_id,
                         fulfilment_unit_id,result,recovery_generation,decided_at,receipt,entitlement_key,purchase_request_id)
                     SELECT operation.id,buyer.account_id,slot.character_id,slot.world_id,'slot-transfer','COMMITTED',1,1,
                         convert_to(jsonb_build_object(
                             'operation_id',operation.id,'account_id',buyer.account_id,'character_id',slot.character_id,
                             'world_id',slot.world_id,'fulfilment_unit_id','slot-transfer','result','COMMITTED',
                             'recovery_generation','1','decided_at','1'
                         )::text,'UTF8'),'permanent-prey-slot',slot.purchase_id
                     FROM slot,buyer,(SELECT uuidv7() AS id) operation
                     RETURNING operation_id,account_id,world_id,character_id
                 )
                 INSERT INTO game_account_prey_unlocks
                     (account_id,world_id,unlock_kind,target,source,claiming_character_id,store_operation_id)
                 SELECT account_id,world_id,'PREY_SLOT_PERMANENT',3,'STORE_CLAIM',character_id,operation_id FROM receipt",
                uuid(&id(232)),
            )))
            .execute(&mut *tx)
            .await?;
        }
        Case::Position
        | Case::PendingPrey
        | Case::PendingCharm
        | Case::PendingSlot
        | Case::RefusedPrey
        | Case::RefusedSlot
        | Case::SlotReplay
        | Case::CharmReplay
        | Case::RefusedCharm
        | Case::PreyReplay => {}
    }
    tx.commit().await?;
    Ok(())
}
