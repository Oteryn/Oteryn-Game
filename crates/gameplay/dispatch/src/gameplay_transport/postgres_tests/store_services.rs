//! Crystal Store services through the same handler used by command 185.
use super::fixture::{Harness, debug, id, run};
use super::store_fixtures::{FakePlatform, Ledger, uuid};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::CommandStatus;
use crate::gameplay_transport::store::{
    RuntimeCatalogue, active_catalogue_revision, execute, execute_with_catalogue,
};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use crate::native_admission_source::store::StoreClient;
use oteryn_protocol_oteryn::store as wire;
use std::sync::{Arc, Mutex};

#[test]
fn store_wildcard_packs_credit_once_and_refuse_over_cap_before_debit() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-wildcards", || {
        scenario(Scenario::Wildcards)
    })
}

#[test]
fn store_xp_boost_projects_and_replays_tiers_until_the_next_server_save() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-xp-boost", || {
        scenario(Scenario::XpBoost)
    })
}

#[test]
fn store_blessing_bundle_grants_every_blessing_and_refuses_while_any_is_at_cap() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-blessings", || {
        scenario(Scenario::Blessings)
    })
}

#[test]
fn store_service_effect_failure_rolls_back_and_replays_after_catalogue_change() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-service-rollback", || {
        scenario(Scenario::Rollback)
    })
}

#[test]
fn store_weekly_expansion_commits_the_task_board_and_refuses_a_second_purchase() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-weekly-expansion", || {
        scenario(Scenario::Weekly)
    })
}

#[test]
fn store_reward_access_is_spent_once_by_a_daily_claim_away_from_the_shrine() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-reward-access", || {
        scenario(Scenario::RewardAccess { dead: false })
    })
}

#[test]
fn store_reward_access_keeps_the_token_when_the_player_is_dead() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-reward-access-dead", || {
        scenario(Scenario::RewardAccess { dead: true })
    })
}

#[test]
fn store_temple_teleport_waits_for_the_next_login_and_is_sold_once_until_then() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-temple-teleport", || {
        scenario(Scenario::Teleport)
    })
}

#[test]
fn store_main_character_change_is_the_only_way_to_change_a_chosen_main() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-main-character", || {
        scenario(Scenario::MainCharacter)
    })
}

#[test]
fn store_premium_time_registers_exact_platform_days_and_replays_without_regranting() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-premium-time", || {
        scenario(Scenario::Premium)
    })
}

#[test]
fn store_service_retry_settles_a_paid_hold_left_before_operation_binding() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-unbound-hold", || {
        scenario(Scenario::UnboundHold { old_quote: false })
    })
}

#[test]
fn store_service_retry_after_a_catalogue_revision_change_delivers_the_paid_hold() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-unbound-old-quote", || {
        scenario(Scenario::UnboundHold { old_quote: true })
    })
}

enum Scenario {
    Wildcards,
    UnboundHold { old_quote: bool },
    XpBoost,
    Blessings,
    Rollback,
    Weekly,
    RewardAccess { dead: bool },
    Premium,
    Teleport,
    MainCharacter,
}

