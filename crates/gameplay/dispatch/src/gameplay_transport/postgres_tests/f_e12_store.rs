use std::sync::{Arc, Mutex};

use super::fixture::{Harness, debug, id, run};
use super::hireling_store_fixtures::{
    FakePlatform, Ledger, command, count, new_hire, purchase, serve, uuid,
};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::store_fixtures::{fresh_store_session, serve_uncertain};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::store::{HirelingStoreAction, PurchaseRequest, StoreDurabilityError};
use crate::foundation::CommandStatus;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::{AdmittedSession, FirstEntryOutcome};
use crate::native_admission_source::store::StoreClient;
use oteryn_protocol_oteryn::store::{self as wire, StorePurchaseCode as Code};

#[derive(Clone, Copy)]
enum Case {
    Service,
    Refusals,
    LostReply,
}

#[test]
fn hire_configure_and_unlock_house_services_with_crystal_prices_and_one_lamp() -> TestResult {
    run_case(
        Case::Service,
        "hire_configure_and_unlock_house_services_with_crystal_prices_and_one_lamp",
    )
}

#[test]
fn ineligible_hireling_purchases_return_exact_codes_without_debit() -> TestResult {
    run_case(
        Case::Refusals,
        "ineligible_hireling_purchases_return_exact_codes_without_debit",
    )
}

#[test]
fn paid_service_lost_reply_recovers_once_and_obsolete_session_cannot_reserve() -> TestResult {
    run_case(
        Case::LostReply,
        "paid_service_lost_reply_recovers_once_and_obsolete_session_cannot_reserve",
    )
}

fn run_case(case: Case, name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run(name, move || {
        run(async move |admin| {
            let h = Harness::create_with_admission_seed(admin, "f_e12_store", true, false).await?;
            let outcome = scenario(&h, case).await;
            h.cleanup().await?;
            outcome?;
            println!("POSTGRES_CASE_COMPLETED {name}");
            Ok(())
        })
    })
}

async fn scenario(h: &Harness, case: Case) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let (content, _) = crate::content::native_gameplay::test_support::activated_with_loot_tables(
        deps.admitted.world_id,
        None,
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(content.active().ok_or("active content")?);
    deps.initialize(&owner).await;
    owner
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;

    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(admitted.game_session_id)
        .await?
        .0;
    admitted.item_fence =
        Some(crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?);
    let account: Vec<u8> =
        sqlx::query_scalar("SELECT uuid_send(account_id) FROM game_character_roots")
            .fetch_one(&h.pool)
            .await?;
    admitted.controller.as_mut().ok_or("controller")?.account_id =
        account.try_into().map_err(|_| "account UUID")?;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        &[
            OfferedCapability {
                id: 3,
                requires: &[],
            },
            OfferedCapability {
                id: 51,
                requires: &[],
            },
            OfferedCapability {
                id: 154,
                requires: &[],
            },
            OfferedCapability {
                id: 165,
                requires: &[3, 51],
            },
            OfferedCapability {
                id: 250,
                requires: &[165],
            },
        ],
        &[3, 51, 154, 165, 250],
    )
    .ok_or("capabilities")?;
    let ledger = Arc::new(Mutex::new(Ledger {
        balance: 10_000,
        world: uuid(admitted.world_id.as_bytes()),
        ..Ledger::default()
    }));
    owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
        Box::new(FakePlatform(ledger.clone())),
        "oteryn-game/store-consumer".into(),
    ))));

    let hire = purchase(
        &owner,
        &mut admitted,
        command(52, 25440, 150, Some(new_hire("Alex Moon")))?,
    )
    .await?;
    assert_eq!(hire.code, Code::Accepted);
    let hireling = hire.operation_id.ok_or("hire identity")?;
    match case {
        Case::Service => services(h, &owner, &mut admitted, &ledger, hireling).await,
        Case::Refusals => refusals(h, &owner, &mut admitted, &ledger).await,
        Case::LostReply => lost_reply(h, &owner, admitted, &ledger).await,
    }
}

fn ledger_state(ledger: &Mutex<Ledger>) -> TestResult<(usize, u64)> {
    let ledger = ledger.lock().map_err(|_| "Platform ledger")?;
    Ok((ledger.debits, ledger.balance))
}

async fn lamp(h: &Harness, hireling: [u8; 16]) -> TestResult<String> {
    Ok(sqlx::query_scalar(
        "SELECT h.lamp_item_instance_id::text FROM game_house_hirelings h
        JOIN game_item_character_inbox_locations l ON l.item_instance_id=h.lamp_item_instance_id
          AND l.character_id=h.owner_character_id
        WHERE h.hireling_id=$1::uuid",
    )
    .bind(uuid(&hireling))
    .fetch_one(&h.pool)
    .await?)
}

async fn receipt(h: &Harness, reply: &wire::StorePurchaseResult) -> TestResult<Vec<u8>> {
    assert_eq!(reply.code, Code::Accepted);
    assert!(reply.order_id.is_some());
    Ok(sqlx::query_scalar(
        "SELECT receipt FROM store_delivery_receipts WHERE operation_id=$1::uuid",
    )
    .bind(uuid(&reply.operation_id.ok_or("service operation")?))
    .fetch_one(&h.pool)
    .await?)
}

