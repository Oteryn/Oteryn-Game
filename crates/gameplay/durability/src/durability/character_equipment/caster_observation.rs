//! One read of what a cast asks about its caster, ahead of the cast.
//!
//! The Channel keeps it in memory, so that a cast need not wait for its own read. It takes the
//! facts of a stored cast from one snapshot and locks nothing. No write is decided from it: a cast
//! that stores something reads its rows again under its own fence.
use super::super::character_authority::observe_recovery_fence;
use super::super::character_known_spells::read_known_spells_in_transaction;
use super::super::character_progression::observe_fenced_root;
use super::super::character_wheel::{CurrentWheelCastRead, WheelRuleset, allocation_beside};
use super::super::fresh_admission::FreshAdmissionStore;
use super::super::item_loop_move::ItemLoopContent;
use super::super::task_board::{BountyTalismanSnapshot, observe_board};
use super::swing_read::{optional, stored};
use super::*;
use crate::foundation::{CommandId, GameSessionId, GameSessionState, RuntimeScopeRefV1};

pub struct CasterObservation {
    /// No command has asked for these facts, so theirs only names the session.
    pub facts: RawCastDurableFacts,
    /// Empty unless the held weapon draws from the quiver.
    pub quiver: Vec<EquippedItem>,
    /// Absent without a ruleset, and when the stored Wheel cannot be decoded.
    pub wheel: Option<CurrentWheelCastRead>,
    pub promoted: bool,
    pub talisman: BountyTalismanSnapshot,
    pub black_skull: bool,
}

/// The content that the Channel last activated.
pub(super) async fn active_digest(
    tx: &mut Transaction<'_, Postgres>,
    world: &[u8; 16],
    channel: &[u8; 16],
) -> std::result::Result<Option<Vec<u8>>, sqlx::Error> {
    sqlx::query_scalar("SELECT server_artifact_digest FROM game_content_activations WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid ORDER BY activation_sequence DESC LIMIT 1")
        .bind(world.as_slice())
        .bind(channel.as_slice())
        .fetch_optional(&mut **tx)
        .await
}

