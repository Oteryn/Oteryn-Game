//! Current appearance state loaded under recovery, admission and Character fences.
use super::*;
use crate::durability::db::commit_semantic_read;
#[path = "current_appearance/house_fence.rs"]
mod house_fence;
use house_fence::observe_house_root;
use oteryn_protocol_oteryn::cyclopedia_character::gallery::owned::Source;

#[derive(Clone, Copy)]
enum ReadScope {
    Channel { gallery: bool },
    House { origin_channel: [u8; 16] },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrentCharacterAppearance {
    pub sex: Sex,
    pub selected: Option<DurableAppearanceSelection>,
    pub earned: Vec<(String, String)>,
    /// Same ordering as earned. Each source belongs to the matched grant.
    pub earned_sources: Vec<Source>,
    pub familiar_looks: Vec<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AppearancePredecessorState {
    Visible,
    RespawnPending,
    Unavailable,
}

pub struct AppearancePredecessor {
    pub session: crate::foundation::GameSessionId,
    pub reconnectable: bool,
    pub fence: Option<CurrentCharacterGameplayFence>,
    pub state: AppearancePredecessorState,
}

/// An Instance fence names an activity (a boss room) or a named House. The activity's own
/// assignment proves the first; only a House has the custody rows of the second.
async fn observe_instance_root(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: &CurrentCharacterGameplayFence,
    node: &NodeIncarnationProof,
    origin_channel: [u8; 16],
) -> Result<
    Result<super::super::character_progression::FencedCharacterRoot, AppearanceWriteError>,
    DurabilityError,
> {
    if let Ok(root) = super::super::character_progression::observe_fenced_root(
        tx,
        &fence.item_fence(),
        None,
        node,
    )
    .await?
    {
        return Ok(Ok(root));
    }
    observe_house_root(tx, fence, node, origin_channel).await
}

impl DurabilityRoot {
    /// Read stored selection DATA under the current native DB gameplay fence.
    /// This proves neither active content/sex compatibility nor current runtime actor/condition
    /// ownership. Callers must independently recheck those owners before publication; selection
    /// provenance may deliberately differ from the currently admitted content revision.
    pub async fn read_current_character_appearance(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<Option<DurableAppearanceSelection>, AppearanceWriteError> {
        self.read_current_character_appearance_state(authority, node, fence, Vec::new())
            .await
            .map(|state| state.selected)
    }

    pub async fn read_current_character_appearance_state(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        grant_keys: Vec<String>,
    ) -> Result<CurrentCharacterAppearance, AppearanceWriteError> {
        self.read_appearance_state_in_scope(
            authority,
            node,
            fence,
            grant_keys,
            ReadScope::Channel { gallery: false },
        )
        .await
    }

    /// Observe durable appearance grants and familiar looks under one current Character fence.
    pub async fn read_current_character_gallery(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        grant_keys: Vec<String>,
    ) -> Result<CurrentCharacterAppearance, AppearanceWriteError> {
        self.read_appearance_state_in_scope(
            authority,
            node,
            fence,
            grant_keys,
            ReadScope::Channel { gallery: true },
        )
        .await
    }

    /// Read-only Instance projection. The activity or the native named-House proof replaces
    /// only the Channel admission check; root revision, interpretation, selected appearance and earned grants
    /// are still read by the same existing owner in this transaction.
    pub async fn read_current_house_character_appearance_state(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        origin_channel: [u8; 16],
        grant_keys: Vec<String>,
    ) -> Result<CurrentCharacterAppearance, AppearanceWriteError> {
        self.read_appearance_state_in_scope(
            authority,
            node,
            fence,
            grant_keys,
            ReadScope::House { origin_channel },
        )
        .await
    }

    /// Validate every detached player input in one snapshot. Scope ACLs
    /// and pending-respawn state are included for published bindings.
    pub async fn validate_appearance_projection(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        house_origin: Option<[u8; 16]>,
        inputs: Vec<AppearancePredecessor>,
    ) -> Result<(), AppearanceWriteError> {
        use super::super::character_authority::{self, CharacterAuthorityError};
        use super::super::fresh_admission::FreshAdmissionStore;
        let recovery = authority.record_for(self).map_err(|_| {
            AppearanceWriteError::Fence(CharacterProgressionError::AuthorityRejected)
        })?;
        let root = self.clone();
        let node = node.clone();
        self.run_read(house_origin.is_none(), &mut (), move |holder, deadline, ()| Box::pin(async move {
            let mut tx = if house_origin.is_some() {
                super::super::db::begin_locking_observation_transaction(holder, deadline).await?
            } else {
                super::super::db::begin_observation_transaction(holder, deadline).await?
            };
            character_authority::observe_recovery_fence(&mut tx, &recovery).await?;
            let store = FreshAdmissionStore::from_root(root);
            for input in inputs {
                let current = match character_authority::current_gameplay_fence_in_transaction(
                    &store, &mut tx, input.session, input.reconnectable,
                ).await {
                    Ok(current) => current,
                    Err(CharacterAuthorityError::Unavailable(error)) => return Err(error),
                    Err(_) => None,
                };
                if current != input.fence {
                    return Ok(Err(AppearanceWriteError::ProjectionChanged {
                        current_revision: current.map(|fence| fence.expected_character_revision.get()),
                    }));
                }
                let Some(fence) = current else { continue };
                if input.state == AppearancePredecessorState::Unavailable {
                    continue;
                }
                if let Some(origin) = house_origin
                    && let Err(error) = observe_instance_root(&mut tx, &fence, &node, origin).await?
                {
                    return Ok(Err(match error {
                        AppearanceWriteError::HouseAccessChanged => error,
                        _ => AppearanceWriteError::ProjectionChanged {
                            current_revision: Some(fence.expected_character_revision.get()),
                        },
                    }));
                }
                let pending: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_pending_respawns WHERE character_id=encode($1,'hex')::uuid)")
                    .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut *tx).await?;
                if pending != (input.state == AppearancePredecessorState::RespawnPending) {
                    return Ok(Err(AppearanceWriteError::ProjectionChanged {
                        current_revision: Some(fence.expected_character_revision.get()),
                    }));
                }
            }
            commit_semantic_read(tx, deadline).await?;
            Ok(Ok(()))
        })).await?
    }

    async fn read_appearance_state_in_scope(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        grant_keys: Vec<String>,
        scope: ReadScope,
    ) -> Result<CurrentCharacterAppearance, AppearanceWriteError> {
        if fence.character_lease_generation == 0
            || matches!(
                (scope, fence.runtime_scope),
                (ReadScope::House { .. }, RuntimeScopeRefV1::Channel { .. })
            )
        {
            return Err(AppearanceWriteError::InvalidInput);
        }
        let recovery = authority.record_for(self).map_err(|_| {
            AppearanceWriteError::Fence(CharacterProgressionError::AuthorityRejected)
        })?;
        let node = node.clone();
        // A House proves its access rows with locks, so it stays on the write holder.
        let pooled = matches!(scope, ReadScope::Channel { .. });
        self.run_read(pooled, &mut (), move |holder, deadline, ()| {
                Box::pin(async move {
                    let mut tx = match scope {
                        ReadScope::Channel { .. } => super::super::db::begin_observation_transaction(holder, deadline).await?,
                        ReadScope::House { .. } => super::super::db::begin_locking_observation_transaction(holder, deadline).await?,
                    };
                    super::super::character_authority::observe_recovery_fence(&mut tx, &recovery).await?;
                    let root = match scope {
                        ReadScope::Channel { .. } => super::super::character_progression::observe_fenced_root(
                            &mut tx, &fence.item_fence(), None, &node,
                        ).await?.map_err(AppearanceWriteError::from),
                        ReadScope::House { origin_channel } => {
                            observe_instance_root(&mut tx, &fence, &node, origin_channel).await?
                        }
                    };
                    let root = match root {
                        Ok(root) => root,
                        Err(error) => return Ok(Err(error)),
                    };
                    if root.revision != fence.expected_character_revision.get() {
                        return Ok(Err(AppearanceWriteError::ProjectionChanged {
                            current_revision: Some(root.revision),
                        }));
                    }
                    let state = sqlx::query("SELECT character_revision::text, profile_revision, ruleset_revision, content_revision FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
                        .bind(fence.character_id.as_bytes().as_slice())
                        .fetch_optional(&mut *tx).await?;
                    let Some(state) = state else {
                        return Ok(Err(CharacterProgressionError::MissingProgressionState.into()));
                    };
                    if numeric_u64(&state, "character_revision")? != root.revision {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    if !state_matches_root(&state, &root) {
                        return Ok(Err(CharacterProgressionError::ProgressionContextMismatch.into()));
                    }
                    let selected = read_selected_appearance(&mut tx, fence.character_id)
                        .await.map_err(read_storage_error)?;
                    if selected.as_ref().is_some_and(|selected| selected.committed_character_revision.get() > root.revision) {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    let pending: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_pending_respawns WHERE character_id=encode($1,'hex')::uuid)")
                        .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut *tx).await?;
                    if pending {
                        return Ok(Err(CharacterProgressionError::RespawnPending.into()));
                    }
                    let sex = match character_sex::read(&mut tx, fence.character_id).await {
                        Ok(sex) => sex,
                        Err(error) => return Ok(Err(error)),
                    };
                    let (earned, earned_sources) = earned_unlocks::read_with_sources(&mut tx, fence.character_id, &grant_keys)
                        .await.map_err(read_storage_error)?.into_iter().unzip();
                    let familiar_looks = if matches!(scope, ReadScope::Channel { gallery: true }) {
                        let familiar = super::super::character_familiar::read_familiar_projection(&mut tx, fence.character_id).await?;
                        if familiar.committed_character_revision().is_some_and(|revision| revision.get() > root.revision) {
                            return Err(DurabilityError::InvalidStoredState);
                        }
                        familiar.state().granted_looks.clone()
                    } else {
                        Vec::new()
                    };
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(CurrentCharacterAppearance { sex, selected, earned, earned_sources, familiar_looks }))
                })
            })
            .await?
    }
}
