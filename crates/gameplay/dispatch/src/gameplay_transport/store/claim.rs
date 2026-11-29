//! Claim an exact native Inbox item using the Platform-issued CLAIM identity.
use super::{ComposedFreshAdmission, read_gameplay_fence, receipt_outbox, uuid_text, wire};
use crate::durability::{
    DurabilityError, character_authority::CharacterAuthorityError, store::StoreDurabilityError,
};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::AdmissionRetryBudget;
use crate::gameplay_transport::connection::{AdmissionRefusal, AdmittedSession};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::native_admission_source::store::{OperationCursor, OperationKind};
use std::time::Duration;
use tokio::time::{Instant, timeout_at};

const FOREGROUND_PLATFORM_BUDGET: Duration = Duration::from_secs(2);

pub(super) enum Failure {
    Rejected,
    Durability(DurabilityError),
}

impl Failure {
    pub(super) fn refusal(&self) -> Option<wire::StoreClaimRefusal> {
        matches!(
            self,
            Self::Durability(
                DurabilityError::RootUnavailable | DurabilityError::RootPassDeadlineExceeded
            )
        )
        .then_some(wire::StoreClaimRefusal::Unavailable)
    }
}

impl From<DurabilityError> for Failure {
    fn from(error: DurabilityError) -> Self {
        Self::Durability(error)
    }
}

impl From<CharacterAuthorityError> for Failure {
    fn from(error: CharacterAuthorityError) -> Self {
        match error {
            CharacterAuthorityError::Unavailable(error) => error.into(),
            _ => Self::Rejected,
        }
    }
}

impl From<StoreDurabilityError> for Failure {
    fn from(error: StoreDurabilityError) -> Self {
        match error {
            StoreDurabilityError::Unavailable(error) => error.into(),
            _ => Self::Rejected,
        }
    }
}

async fn retry_checkout<T>(
    retry: &AdmissionRetryBudget<'_>,
    mut step: impl AsyncFnMut() -> Result<T, Failure>,
) -> Result<T, Failure> {
    loop {
        let result = step().await;
        // RootUnavailable can refuse a checkout before it runs SQL. A timed-out
        // or uncertain transaction follows the normal durable reconciliation.
        if !matches!(
            &result,
            Err(Failure::Durability(DurabilityError::RootUnavailable))
        ) || !retry
            .retries_unavailable(AdmissionRefusal::Unavailable)
            .await
        {
            return result;
        }
    }
}

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_id: u64,
    request: wire::StoreInboxClaimRequest,
) -> Result<wire::StoreClaimReceipt, Failure> {
    let deadline = Instant::now() + FOREGROUND_PLATFORM_BUDGET;
    let account = admitted.controller.ok_or(Failure::Rejected)?.account_id;
    let platform = owner.store.as_ref().ok_or(Failure::Rejected)?;
    let mut retry = AdmissionRetryBudget::for_command(owner.root);
    let fence = retry_checkout(&retry, async || {
        read_gameplay_fence(owner, admitted)
            .await
            .map_err(Failure::from)
    })
    .await?
    .ok_or(Failure::Rejected)?;
    let world = *admitted.world_id.as_bytes();
    let character = *fence.character_id.as_bytes();
    let read = async || {
        owner
            .root
            .read_store_claim_operation(
                account,
                character,
                world,
                request.fulfilment_unit_id.clone(),
            )
            .await
            .map_err(Failure::from)
    };
    let (delivery, operation, item) = if let Some(binding) = retry_checkout(&retry, read).await? {
        binding
    } else {
        drop(retry);
        // The outbox worker discovers claims across all pages. A command can
        // find a newly issued claim on the first page within its remaining budget.
        let account = uuid_text(&account);
        let intent = timeout_at(deadline, async {
            let page = platform
                .lock()
                .await
                .list_pending(&OperationCursor::default())
                .await
                .ok()?;
            for pending in page.entries {
                if pending.operation_kind != OperationKind::Claim {
                    continue;
                }
                let Ok(intent) = platform
                    .lock()
                    .await
                    .read_intent(OperationKind::Claim, &pending.operation_id)
                    .await
                else {
                    continue;
                };
                if intent.account_id == account
                    && intent.entitlement_id == request.fulfilment_unit_id
                {
                    return Some(intent);
                }
            }
            None
        })
        .await
        .ok()
        .flatten()
        .ok_or(Failure::Rejected)?;
        retry = AdmissionRetryBudget::for_command(owner.root);
        retry_checkout(&retry, async || {
            receipt_outbox::remember_claim(owner.root, &intent)
                .await
                .map_err(Failure::from)
        })
        .await?;
        retry_checkout(&retry, read)
            .await?
            .ok_or(Failure::Rejected)?
    };
    if retry_checkout(&retry, async || {
        owner
            .root
            .has_store_restore_conflict(operation)
            .await
            .map_err(Failure::from)
    })
    .await?
    {
        return Err(Failure::Rejected);
    }

    let source = retry_checkout(&retry, async || {
        owner
            .root
            .read_store_claim_source(delivery)
            .await
            .map_err(Failure::from)
    })
    .await?;
    let (receipt, unit) = if let Some(source) = source {
        source
    } else {
        let command = CommandRef::new(
            admitted.game_session_id,
            CommandId::new(command_id).map_err(|_| Failure::Rejected)?,
        );
        let native = owner
            .active_generation
            .and_then(|generation| generation.native_gameplay())
            .ok_or(Failure::Rejected)?;
        // Release any claim checkout ticket before taking the spell lane.
        drop(retry);
        let permit = owner.try_spell_lane_permit().await?;
        retry = AdmissionRetryBudget::for_command(owner.root);
        // Each attempt uses the original session and lease fence. The
        // retrieval transaction proves it again before moving the item.
        retry_checkout(&retry, async || {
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
                .map_err(Failure::from)
        })
        .await?
        .map_err(|_| Failure::Rejected)?
        .ok_or(Failure::Rejected)?
    };
    drop(retry);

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
            .map_err(|_| Failure::Rejected)?,
        decided_at_unix_ms: receipt
            .decided_at
            .parse::<u64>()
            .ok()
            .and_then(|seconds| seconds.checked_mul(1_000))
            .ok_or(Failure::Rejected)?,
    })
}