fn scenario(scenario: Scenario) -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "store_services", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let content = matches!(
            scenario,
            Scenario::Weekly | Scenario::RewardAccess { .. } | Scenario::XpBoost
        )
        .then(|| {
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                deps.admitted.world_id,
                None,
            )
        });
        let deps = if let Some((controller, pin)) = &content {
            let start = pin.entry_start();
            let channel_pin = crate::foundation::ChannelContentPin::from_activation(
                deps.admitted.world_id,
                pin.activation_sequence(),
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                pin.frame_binding().digest(),
                pin.qualified_room().map_revision_digest(),
                (start.x, start.y, start.floor),
            );
            let native = controller
                .active()
                .and_then(|active| active.native_gameplay())
                .ok_or("active gameplay")?;
            Dependencies::with_content(
                channel_pin,
                pin.qualified_room().clone(),
                native.spell_book().clone(),
            )?
        } else {
            deps
        };
        let mut owner = deps.owner(&h, &authority);
        if let Some((controller, _)) = &content {
            owner.active_generation = Some(controller.active().ok_or("active generation")?);
        }
        if let Some((_, pin)) = content
            .as_ref()
            .filter(|_| matches!(scenario, Scenario::Weekly))
        {
            let base =
                oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                    .map_err(debug)?;
            owner.quest_catalogue = Some(Arc::new(
                oteryn_gameplay_quests::quest::task_board::extend(base.catalogue())
                    .map_err(debug)?,
            ));
            let world = deps.admitted.world_id;
            let channel = deps.admitted.channel_id;
            sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,NULL,$4,$5,$6)")
                .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).bind(pin.activation_sequence().to_string())
                .bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice())
                .execute(&h.pool).await?;
            sqlx::query("SELECT game_world_reset_initialize(encode($1,'hex')::uuid,$2,$3,$2,$4,$5,'TIBIA_SERVER_SAVE_BERLIN_06',1)")
                .bind(world.as_bytes().as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind("taskboard-test-map")
                .bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice())
                .execute(&h.pool).await?;
        }
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?
                .0;
        let account: Vec<u8> =
            sqlx::query_scalar("SELECT uuid_send(account_id) FROM game_character_roots")
                .fetch_one(&h.pool)
                .await?;
        let mut admitted = deps.admitted;
        admitted.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
        admitted.item_fence =
            Some(crate::gameplay_transport::item_fence_of(current).ok_or("fence")?);
        // Bind the lease that a normal first entry binds.
        deps.bind_lease(admitted.item_fence.ok_or("item fence")?)
            .await?;
        let mut controller = admitted.controller.ok_or("controller")?;
        controller.account_id = account.try_into().map_err(|_| "account length")?;
        admitted.controller = Some(controller);
        let ledger = Arc::new(Mutex::new(Ledger {
            balance: 800,
            premium_days: matches!(scenario, Scenario::Premium).then_some(30),
            service_grants: true,
            enforce_active_import: matches!(scenario, Scenario::XpBoost),
            world: uuid(admitted.world_id.as_bytes()),
            ..Ledger::default()
        }));
        owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
            Box::new(FakePlatform(ledger.clone())),
            "oteryn-game/store-consumer".into(),
        ))));
        let debits = match scenario {
            Scenario::Wildcards => {
                wildcards(&h, &owner, admitted).await?;
                vec![200, 200, 50, 50]
            }
            Scenario::UnboundHold { old_quote } => {
                unbound_hold(&h, &owner, admitted, &ledger, old_quote).await?;
                vec![50]
            }
            Scenario::XpBoost => {
                xp_boost(&h, &owner, admitted).await?;
                vec![30, 45, 90, 180, 360, 30]
            }
            Scenario::Blessings => {
                blessings(&h, &owner, admitted).await?;
                vec![650]
            }
            Scenario::Rollback => {
                rollback(&h, &owner, admitted).await?;
                vec![650]
            }
            Scenario::Weekly => {
                weekly_expansion(&h, &owner, admitted).await?;
                vec![450]
            }
            Scenario::RewardAccess { dead } => {
                reward_access(&h, &owner, admitted, dead).await?;
                vec![100; if dead { 1 } else { 4 }]
            }
            Scenario::Teleport => {
                teleport(&h, &owner, admitted).await?;
                vec![15]
            }
            Scenario::MainCharacter => {
                main_character(&h, &authority, &owner, admitted).await?;
                vec![250]
            }
            Scenario::Premium => {
                premium(&h, &owner, admitted).await?;
                vec![250]
            }
        };
        assert_eq!(ledger.lock().map_err(|_| "ledger poisoned")?.debits, debits);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

const PACK_FIVE: &str = "store:prey-wildcards-5";
const PACK_TWENTY: &str = "store:prey-wildcards-20";
const PREMIUM: &str = "store:premium-30d";
const ACCESS: &str = "store:instant-reward-access";
const ACCESS_PACK: &str = "store:instant-reward-access-30";
const TELEPORT: &str = "store:temple-teleport";
const MAIN_CHARACTER: &str = "store:main-character-change";
const WEEKLY: &str = "store:permanent-weekly-task-expansion";
const ALL_BLESSINGS: &str = "store:all-blessings-5";

