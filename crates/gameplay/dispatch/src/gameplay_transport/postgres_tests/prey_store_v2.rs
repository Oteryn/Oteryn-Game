use super::store_fixtures::uuid;
use super::*;
use crate::native_admission_source::store::prey_v2::PreyStoreCodec;

const SOURCE: &str = "oteryn-game/store-consumer";

#[derive(Clone, Copy)]
enum Case {
    Replay,
    Cap,
    Slot,
    Refusal,
    Restore,
}

#[test]
fn prey_store_wildcard_delivery_credits_account_world_once() -> TestResult {
    scenario(Case::Replay)
}

#[test]
fn prey_store_wildcard_pack_over_cap_rejected_without_partial_credit() -> TestResult {
    scenario(Case::Cap)
}

#[test]
fn prey_store_permanent_slot_delivery_grants_slot_three() -> TestResult {
    scenario(Case::Slot)
}

#[test]
fn prey_store_rejected_delivery_records_irrevocable_no_grant() -> TestResult {
    scenario(Case::Refusal)
}

#[test]
fn prey_store_restore_reattests_surviving_decision_without_regrant() -> TestResult {
    scenario(Case::Restore)
}

fn scenario(case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || run_case(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Prey Store scenario panicked")??;
    Ok(())
}

fn run_case(case: Case) -> TestResult {
    run(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "prey_store", true, false).await?;
        {
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let codec = PreyStoreCodec::new(SOURCE);
            let deliver = async |seed: u8, offer: &str, target: u8| -> TestResult<Vec<u8>> {
                maintain_ready(&h.root).await?;
                let operation = uuid(&id(seed));
                let (kind, product, key, quantity) = match offer {
                    "store:permanent-prey-slot" => (
                        "PREY_PERMANENT_SLOT",
                        "permanent_slot",
                        "permanent-prey-slot",
                        1,
                    ),
                    "store:prey-wildcard" => ("PREY_WILDCARD", "wildcard", "prey-wildcard", 1),
                    "store:prey-wildcard-pack-5" => {
                        ("PREY_WILDCARD", "wildcard", "prey-wildcard", 5)
                    }
                    _ => return Err("unknown test offer".into()),
                };
                let raw = format!(
                    concat!(
                        r#"{{"contract_version":2,"operation_kind":"DELIVER","issuer_authority":"OTERYN_PLATFORM_STORE_AUTHORITY","source_revision":"101","#,
                        r#""operation_id":"{}","order_id":"{}","entitlement_id":"{}","account_id":"{}","character_id":"{}","world_id":"{}","#,
                        r#""product_id":"oteryn.prey.{}","product_version":"1","unit_kind":"{}","catalog_revision":"{}","offer_key":"{}","#,
                        r#""grant_key":"{}","grant_revision":"1","quantity":{},"issued_at_source":"1792756800","audience":"OTERYN_GAME_STORE"}}"#,
                    ),
                    operation,
                    uuid(&id(seed + 30)),
                    uuid(&id(seed + 60)),
                    uuid(&id(40)),
                    uuid(&id(target)),
                    uuid(&id(42)),
                    product,
                    kind,
                    "1".repeat(64),
                    offer,
                    key,
                    quantity,
                );
                let intent = codec
                    .decode_intent(&operation, raw.as_bytes())
                    .map_err(debug)?;
                h.root
                    .deliver_prey_store_v2(&authority, SOURCE, &intent, raw.as_bytes(), false)
                    .await
                    .map_err(debug)?
                    .ok_or_else(|| "delivery was unresolved".into())
            };
            let balance = async || -> TestResult<i16> {
                Ok(sqlx::query_scalar(
                "SELECT COALESCE((SELECT balance FROM game_account_prey_wildcards WHERE account_id=$1::text::uuid AND world_id=$2::text::uuid),0)::smallint",
            ).bind(uuid(&id(40))).bind(uuid(&id(42))).fetch_one(&h.pool).await?)
            };
            let code = |bytes: &[u8]| -> TestResult<String> {
                let value: serde_json::Value = serde_json::from_slice(bytes)?;
                Ok(value["result_code"]
                    .as_str()
                    .ok_or("receipt code")?
                    .to_owned())
            };
            let mut restore_original = None;
            match case {
                Case::Replay => {
                    let original = deliver(100, "store:prey-wildcard", 41).await?;
                    assert_eq!(code(&original)?, "STORE_OK");
                    assert_eq!(original, deliver(100, "store:prey-wildcard", 41).await?);
                    assert_eq!(balance().await?, 1);
                    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_account_prey_wildcard_entries WHERE kind='STORE'")
                    .fetch_one(&h.pool).await?;
                    assert_eq!(count, 1);
                }
                Case::Cap => {
                    for id in 100..110 {
                        assert_eq!(
                            code(&deliver(id, "store:prey-wildcard-pack-5", 41).await?)?,
                            "STORE_OK"
                        );
                    }
                    assert_eq!(
                        code(&deliver(110, "store:prey-wildcard", 41).await?)?,
                        "STORE_OK"
                    );
                    assert_eq!(balance().await?, 51);
                    assert_eq!(
                        code(&deliver(111, "store:prey-wildcard-pack-5", 41).await?)?,
                        "STORE_PREY_WILDCARD_LIMIT"
                    );
                    assert_eq!(balance().await?, 51);
                }
                Case::Slot => {
                    assert_eq!(
                        code(&deliver(100, "store:permanent-prey-slot", 41).await?)?,
                        "STORE_OK"
                    );
                    assert_eq!(
                        code(&deliver(101, "store:permanent-prey-slot", 41).await?)?,
                        "STORE_PREY_SLOT_ALREADY_OWNED"
                    );
                    let target: i16 = sqlx::query_scalar("SELECT target FROM game_account_prey_unlocks WHERE account_id=$1::text::uuid AND world_id=$2::text::uuid")
                    .bind(uuid(&id(40))).bind(uuid(&id(42))).fetch_one(&h.pool).await?;
                    assert_eq!(target, 3);
                }
                Case::Restore => {
                    let original = deliver(100, "store:prey-wildcard", 41).await?;
                    assert_eq!(code(&original)?, "STORE_OK");
                    assert_eq!(balance().await?, 1);
                    restore_original = Some(original);
                }
                Case::Refusal => {
                    let original = deliver(100, "store:prey-wildcard", 94).await?;
                    assert_eq!(code(&original)?, "STORE_PREY_TARGET_INELIGIBLE");
                    let recorded: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_store_prey_no_grants WHERE operation_id=$1::text::uuid)")
                    .bind(uuid(&id(100))).fetch_one(&h.pool).await?;
                    assert!(recorded);
                    assert_eq!(original, deliver(100, "store:prey-wildcard", 94).await?);
                    assert!(deliver(100, "store:prey-wildcard", 41).await.is_err());
                    assert_eq!(balance().await?, 0);
                }
            }
            if let Some(original) = restore_original {
                let previous = seal.record().recovery_generation;
                let issued_at = seal.record().issued_at + 1;
                drop(authority);
                drop(seal);
                let transition = h
                    .recovery
                    .begin_recovery(previous, id(181), issued_at)
                    .map_err(debug)?;
                maintain_ready(&h.root).await?;
                h.root
                    .reconcile_character_recovery(&transition)
                    .await
                    .map_err(debug)?;
                drop(transition);
                let seal = h.recovery.seal_current().map_err(debug)?;
                let current = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                maintain_ready(&h.root).await?;
                let updated = h
                    .root
                    .reattest_prey_store_v2(&current, SOURCE, &uuid(&id(100)))
                    .await
                    .map_err(debug)?
                    .ok_or("surviving decision was not attested")?;
                let mut expected: serde_json::Value = serde_json::from_slice(&original)?;
                expected["recovery_generation"] = (previous + 1).to_string().into();
                assert_eq!(
                    serde_json::from_slice::<serde_json::Value>(&updated)?,
                    expected
                );
                maintain_ready(&h.root).await?;
                let proof = h
                    .root
                    .prey_store_receipt_evidence(&current, SOURCE, &uuid(&id(100)), &updated)
                    .await
                    .map_err(debug)?
                    .ok_or("missing recovery evidence")?;
                let proof = serde_json::to_value(proof)?;
                assert_eq!(
                    proof["recovery_generation"],
                    expected["recovery_generation"]
                );
                assert_eq!(proof["character_id"], expected["character_id"]);
                assert_eq!(proof["world_id"], expected["world_id"]);
                assert_eq!(proof["no_grant"], false);
                let stored: String = sqlx::query_scalar(
                    "SELECT decision_digest FROM game_store_prey_receipts
                    WHERE operation_id=$1::text::uuid AND recovery_generation=$2::text::numeric",
                )
                .bind(uuid(&id(100)))
                .bind(previous.to_string())
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(proof["decision_digest"], stored);
                let raw: Vec<u8> =
                    sqlx::query_scalar("SELECT intent FROM game_store_prey_operations")
                        .fetch_one(&h.pool)
                        .await?;
                let id_old = uuid(&id(100));
                let id_unknown = uuid(&id(101));
                let raw = std::str::from_utf8(&raw)?.replace(&id_old, &id_unknown);
                let unknown = codec
                    .decode_intent(&id_unknown, raw.as_bytes())
                    .map_err(debug)?;
                maintain_ready(&h.root).await?;
                assert!(
                    h.root
                        .deliver_prey_store_v2(&current, SOURCE, &unknown, raw.as_bytes(), false,)
                        .await
                        .map_err(debug)?
                        .is_none()
                );
                assert_eq!(balance().await?, 1);
                let count: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM game_store_prey_receipts")
                        .fetch_one(&h.pool)
                        .await?;
                assert_eq!(count, 2);
            }
            eprintln!("PREY_STORE_POSTGRES_CASE_COMPLETED");
        }
        h.cleanup().await
    })
}