async fn stored_account(
    tx: &mut Transaction<'_, Postgres>,
    character: CharacterId,
) -> std::result::Result<[u8; 16], DurabilityError> {
    let account: String = sqlx::query_scalar(
        "SELECT account_id::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_bytes().as_slice())
    .fetch_one(&mut **tx)
    .await?;
    uuid(account).map_err(stored)
}

impl DurabilityRoot {
    /// [`Self::read_lifecycle_durable_facts`] of a Channel from one snapshot on a read
    /// connection, so that a login need not queue behind the writers of the Channel. The write
    /// that follows proves its own fence and rows again.
    pub(super) async fn observe_lifecycle_durable_facts(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        gameplay: &super::super::character_progression::CurrentCharacterGameplayFence,
        content_digest: [u8; 32],
    ) -> std::result::Result<RawLifecycleDurableFacts, DurabilityError> {
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } = gameplay.runtime_scope
        else {
            return Err(DurabilityError::Unavailable);
        };
        let node = node.clone();
        let revision = gameplay.expected_character_revision.get();
        let fence = CurrentCharacterItemFence {
            character_id: gameplay.character_id,
            game_session_id: gameplay.game_session_id,
            connection_generation: gameplay.connection_generation,
            character_lease_generation: gameplay.character_lease_generation,
            runtime_scope: gameplay.runtime_scope,
            scope_ownership_generation: gameplay.scope_ownership_generation,
        };
        self.run_pooled_read(&mut (), move |connection, deadline, ()| {
            Box::pin(async move {
                let mut tx =
                    super::super::db::begin_observation_transaction(connection, deadline).await?;
                observe_recovery_fence(&mut tx, &record).await?;
                let Ok(root) = observe_fenced_root(&mut tx, &fence, Some(revision), &node).await?
                else {
                    return Err(DurabilityError::Unavailable);
                };
                if active_digest(&mut tx, world_id.as_bytes(), channel_id.as_bytes())
                    .await?
                    .as_deref()
                    != Some(content_digest.as_slice())
                {
                    return Err(DurabilityError::Unavailable);
                }
                let account = stored_account(&mut tx, fence.character_id).await?;
                let equipment =
                    equipment_snapshot(&mut tx, &fence, content_digest, root.revision, false)
                        .await
                        .map_err(stored)?;
                let facts = lifecycle_facts_beside(&mut tx, account, fence, equipment, false)
                    .await
                    .map_err(stored)?;
                super::super::db::commit_semantic_read(tx, deadline).await?;
                Ok(facts)
            })
        })
        .await
    }

    /// Reads the caster of an active session of a Channel on a read connection.
    /// `needs_ammunition` says whether the held weapon draws from the quiver.
    pub async fn observe_caster<C: ItemLoopContent>(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        session: GameSessionId,
        content: &C,
        needs_ammunition: impl Fn(&EquipmentSnapshot) -> bool + Send + Sync,
        ruleset: Option<&WheelRuleset>,
    ) -> std::result::Result<CasterObservation, DurabilityError> {
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let command = CommandId::new(1)
            .map(|id| CommandRef::new(session, id))
            .map_err(|_| DurabilityError::Unavailable)?;
        let store = FreshAdmissionStore::from_root(self.clone());
        let node = node.clone();
        let mut context = (content, needs_ammunition, ruleset);
        self.run_pooled_read(&mut context, move |connection, deadline, context| {
            Box::pin(async move {
                let (content, needs_ammunition, ruleset) = &*context;
                let mut tx =
                    super::super::db::begin_observation_transaction(connection, deadline).await?;
                observe_recovery_fence(&mut tx, &record).await?;
                let current = store
                    .current_session_in_transaction(&mut tx, session)
                    .await?;
                let scope = current.current_runtime_scope();
                let RuntimeScopeRefV1::Channel {
                    world_id,
                    channel_id,
                } = scope
                else {
                    return Err(DurabilityError::Unavailable);
                };
                if current.session_state() != GameSessionState::Active {
                    return Err(DurabilityError::Unavailable);
                }
                let character_id =
                    CharacterId::from_bytes(*current.commit().character_id().as_bytes())
                        .map_err(|_| DurabilityError::InvalidStoredState)?;
                let fence = CurrentCharacterItemFence {
                    character_id,
                    game_session_id: session,
                    connection_generation: current.current_connection_generation(),
                    character_lease_generation: current.current_character_lease().generation(),
                    runtime_scope: scope,
                    scope_ownership_generation: current.current_scope_generation(),
                };
                let Ok(root) = observe_fenced_root(&mut tx, &fence, None, &node).await? else {
                    return Err(DurabilityError::Unavailable);
                };
                let digest = content.loop_content_digest();
                if active_digest(&mut tx, world_id.as_bytes(), channel_id.as_bytes())
                    .await?
                    .as_deref()
                    != Some(digest.as_slice())
                {
                    return Err(DurabilityError::Unavailable);
                }
                let account = stored_account(&mut tx, character_id).await?;
                let equipment = equipment_snapshot(&mut tx, &fence, digest, root.revision, false)
                    .await
                    .map_err(stored)?;
                let facts = lifecycle_facts_beside(&mut tx, account, fence, equipment, false)
                    .await
                    .map_err(stored)?;
                let facts = RawCastDurableFacts {
                    learned: read_known_spells_in_transaction(&mut tx, character_id).await?,
                    account: facts.account,
                    loyalty_points: facts.loyalty_points,
                    equipment: facts.equipment,
                    build: facts.build,
                    level: facts.level,
                    command,
                    fence: facts.fence,
                };
                let quiver = if needs_ammunition(&facts.equipment) {
                    read_quiver_entries(
                        &mut tx,
                        world_id.as_bytes(),
                        &facts.equipment,
                        *content,
                        false,
                    )
                    .await?
                    .entries
                } else {
                    Vec::new()
                };
                let wheel = match ruleset {
                    Some(ruleset) => {
                        optional(allocation_beside(&mut tx, facts.clone(), ruleset).await)?
                    }
                    None => None,
                };
                let promoted = super::super::character_promotion::read_durable_promotion(
                    &mut tx,
                    character_id,
                )
                .await?;
                let (talisman, _) =
                    observe_board(&mut tx, character_id.as_bytes(), world_id.as_bytes()).await?;
                let black_skull =
                    super::super::pvp_live::observe_black_skull(&mut tx, character_id.as_bytes())
                        .await?;
                super::super::db::commit_semantic_read(tx, deadline).await?;
                Ok(CasterObservation {
                    facts,
                    quiver,
                    wheel,
                    promoted,
                    talisman,
                    black_skull,
                })
            })
        })
        .await
    }
}
