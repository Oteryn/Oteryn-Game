//! Platform Store purchase and delivery over the real node.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::store as wire;

async fn command(
    client: &mut DevClientSession,
    kind: u32,
    payload: Result<Vec<u8>, wire::StoreWireError>,
) -> TestResult<Vec<u8>> {
    let payload = payload.map_err(|error| format!("store command {kind} encode: {error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(wire::CAPABILITY_STORE_V1, kind, &payload)
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "store command {kind} status={:?} command_id={}",
            reply.status, reply.command_id
        )
        .into());
    }
    Ok(reply.payload)
}

async fn catalogue(
    client: &mut DevClientSession,
    category: &str,
) -> TestResult<wire::StoreCataloguePage> {
    let bytes = command(
        client,
        wire::COMMAND_TYPE_STORE_CATALOGUE_PAGE,
        wire::encode_catalogue_request(&wire::StoreCatalogueRequest {
            category: category.into(),
            page_cursor: String::new(),
        }),
    )
    .await?;
    wire::decode_catalogue_page(&bytes)
        .map_err(|error| format!("store catalogue decode: {error:?}").into())
}

async fn purchase_journal_stage(url: &str, request_id: &[u8; 16]) -> &'static str {
    let lookup = async {
        let mut db = sqlx::PgConnection::connect(url).await?;
        sqlx::query_scalar::<_, i16>(
            "SELECT state FROM store_purchase_requests WHERE purchase_request_id = $1::uuid",
        )
        .bind(uuid_text(request_id))
        .fetch_optional(&mut db)
        .await
    };
    match tokio::time::timeout(Duration::from_secs(2), lookup).await {
        Ok(Ok(None)) => "absent",
        Ok(Ok(Some(1))) => "sent",
        Ok(Ok(Some(2))) => "answered",
        _ => "unknown",
    }
}

const BLESSING_CATEGORY: &str = "consumables.blessings";
const BLESSING_OFFER: &str = "store:blessing:twist_of_fate";

/// Twist of Fate is a SERVICE unit that Game delivers as a character blessing, so the purchase
/// must be debited, ordered, delivered and acknowledged.
async fn blessing_delivery(client: &mut DevClientSession, url: &str) -> TestResult {
    let page = catalogue(client, BLESSING_CATEGORY).await?;
    let offer = page
        .offers
        .iter()
        .find(|offer| offer.offer_key == BLESSING_OFFER)
        .ok_or_else(|| format!("store catalogue missing {BLESSING_OFFER}"))?;
    let remaining = page
        .total_coins
        .checked_sub(offer.price)
        .filter(|_| offer.price > 0 && offer.currency == "TIBIA_COIN")
        .ok_or_else(|| {
            format!(
                "store invalid quote {offer:?}, balance={}",
                page.total_coins
            )
        })?;
    // A UUIDv7 distinct from the ITEM purchase, which uses the session id itself.
    let mut request_id = *client.join_snapshot().game_session_id.as_bytes();
    request_id[15] ^= 0xff;
    let result = purchase(client, url, &page, offer, request_id).await?;
    let (wire::StorePurchaseCode::Accepted, Some(order), Some(operation)) =
        (result.code, result.order_id, result.operation_id)
    else {
        return Err(format!("store purchase refused: {result:?}").into());
    };
    let order_id = uuid_text(&order);
    let operation_id = uuid_text(&operation);
    evidence(&format!(
        "mechanic=store step=purchase order={order_id} operation={operation_id} offer={BLESSING_OFFER}"
    ));

    let after = catalogue(client, BLESSING_CATEGORY).await?;
    if after.total_coins != remaining || after.catalog_revision != page.catalog_revision {
        return Err(format!(
            "store expected balance={remaining} revision={}, observed balance={} revision={}",
            page.catalog_revision, after.total_coins, after.catalog_revision
        )
        .into());
    }
    require_debit(client, BLESSING_OFFER, order, offer.price).await?;
    evidence(&format!(
        "mechanic=store step=debit order={order_id} balance={remaining} delta=-{}",
        offer.price
    ));

    let mut db = sqlx::PgConnection::connect(url).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    tokio::time::timeout_at(deadline, async {
        loop {
            let (acknowledged, item, entitlement): (bool, Option<String>, Option<String>) =
                sqlx::query_as(
                    "SELECT o.acknowledged_at IS NOT NULL
                         -- A SERVICE decision keeps its own receipt.
                         AND NOT EXISTS (SELECT 1 FROM game_store_service_receipts s
                             WHERE s.operation_id=r.operation_id AND s.acknowledged_at IS NULL),
                         i.definition_production_key, r.entitlement_key
                     FROM store_delivery_receipts r JOIN store_receipt_outbox o USING (operation_id)
                     LEFT JOIN game_item_instances i USING (item_instance_id)
                     WHERE r.operation_id = $1::uuid AND r.result = 'COMMITTED'
                       AND r.purchase_request_id = $2::uuid",
                )
                .bind(&operation_id)
                .bind(uuid_text(&request_id))
                .fetch_one(&mut db)
                .await?;
            if item.is_some()
                || entitlement.as_deref() != Some("store-blessing:oteryn:blessing.twist_of_fate")
            {
                return Err(
                    format!("store unexpected delivery for operation={operation_id}").into(),
                );
            }
            if acknowledged {
                return Ok::<(), Box<dyn std::error::Error>>(());
            }
            client.service_liveness(Duration::from_millis(100)).await?;
        }
    })
    .await
    .map_err(|_| {
        format!("store receipt acknowledgement timed out for operation={operation_id}")
    })??;
    evidence(&format!(
        "mechanic=store step=delivery operation={operation_id} receipt=acknowledged"
    ));
    Ok(())
}