fn catalogue() -> TestResult<RuntimeCatalogue> {
    RuntimeCatalogue::from_json(&serde_json::to_vec(&serde_json::json!({
        "schema":"OTERYN_STORE_RUNTIME_CATALOGUE/v1",
        "source":{"crystal":"201189f871d23597b82caf88fd611454a2ddefb8"},
        "offers":[{
            "key":ALL_BLESSINGS, "category":"consumables.blessings", "title":"All Regular Blessings",
            "price":650, "currency":"TIBIA_COIN", "source_line":127,
            "service":{"kind":"blessings","count":5}
        }, {
            "key":WEEKLY, "category":"extras.useful-things", "title":"Permanent Weekly Task Expansion",
            "price":450, "currency":"TIBIA_COIN", "source_line":6570,
            "service":{"kind":"weekly_task_expansion"}
        }, {
            "key":ACCESS, "category":"extras.useful-things", "title":"Instant Reward Access",
            "price":100, "currency":"TIBIA_COIN", "source_line":6546,
            "service":{"kind":"instant_reward_access"}
        }, {
            "key":ACCESS_PACK, "category":"extras.useful-things", "title":"Instant Reward Access",
            "price":100, "currency":"TIBIA_COIN", "source_line":6546,
            "service":{"kind":"instant_reward_access","count":30}
        }, {
            "key":TELEPORT, "category":"extras.useful-things", "title":"Temple Teleport",
            "price":15, "currency":"TIBIA_COIN", "source_line":6614,
            "service":{"kind":"temple_teleport"}
        }, {
            "key":MAIN_CHARACTER, "category":"extras.useful-things", "title":"Main Character Change",
            "price":250, "currency":"TIBIA_COIN", "source_line":6614,
            "service":{"kind":"main_character_change"}
        }, {
            "key":PREMIUM, "category":"premium-time", "title":"30 Days of Premium Time",
            "price":250, "currency":"TIBIA_COIN", "source_line":65,
            "service":{"kind":"premium_time","days":30}
        }]
    }))?)
    .ok_or_else(|| "admit Crystal Store service offers".into())
}

async fn buy(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    catalogue: &RuntimeCatalogue,
    command: u64,
    seed: u8,
    offer: (&str, u64),
) -> TestResult<wire::StorePurchaseResult> {
    let (status, bytes) =
        command_purchase(owner, admitted, catalogue, command, seed, offer).await?;
    assert_eq!(status, CommandStatus::Accepted);
    wire::decode_purchase_result(&bytes).map_err(debug)
}

async fn command_purchase(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    catalogue: &RuntimeCatalogue,
    command: u64,
    seed: u8,
    offer: (&str, u64),
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let request = wire::StorePurchaseRequest {
        requested_name: None,
        purchase_request_id: id(seed),
        offer_key: offer.0.into(),
        catalog_revision: catalogue.rules.revision().into(),
        price: offer.1,
        currency: "TIBIA_COIN".into(),
    };
    let payload = wire::encode_purchase_request(&request).map_err(debug)?;
    let (status, bytes) =
        execute_with_catalogue(owner, admitted, command, &payload, |_| Some(catalogue)).await;
    Ok((status, bytes))
}

async fn wildcards(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    for (index, (seed, pack, price, expected)) in [
        (60, PACK_TWENTY, 200, wire::StorePurchaseCode::Accepted),
        (60, PACK_TWENTY, 200, wire::StorePurchaseCode::Accepted),
        (61, PACK_TWENTY, 200, wire::StorePurchaseCode::Accepted),
        (
            62,
            PACK_TWENTY,
            200,
            wire::StorePurchaseCode::OfferUnavailable,
        ),
        (63, PACK_FIVE, 50, wire::StorePurchaseCode::Accepted),
        (64, PACK_FIVE, 50, wire::StorePurchaseCode::Accepted),
    ]
    .into_iter()
    .enumerate()
    {
        let payload = wire::encode_purchase_request(&wire::StorePurchaseRequest {
            requested_name: None,
            purchase_request_id: id(seed),
            offer_key: pack.into(),
            catalog_revision: active_catalogue_revision().into(),
            price,
            currency: "TIBIA_COIN".into(),
        })
        .map_err(debug)?;
        let (status, bytes) = execute(
            owner,
            admitted,
            (index + 1) as u64,
            wire::COMMAND_TYPE_STORE_PURCHASE,
            &payload,
        )
        .await;
        assert_eq!(status, CommandStatus::Accepted);
        let result = wire::decode_purchase_result(&bytes).map_err(debug)?;
        assert_eq!(result.code, expected);
    }
    let settled: (i16, i64, i64, i64) = sqlx::query_as(
        "SELECT balance,(SELECT count(*) FROM game_account_prey_wildcard_entries WHERE kind='STORE'),
                (SELECT count(*) FROM game_store_service_decisions),(SELECT count(*) FROM game_store_service_receipts)
         FROM game_account_prey_wildcards",
    ).fetch_one(&h.pool).await?;
    assert_eq!(settled, (50, 4, 4, 4));
    Ok(())
}

