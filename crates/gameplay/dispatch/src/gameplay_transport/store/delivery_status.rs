//! Evidence-only reconciliation for retained Premium Time delivery decisions.
use super::super::operator_event;
use super::{receipt_outbox::worker_tick, uuid_bytes};
use crate::durability::DurabilityRoot;
use crate::native_admission_source::store::{
    OperationCursor, OperationKind, ProtocolError, StoreClient,
};

pub async fn run_store_delivery_status_reconciliation(
    root: &DurabilityRoot,
    mut client: StoreClient,
) {
    let mut tick = worker_tick();
    let mut cursor = OperationCursor::default();
    loop {
        tick.tick().await;
        match reconcile_delivery_status_page(root, &mut client, &cursor).await {
            Ok(next) => cursor = next,
            Err(ProtocolError::RateLimited(delay)) => tick.reset_after(delay.max(tick.period())),
            Err(_) => operator_event("event=store_delivery_status class=page_unavailable"),
        }
    }
}

pub(in crate::gameplay_transport) async fn reconcile_delivery_status_page(
    root: &DurabilityRoot,
    client: &mut StoreClient,
    cursor: &OperationCursor,
) -> Result<OperationCursor, ProtocolError> {
    let page = client.reconcile(cursor).await?;
    for entry in &page.operations {
        if entry.operation_kind != OperationKind::Deliver {
            continue;
        }
        let report = |class| {
            operator_event(&format!(
                "event=store_delivery_status class={class} operation_id={}",
                entry.operation_id
            ));
        };
        let operation = uuid_bytes(&entry.operation_id).ok_or(ProtocolError::Malformed)?;
        let (binding, generation, decided_at) = match root
            .read_current_premium_store_registration(operation)
            .await
        {
            Ok(Some(registration)) => registration,
            Ok(None) => continue,
            Err(_) => {
                report("read_failed");
                continue;
            }
        };
        let intent = match client.read_reconciliation_intent(entry).await {
            Ok(intent) => intent,
            Err(error @ ProtocolError::RateLimited(_)) => return Err(error),
            Err(ProtocolError::Conflict | ProtocolError::NotFound) => {
                report("reconciliation_required");
                continue;
            }
            Err(_) => {
                report("read_failed");
                continue;
            }
        };
        if intent.binding_digest != binding
            || intent.unit_kind != "PREMIUM_TIME"
            || !matches!(intent.quantity, Some(1..=366))
        {
            report("reconciliation_required");
            continue;
        }
        let Ok(receipt) = client.delivery_receipt(&intent, &generation, &decided_at.to_string())
        else {
            report("reconciliation_required");
            continue;
        };
        match client.reconcile_retained_receipt(entry, &receipt).await {
            Ok(()) => {}
            Err(error @ ProtocolError::RateLimited(_)) => return Err(error),
            Err(ProtocolError::Conflict | ProtocolError::NotFound) => {
                report("reconciliation_required");
            }
            Err(_) => report("publication_unconfirmed"),
        }
    }
    Ok(page
        .operations
        .last()
        .map_or_else(OperationCursor::default, |entry| OperationCursor {
            after_source_revision: entry.source_revision.clone(),
            after_operation_id: entry.operation_id.clone(),
        }))
}
