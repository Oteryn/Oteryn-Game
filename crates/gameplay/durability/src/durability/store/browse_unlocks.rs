//! Character-scoped evidence for Store browse. Checkout still rechecks eligibility.
use super::{StoreDurabilityError, StoreValidationError};
use crate::durability::{
    DurabilityRoot, character_authority::ReconciledCharacterAuthority,
    character_progression::observe_item_only_fence, item_transfer::CurrentCharacterItemFence,
    runtime_scope_assignment::NodeIncarnationProof,
};

#[derive(Default)]
pub struct StoreBrowseUnlocks {
    pub charm_expansion: bool,
    pub prey_expansion: bool,
    pub permanent_prey_slot: bool,
    pub cosmetics: Vec<String>,
}

impl DurabilityRoot {
    /// One fenced, bounded read for the visible page. A pending cosmetic
    /// reservation is not ownership. Use the same two committed grant sources
    /// as character_appearance::earned_unlocks.
    pub async fn store_browse_unlocks(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        keys: Vec<String>,
    ) -> Result<StoreBrowseUnlocks, StoreDurabilityError> {
        if keys.len() > oteryn_protocol_oteryn::store::MAX_STORE_PAGE_ENTRIES
            || keys.iter().any(|key| key.is_empty() || key.len() > 128)
        {
            return Err(StoreValidationError::InvalidBytes.into());
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| StoreDurabilityError::AuthorityRejected)?;
        let node = node.clone();
        self.run_look_in_turn(recovery, move |tx| {
            Box::pin(async move {
                if observe_item_only_fence(tx, &fence, &node).await?.is_err() {
                    return Ok(Err(StoreDurabilityError::AuthorityRejected));
                }
                let (charm_expansion, prey_expansion, permanent_prey_slot, cosmetics):
                    (bool, bool, bool, Vec<String>) = sqlx::query_as(
                    "SELECT EXISTS(SELECT 1 FROM game_character_charm_expansions c WHERE c.character_id=a.character_id),
                            EXISTS(SELECT 1 FROM game_character_prey_expansions p WHERE p.character_id=a.character_id),
                            EXISTS(SELECT 1 FROM game_account_prey_unlocks u
                                   WHERE u.account_id=a.account_id AND u.world_id=encode($2,'hex')::uuid
                                   AND u.unlock_kind='PREY_SLOT_PERMANENT' AND u.target=3),
                            ARRAY(SELECT k FROM unnest($3::text[]) AS offers(k)
                                  WHERE EXISTS(SELECT 1 FROM game_character_store_cosmetics g
                                      JOIN game_cosmetic_token_purchases t USING(purchase_id,character_id)
                                      WHERE g.character_id=a.character_id AND g.offer_key=k AND g.operation_id=t.purchase_id)
                                     OR EXISTS(SELECT 1 FROM store_delivery_receipts r
                                      WHERE r.character_id=a.character_id AND r.account_id=a.account_id
                                      AND r.entitlement_key LIKE 'store-cosmetic:%'
                                      AND r.entitlement_key='store-cosmetic:'||k))
                       FROM game_character_roots a WHERE a.character_id=encode($1,'hex')::uuid",
                )
                .bind(fence.character_id.as_bytes().as_slice())
                .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
                .bind(keys)
                .fetch_one(&mut **tx)
                .await?;
                Ok(Ok(StoreBrowseUnlocks { charm_expansion, prey_expansion, permanent_prey_slot, cosmetics }))
            })
        })
        .await?
    }
}