/// Platform debits and records its answer, but the reply is lost before Game binds the
/// operation. The paid hold stays reserved without a receipt, and the retry of the same
/// request replays the recorded answer, binds and credits exactly once with one debit.
/// With `old_quote` the catalogue revision has changed before the retry, so the retained
/// quote resumes through the old-quote path and still re-requests Platform in COINS.
async fn unbound_hold(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    ledger: &Mutex<Ledger>,
    old_quote: bool,
) -> TestResult {
    let payload = wire::encode_purchase_request(&wire::StorePurchaseRequest {
        requested_name: None,
        purchase_request_id: id(70),
        offer_key: PACK_FIVE.into(),
        catalog_revision: active_catalogue_revision().into(),
        price: 50,
        currency: "TIBIA_COIN".into(),
    })
    .map_err(debug)?;
    ledger.lock().map_err(|_| "ledger poisoned")?.lose_next_debit_answer = true;
    let (status, bytes) =
        execute(owner, admitted, 1, wire::COMMAND_TYPE_STORE_PURCHASE, &payload).await;
    let accepted = status == CommandStatus::Accepted
        && wire::decode_purchase_result(&bytes)
            .is_ok_and(|result| result.code == wire::StorePurchaseCode::Accepted);
    assert!(!accepted, "a lost Platform answer is never reported as accepted");
    let hold: (bool, i64, i64) = sqlx::query_as(
        "SELECT p.operation_id IS NULL,(SELECT count(*) FROM game_store_service_decisions),
                (SELECT count(*) FROM game_account_prey_wildcard_entries)
         FROM game_store_service_purchases p WHERE p.purchase_id=encode($1,'hex')::uuid",
    )
    .bind(id(70).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(hold, (true, 0, 0), "the paid hold stays unbound and uncredited");
    assert_eq!(ledger.lock().map_err(|_| "ledger poisoned")?.debits, vec![50]);

    let (status, bytes) = if old_quote {
        execute_with_catalogue(owner, admitted, 2, &payload, |_| None).await
    } else {
        execute(owner, admitted, 2, wire::COMMAND_TYPE_STORE_PURCHASE, &payload).await
    };
    assert_eq!(status, CommandStatus::Accepted);
    let result = wire::decode_purchase_result(&bytes).map_err(debug)?;
    assert_eq!(result.code, wire::StorePurchaseCode::Accepted);
    let settled: (bool, i16, i64, i64) = sqlx::query_as(
        "SELECT p.operation_id IS NOT NULL,w.balance,(SELECT count(*) FROM game_store_service_decisions),
                (SELECT count(*) FROM game_store_service_receipts)
         FROM game_store_service_purchases p CROSS JOIN game_account_prey_wildcards w
         WHERE p.purchase_id=encode($1,'hex')::uuid",
    )
    .bind(id(70).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(settled, (true, 5, 1, 1));
    Ok(())
}

async fn xp_boost(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use wire::StorePurchaseCode::{Accepted, OfferUnavailable};

    super::daily_reward_fixtures::epoch(h, 1).await?;
    assert_visible_xp_tier(owner, admitted, Some((1, 30))).await?;
    let wrong_tier = buy_xp_tier(owner, admitted, 1, 60, 2, 45).await?;
    assert_eq!(wrong_tier.code, OfferUnavailable);
    let purchase = buy_xp_tier(owner, admitted, 2, 61, 1, 30).await?;
    assert_eq!(purchase.code, Accepted);
    let replay = buy_xp_tier(owner, admitted, 3, 61, 1, 30).await?;
    assert_eq!(replay, purchase);
    let active = buy_xp_tier(owner, admitted, 4, 62, 2, 45).await?;
    assert_eq!(active.code, OfferUnavailable);
    assert_visible_xp_tier(owner, admitted, None).await?;
    let settled: (i16, i16, i64) = sqlx::query_as(
        "SELECT b.remaining_minutes,p.amount,(SELECT count(*) FROM game_store_service_receipts)
         FROM game_store_hunting_xp_boosts b JOIN game_store_service_purchases p USING(operation_id)"
    ).fetch_one(&h.pool).await?;
    assert_eq!(settled, (60, 1, 1));

    for (tier, price) in [(2, 45), (3, 90), (4, 180), (5, 360)] {
        expire_xp_boost(h).await?;
        assert_visible_xp_tier(owner, admitted, Some((tier, price))).await?;
        let purchase =
            buy_xp_tier(owner, admitted, u64::from(tier) + 4, 62 + tier, tier, price).await?;
        assert_eq!(purchase.code, Accepted);
    }
    expire_xp_boost(h).await?;
    assert_visible_xp_tier(owner, admitted, None).await?;
    assert_eq!(
        buy_xp_tier(owner, admitted, 10, 68, 5, 360).await?.code,
        OfferUnavailable
    );

    super::daily_reward_fixtures::epoch(h, 2).await?;
    assert_visible_xp_tier(owner, admitted, Some((1, 30))).await?;
    assert_eq!(
        buy_xp_tier(owner, admitted, 11, 69, 1, 30).await?.code,
        Accepted
    );
    eprintln!("POSTGRES_EXECUTED Store XP boost tiers and server save");
    Ok(())
}

async fn expire_xp_boost(h: &Harness) -> TestResult {
    sqlx::query(
        "UPDATE game_store_hunting_xp_boosts SET remaining_minutes=0 WHERE remaining_minutes>0",
    )
    .execute(&h.pool)
    .await?;
    Ok(())
}

async fn buy_xp_tier(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command: u64,
    seed: u8,
    tier: u8,
    price: u64,
) -> TestResult<wire::StorePurchaseResult> {
    let request = wire::StorePurchaseRequest {
        requested_name: None,
        purchase_request_id: id(seed),
        offer_key: format!("store:xp-boost-{tier}"),
        catalog_revision: active_catalogue_revision().into(),
        price,
        currency: "TIBIA_COIN".into(),
    };
    let payload = wire::encode_purchase_request(&request).map_err(debug)?;
    let (status, bytes) = execute(
        owner,
        admitted,
        command,
        wire::COMMAND_TYPE_STORE_PURCHASE,
        &payload,
    )
    .await;
    assert_eq!(status, CommandStatus::Accepted);
    wire::decode_purchase_result(&bytes).map_err(debug)
}

async fn assert_visible_xp_tier(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    tier: Option<(u8, u64)>,
) -> TestResult {
    let expected: Vec<_> = tier
        .into_iter()
        .map(|(tier, price)| (format!("store:xp-boost-{tier}"), price))
        .collect();
    let request = wire::StoreCatalogueRequest {
        category: "boosts".into(),
        page_cursor: String::new(),
    };
    let payload = wire::encode_catalogue_request(&request).map_err(debug)?;
    let (status, bytes) = execute(
        owner,
        admitted,
        80,
        wire::COMMAND_TYPE_STORE_CATALOGUE_PAGE,
        &payload,
    )
    .await;
    assert_eq!(status, CommandStatus::Accepted);
    let page = wire::decode_catalogue_page(&bytes).map_err(debug)?;
    assert_eq!(
        page.offers
            .into_iter()
            .map(|offer| (offer.offer_key, offer.price))
            .collect::<Vec<_>>(),
        expected
    );

    let query = wire::browse::Query {
        category: request.category,
        search: String::new(),
        sort: 0,
        cursor: String::new(),
    };
    let (status, bytes) = execute(
        owner,
        admitted,
        81,
        wire::browse::COMMAND_TYPE,
        &query.encode().map_err(debug)?,
    )
    .await;
    assert_eq!(status, CommandStatus::Accepted);
    let page = wire::browse::Page::decode(&bytes).map_err(debug)?;
    assert_eq!(
        page.products
            .into_iter()
            .map(|product| (product.offer.offer_key, product.offer.price))
            .collect::<Vec<_>>(),
        expected
    );
    Ok(())
}

async fn blessings(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let catalogue = catalogue()?;
    let purchase = buy(owner, admitted, &catalogue, 1, 60, (ALL_BLESSINGS, 650)).await?;
    assert_eq!(purchase.code, wire::StorePurchaseCode::Accepted);
    let replay = buy(owner, admitted, &catalogue, 2, 60, (ALL_BLESSINGS, 650)).await?;
    assert_eq!(replay, purchase);
    let capped = buy(owner, admitted, &catalogue, 3, 61, (ALL_BLESSINGS, 650)).await?;
    assert_eq!(capped.code, wire::StorePurchaseCode::OfferUnavailable);
    let settled: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_blessings),
                (SELECT count(*) FROM game_character_blessing_extra_charges WHERE remaining=4),
                (SELECT count(*) FROM store_receipt_outbox)",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(settled, (8, 8, 1));
    Ok(())
}

async fn rollback(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let catalogue = catalogue()?;
    sqlx::raw_sql(
        "CREATE FUNCTION reject_store_credit() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN RAISE EXCEPTION 'injected Store effect failure'; END $$;
         CREATE TRIGGER reject_store_credit BEFORE INSERT ON game_character_blessing_extra_charges
         FOR EACH ROW EXECUTE FUNCTION reject_store_credit();",
    )
    .execute(&h.pool)
    .await?;
    let interrupted = command_purchase(owner, admitted, &catalogue, 1, 60, (ALL_BLESSINGS, 650)).await?;
    assert_eq!(interrupted, (CommandStatus::Rejected, Vec::new()));
    let rolled_back: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_blessings),
                (SELECT count(*) FROM store_delivery_receipts),
                (SELECT count(*) FROM store_receipt_outbox),
                (SELECT count(*) FROM game_store_service_purchases WHERE operation_id IS NULL)",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(rolled_back, (0, 0, 0, 1));
    sqlx::query("DROP TRIGGER reject_store_credit ON game_character_blessing_extra_charges")
        .execute(&h.pool)
        .await?;
    let retained = wire::StorePurchaseRequest {
        requested_name: None,
        purchase_request_id: id(60),
        offer_key: ALL_BLESSINGS.into(),
        catalog_revision: catalogue.rules.revision().into(),
        price: 650,
        currency: "TIBIA_COIN".into(),
    };
    let payload = wire::encode_purchase_request(&retained).map_err(debug)?;
    let (status, bytes) = execute_with_catalogue(owner, admitted, 2, &payload, |_| None).await;
    assert_eq!(status, CommandStatus::Accepted);
    let replay = wire::decode_purchase_result(&bytes).map_err(debug)?;
    assert_eq!(replay.code, wire::StorePurchaseCode::Accepted);
    let settled: (i64,i64,i64) = sqlx::query_as(
        "SELECT count(*),(SELECT count(*) FROM store_delivery_receipts),(SELECT count(*) FROM store_receipt_outbox)
         FROM game_character_blessings",
    ).fetch_one(&h.pool).await?;
    assert_eq!(settled, (8, 1, 1));
    Ok(())
}

