//! Where a login enters, and whether its Channel is still this node's: advisory reads.
//!
//! The rows are consumed later by writes that name the occurrence or version they saw and
//! prove it again under their own locks.
use super::character_authority::{ReconciledCharacterAuthority, observe_recovery_fence};
use super::character_build::read_current_build_state;
use super::character_death::{ConsumedRespawn, observe_pending_respawn};
use super::character_last_position::{
    HouseLastPosition, StoredLastPosition, load_scoped_last_position,
};
use super::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence, observe_fenced_root,
};
use super::character_tutorial::{StoredTutorialProgress, observe_tutorial};
use super::db::{begin_observation_transaction, commit_semantic_read};
use super::npc_travel::{PendingArrival, TravelStoreError, observe_arrival};
use super::runtime_scope_assignment::{
    AssignmentError, NodeIncarnationProof, RuntimeScopeAssignment, assignment_scope_key,
    load_assignment, writer_high_water,
};
use super::{DurabilityError, DurabilityRoot};
use crate::foundation::RuntimeScopeRefV1;

pub struct LoginPosition {
    pub respawn: Option<ConsumedRespawn>,
    pub last: Option<StoredLastPosition>,
    /// The House `last` was saved in.
    pub house: Option<HouseLastPosition>,
    pub arrival: Option<PendingArrival>,
    pub tutorial: Option<StoredTutorialProgress>,
    pub vocation: String,
    /// A Store Temple Teleport this login has to apply.
    pub temple_teleport: Option<[u8; 16]>,
}

impl DurabilityRoot {
    /// Everything that decides the entry cell, in one snapshot under the gameplay fence.
    pub async fn read_login_position(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<LoginPosition, CharacterProgressionError> {
        let RuntimeScopeRefV1::Channel { world_id, .. } = fence.runtime_scope else {
            return Err(CharacterProgressionError::InvalidInput);
        };
        if fence.character_lease_generation == 0 {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        self.run_pooled_read(&mut (), move |connection, deadline, ()| {
            Box::pin(async move {
                let mut tx = begin_observation_transaction(connection, deadline).await?;
                observe_recovery_fence(&mut tx, &recovery).await?;
                if let Err(error) = observe_fenced_root(
                    &mut tx,
                    &fence.item_fence(),
                    Some(fence.expected_character_revision.get()),
                    &node,
                )
                .await?
                {
                    return Ok(Err(error));
                }
                let character = fence.character_id;
                let respawn = observe_pending_respawn(&mut tx, character).await?;
                let (last, house) = load_scoped_last_position(&mut tx, character)
                    .await?
                    .map_or((None, None), |saved| (Some(saved.position), saved.house));
                // A pending respawn wins over an arrival, whose row is then not read.
                let arrival = if respawn.is_some() {
                    None
                } else {
                    match observe_arrival(&mut tx, character, world_id).await {
                        Ok(arrival) => arrival,
                        Err(TravelStoreError::Storage(error)) => return Err(error),
                        Err(_) => return Err(DurabilityError::InvalidStoredState),
                    }
                };
                let tutorial = observe_tutorial(&mut tx, character).await?;
                let vocation = read_current_build_state(&mut tx, character)
                    .await?
                    .vocation()
                    .to_owned();
                let temple_teleport = super::store::temple_teleport::waiting(
                    &mut tx,
                    character.as_bytes(),
                    world_id.as_bytes(),
                )
                .await?;
                commit_semantic_read(tx, deadline).await?;
                Ok(Ok(LoginPosition {
                    respawn,
                    last,
                    house,
                    arrival,
                    tutorial,
                    vocation,
                    temple_teleport,
                }))
            })
        })
        .await?
    }

    /// The committed assignment a login compares with its runtime. It leaves the check of the
    /// whole assignment history, which locks the writer row, to startup and to every writer.
    pub async fn observe_runtime_scope_assignment(
        &self,
        scope: RuntimeScopeRefV1,
    ) -> Result<Option<RuntimeScopeAssignment>, AssignmentError> {
        let key = assignment_scope_key(scope);
        Ok(self
            .run_pooled_read(&mut (), move |connection, deadline, ()| {
                Box::pin(async move {
                    let mut tx = begin_observation_transaction(connection, deadline).await?;
                    let high_water = writer_high_water(&mut tx, false).await?;
                    let current = load_assignment(&mut tx, &key, false).await?;
                    if current
                        .as_ref()
                        .is_some_and(|current| current.source_revision > high_water)
                    {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    commit_semantic_read(tx, deadline).await?;
                    Ok(current)
                })
            })
            .await?)
    }
}
