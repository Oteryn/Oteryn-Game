//! Empty durable Ground census under the current Channel's Item fence.
use super::{
    locked_scope_in_transaction, read_creature_empty_tiles_in_transaction, Result,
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
    let authority = locked_scope_in_transaction(tx, node, scope, generation).await?;
    read_creature_empty_tiles_in_transaction(tx, &authority, positions).await
}