async fn weekly_expansion(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let catalogue = catalogue()?;
    let purchase = buy(owner, admitted, &catalogue, 1, 60, (WEEKLY, 450)).await?;
    assert_eq!(purchase.code, wire::StorePurchaseCode::Accepted);
    assert_eq!(
        buy(owner, admitted, &catalogue, 2, 60, (WEEKLY, 450)).await?,
        purchase
    );
    assert_eq!(
        buy(owner, admitted, &catalogue, 3, 61, (WEEKLY, 450))
            .await?
            .code,
        wire::StorePurchaseCode::OfferUnavailable
    );
    let settled: (bool,i64,i64) = sqlx::query_as(
        "SELECT (body->>'expansion')::boolean,(SELECT count(*) FROM game_task_board_expansion_deliveries),
                (SELECT count(*) FROM store_receipt_outbox) FROM game_character_task_boards",
    ).fetch_one(&h.pool).await?;
    assert_eq!(settled, (true, 1, 1));
    Ok(())
}

async fn reward_access(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    dead: bool,
) -> TestResult {
    use oteryn_protocol_oteryn::daily_reward as daily;
    let catalogue = catalogue()?;
    sqlx::query(
        "INSERT INTO game_world_reset_history(world_id,reset_epoch,reset_day,reset_at_unix_ms,committed_at_unix_ms)
         SELECT world_id,1,1,118800000,118800000 FROM game_character_roots",
    ).execute(&h.pool).await?;
    let purchase = buy(owner, admitted, &catalogue, 1, 60, (ACCESS, 100)).await?;
    assert_eq!(purchase.code, wire::StorePurchaseCode::Accepted);
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let command = crate::gameplay_transport::connection::UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: 2,
        item_fence: admitted.item_fence,
    };
    if dead {
        use oteryn_gameplay_combat::ability::creature_bite::CreatureBiteVitals;
        let mut runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let now = crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
            owner.owner_now().get(),
        );
        states
            .apply_creature_damage(&mut runtime, actor, admitted.game_session_id, 100_000, now)
            .ok_or("lethal hit")?;
        assert!(states.is_dead(actor));
    }
    let first = owner
        .daily_command(actor, command, daily::COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM,&[])
        .await
        .ok_or("claim result")?;
    if dead {
        assert_eq!(
            first,
            daily::DailyRewardResult {
                disposition: 7,
                transaction_id: None
            }
            .encode()
            .map_err(debug)?
        );
        let uses: i64 = sqlx::query_scalar("SELECT count(*) FROM game_store_reward_access_uses")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(uses, 0);
        return Ok(());
    }
    assert!(first.starts_with(&[8, 1, 18, 16]));
    let replay = owner
        .daily_command(actor, command, daily::COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM,&[])
        .await
        .ok_or("claim replay")?;
    assert_eq!(
        replay,
        daily::DailyRewardResult {
            disposition: 2,
            transaction_id: None
        }
        .encode()
        .map_err(debug)?,
    );
    let uses: i64 = sqlx::query_scalar("SELECT count(*) FROM game_store_reward_access_uses")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(uses, 1);
    // A pack fills up to ninety owned accesses; one more pack is refused before debit.
    for (command, seed, code) in [
        (3, 61, wire::StorePurchaseCode::Accepted),
        (4, 62, wire::StorePurchaseCode::Accepted),
        (5, 63, wire::StorePurchaseCode::Accepted),
        (6, 64, wire::StorePurchaseCode::OfferUnavailable),
    ] {
        let pack = buy(owner, admitted, &catalogue, command, seed, (ACCESS_PACK, 100)).await?;
        assert_eq!(pack.code, code, "pack {seed}");
    }
    // Two later days each burn their own access of the same pack.
    for day in 2_i64..=3 {
        sqlx::query(
            "INSERT INTO game_world_reset_history(world_id,reset_epoch,reset_day,reset_at_unix_ms,committed_at_unix_ms)
             SELECT world_id,$1,$1,$2,$2 FROM game_character_roots",
        )
        .bind(day)
        .bind(118_800_000 + (day - 1) * 86_400_000)
        .execute(&h.pool)
        .await?;
        let command = crate::gameplay_transport::connection::UseCommand {
            command_id: 10 + u64::try_from(day)?,
            ..command
        };
        let claim = owner
            .daily_command(actor, command, daily::COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM, &[])
            .await
            .ok_or("claim from a pack")?;
        assert!(claim.starts_with(&[8, 1]), "day {day}: {claim:?}");
    }
    let burned: Vec<(i64, i16)> = sqlx::query_as(
        "SELECT count(*),max(u.ordinal) FROM game_store_reward_access_uses u
         JOIN game_store_service_purchases p USING(purchase_id)
         GROUP BY p.purchase_id ORDER BY 1",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(burned, [(1, 1), (2, 2)]);
    Ok(())
}

