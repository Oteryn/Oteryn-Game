//! Answer a Platform request to take back an item that waits for its delivery.
use super::receipt_outbox::publish_at_current_generation;
use super::service_worker::{Unsettled, unread};
use super::{StoreClient, uuid_bytes};
use crate::durability::DurabilityRoot;
use crate::durability::store::{StoreItemRevocation, StoreItemRevocationDecision};
use crate::native_admission_source::store::{
    DeliveryIntent, OperationKind, ProtocolError, StoreOperation,
};

const CONTRADICTED: Unsettled = Unsettled::Alarm("ITEM_REVOCATION_CONTRADICTED");

/// Decide once and publish the stored decision. A revoked item is never delivered later;
/// a delivered one stays with the buyer and Platform keeps the coins.
pub(super) async fn revoke(
    root: &DurabilityRoot,
    client: &mut StoreClient,
    intent: &DeliveryIntent,
) -> Result<(), Unsettled> {
    if intent.operation_kind != OperationKind::RevokeUnclaimed || intent.unit_kind != "ITEM" {
        return Err(CONTRADICTED);
    }
    let delivery_id = intent
        .delivery_operation_id
        .as_deref()
        .ok_or(CONTRADICTED)?;
    // The request does not name a count. Its delivery operation does.
    let StoreOperation::Other(delivery) = client
        .read_operation(OperationKind::Deliver, delivery_id)
        .await
        .map_err(unread)?
    else {
        return Err(CONTRADICTED);
    };
    let request = request(intent, &delivery).ok_or(CONTRADICTED)?;
    let decision = root
        .revoke_store_item(request)
        .await
        .map_err(|_| Unsettled::Later)?
        .ok_or(CONTRADICTED)?;
    let source = client.source_authority().to_owned();
    publish_at_current_generation(
        root,
        client,
        &decision.recovery_generation,
        |_, generation| receipt(&source, intent, &decision, generation),
    )
    .await
    .map_err(|error| match error {
        ProtocolError::RateLimited(delay) => Unsettled::RateLimited(delay),
        ProtocolError::Transport => Unsettled::Later,
        ProtocolError::Conflict => Unsettled::Alarm("RECEIPT_CONFLICT"),
        _ => Unsettled::Alarm("RECEIPT_REFUSED"),
    })
}

fn request(intent: &DeliveryIntent, delivery: &DeliveryIntent) -> Option<StoreItemRevocation> {
    let same_unit = delivery.account_id == intent.account_id
        && delivery.entitlement_id == intent.entitlement_id
        && delivery.product_id == intent.product_id
        && delivery.product_version == intent.product_version
        && delivery.unit_kind == intent.unit_kind;
    if !same_unit {
        return None;
    }
    Some(StoreItemRevocation {
        operation_id: uuid_bytes(&intent.operation_id)?,
        delivery_operation_id: uuid_bytes(&delivery.operation_id)?,
        account_id: uuid_bytes(&intent.account_id)?,
        fulfilment_unit_id: intent.entitlement_id.clone(),
        binding_digest: intent.binding_digest.clone(),
        quantity: delivery.quantity.filter(|quantity| *quantity > 0)?,
    })
}

/// The member order of the contract. `StoreClient::publish_receipt` checks every member.
fn receipt(
    source: &str,
    intent: &DeliveryIntent,
    decision: &StoreItemRevocationDecision,
    generation: &str,
) -> Result<Vec<u8>, ProtocolError> {
    let (outcome, code, member) = match decision.revoked_quantity {
        Some(quantity) => (
            "COMMITTED",
            "STORE_OK",
            format!("\"revoked_quantity\":{quantity},"),
        ),
        None => ("REJECTED", "STORE_LINE_ALREADY_CLAIMED", String::new()),
    };
    let text = |value: &str| serde_json::to_string(value).map_err(|_| ProtocolError::InvalidInput);
    let mut body = String::from("{\"contract_version\":1");
    for (name, value) in [
        ("operation", "PublishStoreDeliveryReceiptV1"),
        ("source_authority", source),
        ("issuer_authority", "OTERYN_PLATFORM_STORE_AUTHORITY"),
        ("operation_kind", "REVOKE_UNCLAIMED"),
        ("operation_id", &intent.operation_id),
        ("binding_digest", &intent.binding_digest),
        ("outcome", outcome),
        ("result_code", code),
        ("account_id", &intent.account_id),
        ("entitlement_id", &intent.entitlement_id),
        ("product_id", &intent.product_id),
        ("product_version", &intent.product_version),
    ] {
        body.push_str(&format!(",\"{name}\":{}", text(value)?));
    }
    body.push_str(&format!(
        ",{member}\"recovery_generation\":{},\"decided_at\":\"{}\"}}",
        text(generation)?,
        decision.decided_at
    ));
    Ok(body.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    const INTENT: &str = include_str!(
        "../../../../native-admission-source/tests/fixtures/store-wire-v1/intent.revoke-unclaimed.json"
    );
    const REFUSED: &str = include_str!(
        "../../../../native-admission-source/tests/fixtures/store-wire-v1/receipt.revoke-unclaimed.rejected-already-claimed.json"
    );

    /// A revocation answer is the shared wire fixture, member for member; a revoked unit
    /// differs only in its outcome and count.
    #[test]
    fn the_receipt_is_the_shared_wire_fixture() -> Result<(), Box<dyn std::error::Error>> {
        let expected: serde_json::Value = serde_json::from_str(REFUSED)?;
        let mut intent: DeliveryIntent = serde_json::from_str(INTENT)?;
        intent.binding_digest = expected["binding_digest"].as_str().ok_or("digest")?.into();
        let mut decision = StoreItemRevocationDecision {
            revoked_quantity: None,
            recovery_generation: "7".into(),
            decided_at: 1_792_757_202,
        };
        let refused = receipt("oteryn-game/store-consumer", &intent, &decision, "7")
            .map_err(|error| format!("{error:?}"))?;
        let compact: String = REFUSED.split_whitespace().collect();
        assert_eq!(String::from_utf8(refused)?, compact);
        decision.revoked_quantity = Some(3);
        let revoked = receipt("oteryn-game/store-consumer", &intent, &decision, "7")
            .map_err(|error| format!("{error:?}"))?;
        let revoked: serde_json::Value = serde_json::from_slice(&revoked)?;
        assert_eq!(revoked["outcome"], "COMMITTED");
        assert_eq!(revoked["result_code"], "STORE_OK");
        assert_eq!(revoked["revoked_quantity"], 3);
        Ok(())
    }
}
