//! Empty durable Ground census under the current Channel's Item fence.
//! Read-only: it takes the node fence and Ground lock but mints no
//! `SpellItemScopeAuthority`, which stays behind a spell-lane permit.
use super::{
    Result, SpellItemError, empty_tiles_in_locked_scope, lock_scope_fence_in_transaction,
};
use crate::durability::runtime_scope_assignment::NodeIncarnationProof;
use crate::foundation::RuntimeScopeRefV1;
use sqlx::{Postgres, Transaction};

pub async fn empty_operator_spawn_tiles(
    tx: &mut Transaction<'_, Postgres>,
    node: &NodeIncarnationProof,
    scope: RuntimeScopeRefV1,
    generation: u64,
    positions: &[Vec<u8>],
) -> Result<Vec<Vec<u8>>> {
    if positions.len() > 256 || positions.iter().any(|position| position.len() != 10) {
        return Err(SpellItemError::Rejected("creature empty-cell read bound"));
    }
    lock_scope_fence_in_transaction(tx, node, scope, generation).await?;
    empty_tiles_in_locked_scope(tx, scope, positions).await
}
