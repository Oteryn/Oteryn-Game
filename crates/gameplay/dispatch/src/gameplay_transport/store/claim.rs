//! Claim an exact native Inbox item using the Platform-issued CLAIM identity.
use super::{
    ComposedFreshAdmission, purchase_fence, receipt_outbox, retry_store_step, uuid_text, wire,
};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::AdmissionRetryBudget;
use crate::gameplay_transport::connection::AdmittedSession;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::native_admission_source::store::{OperationCursor, OperationKind};
use std::time::Duration;
use tokio::time::{Instant, timeout_at};

const FOREGROUND_PLATFORM_BUDGET: Duration = Duration::from_secs(2);

pub(super) struct Refusal {
    reason: &'static str,
    cause: Option<String>,
}

impl Refusal {
    pub(super) fn at(reason: &'static str) -> Self {
        Self {
            reason,
            cause: None,
        }
    }

    pub(super) fn caused_by(reason: &'static str, cause: impl std::fmt::Debug) -> Self {
        Self {
            reason,
            cause: Some(format!("{cause:?}").replace(char::is_whitespace, "_")),
        }
    }

    pub(super) fn log(&self, command_id: u64) {
        let cause = self.cause.as_deref().unwrap_or("none");
        let reason = self.reason;
        super::super::operator_event(&format!(
            "event=store_claim_refused reason={reason} command_id={command_id} error={cause}"
        ));
    }
}

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_id: u64,
    request: wire::StoreInboxClaimRequest,
) -> Result<wire::StoreClaimReceipt, Refusal> {
    let deadline = Instant::now() + FOREGROUND_PLATFORM_BUDGET;
    let account = admitted
        .controller
        .ok_or_else(|| Refusal::at("claim-controller-missing"))?
        .account_id;
    // Keep background work from taking the holder between Platform discovery,
    // recording the claim binding, and committing the custody move.
    let budget = AdmissionRetryBudget::for_foreground_command(owner.root)
        .map_err(|error| Refusal::caused_by("claim-foreground-budget", error))?;
    let fence = retry_store_step(&budget, async || purchase_fence(owner, admitted).await)
        .await
        .map_err(|error| Refusal::caused_by("claim-gameplay-fence", error))?;
    let world = *admitted.world_id.as_bytes();
    let character = *fence.character_id.as_bytes();
    let read = || {
        owner.root.read_store_claim_operation(
            account,
            character,
            world,
            request.fulfilment_unit_id.clone(),
        )
    };
    let platform = owner
        .store
        .as_ref()
        .ok_or_else(|| Refusal::at("claim-platform-missing"))?;
    let (delivery, operation, item) = if let Some(binding) = read()
        .await
        .map_err(|error| Refusal::caused_by("claim-binding-read", error))?
    {
        binding
    } else {
        // The outbox worker discovers claims across all pages. A command can
        // find a newly issued claim on the first page within its remaining budget.
        let account = uuid_text(&account);
        let intent = timeout_at(deadline, async {
            let page = platform
                .lock()
                .await
                .list_pending(&OperationCursor::default())
                .await
                .map_err(|error| Refusal::caused_by("claim-list-pending", error))?;
            let mut read_failure = None;
            for pending in page.entries {
                if pending.operation_kind != OperationKind::Claim {
                    continue;
                }
                let intent = match platform
                    .lock()
                    .await
                    .read_intent(OperationKind::Claim, &pending.operation_id)
                    .await
                {
                    Ok(intent) => intent,
                    Err(error) => {
                        read_failure = Some(Refusal::caused_by("claim-intent-read", error));
                        continue;
                    }
                };
                if intent.account_id == account
                    && intent.entitlement_id == request.fulfilment_unit_id
                {
                    return Ok(intent);
                }
            }
            Err(read_failure.unwrap_or_else(|| Refusal::at("claim-intent-not-found")))
        })
        .await
        .map_err(|_| Refusal::at("claim-discovery-timeout"))??;
        receipt_outbox::remember_claim(owner.root, &intent).await?;
        read()
            .await
            .map_err(|error| Refusal::caused_by("claim-binding-reread", error))?
            .ok_or_else(|| Refusal::at("claim-binding-not-retained"))?
    };
    if owner
        .root
        .has_store_restore_conflict(operation)
        .await
        .map_err(|error| Refusal::caused_by("claim-restore-conflict-read", error))?
    {
        return Err(Refusal::at("claim-restore-conflict"));
    }

    let (receipt, unit) = if let Some(source) =
        owner
            .root
            .read_store_claim_source(delivery)
            .await
            .map_err(|error| Refusal::caused_by("claim-receipt-read", error))?
    {
        source
    } else {
        let command_id = CommandId::new(command_id)
            .map_err(|error| Refusal::caused_by("claim-command-id-invalid", error))?;
        let command = CommandRef::new(admitted.game_session_id, command_id);
        let generation = owner
            .active_generation
            .ok_or_else(|| Refusal::at("claim-generation-missing"))?;
        let native = generation
            .native_gameplay()
            .ok_or_else(|| Refusal::at("claim-native-content-missing"))?;
        let permit = owner
            .spell_lane_permit()
            .await
            .ok_or_else(|| Refusal::at("claim-spell-lane-unavailable"))?;
        owner
            .root
            .commit_store_inbox_retrieval(
                &permit,
                owner.character,
                owner.holder,
                fence.item_fence(),
                command,
                &NativeItemWeights(native).with_wheel(owner.premium_coordinator),
                item,
                delivery,
            )
            .await
            .map_err(|error| Refusal::caused_by("claim-retrieval-write", error))?
            .map_err(|error| Refusal::caused_by("claim-retrieval-refused", error))?
            .ok_or_else(|| Refusal::at("claim-retrieval-moved-no-item"))?
    };
    drop(budget);

    // The worker republishes from the durable move when this attempt runs out
    // of time or the original generation needs reconciliation.
    let _ = timeout_at(deadline, async {
        let intent = platform
            .lock()
            .await
            .read_intent(OperationKind::Claim, &uuid_text(&operation))
            .await
            .ok()?;
        if intent.account_id != receipt.account_id
            || intent.entitlement_id != receipt.fulfilment_unit_id
        {
            return None;
        }
        let mut client = platform.lock().await;
        let bytes = client
            .claim_receipt(
                &intent,
                &receipt.character_id,
                &receipt.world_id,
                &unit,
                &receipt.recovery_generation,
                &receipt.decided_at,
            )
            .ok()?;
        client.publish_receipt(&bytes).await.ok()
    })
    .await;

    Ok(wire::StoreClaimReceipt {
        operation_id: operation,
        fulfilment_unit_id: request.fulfilment_unit_id,
        result: wire::StoreClaimCode::Committed,
        recovery_generation: receipt
            .recovery_generation
            .parse()
            .map_err(|_| Refusal::at("claim-receipt-recovery-generation-invalid"))?,
        decided_at_unix_ms: receipt
            .decided_at
            .parse::<u64>()
            .map_err(|_| Refusal::at("claim-receipt-time-invalid"))?
            .checked_mul(1_000)
            .ok_or_else(|| Refusal::at("claim-receipt-time-overflow"))?,
    })
}
