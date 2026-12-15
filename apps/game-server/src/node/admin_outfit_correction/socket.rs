//! Bridge from a registered GPO-0 attempt to the outfit owner and the shared receipt.
use super::*;
use crate::durability::CheckoutOutcome;
use oteryn_admin_contracts::{
    NodeAdminReply as Reply, NodeAdminRequest, NodeReceipt, NodeResult, node_command_binding,
};
use sqlx::{PgConnection, types::Json};

struct AttemptBinding {
    issuer: String,
    intent_digest: [u8; 32],
    recorded: bool,
}

async fn binding(
    tx: &mut PgConnection,
    envelope: &NodeAdminRequest,
) -> Result<Option<AttemptBinding>, DurabilityError> {
    let row: Option<(String, Vec<u8>, String)> = sqlx::query_as(
        "SELECT issuer,intent_digest,attempt_state FROM game_admin_outfit_attempt_binding($1,$2)",
    )
    .bind(Json(&envelope.request))
    .bind(&envelope.agent_id)
    .fetch_optional(tx)
    .await?;
    row.map(|(issuer, digest, state)| {
        Ok(AttemptBinding {
            issuer,
            intent_digest: digest
                .try_into()
                .map_err(|_| DurabilityError::InvalidStoredState)?,
            recorded: match state.as_str() {
                "registered" => false,
                "recorded" => true,
                _ => return Err(DurabilityError::InvalidStoredState),
            },
        })
    })
    .transpose()
}

impl OutfitCorrectionExecutor<'_, '_, '_> {
    pub(in super::super) async fn execute_socket(&self, envelope: &NodeAdminRequest) -> Reply {
        let attempt = match self.root.checkout_ready().checkout_outcome() {
            CheckoutOutcome::Acquired(mut holder) => binding(&mut holder, envelope).await,
            CheckoutOutcome::Busy(_) | CheckoutOutcome::Failed(_) => return Reply::ReadFailed,
        };
        let Ok(Some(attempt)) = attempt else {
            return Reply::ReadFailed;
        };
        let receipt = std::sync::Mutex::new(None);
        let result = self
            .execute(AuthorizedOutfitDelivery {
                issuer_id: &attempt.issuer,
                intent_digest: attempt.intent_digest,
                request: &envelope.request,
                authorization: SocketOutfitAuthorization {
                    envelope,
                    receipt: &receipt,
                },
            })
            .await;
        match result {
            OutfitCorrectionExecution::NotIssued(code) if native_appearance_refusal(code) => {
                self.seal_refusal(envelope, code).await
            }
            OutfitCorrectionExecution::NotIssued(code) => Reply::NotIssued { code },
            OutfitCorrectionExecution::IssuedUnknown => Reply::IssuedUnknown,
            OutfitCorrectionExecution::ReadFailed => Reply::ReadFailed,
            OutfitCorrectionExecution::Committed(_) => match receipt.into_inner() {
                Ok(Some(receipt)) => Reply::Completed {
                    receipt: Box::new(receipt),
                },
                _ => Reply::ReadFailed,
            },
        }
    }

    async fn seal_refusal(&self, envelope: &NodeAdminRequest, code: ErrorCode) -> Reply {
        let CheckoutOutcome::Acquired(mut holder) = self.root.checkout_ready().checkout_outcome()
        else {
            return Reply::ReadFailed;
        };
        let sealed =
            sqlx::query_scalar("SELECT game_admin_seal_outfit_refusal($1,$2,$3::jsonb #>> '{}')")
                .bind(Json(&envelope.request))
                .bind(&envelope.agent_id)
                .bind(Json(code))
                .fetch_one(&mut *holder)
                .await;
        if matches!(sealed, Ok(true)) {
            Reply::NotIssued { code }
        } else {
            Reply::ReadFailed
        }
    }
}

fn native_appearance_refusal(code: ErrorCode) -> bool {
    matches!(
        code,
        ErrorCode::AppearanceCombinationInvalid
            | ErrorCode::AppearanceNotReversible
            | ErrorCode::AppearanceStateBusy
            | ErrorCode::CosmeticNotEntitled
            | ErrorCode::OutfitUnknown
    )
}

