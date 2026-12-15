//! Store blessing delivery uses the same immutable receipt and outbox as other offers.

use super::super::DurabilityRoot;
use super::super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::super::character_progression::CurrentCharacterGameplayFence;
use super::super::db::{
    begin_semantic_transaction, commit_semantic_read, commit_semantic_transaction,
    lock_admission_relations,
};
use super::super::runtime_scope_assignment::NodeIncarnationProof;
use super::codec::{
    DeliveryIdentity, DeliveryReceipt, PurchaseRequest, StoreValidationError, uuid_v7,
};
use super::purchase::{
    assert_character_purchase_fence, insert_request_with_checkout_world, lock_request, read_request,
};
use super::storage::{
    PurchaseRequestState, ReceiptPayload, StoreDurabilityError, account_matches,
    assert_store_fence, write_receipt,
};
use crate::foundation::RuntimeScopeRefV1;
use oteryn_gameplay_content::content::blessing_catalogue::BlessingCatalogue;
use sqlx::types::Uuid;

pub struct StoreBlessingDelivery {
    pub identity: DeliveryIdentity,
    pub operation_id: [u8; 16],
    pub purchase_request_id: [u8; 16],
    pub blessing_key: String,
}

pub enum TwistOfFateCheckout {
    Unavailable,
    UnresolvedLegacy,
    Sent([u8; 16]),
    Answered(Vec<u8>),
}

