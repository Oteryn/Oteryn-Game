use super::*;
use crate::native_admission_source::store::prey_v2::{Client, PurchaseDecision, Route};

pub(super) const CATEGORY: &str = "useful-things.prey";

#[derive(Serialize)]
struct Unit<'a> {
    product_id: &'a str,
    product_version: &'a str,
    unit_kind: &'a str,
    grant_key: &'a str,
    grant_revision: &'a str,
    quantity: u16,
}

#[derive(Serialize)]
struct PriceRow<'a> {
    offer_key: &'a str,
    currency: &'a str,
    unit_price: String,
    max_quantity: u8,
    purchasable: bool,
    units: [Unit<'a>; 1],
}

/// Game-authored canonical S-5 pair. The v1 artifact is the active v1 feed.
pub fn price_list_pair(purchasable: bool) -> Option<(&'static [u8], Vec<u8>)> {
    let v1 = std::str::from_utf8(PLATFORM_CATALOGUE_JSON).ok()?;
    Some((PLATFORM_CATALOGUE_JSON, v2_price_list(v1, purchasable)?))
}

fn v2_price_list(v1: &str, purchasable: bool) -> Option<Vec<u8>> {
    #[derive(Deserialize)]
    struct Feed<'a> {
        #[serde(borrow)]
        offers: Vec<&'a serde_json::value::RawValue>,
    }
    #[derive(Deserialize)]
    struct Key<'a> {
        offer_key: &'a str,
    }
    v1.strip_prefix(r#"{"contract_version":1,"offers":["#)?;
    // A v2 Prey row replaces any v1 row with the same offer key, and the services that
    // sell the same goods.
    let mut offers = Vec::new();
    for row in serde_json::from_str::<Feed<'_>>(v1).ok()?.offers {
        let key = serde_json::from_str::<Key<'_>>(row.get()).ok()?.offer_key;
        if !rules::PREY_OFFERS.iter().any(|offer| offer.key == key)
            && !service_worker::sells_prey(&serde_json::from_str(row.get()).ok()?)
        {
            offers.push(row.get().to_owned());
        }
    }
    for offer in rules::PREY_OFFERS {
        let row = PriceRow {
            offer_key: offer.key,
            currency: "COINS",
            unit_price: offer.unit_price.to_string(),
            max_quantity: 1,
            purchasable,
            units: [Unit {
                product_id: offer.product,
                product_version: "1",
                unit_kind: offer.unit_kind,
                grant_key: offer.grant,
                grant_revision: "1",
                quantity: offer.quantity,
            }],
        };
        offers.push(serde_json::to_string(&row).ok()?);
    }
    let v2 = format!(
        r#"{{"contract_version":2,"offers":[{}]}}"#,
        offers.join(",")
    );
    Some(v2.into_bytes())
}

static SELECTED_REVISION: LazyLock<Option<String>> =
    LazyLock::new(|| price_list_pair(true).map(|(_, v2)| platform_revision(&v2)));

fn selected(client: Option<&Client>, world: &str, mode: StorePurchaseMode) -> bool {
    mode == StorePurchaseMode::Enabled && client.is_some_and(|client| client.sales_selected(world))
}

/// Whether the v2 sales of this World are selected, even while purchases are disabled.
pub(super) async fn sells(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
) -> bool {
    let Some(platform) = owner.host.store() else {
        return false;
    };
    let world = uuid_text(admitted.world_id.as_bytes());
    platform
        .lock()
        .await
        .prey_v2()
        .is_some_and(|client| client.sales_selected(&world))
}

pub(super) async fn catalogue(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
    request: &wire::StoreCatalogueRequest,
) -> Option<wire::StoreCataloguePage> {
    let world = uuid_text(admitted.world_id.as_bytes());
    let mut client = owner.host.store()?.lock().await;
    if !selected(
        client.prey_v2().as_deref(),
        &world,
        owner.host.store_purchases(),
    ) || owner
        .character
        .record_for(owner.root)
        .ok()?
        .predecessor_generation
        != 0
    {
        return None;
    }
    let account = uuid_text(&admitted.controller?.account_id);
    let balance = client.balance(&account).await.ok()?;
    let [balance] = balance.balances.as_slice() else {
        return None;
    };
    if balance.currency != "COINS" {
        return None;
    }
    let total_coins = balance.available.parse().ok()?;
    Some(wire::StoreCataloguePage {
        catalog_revision: SELECTED_REVISION.as_ref()?.clone(),
        offers: rules::PREY_OFFERS
            .iter()
            .filter(|offer| offer.key > request.page_cursor.as_str())
            .map(|offer| wire::StoreOffer {
                offer_key: offer.key.into(),
                title: offer.title.into(),
                price: offer.unit_price,
                currency: "TIBIA_COIN".into(),
            })
            .collect(),
        next_page_cursor: String::new(),
        total_coins,
        transferable_coins: total_coins,
    })
}

