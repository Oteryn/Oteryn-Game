use crate::durability::{
    DurabilityRoot, character_authority::ReconciledCharacterAuthority, prey::PreyStorePublication,
};
use crate::native_admission_source::store::{
    OperationCursor, ProtocolError,
    prey_v2::{Client, PreyStoreCodec},
};

pub(super) struct Worker {
    pending: OperationCursor,
    reconcile: OperationCursor,
    outbox: String,
}

impl Default for Worker {
    fn default() -> Self {
        Self {
            pending: OperationCursor::default(),
            reconcile: OperationCursor::default(),
            outbox: Self::START.into(),
        }
    }
}

impl Worker {
    const START: &str = "00000000-0000-0000-0000-000000000000";

    pub(super) async fn tick(
        &mut self,
        root: &DurabilityRoot,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        peer: &mut Client,
        recovery_only: bool,
    ) {
        if let Ok(outbox) = root
            .pending_prey_store_receipts(authority, peer.world(), &self.outbox)
            .await
        {
            self.outbox = outbox
                .last()
                .map_or_else(|| Self::START.into(), |entry| entry.operation.clone());
            for entry in outbox {
                publish(root, authority, peer, entry).await;
            }
        }
        if let Ok(page) = peer.pending(&self.pending).await {
            for entry in &page.entries {
                decide(root, authority, peer, &entry.operation_id, recovery_only).await;
            }
            self.pending = page
                .entries
                .last()
                .map_or_else(OperationCursor::default, OperationCursor::from);
        }
        if let Ok(page) = peer.reconcile(&self.reconcile).await {
            for entry in page
                .operations
                .iter()
                .filter(|entry| entry.state == "REOPENED")
            {
                decide(root, authority, peer, &entry.operation_id, true).await;
            }
            self.reconcile =
                page.operations
                    .last()
                    .map_or_else(OperationCursor::default, |entry| OperationCursor {
                        after_source_revision: entry.source_revision.clone(),
                        after_operation_id: entry.operation_id.clone(),
                    });
        }
    }
}

async fn decide(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    peer: &mut Client,
    operation: &str,
    recovery_only: bool,
) {
    let Ok((intent, raw)) = peer.read_intent(operation).await else {
        return;
    };
    match root
        .deliver_prey_store_v2(
            authority,
            peer.source_authority(),
            &intent,
            &raw,
            recovery_only,
        )
        .await
    {
        Ok(Some(receipt)) => {
            publish(
                root,
                authority,
                peer,
                PreyStorePublication {
                    operation: operation.into(),
                    intent: raw,
                    receipt,
                },
            )
            .await
        }
        Ok(None) => {}
        Err(error) => oteryn_error_codes::emit(
            "oteryn-game-server",
            &oteryn_error_codes::Line::new(
                oteryn_error_codes::Level::Warn,
                "gameplay_transport",
                "prey_store_delivery_unresolved",
            )
            .field(
                "operation",
                oteryn_error_codes::FieldValue::Token(operation),
            )
            .field(
                "error",
                oteryn_error_codes::FieldValue::Token(&format!("{error}")),
            ),
        ),
    }
}

async fn publish(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    peer: &mut Client,
    entry: PreyStorePublication,
) {
    let source = peer.source_authority().to_owned();
    let codec = PreyStoreCodec::new(&source);
    let Ok(intent) = codec.decode_intent(&entry.operation, &entry.intent) else {
        return;
    };
    if intent.world_id != peer.world() {
        return;
    }
    let _ = codec
        .publish_saved_receipt(
            &intent,
            &entry.receipt,
            async |bytes: &[u8]| {
                let evidence = root
                    .prey_store_receipt_evidence(authority, &source, &entry.operation, bytes)
                    .await
                    .map_err(|_| ProtocolError::Transport)?;
                peer.publish(bytes, evidence.as_ref()).await?;
                root.acknowledge_prey_store_receipt(authority, &entry.operation, bytes.to_vec())
                    .await
                    .map_err(|_| ProtocolError::Transport)
            },
            async || {
                root.reattest_prey_store_v2(authority, &source, &entry.operation)
                    .await
                    .map_err(|_| ProtocolError::Transport)
            },
        )
        .await;
}

/// A notice can be acknowledged while a surviving paid PENDING operation
/// remains unknown to Platform. Keep the operator fenced until its local
/// receipt is accepted, even if Platform never created a REOPENED row.
pub(super) async fn drain(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    peer: &mut Client,
) -> Result<(), crate::durability::DurabilityError> {
    let deadline = std::time::Duration::from_secs(30);
    tokio::time::timeout(deadline, async {
        loop {
            let pending = root
                .pending_prey_store_receipts(authority, peer.world(), Worker::START)
                .await?;
            if pending.is_empty() {
                return Ok(());
            }
            for entry in pending {
                publish(root, authority, peer, entry).await;
            }
            tokio::time::sleep(crate::native_admission_source::store::POLL).await;
        }
    })
    .await
    .map_err(|_| crate::durability::DurabilityError::Unavailable)?
}