#[test]
fn prey_store_v2_off_offers_not_buyable() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| off_scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Prey Store capability scenario panicked")??;
    Ok(())
}

fn off_scenario() -> TestResult {
    use crate::gameplay_transport::store;
    use oteryn_protocol_oteryn::{CommandStatus, store as wire};
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "prey_store_off", true, false).await?;
        {
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let deps = Dependencies::new()?;
            let mut owner = deps.owner(&h, &authority);
            let admitted = deps.admitted;
            owner.store = Some(super::store_fixtures::platform(
                admitted.world_id.as_bytes(),
            ));
            let page = wire::StoreCatalogueRequest {
                category: "useful-things.prey".into(),
                page_cursor: String::new(),
            };
            let query = wire::encode_catalogue_request(&page).map_err(debug)?;
            let (status, response) = store::execute(
                &owner,
                admitted,
                1,
                wire::COMMAND_TYPE_STORE_CATALOGUE_PAGE,
                &query,
            )
            .await;
            assert_eq!(status, CommandStatus::Accepted);
            let response = wire::decode_catalogue_page(&response).map_err(debug)?;
            // The v1 catalogue sells the permanent slot itself; no other v2 offer is listed.
            let listed: Vec<_> = response
                .offers
                .iter()
                .filter(|row| oteryn_gameplay_economy::store::prey_offer(&row.offer_key).is_some())
                .map(|row| row.offer_key.as_str())
                .collect();
            assert_eq!(listed, ["store:permanent-prey-slot"]);
            let (_, v2) = store::prey_store_price_list_pair(true).ok_or("v2 price list")?;
            let revision = super::store_fixtures::sha256(&v2);
            for offer in oteryn_gameplay_economy::store::PREY_OFFERS {
                let (kind, bytes) =
                    super::store_fixtures::purchase_request(93, offer.key, offer.unit_price)?;
                let mut request = wire::decode_purchase_request(&bytes).map_err(debug)?;
                request.catalog_revision.clone_from(&revision);
                let bytes = wire::encode_purchase_request(&request).map_err(debug)?;
                let (status, reply) = store::execute(&owner, admitted, 2, kind, &bytes).await;
                assert_eq!(status, CommandStatus::Accepted);
                let reply = wire::decode_purchase_result(&reply).map_err(debug)?;
                assert_eq!(reply.code, wire::StorePurchaseCode::PurchaseDisabled);
            }
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_store_prey_purchases")
                .fetch_one(&h.pool)
                .await?;
            assert_eq!(count, 0);
        }
        h.cleanup().await
    })
}
