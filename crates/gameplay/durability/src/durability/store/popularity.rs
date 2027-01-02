//! Public ranking from immutable in-game purchase receipts; never a coin ledger.
use super::{StoreDurabilityError, StoreValidationError};
use crate::durability::DurabilityRoot;
use sqlx::Row;
use std::collections::BTreeMap;
impl DurabilityRoot {
    /// Purchases per offer. The bound leaves room above every catalogue this build can admit.
    pub async fn store_popularity(
        &self,
        keys: Vec<String>,
    ) -> Result<BTreeMap<String, u64>, StoreDurabilityError> {
        if keys.len() > 2_048 || keys.iter().any(|k| k.is_empty() || k.len() > 128) {
            return Err(StoreValidationError::InvalidBytes.into());
        }
        self.run_unfenced_look(move |tx| {
            Box::pin(async move {
                let rows = sqlx::query(
                    "SELECT offer_key,purchases FROM game_store_offer_popularity \
                     WHERE offer_key=ANY($1) LIMIT 2048",
                )
                .bind(keys)
                .fetch_all(&mut **tx)
                .await?;
                let mut result = BTreeMap::new();
                for row in rows {
                    let count = row.try_get::<i64, _>("purchases")?;
                    let count = u64::try_from(count)
                        .map_err(|_| crate::durability::DurabilityError::InvalidStoredState)?;
                    result.insert(row.try_get("offer_key")?, count);
                }
                Ok(Ok(result))
            })
        })
        .await?
    }
}