pub(super) async fn purchase(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
    request: &wire::StorePurchaseRequest,
    offer: &rules::PreyOffer,
) -> Option<wire::StorePurchaseResult> {
    let disabled = || Some(refusal(wire::StorePurchaseCode::PurchaseDisabled));
    let Some(platform) = owner.host.store() else {
        return disabled();
    };
    let world = uuid_text(admitted.world_id.as_bytes());
    let fence = gameplay_fence(owner, admitted).await;
    let mut client = platform.lock().await;
    let Some(peer) = client.prey_v2() else {
        return disabled();
    };
    let source = peer.source_authority().to_owned();
    let binding = PurchaseStoreOffer {
        purchase_request_id: uuid_text(&request.purchase_request_id),
        account_id: uuid_text(&admitted.controller?.account_id),
        character_id: uuid_text(admitted.item_fence?.character_id.as_bytes()),
        world_id: world.clone(),
        catalog_revision: request.catalog_revision.clone(),
        offer_key: request.offer_key.clone(),
        unit_price: request.price.to_string(),
        currency: "COINS".into(),
        quantity: 1,
    };
    if request.currency != "TIBIA_COIN" {
        return Some(refusal(wire::StorePurchaseCode::StaleQuote));
    }
    let codec = crate::native_admission_source::store::prey_v2::PreyStoreCodec::new(&source);
    let bytes = codec.purchase_request(&binding).ok()?;
    let enabled = selected(Some(peer), &world, owner.host.store_purchases())
        && owner
            .character
            .record_for(owner.root)
            .ok()?
            .predecessor_generation
            == 0;
    let current_quote = SELECTED_REVISION.as_ref()? == &request.catalog_revision
        && request.price == offer.unit_price;
    purchase_recovery::prey_v2(&binding.purchase_request_id, &bytes);
    let journal = owner
        .root
        .reserve_prey_store_v2_purchase(
            owner.character,
            fence.map(|fence| (owner.holder, fence)),
            binding.account_id.clone(),
            binding.purchase_request_id.clone(),
            bytes.clone(),
            enabled && current_quote && fence.is_some(),
        )
        .await
        .inspect_err(purchase_recovery::flag)
        .ok()?;
    let Some(answer) = journal else {
        return if enabled && !current_quote {
            Some(refusal(wire::StorePurchaseCode::StaleQuote))
        } else {
            disabled()
        };
    };
    let answer = if let Some(answer) = answer {
        answer
    } else {
        let evidence = if offer.unit_kind == "PREY_PERMANENT_SLOT" {
            Some(
                owner
                    .root
                    .prey_store_slot_evidence(owner.character, &binding.account_id, &world)
                    .await
                    .inspect_err(purchase_recovery::flag_durable)
                    .ok()?,
            )
        } else {
            None
        };
        purchase_recovery::platform_sent();
        let answer = peer
            .exchange_with_evidence(Route::Purchase, &bytes, evidence.as_ref())
            .await
            .ok()?;
        owner
            .root
            .record_prey_store_purchase_answer(
                owner.character,
                &source,
                binding.purchase_request_id,
                bytes.clone(),
                answer.clone(),
            )
            .await
            .inspect_err(purchase_recovery::flag_durable)
            .ok()?;
        answer
    };
    Some(
        match codec.purchase_answer(&bytes, &answer).ok()?.decision {
            PurchaseDecision::Accepted {
                order_id,
                units: [unit],
                ..
            } => wire::StorePurchaseResult {
                code: wire::StorePurchaseCode::Accepted,
                order_id: Some(uuid_bytes(&order_id)?),
                operation_id: Some(uuid_bytes(&unit.delivery_operation_id)?),
            },
            PurchaseDecision::AccountRestricted => {
                refusal(wire::StorePurchaseCode::AccountRestricted)
            }
            PurchaseDecision::StaleQuote => refusal(wire::StorePurchaseCode::StaleQuote),
            PurchaseDecision::OfferUnavailable => {
                refusal(wire::StorePurchaseCode::OfferUnavailable)
            }
            PurchaseDecision::PurchaseDisabled => {
                refusal(wire::StorePurchaseCode::PurchaseDisabled)
            }
            PurchaseDecision::InsufficientBalance => {
                refusal(wire::StorePurchaseCode::InsufficientBalance)
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prey_store_off_catalogue_contains_only_disabled_prey_rows()
    -> Result<(), Box<dyn std::error::Error>> {
        assert!(!selected(None, "unconfigured", StorePurchaseMode::Enabled));
        let (legacy, v2) = price_list_pair(false).ok_or("paired price lists")?;
        assert_eq!(legacy, PLATFORM_CATALOGUE_JSON);
        let v2: serde_json::Value = serde_json::from_slice(&v2)?;
        let offers = v2["offers"].as_array().ok_or("offers")?;
        for binding in rules::PREY_OFFERS {
            let row = offers
                .iter()
                .find(|row| row["offer_key"] == binding.key)
                .ok_or(binding.key)?;
            assert_eq!(row["purchasable"], false);
        }
        Ok(())
    }

    #[test]
    fn the_v2_price_list_replaces_the_prey_services() -> Result<(), Box<dyn std::error::Error>> {
        let v1: serde_json::Value = serde_json::from_slice(PLATFORM_CATALOGUE_JSON)?;
        let rows = v1["offers"].as_array().ok_or("offers")?;
        let (_, v2) = price_list_pair(true).ok_or("paired price lists")?;
        let v2: serde_json::Value = serde_json::from_slice(&v2)?;
        let v2 = v2["offers"].as_array().ok_or("offers")?;
        let sold =
            |list: &[serde_json::Value], key: &str| list.iter().any(|row| row["offer_key"] == key);
        for key in ["store:prey-wildcards-5", "store:prey-wildcards-20"] {
            assert!(sold(rows, key) && !sold(v2, key), "{key}");
        }
        assert!(!v2.iter().any(service_worker::sells_prey));
        assert!(sold(v2, "store:charm-expansion"));
        Ok(())
    }
}