async fn teleport(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let catalogue = catalogue()?;
    let purchase = buy(owner, admitted, &catalogue, 1, 60, (TELEPORT, 15)).await?;
    assert_eq!(purchase.code, wire::StorePurchaseCode::Accepted);
    assert_eq!(
        buy(owner, admitted, &catalogue, 2, 61, (TELEPORT, 15))
            .await?
            .code,
        wire::StorePurchaseCode::OfferUnavailable
    );
    let waiting: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_store_service_purchases
                  WHERE kind='TEMPLE_TELEPORT' AND operation_id IS NOT NULL),
                (SELECT count(*) FROM game_store_temple_teleport_uses)",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(waiting, (1, 0), "the buyer stays put until the next login");
    Ok(())
}

/// Another Character of the account is the main one. The free command is refused, the
/// service changes it once, and the buyer cannot pay for what it already is.
async fn main_character(
    h: &Harness,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use crate::durability::guild_chat_fixture as characters;
    let account = admitted.controller.ok_or("controller")?.account_id;
    let other = characters::sid(91, 1);
    characters::historical_character(
        &h.pool,
        91,
        crate::domain::CharacterId::from_bytes(other).map_err(debug)?,
        account,
        *admitted.world_id.as_bytes(),
        "Alice",
    )
    .await?;
    sqlx::query(
        "INSERT INTO game_account_social_profiles(account_id,main_character)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid)",
    )
    .bind(account.as_slice())
    .bind(other.as_slice())
    .execute(&h.pool)
    .await?;
    assert_eq!(free_main_character(h, authority, admitted, 901).await?, 10);
    assert_eq!(shown_main(h).await?, uuid(&other));

    let catalogue = catalogue()?;
    let purchase = buy(owner, admitted, &catalogue, 1, 60, (MAIN_CHARACTER, 250)).await?;
    assert_eq!(purchase.code, wire::StorePurchaseCode::Accepted);
    assert_eq!(
        buy(owner, admitted, &catalogue, 2, 60, (MAIN_CHARACTER, 250)).await?,
        purchase
    );
    let buyer = admitted.item_fence.ok_or("item fence")?.character_id;
    assert_eq!(shown_main(h).await?, uuid(buyer.as_bytes()));
    assert_eq!(
        buy(owner, admitted, &catalogue, 3, 61, (MAIN_CHARACTER, 250))
            .await?
            .code,
        wire::StorePurchaseCode::OfferUnavailable
    );
    assert_eq!(
        free_main_character(h, authority, admitted, 902).await?,
        1,
        "the main Character may confirm itself"
    );

    // A deleted main no longer counts, so the first choice is free again.
    sqlx::query("UPDATE game_account_social_profiles SET main_character=NULL")
        .execute(&h.pool)
        .await?;
    assert_eq!(free_main_character(h, authority, admitted, 903).await?, 1);
    assert_eq!(shown_main(h).await?, uuid(buyer.as_bytes()));
    Ok(())
}