async fn services(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    ledger: &Mutex<Ledger>,
    hireling: [u8; 16],
) -> TestResult {
    let lamp_id = lamp(h, hireling).await?;
    let rename = wire::StoreHirelingCustomization {
        hireling_id: Some(hireling),
        name: Some("Morgan Moon".into()),
        sex: None,
    };
    // Crystal 201189f8 data/modules/scripts/gamestore/gamestore.lua:6316.
    let renamed = purchase(owner, admitted, command(53, 25438, 250, Some(rename))?).await?;
    assert!(!receipt(h, &renamed).await?.is_empty());
    let name: String =
        sqlx::query_scalar("SELECT name FROM game_house_hirelings WHERE hireling_id=$1::uuid")
            .bind(uuid(&hireling))
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(name, "Morgan Moon");

    let (status, payload) = serve(
        owner,
        admitted,
        (
            wire::COMMAND_TYPE_STORE_CATALOGUE_PAGE,
            wire::encode_catalogue_request(&wire::StoreCatalogueRequest {
                category: "houses.hirelings".into(),
                page_cursor: String::new(),
            })
            .map_err(debug)?,
        ),
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    let page = wire::decode_catalogue_page(&payload).map_err(debug)?;
    assert!(page.next_page_cursor.is_empty());
    let offers: Vec<_> = page
        .offers
        .iter()
        .map(|offer| {
            (
                offer.offer_key.as_str(),
                offer.title.as_str(),
                offer.price,
                offer.currency.as_str(),
            )
        })
        .collect();
    // Crystal 201189f8 data/modules/scripts/gamestore/gamestore.lua:6305-6366.
    // The Store cursor orders by offer key. The same donor lines bind roles and prices.
    assert_eq!(
        offers,
        [
            ("store:hireling:1001", "Hireling Banker", 250, "TIBIA_COIN"),
            ("store:hireling:1002", "Hireling Cook", 900, "TIBIA_COIN"),
            ("store:hireling:1003", "Hireling Steward", 250, "TIBIA_COIN"),
            ("store:hireling:1004", "Hireling Trader", 250, "TIBIA_COIN"),
            (
                "store:hireling:25437",
                "Hireling Sex Change",
                120,
                "TIBIA_COIN"
            ),
            (
                "store:hireling:25438",
                "Hireling Name Change",
                250,
                "TIBIA_COIN"
            ),
            (
                "store:hireling:25440",
                "Hireling Apprentice",
                150,
                "TIBIA_COIN"
            ),
        ]
    );
    let mut expected_balance = 9_600;
    for (i, (role, price)) in [(1001, 250), (1002, 900), (1003, 250), (1004, 250)]
        .into_iter()
        .enumerate()
    {
        let purchased = purchase(
            owner,
            admitted,
            command(54 + u8::try_from(i)?, role, price, None)?,
        )
        .await?;
        assert!(!receipt(h, &purchased).await?.is_empty());
        let entitlement: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_hireling_entitlements e
            JOIN game_house_hirelings h ON h.owner_character_id=e.character_id
            WHERE h.hireling_id=$1::uuid AND e.entitlement_id=$2",
        )
        .bind(uuid(&hireling))
        .bind(i16::try_from(role)?)
        .fetch_one(&h.pool)
        .await?;
        expected_balance -= price;
        assert_eq!(ledger_state(ledger)?, (3 + i, expected_balance));
        assert_eq!(entitlement, 1);
        assert_eq!(lamp(h, hireling).await?, lamp_id);

        use oteryn_protocol_oteryn::hireling::management;
        let (status, payload) = serve(
            owner,
            admitted,
            (
                management::COMMAND_TYPE_HIRELING_MANAGEMENT,
                management::Request::List.encode(),
            ),
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        let Some(management::Reply::State(entries)) = management::Reply::decode_wire(&payload)
        else {
            return Err("missing hireling list after purchase".into());
        };
        let [entry] = entries.as_slice() else {
            return Err("expected one owned hireling after purchase".into());
        };
        assert_eq!(entry.hireling, hireling);
        assert_eq!(entry.name, "Morgan Moon");
        assert_eq!(entry.skills, (1 << (i + 1)) - 1);
    }
    assert_eq!(
        count(h, "SELECT count(*) FROM game_house_hirelings").await?,
        1
    );
    assert_eq!(
        count(h, "SELECT count(*) FROM store_delivery_receipts").await?,
        6
    );
    Ok(())
}

async fn refusals(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    ledger: &Mutex<Ledger>,
) -> TestResult {
    ledger.lock().map_err(|_| "Platform ledger")?.balance = 899;
    let missing = wire::StoreHirelingCustomization {
        hireling_id: Some(id(240)),
        name: None,
        sex: None,
    };
    let before = ledger_state(ledger)?;
    for (label, intent, code) in [
        (
            "missing identity",
            command(60, 25437, 120, Some(missing))?,
            Code::OfferUnavailable,
        ),
        (
            "stale quote",
            command(61, 1002, 899, None)?,
            Code::StaleQuote,
        ),
        (
            "insufficient funds for Cook",
            command(62, 1002, 900, None)?,
            Code::InsufficientBalance,
        ),
    ] {
        let result = purchase(owner, admitted, intent).await?;
        assert_eq!(
            (result.code, result.order_id, result.operation_id),
            (code, None, None),
            "{label}"
        );
        assert_eq!(ledger_state(ledger)?, before, "{label}");
        assert_eq!(
            count(h, "SELECT count(*) FROM game_hireling_entitlements").await?,
            0,
            "{label}"
        );
        assert_eq!(
            count(h, "SELECT count(*) FROM store_delivery_receipts").await?,
            1,
            "{label}"
        );
        assert_eq!(
            count(
                h,
                "SELECT count(*) FROM game_hireling_store_reservations WHERE state=1"
            )
            .await?,
            0,
            "{label}"
        );
    }
    // Fill the character's real hireling capacity via purchases, then attempt one more
    // with sufficient funds and remaining Inbox space.
    ledger.lock().map_err(|_| "Platform ledger")?.balance = 2_000;
    for (offset, name) in [
        "Alden", "Bryn", "Cora", "Dara", "Elin", "Faye", "Glen", "Hana", "Iris",
    ]
    .into_iter()
    .enumerate()
    {
        let hired = purchase(
            owner,
            admitted,
            command(70 + u8::try_from(offset)?, 25440, 150, Some(new_hire(name)))?,
        )
        .await?;
        assert_eq!(hired.code, Code::Accepted);
    }
    let before = ledger_state(ledger)?;
    assert_eq!(before.1, 650);
    assert_eq!(
        count(
            h,
            "SELECT count(*) FROM game_item_character_inbox_locations"
        )
        .await?,
        10
    );
    let capped = purchase(
        owner,
        admitted,
        command(79, 25440, 150, Some(new_hire("Jana")))?,
    )
    .await?;
    assert_eq!(
        (capped.code, capped.order_id, capped.operation_id),
        (Code::OfferUnavailable, None, None)
    );
    assert_eq!(ledger_state(ledger)?, before);
    assert_eq!(
        count(h, "SELECT count(*) FROM game_house_hirelings").await?,
        10
    );
    assert_eq!(
        count(h, "SELECT count(*) FROM store_delivery_receipts").await?,
        10
    );
    Ok(())
}

async fn lost_reply(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    ledger: &Mutex<Ledger>,
) -> TestResult {
    let obsolete =
        super::quest_collect_owed_fixtures::gameplay_fence(owner, admitted.game_session_id).await?;
    let account = admitted.controller.ok_or("controller")?.account_id;
    let order = command(65, 1002, 900, None)?;
    ledger
        .lock()
        .map_err(|_| "Platform ledger")?
        .lose_next_answer = true;
    serve_uncertain(owner, &mut admitted, order.clone()).await?;
    assert_eq!(ledger_state(ledger)?, (2, 8_950));
    assert_eq!(
        count(h, "SELECT count(*) FROM game_hireling_entitlements").await?,
        0
    );

    let (mut successor, _) = fresh_store_session(h, owner, admitted, 109).await?;
    let fence = successor.item_fence.ok_or("successor item fence")?;
    assert!(fence.character_lease_generation > obsolete.character_lease_generation);
    assert_ne!(successor.game_session_id, admitted.game_session_id);

    let stale = h
        .root
        .reserve_hireling_store_purchase(
            owner.character,
            owner.holder,
            PurchaseRequest {
                purchase_request_id: id(66),
                account_id: account,
                character_id: *obsolete.character_id.as_bytes(),
                binding: vec![1; 32],
            },
            HirelingStoreAction::Unlock {
                entitlement_id: 1001,
            },
            obsolete,
            *admitted.channel_id.as_bytes(),
            None,
        )
        .await;
    assert!(
        matches!(stale, Err(StoreDurabilityError::AuthorityRejected)),
        "{stale:?}"
    );

    let recovered = purchase(owner, &mut successor, order.clone()).await?;
    // The fixture gives the second paid order its original Platform identities.
    assert_eq!(
        (recovered.order_id, recovered.operation_id),
        (Some(id(132)), Some(id(102)))
    );
    let original = receipt(h, &recovered).await?;
    assert_eq!(purchase(owner, &mut successor, order).await?, recovered);
    assert_eq!(receipt(h, &recovered).await?, original);
    assert_eq!(ledger_state(ledger)?, (2, 8_950));
    assert_eq!(
        count(
            h,
            "SELECT count(*) FROM game_hireling_entitlements WHERE entitlement_id=1002"
        )
        .await?,
        1
    );
    assert_eq!(
        count(h, "SELECT count(*) FROM game_hireling_entitlements").await?,
        1
    );
    assert_eq!(
        count(h, "SELECT count(*) FROM store_delivery_receipts").await?,
        2
    );
    Ok(())
}