async fn require_debit(
    client: &mut DevClientSession,
    offer_key: &str,
    order: [u8; 16],
    price: u64,
) -> TestResult {
    let bytes = command(
        client,
        wire::COMMAND_TYPE_STORE_HISTORY_PAGE,
        wire::encode_coin_history_request(&wire::StoreHistoryRequest {
            page_cursor: String::new(),
        }),
    )
    .await?;
    let history = wire::decode_coin_history_page(&bytes)
        .map_err(|error| format!("store history decode: {error:?}"))?;
    let debit = -i64::try_from(price)?;
    if !history.entries.iter().any(|row| {
        row.order_id == Some(order)
            && row.kind == "STORE_PURCHASE"
            && row.currency == "COINS"
            && row.available_delta == debit
            && row.reserved_delta == 0
            && row.offer_key.as_deref() == Some(offer_key)
            && row.quantity == Some(1)
    }) {
        return Err(format!(
            "store history missing matching debit for order={}",
            uuid_text(&order)
        )
        .into());
    }
    Ok(())
}

async fn purchase(
    client: &mut DevClientSession,
    url: &str,
    page: &wire::StoreCataloguePage,
    offer: &wire::StoreOffer,
    request_id: [u8; 16],
) -> TestResult<wire::StorePurchaseResult> {
    let offer_key = offer.offer_key.as_str();
    let sent = command(
        client,
        wire::COMMAND_TYPE_STORE_PURCHASE,
        wire::encode_purchase_request(&wire::StorePurchaseRequest {
            purchase_request_id: request_id,
            offer_key: offer.offer_key.clone(),
            catalog_revision: page.catalog_revision.clone(),
            price: offer.price,
            currency: offer.currency.clone(),
            requested_name: None,
        }),
    )
    .await;
    let bytes = match sent {
        Ok(bytes) => bytes,
        Err(error) => {
            let stage = purchase_journal_stage(url, &request_id).await;
            return Err(format!(
                "store purchase offer={offer_key} journal={stage} failed: {error}"
            )
            .into());
        }
    };
    wire::decode_purchase_result(&bytes)
        .map_err(|error| format!("store purchase decode: {error:?}").into())
}

/// The ITEM delivery and the blessing delivery are separate checks: each runs and reports.
pub(super) async fn store(
    client: &mut DevClientSession,
    url: &str,
    world_bundle: bool,
) -> TestResult {
    let delivery = if world_bundle {
        item_delivery(client, url).await
    } else {
        // The entry-room fixture has no native item definitions, so no ITEM offer can be
        // delivered here; the world-bundle run proves ITEM delivery.
        evidence("mechanic=store step=item-delivery status=not-run needed=native-item-definitions");
        Ok(())
    };
    let blessing = blessing_delivery(client, url).await;
    match (delivery, blessing) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(error), Ok(())) => Err(format!("store item delivery: {error}").into()),
        (Ok(()), Err(error)) => Err(format!("store blessing delivery: {error}").into()),
        (Err(delivery), Err(blessing)) => Err(format!(
            "store item delivery: {delivery}; store blessing delivery: {blessing}"
        )
        .into()),
    }
}

