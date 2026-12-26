//! One read of every stored value a swing is decided from.
//!
//! The worn equipment, the quiver, the Bounty talisman and the weapon proficiency are read under
//! one current fence, which the same transaction resolves. The values only shape the swing:
//! each write it leads to keeps its own fence and reads its own rows again.
use super::super::character_proficiency::read::read_tracks_in_transaction;
use super::super::character_proficiency::{ProficiencyDefinitions, StoredProficiencyTrack};
use super::super::fresh_admission::FreshAdmissionStore;
use super::super::owner_watch::read_talisman_stamp;
use super::super::task_board::{BountyTalismanSnapshot, read_talisman_in_item_transaction};
use super::*;
use crate::foundation::{
    GameSessionId, GameSessionState, RuntimeScopeRefV1, ScopeOwnershipGeneration,
};
use std::sync::Arc;

pub struct SwingInputsRead {
    pub worn: MovementEquipmentSnapshot,
    pub quiver: QuiverEntries,
    /// Absent when the stored board cannot be decoded.
    pub talisman: Option<TalismanRead>,
    /// Absent when no definitions were given or the stored history cannot be decoded.
    pub proficiency: Option<Vec<StoredProficiencyTrack>>,
}

pub struct TalismanRead {
    pub snapshot: BountyTalismanSnapshot,
    /// The watch statement's text of the same rows; absent without a board.
    pub stamp: Option<String>,
}

pub(super) fn stored(error: EquipmentError) -> DurabilityError {
    match error {
        EquipmentError::Durability(error) => error,
        EquipmentError::Database(error) => error.into(),
        EquipmentError::Rejected(_) => DurabilityError::Unavailable,
    }
}

/// An optional part that cannot be decoded is absent and leaves the rest of the read usable.
pub(super) fn optional<T>(
    read: std::result::Result<T, DurabilityError>,
) -> std::result::Result<Option<T>, DurabilityError> {
    match read {
        Ok(value) => Ok(Some(value)),
        Err(DurabilityError::InvalidStoredState) => Ok(None),
        Err(error) => Err(error),
    }
}

impl DurabilityRoot {
    /// Reads the swing inputs of an active session of a Channel. `definitions` asks for the
    /// weapon proficiency as well, whose history check is the costly part. `character` names the
    /// owner of the pass and has to be the one of the session.
    pub async fn read_swing_inputs<C: super::super::item_loop_move::ItemLoopContent>(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        (character, session): (CharacterId, GameSessionId),
        (scope, generation): (RuntimeScopeRefV1, ScopeOwnershipGeneration),
        content: &C,
        definitions: Option<Arc<dyn ProficiencyDefinitions>>,
    ) -> std::result::Result<SwingInputsRead, DurabilityError> {
        let RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } = scope
        else {
            return Err(DurabilityError::Unavailable);
        };
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let store = FreshAdmissionStore::from_root(self.clone());
        let node = node.clone();
        let mut context = content;
        let owner = PassKeys::new([PassKey::Character(*character.as_bytes())]);
        self.issue_owned_pass_in_turn(owner)
            .await?
            .run_with_context(&mut context, move |holder, deadline, content| {
                Box::pin(async move {
                    let content = *content;
                    let mut tx =
                        super::super::db::begin_semantic_transaction(holder, deadline).await?;
                    // The equipment owner's lock order, with the session row read inside it.
                    assert_recovery_fence(&mut tx, &record).await?;
                    super::super::db::lock_admission_relations(&mut tx).await?;
                    lock_equipment_content(&mut tx, world_id.as_bytes(), channel_id.as_bytes())
                        .await
                        .map_err(stored)?;
                    let current = store
                        .current_session_in_transaction(&mut tx, session)
                        .await?;
                    if current.session_state() != GameSessionState::Active
                        || current.commit().character_id().as_bytes() != character.as_bytes()
                        || current.current_runtime_scope() != scope
                        || current.current_scope_generation() != generation
                    {
                        return Err(DurabilityError::Unavailable);
                    }
                    let fence = CurrentCharacterItemFence {
                        character_id: character,
                        game_session_id: session,
                        connection_generation: current.current_connection_generation(),
                        character_lease_generation: current.current_character_lease().generation(),
                        runtime_scope: scope,
                        scope_ownership_generation: generation,
                    };
                    let equipment = read_current_equipment_snapshot_in_transaction(
                        &mut tx,
                        &record,
                        &node,
                        &fence,
                        content.loop_content_digest(),
                    )
                    .await
                    .map_err(stored)?;
                    let quiver = read_quiver_entries(
                        &mut tx,
                        world_id.as_bytes(),
                        &equipment,
                        content,
                        true,
                    )
                    .await?;
                    let worn = MovementEquipmentSnapshot::read(&mut tx, fence, equipment).await?;
                    // The Character root is locked: no board or proficiency writer runs now.
                    let stamp = read_talisman_stamp(&mut tx, fence.character_id).await?;
                    let talisman =
                        optional(read_talisman_in_item_transaction(&mut tx, fence).await)?
                            .map(|snapshot| TalismanRead { snapshot, stamp });
                    let proficiency = match definitions.as_deref() {
                        Some(definitions) => optional(
                            read_tracks_in_transaction(
                                &mut tx,
                                fence.character_id,
                                Some(definitions),
                            )
                            .await,
                        )?,
                        None => None,
                    };
                    super::super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(SwingInputsRead {
                        worn,
                        quiver,
                        talisman,
                        proficiency,
                    })
                })
            })
            .await
    }
}
