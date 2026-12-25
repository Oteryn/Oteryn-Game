//! Session-independent epoch preparation, under the existing Channel timer fence.
use super::*;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::RuntimeScopeRefV1;
#[derive(Debug, Clone)]
pub struct CyclopediaWorldBinding {
    pub scope: RuntimeScopeRefV1,
    pub generation: u64,
    pub bundle: [u8; 32],
    pub epoch: u64,
    pub main_areas: BTreeSet<u32>,
    pub legacy_area: u32,
}

/// Why the epoch of a World could not be prepared. The two mismatches name stored pins that
/// this process can never satisfy; only an operator step moves them, so a retry is useless.
#[derive(Debug)]
pub enum CyclopediaEpochError {
    /// The active World epoch is absent, or it names another epoch or another World bundle.
    WorldEpochMismatch,
    /// A stored area pool still belongs to another World bundle or area catalogue.
    AreaPinMismatch,
    Durability(DurabilityError),
}

impl CyclopediaEpochError {
    /// The fixed log token of a failure that no retry can change; `None` for a passing one.
    #[must_use]
    pub const fn permanent_reason(&self) -> Option<&'static str> {
        match self {
            Self::WorldEpochMismatch => Some("world_epoch_mismatch"),
            Self::AreaPinMismatch => Some("cyclopedia_area_mismatch"),
            Self::Durability(error) => error.permanent_reason(),
        }
    }
}

impl std::fmt::Display for CyclopediaEpochError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WorldEpochMismatch => {
                formatter.write_str("active World epoch does not match this node")
            }
            Self::AreaPinMismatch => {
                formatter.write_str("stored Cyclopedia area belongs to another World bundle")
            }
            Self::Durability(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for CyclopediaEpochError {}

impl From<DurabilityError> for CyclopediaEpochError {
    fn from(error: DurabilityError) -> Self {
        Self::Durability(error)
    }
}

impl From<sqlx::Error> for CyclopediaEpochError {
    fn from(error: sqlx::Error) -> Self {
        Self::Durability(error.into())
    }
}

impl From<CyclopediaEpochError> for DurabilityError {
    fn from(error: CyclopediaEpochError) -> Self {
        match error {
            CyclopediaEpochError::Durability(error) => error,
            CyclopediaEpochError::WorldEpochMismatch | CyclopediaEpochError::AreaPinMismatch => {
                Self::InvalidStoredState
            }
        }
    }
}

impl DurabilityRoot {
    pub async fn prepare_cyclopedia_epoch(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        permit: &SpellLanePermit,
        binding: CyclopediaWorldBinding,
    ) -> Result<BTreeSet<u32>, CyclopediaEpochError> {
        let mut context = (authority, node, permit);
        self.issue_semantic_pass_in_turn().await?.run_with_context(&mut context,move |holder,deadline,context|Box::pin(async move {
            let (authority,node,permit)=context;
            let mut tx=begin_type2_transaction(holder,deadline).await?;
            crate::durability::spell_item_transaction::assert_spell_item_scope_in_transaction(&mut tx,permit,self,authority,node,binding.scope,binding.generation)
                .await.map_err(|_|DurabilityError::Unavailable)?;
            let active=sqlx::query("SELECT a.reset_epoch::text,e.target_digest FROM game_world_reset_active a JOIN game_world_reset_epochs e USING(world_id,reset_epoch) WHERE a.world_id=encode($1,'hex')::uuid FOR SHARE OF a")
                .bind(binding.scope.world_id().as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
            if !active.as_ref().is_some_and(|r|numeric_u64(r,"reset_epoch").ok()==Some(binding.epoch) && r.try_get::<Vec<u8>,_>("target_digest").ok().as_deref()==Some(binding.bundle.as_slice())) {return Ok(Err(CyclopediaEpochError::WorldEpochMismatch));}
            let retiring:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_world_reset_jobs WHERE world_id=encode($1,'hex')::uuid AND phase='RETIRING')")
                .bind(binding.scope.world_id().as_bytes().as_slice()).fetch_one(&mut **tx).await?;
            if retiring {return Err(DurabilityError::Unavailable);}
            match respawn::prepare(&mut tx,binding.scope.world_id(),binding.bundle,binding.epoch,&binding.main_areas,binding.legacy_area).await {
                Ok(improved)=>{
                    tx.commit(deadline).await?;
                    Ok(Ok(improved))
                }
                Err(CyclopediaEpochError::Durability(error))=>Err(error),
                // The dropped transaction rolls back; the holder itself is healthy.
                Err(mismatch)=>Ok(Err(mismatch)),
            }
        })).await?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::durability::HolderBusy;

    #[test]
    fn only_failures_no_retry_can_change_are_permanent() {
        for (error, reason) in [
            (
                CyclopediaEpochError::WorldEpochMismatch,
                "world_epoch_mismatch",
            ),
            (
                CyclopediaEpochError::AreaPinMismatch,
                "cyclopedia_area_mismatch",
            ),
            (
                DurabilityError::InvalidStoredState.into(),
                "invalid_stored_state",
            ),
            (
                DurabilityError::InvalidConfiguration.into(),
                "invalid_configuration",
            ),
        ] {
            assert_eq!(error.permanent_reason(), Some(reason), "{error}");
        }
        for error in [
            DurabilityError::Unavailable,
            DurabilityError::RootNotReady,
            DurabilityError::HolderBusy(HolderBusy::deadline()),
            DurabilityError::RootPassDeadlineExceeded,
            DurabilityError::CommitRejected,
            DurabilityError::CommitTransactionTimeout,
            DurabilityError::CommitOutcomeUnknown,
            DurabilityError::RootTaskFailed,
            sqlx::Error::PoolTimedOut.into(),
        ] {
            let error = CyclopediaEpochError::from(error);
            assert_eq!(error.permanent_reason(), None, "{error}");
        }
    }
}