async fn item_delivery(client: &mut DevClientSession, url: &str) -> TestResult {
    let (category, offer_key) = ("consumables.exercise-weapons", "store:exercise-sword");
    let page = catalogue(client, category).await?;
    let offer = page
        .offers
        .iter()
        .find(|offer| offer.offer_key == offer_key)
        .ok_or_else(|| format!("store catalogue missing {offer_key}"))?;
    let remaining = page
        .total_coins
        .checked_sub(offer.price)
        .filter(|_| offer.price > 0 && offer.currency == "TIBIA_COIN")
        .ok_or_else(|| {
            format!(
                "store invalid quote {offer:?}, balance={}",
                page.total_coins
            )
        })?;
    evidence(&format!(
        "mechanic=store step=catalogue category={category} offers={} balance={} price={}",
        page.offers.len(),
        page.total_coins,
        offer.price
    ));

    // One ITEM purchase per admitted session.
    let request_id = *client.join_snapshot().game_session_id.as_bytes();
    let result = purchase(client, url, &page, offer, request_id).await?;
    let (wire::StorePurchaseCode::Accepted, Some(order), Some(operation)) =
        (result.code, result.order_id, result.operation_id)
    else {
        return Err(format!("store purchase refused: {result:?}").into());
    };
    let order_id = uuid_text(&order);
    let operation_id = uuid_text(&operation);
    evidence(&format!(
        "mechanic=store step=purchase order={order_id} operation={operation_id} offer={offer_key}"
    ));

    let after = catalogue(client, category).await?;
    if after.total_coins != remaining || after.catalog_revision != page.catalog_revision {
        return Err(format!(
            "store expected balance={remaining} revision={}, observed balance={} revision={}",
            page.catalog_revision, after.total_coins, after.catalog_revision
        )
        .into());
    }
    require_debit(client, offer_key, order, offer.price).await?;
    let debit = -i64::try_from(offer.price)?;
    evidence(&format!(
        "mechanic=store step=debit order={order_id} balance={remaining} delta={debit}"
    ));

    // Accepted requires the Game effect to commit. Independently require the
    // matching outbox entry to acknowledge successful Platform publication.
    let mut db = sqlx::PgConnection::connect(url).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    tokio::time::timeout_at(deadline, async {
        loop {
            let (acknowledged, item, entitlement): (bool, Option<String>, Option<String>) =
                sqlx::query_as(
                    "SELECT o.acknowledged_at IS NOT NULL
                         -- A SERVICE decision keeps its own receipt.
                         AND NOT EXISTS (SELECT 1 FROM game_store_service_receipts s
                             WHERE s.operation_id=r.operation_id AND s.acknowledged_at IS NULL),
                         i.definition_production_key, r.entitlement_key
                     FROM store_delivery_receipts r JOIN store_receipt_outbox o USING (operation_id)
                     LEFT JOIN game_item_instances i USING (item_instance_id)
                     WHERE r.operation_id = $1::uuid AND r.result = 'COMMITTED'
                       AND r.purchase_request_id IS NULL",
                )
                .bind(&operation_id)
                .fetch_one(&mut db)
                .await?;
            if item.as_deref() != Some("oteryn:item.tibia.i28552") || entitlement.is_some() {
                return Err(
                    format!("store unexpected delivery for operation={operation_id}").into(),
                );
            }
            if acknowledged {
                return Ok::<(), Box<dyn std::error::Error>>(());
            }
            client.service_liveness(Duration::from_millis(100)).await?;
        }
    })
    .await
    .map_err(|_| {
        format!("store receipt acknowledgement timed out for operation={operation_id}")
    })??;
    evidence(&format!(
        "mechanic=store step=delivery operation={operation_id} receipt=acknowledged"
    ));
    Ok(())
}
