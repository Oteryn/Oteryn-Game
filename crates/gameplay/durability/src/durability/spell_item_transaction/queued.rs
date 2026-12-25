//! The ammunition of a shot that hit already (channel memory save design 8.3).
//!
//! It runs the statements of a paid shot on the saver's transaction. The ids, the counts, the
//! revision and the place of the stack were fixed when the shot was fired, so the writer reads
//! nothing to plan from and compares all of them with the locked rows. No row of the Ground or
//! of a corpse is touched, so the entry needs neither the spell lane nor the owner lock.
//!
//! The receipt is keyed by the command and the swing. A command that attacks for minutes has one
//! receipt for each shot, which a USE receipt could not give.
use super::super::DurabilityRoot;
use super::super::character_progression::{CharacterProgressionError, assert_item_only_fence};
use super::super::item_mint_audit::Type2Transaction;
use super::super::item_queue::{
    QueuedFuture, QueuedItem, QueuedItemError, QueuedItemWrite, QueuedWriteContext,
};
use super::*;
use std::fmt;
use std::sync::Arc;

mod conjure;
pub use conjure::CarriedGrant;

/// One unit out of a worn quiver.
pub struct QueuedShot {
    root: DurabilityRoot,
    request: SpellItemTransactionRequest,
}

impl fmt::Debug for QueuedShot {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("QueuedShot")
            .field("command", &self.request.command)
            .field("swing", &self.request.swing_ordinal)
            .field("operations", &self.request.operations)
            .finish_non_exhaustive()
    }
}

/// The stack and the quiver of a shot that one entry of the list can hold.
fn quiver_unit(
    request: &SpellItemTransactionRequest,
    fence: &CurrentCharacterItemFence,
) -> Option<([u8; 16], [u8; 16])> {
    let [SpellItemOperation::ConsumeInventory(unit)] = request.operations.as_slice() else {
        return None;
    };
    let InventoryCustody::Container { parent, .. } = unit.custody else {
        return None;
    };
    (request.swing_ordinal.is_some()
        && request.command.game_session_id() == fence.game_session_id
        && request.companion.is_none()
        && request.direct_companion.is_none()
        && unit.quantity_after.checked_add(1) == Some(unit.quantity_before)
        && matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Channel { .. }
        ))
    .then_some((unit.item_instance_id, parent))
}

impl QueuedShot {
    /// The entry of one shot. `None` when it takes anything but one unit of a contained stack,
    /// or when its Character is not in a Channel: such a shot is paid before it hits.
    ///
    /// Two shots of one stack change one item, so each has a save of its own. The quiver is only
    /// read, and shots of other stacks and other players share a save.
    #[must_use]
    pub fn entry(
        root: &DurabilityRoot,
        fence: &CurrentCharacterItemFence,
        request: SpellItemTransactionRequest,
    ) -> Option<QueuedItem> {
        let (stack, quiver) = quiver_unit(&request, fence)?;
        let id = request.transaction_id;
        let write = Arc::new(Self {
            root: root.clone(),
            request,
        });
        Some(
            QueuedItem::new(id, fence, vec![stack, quiver], write)
                .changing_only(vec![stack])
                .beside_the_carried(),
        )
    }
}

fn refused(error: SpellItemError) -> QueuedItemError {
    match error {
        SpellItemError::Durability(error)
        | SpellItemError::Training(CharacterProgressionError::Unavailable(error)) => {
            QueuedItemError::Unavailable(error)
        }
        SpellItemError::Database(error) => QueuedItemError::from(error),
        SpellItemError::Rejected(_)
        | SpellItemError::FieldCapabilityRefused
        | SpellItemError::Training(_) => QueuedItemError::Refused,
    }
}

/// The authority of `request` in the transaction of the save. The caller holds the fence.
async fn authority_of(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    fence: &CurrentCharacterItemFence,
    request: &SpellItemTransactionRequest,
) -> Result<SpellItemAuthority> {
    let physical: String = sqlx::query_scalar("SELECT pg_current_xact_id()::text")
        .fetch_one(&mut **tx)
        .await?;
    Ok(SpellItemAuthority::bound(
        root,
        fence,
        request.command,
        request.catalog_digest,
        physical,
    ))
}

impl QueuedItemWrite for QueuedShot {
    fn write<'t>(
        &'t self,
        tx: &'t mut Type2Transaction<'_>,
        context: &'t QueuedWriteContext,
    ) -> QueuedFuture<'t> {
        Box::pin(async move {
            match assert_item_only_fence(tx, &context.fence, &context.node).await? {
                Ok(_) => {}
                Err(CharacterProgressionError::Unavailable(error)) => return Err(error.into()),
                Err(_) => return Err(QueuedItemError::Refused),
            }
            let authority = authority_of(tx, &self.root, &context.fence, &self.request)
                .await
                .map_err(refused)?;
            // An earlier send that did commit is found by its receipt, with the same ids and the
            // same binding.
            apply_spell_items_in_transaction_guarded(
                tx,
                &authority,
                &self.request,
                Ok(()),
                &SpellFieldOrigin::System,
            )
            .await
            .map(|_| ())
            .map_err(refused)
        })
    }
}

#[cfg(test)]
#[path = "tests/queued_shot.rs"]
mod tests;