struct SocketOutfitAuthorization<'a> {
    envelope: &'a NodeAdminRequest,
    receipt: &'a std::sync::Mutex<Option<NodeReceipt>>,
}

impl OutfitEffectAuthorization for SocketOutfitAuthorization<'_> {
    async fn recheck(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        intent: &OutfitCorrectionIntent,
        effect: OutfitAuthorizationEffect<'_>,
    ) -> Result<Result<(), OutfitCorrectionRefusal>, DurabilityError> {
        let attempt = binding(tx, self.envelope)
            .await?
            .ok_or(DurabilityError::Unavailable)?;
        if attempt.issuer != intent.issuer_id
            || attempt.intent_digest != intent.signed_intent_digest
        {
            return Ok(Err(OutfitCorrectionRefusal::IdempotencyConflict));
        }
        let request = &self.envelope.request;
        let digest =
            node_command_binding(request).map_err(|_| DurabilityError::InvalidStoredState)?;
        let receipt = match effect {
            OutfitAuthorizationEffect::Commit { receipt, .. } if !attempt.recorded => {
                self.record(tx, receipt, &digest).await?
            }
            OutfitAuthorizationEffect::ReadReceipt if attempt.recorded => {
                let receipt: Option<Json<NodeReceipt>> = sqlx::query_scalar(
                    "SELECT receipt FROM admin_node_receipts
                     WHERE operation_id=$1::text::uuid AND request_id=$2::text::uuid AND binding=$3",
                )
                .bind(&request.admin_operation_id)
                .bind(&request.request_id)
                .bind(&digest)
                .fetch_optional(&mut **tx)
                .await?;
                let receipt = receipt.ok_or(DurabilityError::InvalidStoredState)?.0;
                sqlx::query(
                    "INSERT INTO game_admin_outfit_receipt_reads(request_id,issuer_id,admin_id,ledger_id)
                     VALUES($1::text::uuid,$2,$3,$4::text::uuid) ON CONFLICT (request_id) DO NOTHING",
                )
                .bind(&receipt.request_id)
                .bind(&intent.issuer_id)
                .bind(&intent.admin_id)
                .bind(&receipt.ledger_id)
                .execute(&mut **tx)
                .await?;
                receipt
            }
            _ => return Err(DurabilityError::InvalidStoredState),
        };
        *self
            .receipt
            .lock()
            .map_err(|_| DurabilityError::Unavailable)? = Some(receipt);
        Ok(Ok(()))
    }
}

impl SocketOutfitAuthorization<'_> {
    async fn record(
        &self,
        tx: &mut PgConnection,
        receipt: &OutfitCorrectionReceipt,
        binding: &str,
    ) -> Result<NodeReceipt, DurabilityError> {
        let request = &self.envelope.request;
        let result = NodeResult::CharacterOutfitCorrect(result_body(receipt));
        let (ledger_id, completed_at) =
            super::super::admin_socket::append_ledger(tx, self.envelope, &result)
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
        let receipt = NodeReceipt {
            ledger_id,
            request_id: request.request_id.clone(),
            operation_id: request.admin_operation_id.clone(),
            completed_at,
            preview: None,
            preview_revision: None,
            result,
        };
        sqlx::query(
            "INSERT INTO admin_node_receipts(operation_id,request_id,binding,receipt)
             VALUES($1::text::uuid,$2::text::uuid,$3,$4)",
        )
        .bind(&receipt.operation_id)
        .bind(&receipt.request_id)
        .bind(binding)
        .bind(Json(&receipt))
        .execute(&mut *tx)
        .await?;
        let decision: String =
            sqlx::query_scalar("SELECT game_admin_record_effect_attempt($1,$2,$3)")
                .bind(Json(request))
                .bind(&self.envelope.agent_id)
                .bind(Json(&receipt))
                .fetch_one(tx)
                .await?;
        if decision == "registered" {
            Ok(receipt)
        } else {
            Err(DurabilityError::Unavailable)
        }
    }
}