async fn shown_main(h: &Harness) -> TestResult<String> {
    Ok(
        sqlx::query_scalar("SELECT main_character::text FROM game_account_social_profiles")
            .fetch_one(&h.pool)
            .await?,
    )
}

async fn free_main_character(
    h: &Harness,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
    admitted: AdmittedSession,
    command: u64,
) -> TestResult<u64> {
    use crate::durability::vip::VipPrepared;
    use oteryn_protocol_oteryn::vip;
    let prepared = h
        .root
        .prepare_vip(
            authority,
            &h.node,
            admitted.item_fence.ok_or("item fence")?,
            command,
            vip::Request {
                operation: vip::Operation::MainCharacter,
                number: 0,
                text: String::new(),
                icon: 0,
                notify: false,
                groups: vec![],
            },
        )
        .await?;
    let result = match prepared {
        VipPrepared::Replayed(result) => result,
        VipPrepared::Fresh(write) => {
            write
                .commit(crate::domain::premium::PremiumStatus::NotCurrent, None)
                .await?
        }
    };
    result["code"].as_u64().ok_or_else(|| "result code".into())
}

async fn premium(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let catalogue = catalogue()?;
    let purchased = buy(owner, admitted, &catalogue, 1, 60, (PREMIUM, 250)).await?;
    assert_eq!(purchased.code, wire::StorePurchaseCode::Accepted);
    assert_eq!(
        buy(owner, admitted, &catalogue, 2, 60, (PREMIUM, 250)).await?,
        purchased
    );
    let registered: (i16,i64,i64) = sqlx::query_as(
        "SELECT amount,(SELECT count(*) FROM store_receipt_outbox WHERE acknowledged_at IS NOT NULL),
                (SELECT count(*) FROM game_premium_evidence)
         FROM game_store_service_purchases WHERE kind='PREMIUM_TIME' AND operation_id IS NOT NULL",
    ).fetch_one(&h.pool).await?;
    assert_eq!(registered, (30, 1, 0));
    Ok(())
}