impl DurabilityRoot {
    /// Authorize fresh checkout under the current World policy and retain the
    /// World in the Platform request before the debit can be attempted.
    pub async fn prepare_store_twist_of_fate_checkout(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: PurchaseRequest,
    ) -> Result<TwistOfFateCheckout, StoreDurabilityError> {
        request.validate()?;
        let RuntimeScopeRefV1::Channel { world_id, .. } = fence.runtime_scope else {
            return Ok(TwistOfFateCheckout::Unavailable);
        };
        let recovery = authority
            .record_for(self)
            .map_err(|_| StoreDurabilityError::AuthorityRejected)?;
        let node = node.clone();
        let root = self.clone();
        self.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            lock_request(&mut tx, &request).await?;
            if !assert_character_purchase_fence(&mut tx, &node, &fence, &request).await? {
                return Ok(Err(StoreDurabilityError::AuthorityRejected));
            }
            let state = match read_request(&mut tx, &request).await {
                Ok(state) => state,
                Err(error) => return Ok(Err(error)),
            };
            let world = Uuid::from_bytes(*world_id.as_bytes());
            let checkout = match state {
                Some(PurchaseRequestState::Answered(bytes)) => TwistOfFateCheckout::Answered(bytes),
                Some(PurchaseRequestState::Sent) => {
                    let origin: Option<Uuid> = sqlx::query_scalar(
                        "SELECT checkout_world_id FROM store_purchase_requests WHERE purchase_request_id=$1",
                    )
                    .bind(Uuid::from_bytes(request.purchase_request_id))
                    .fetch_one(&mut *tx)
                    .await?;
                    origin.map_or(TwistOfFateCheckout::UnresolvedLegacy, |world| {
                        TwistOfFateCheckout::Sent(*world.as_bytes())
                    })
                }
                None => {
                    let policy = super::super::spell_field_policy::read_world_field_policy_in_transaction(
                        &mut tx, &root, fence.runtime_scope, fence.scope_ownership_generation.get(),
                    ).await?;
                    if policy.is_some_and(|policy| policy.bind(&tx).mode().combat_type().is_retro()) {
                        TwistOfFateCheckout::Unavailable
                    } else {
                        insert_request_with_checkout_world(&mut tx, &request, Some(world)).await?;
                        commit_semantic_transaction(tx, deadline).await?;
                        return Ok(Ok(TwistOfFateCheckout::Sent(*world.as_bytes())));
                    }
                }
            };
            commit_semantic_read(tx, deadline).await?;
            Ok(Ok(checkout))
        })).await?
    }

    pub async fn grant_store_blessing(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        plan: StoreBlessingDelivery,
    ) -> Result<DeliveryReceipt, StoreDurabilityError> {
        plan.identity.validate()?;
        if !uuid_v7(&plan.operation_id) || !uuid_v7(&plan.purchase_request_id) {
            return Err(StoreValidationError::InvalidUuid.into());
        }
        let catalogue = BlessingCatalogue::load()
            .map_err(|_| super::super::DurabilityError::InvalidStoredState)?;
        if !catalogue
            .blessings
            .iter()
            .any(|blessing| blessing.storage_key == plan.blessing_key)
        {
            return Err(StoreValidationError::InvalidText.into());
        }
        let key = format!("store-blessing:{}", plan.blessing_key);
        self.deliver_store_entitlement(authority, node, fence, plan.identity, plan.operation_id, plan.purchase_request_id, key).await
    }

    pub async fn grant_store_xp_boost(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        identity: DeliveryIdentity,
        operation_id: [u8; 16],
        purchase_request_id: [u8; 16],
    ) -> Result<DeliveryReceipt, StoreDurabilityError> {
        identity.validate()?;
        if !uuid_v7(&operation_id) || !uuid_v7(&purchase_request_id) {
            return Err(StoreValidationError::InvalidUuid.into());
        }
        self.deliver_store_entitlement(authority, node, fence, identity, operation_id, purchase_request_id, "store-xp-boost".into()).await
    }

    async fn deliver_store_entitlement(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        identity: DeliveryIdentity,
        operation_id: [u8; 16],
        purchase_request_id: [u8; 16],
        entitlement_key: String,
    ) -> Result<DeliveryReceipt, StoreDurabilityError> {
        if identity.character_id != *fence.character_id.as_bytes()
            || identity.world_id != *fence.runtime_scope.world_id().as_bytes()
        {
            return Err(StoreDurabilityError::AuthorityRejected);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| StoreDurabilityError::AuthorityRejected)?;
        let node = node.clone();
        self.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            sqlx::query(
                "SELECT pg_advisory_xact_lock(hashtextextended('oteryn:store-delivery:'||encode($1,'hex'),0))",
            ).bind(operation_id.as_slice()).execute(&mut *tx).await?;
            lock_admission_relations(&mut tx).await?;
            if !assert_store_fence(&mut tx, &fence, &node, None).await?
                || !account_matches(&mut tx, &fence, &identity.account_id).await?
            {
                return Ok(Err(StoreDurabilityError::AuthorityRejected));
            }
            let existing: Option<(bool, Vec<u8>)> = sqlx::query_as(
                "SELECT (ROW(account_id, character_id, world_id, fulfilment_unit_id,
                             purchase_request_id, entitlement_key) IS NOT DISTINCT FROM
                         ROW(encode($2,'hex')::uuid, encode($3,'hex')::uuid,
                             encode($4,'hex')::uuid, $5::text, encode($6,'hex')::uuid, $7::text)),
                         receipt
                   FROM store_delivery_receipts WHERE operation_id=encode($1,'hex')::uuid",
            )
            .bind(operation_id.as_slice())
            .bind(identity.account_id.as_slice())
            .bind(identity.character_id.as_slice())
            .bind(identity.world_id.as_slice())
            .bind(&identity.fulfilment_unit_id)
            .bind(purchase_request_id.as_slice())
            .bind(&entitlement_key)
            .fetch_optional(&mut *tx)
            .await?;
            let receipt = match existing {
                Some((false, _)) => return Ok(Err(StoreDurabilityError::ConflictingOperation)),
                Some((true, receipt)) => serde_json::from_slice(&receipt)
                    .map_err(|_| super::super::DurabilityError::InvalidStoredState)?,
                None => match write_receipt(
                    &mut tx,
                    &recovery,
                    operation_id,
                    &identity,
                    ReceiptPayload {
                        purchase_request_id: Some(purchase_request_id),
                        entitlement_key: Some(&entitlement_key),
                        ..ReceiptPayload::default()
                    },
                ).await {
                    Ok(receipt) => receipt,
                    Err(error) => return Ok(Err(error)),
                },
            };
            commit_semantic_transaction(tx, deadline).await?;
            Ok(Ok(receipt))
        })).await?
    }
}
