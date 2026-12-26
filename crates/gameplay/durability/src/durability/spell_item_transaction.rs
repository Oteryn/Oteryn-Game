//! Candidate SPELL-ITEM-1 writer on the existing durable ItemInstance owner.
//! Every helper runs inside the compositor's existing PostgreSQL transaction.
//! No helper commits, spawns a creature, or manufactures a creature-death cause.
#![allow(
    dead_code,
    reason = "spell import candidate; awaits its production owner caller"
)]

mod movement_read;
pub use movement_read::PlayerStepRead;

use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::item_transfer::CurrentCharacterItemFence;
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::spell_items_abi::*;
use super::spell_owner_commit::{DetachedSpellReceipt, SpellLanePermit, SpellLaneReadFence};
use super::{DurabilityError, DurabilityRoot};
use crate::durability::item_mint::{GroundPlacement, TypedDefinitionRef};
use crate::foundation::CommandRef;
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Row, Transaction};

mod corpse_projection;
pub mod corpse_target;

#[derive(Debug)]
pub enum SpellItemError {
    Rejected(&'static str),
    FieldCapabilityRefused,
    Durability(DurabilityError),
    Database(sqlx::Error),
    Training(super::character_progression::CharacterProgressionError),
}
impl From<DurabilityError> for SpellItemError {
    fn from(value: DurabilityError) -> Self {
        Self::Durability(value)
    }
}
impl From<sqlx::Error> for SpellItemError {
    fn from(value: sqlx::Error) -> Self {
        Self::Database(value)
    }
}
type Result<T> = std::result::Result<T, SpellItemError>;

mod direct_companion;
mod kept_reads;
mod memory_authority;
mod operator_spawn;
mod queued;
mod soul_war_caster;
pub use direct_companion::{
    CommittedDirectCompanionAcquisition, DirectCompanionAcquisitionSource, DirectCompanionSource,
    PendingDirectCompanionAcquisition, PreparedDirectCompanionAcquisition,
    direct_companion_source_seal, reconcile_committed_direct_companion_acquisition_in_transaction,
    record_prepared_direct_companion_acquisition_in_transaction,
};
use kept_reads::KeptReads;
pub use kept_reads::{
    MissingReads, keep_soul_war_caster_taints_in_transaction, keep_world_party_in_transaction,
};
pub use operator_spawn::empty_operator_spawn_tiles;
pub use queued::{CarriedGrant, QueuedShot};
pub use soul_war_caster::read_current_soul_war_caster_taints_in_transaction;

/// Read immutable source attribution only for an exact current live Ground item.
/// The property never authorizes an Item mutation or substitutes for custody.
pub async fn read_source_item_description_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    item: [u8; 16],
    state_revision: u64,
) -> Result<Option<String>> {
    check_transaction(tx, authority).await?;
    let row = sqlx::query("SELECT d.description FROM game_item_instances i JOIN game_item_ground_locations g USING(item_instance_id,world_id) LEFT JOIN game_spell_item_source_descriptions d USING(item_instance_id) WHERE i.item_instance_id=encode($1,'hex')::uuid AND i.world_id=encode($2,'hex')::uuid AND i.state_revision=$3::text::numeric(20,0) AND i.lifecycle=1 AND i.quantity>0 AND g.channel_id=encode($4,'hex')::uuid AND g.runtime_scope_ownership_generation=$5::text::numeric(20,0) FOR SHARE OF i")
        .bind(item.as_slice()).bind(authority.world.as_slice())
        .bind(state_revision.to_string()).bind(authority.channel_bytes()?.as_slice())
        .bind(authority.ownership_generation.to_string())
        .fetch_optional(&mut **tx).await?
        .ok_or(SpellItemError::Rejected("source description requires current exact Item custody"))?;
    Ok(row.try_get("description")?)
}

pub async fn begin_spell_owner_transaction<'a>(
    holder: &'a mut sqlx::pool::PoolConnection<Postgres>,
    deadline: tokio::time::Instant,
) -> std::result::Result<Transaction<'a, Postgres>, DurabilityError> {
    super::db::begin_semantic_transaction(holder, deadline).await
}

/// Waits for the session's writers before a receipt is read as absent.
pub async fn lock_session_writers(
    tx: &mut Transaction<'_, Postgres>,
    session: crate::foundation::GameSessionId,
) -> std::result::Result<(), DurabilityError> {
    super::db::lock_session_writers(tx, session).await
}

/// Field harm may expire a protective Item. Take the canonical type-2 fence
/// before recovery, session, scope or Item locks, just as the timed Item owner.
pub async fn begin_field_owner_transaction<'a>(
    holder: &'a mut sqlx::pool::PoolConnection<Postgres>,
    deadline: tokio::time::Instant,
) -> std::result::Result<super::item_mint_audit::Type2Transaction<'a>, DurabilityError> {
    super::db::begin_type2_transaction(holder, deadline).await
}

pub struct WorldItemSpellCommit {
    pub committed: super::spell_owner_commit::CommittedSpellOwnerTransaction,
    pub training: Option<super::character_build::BuildCommitOutcome>,
    pub replayed: bool,
}

/// An exact optional D151 successor from the existing Character build owner.
/// The formula is Content-qualified before construction and revalidated by
/// that writer; there is no special spell-only training table.
pub struct WorldItemTraining {
    pub fence: super::character_progression::CurrentCharacterGameplayFence,
    pub request: super::character_build::BuildChangeRequest,
    pub formula: Box<dyn super::character_build::BuildFormula + Send + Sync>,
}

/// What one pass over the due Item deadlines of a scope did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemDeadlinePass {
    pub changed: usize,
    /// Whether it may have changed an item that a Character carries.
    pub carried: bool,
    /// An item with an unsaved action was due. The items of players keep their deadlines until
    /// that action is saved.
    pub put_off: bool,
    /// How soon the next deadline is due, within a second.
    pub next_ms: Option<u64>,
}

impl DurabilityRoot {
    /// One source-owned due pass; no caller event, caster cost or synthetic command.
    /// The live runtime scope owner must remain held around this await. Field
    /// progress can commit before the ordinary Item timers run. An error can
    /// therefore leave committed field progress, which the immutable receipts
    /// reconcile on the next pass.
    pub async fn drain_spell_item_deadlines(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        scope: crate::foundation::RuntimeScopeRefV1,
        generation: u64,
    ) -> Result<usize> {
        self.drain_spell_item_deadlines_inner(permit, recovery, node, scope, generation, None)
            .await
            .map(|pass| pass.changed)
    }

    /// The same pass, and when the next one is due. `unsaved` are the items of actions that players
    /// were shown and that are not saved yet: no such item ends before its action.
    pub async fn drain_spell_item_deadlines_with_next(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        scope: crate::foundation::RuntimeScopeRefV1,
        generation: u64,
        unsaved: &[[u8; 16]],
    ) -> Result<ItemDeadlinePass> {
        self.drain_spell_item_deadlines_inner(
            permit,
            recovery,
            node,
            scope,
            generation,
            Some(unsaved),
        )
        .await
    }

    async fn drain_spell_item_deadlines_inner(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        scope: crate::foundation::RuntimeScopeRefV1,
        generation: u64,
        unsaved: Option<&[[u8; 16]]>,
    ) -> Result<ItemDeadlinePass> {
        let lookahead_ms = if unsaved.is_some() { 1_000 } else { 0 };
        let unsaved = unsaved.unwrap_or_default().to_vec();
        let record = recovery
            .record_for(self)
            .map_err(|_| SpellItemError::Rejected("due pass recovery authority"))?;
        let root = self.clone();
        let node = node.clone();
        let mut context = permit;
        root.issue_semantic_pass_in_turn()
            .await?
            .run_with_context(&mut context, move |holder, deadline, permit| {
                Box::pin(async move {
                    let permit: &SpellLanePermit = permit;
                    const LIMIT: usize = 500;
                    let mut tx = begin_spell_owner_transaction(holder, deadline).await?;
                    let field_outcome: Result<_> = async {
                        let authority = assert_spell_item_scope_with_recovery(
                            &mut tx, permit, &record, &node, scope, generation,
                        )
                        .await?;
                        let mut field_changes = 0;
                        if authority.channel_bytes().is_some() {
                            field_changes =
                                super::field_removal::retire_restarted_fields(&mut tx, &authority, LIMIT)
                                    .await?;
                            field_changes += expire_due_spell_items_bounded(
                                &mut tx, &authority, LIMIT - field_changes,
                            ).await?.len();
                        }
                        // Crystal 201189f data/items/items.xml:73328-73347:
                        // the Primal corpse uses the same absolute chain inside
                        // its exact Instance.
                        let (chained, next_ms) =
                            super::spell_item_temporal::drain_field_chains_in_transaction(
                                &mut tx,
                                &authority,
                                LIMIT - field_changes,
                                lookahead_ms,
                            )
                            .await?;
                        Ok((authority, field_changes + chained, next_ms))
                    }
                    .await;
                    let (mut authority, mut changed, mut next_ms) = match field_outcome {
                        Ok(outcome) => outcome,
                        Err(error) => return Ok(Err(error)),
                    };
                    let mut carried = false;
                    let put_off = super::spell_item_temporal::is_one_due(&mut tx, &unsaved).await?;
                    if authority.channel_bytes().is_some() && changed < LIMIT && !put_off {
                        if changed > 0 {
                            // A refused or slow ordinary timer cannot roll back
                            // field receipts. The same holder budget still applies.
                            super::db::commit_semantic_transaction(tx, deadline).await?;
                            tx = begin_spell_owner_transaction(holder, deadline).await?;
                            authority = match assert_spell_item_scope_with_recovery(
                                &mut tx, permit, &record, &node, scope, generation,
                            ).await {
                                Ok(authority) => authority,
                                Err(error) => return Ok(Err(error)),
                            };
                        }
                        let items = match super::spell_item_temporal::drain_due_items_in_transaction(
                            &mut tx, &authority, LIMIT - changed,
                        ).await {
                            Ok(items) => items,
                            Err(error) => return Ok(Err(error)),
                        };
                        changed += items.changed;
                        carried = items.carried > 0;
                        if items.rest {
                            next_ms = Some(0);
                        }
                    }
                    super::db::commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(ItemDeadlinePass {
                        changed,
                        carried,
                        put_off,
                        next_ms,
                    }))
                })
            })
            .await?
    }
    pub async fn read_standing_player_tile(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        content_digest: [u8; 32],
        target: SpellGroundTarget,
    ) -> Result<StandingTileRead> {
        permit.check_scope(fence.runtime_scope)?;
        let record = recovery
            .record_for(self)
            .map_err(|_| SpellItemError::Rejected("standing read recovery authority"))?;
        let root = self.clone();
        let node = node.clone();
        let mut context = permit;
        self.try_issue_semantic_pass()?
            .run_with_context(&mut context, move |holder, deadline, permit| {
                Box::pin(async move {
                    let mut tx = begin_spell_owner_transaction(holder, deadline).await?;
                    let result = match read_standing_player_tile_with_recovery(
                        &mut tx,
                        permit,
                        &root,
                        &record,
                        &node,
                        &fence,
                        content_digest,
                        &target,
                        false,
                    )
                    .await
                    {
                        Ok(value) => value,
                        Err(error) => return Ok(Err(error)),
                    };
                    super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(result))
                })
            })
            .await?
    }

    /// One bounded physical SQL transaction contains the actual Item source,
    /// caster-cost receipt and optional Character training/companion source.
    /// The outer Channel compositor must retain its physical preflight/owner
    /// lock and install only after this returns a genuine COMMIT capability.
    #[allow(
        clippy::too_many_arguments,
        reason = "explicit provenance accompanies the existing authority and commit window"
    )]
    pub async fn commit_world_item_spell<T: Send + 'static>(
        &self,
        window: &mut super::spell_owner_commit::SpellCommitWindow<'_, T>,
        recovery_authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: SpellItemTransactionRequest,
        training: Option<WorldItemTraining>,
        origin: SpellFieldOrigin,
    ) -> Result<WorldItemSpellCommit> {
        let recovery = recovery_authority
            .record_for(self)
            .map_err(|_| SpellItemError::Rejected("unbound Character recovery authority"))?;
        let root = self.clone();
        let node = node.clone();
        let mut context = window;
        self.issue_semantic_pass_in_turn()
            .await?
            .run_with_context(&mut context, move |holder, deadline, window| {
                Box::pin(async move {
                    let mut tx = super::db::begin_semantic_transaction(holder, deadline).await?;
                    let authority = match assert_spell_item_authority_with_recovery(
                        &mut tx,
                        window.permit(),
                        &root,
                        &recovery,
                        &node,
                        &fence,
                        request.command,
                        request.catalog_digest,
                    )
                    .await
                    {
                        Ok(value) => value,
                        Err(error) => return Ok(Err(error)),
                    };
                    let items =
                        match apply_spell_items_in_transaction(&mut tx, &authority, &request, &origin).await
                        {
                            Ok(value) => value,
                            Err(error) => return Ok(Err(error)),
                        };
                    if let SpellItemTransactionOutcome::AlreadyCommitted(items) = items {
                        // Reconcile the original training source; never turn a
                        // missing historical receipt into a fresh build write.
                        let companion = if request.companion.is_some() {
                            match reconcile_committed_companion_acquisition_in_transaction(
                                &mut tx,
                                &authority,
                                request.transaction_id,
                            )
                            .await
                            {
                                Ok(Some(value)) => Some(value),
                                Ok(None) => {
                                    return Ok(Err(SpellItemError::Rejected(
                                        "missing committed acquisition source",
                                    )));
                                }
                                Err(error) => return Ok(Err(error)),
                            }
                        } else {
                            None
                        };
                        let direct = if request.direct_companion.is_some() {
                            match reconcile_committed_direct_companion_acquisition_in_transaction(&mut tx,&authority,&request).await {
                                Ok(Some(value)) => Some(value),
                                Ok(None) => return Ok(Err(SpellItemError::Rejected("missing committed direct acquisition source"))),
                                Err(error) => return Ok(Err(error)),
                            }
                        } else { None };
                        let committed = super::spell_owner_commit::reconcile_committed_spell_owner_transaction_with_direct(
                            &mut tx,items,companion,direct).await?;
                        let training = if let Some(training) = training {
                            let pending =
                                match super::character_build::prepare_character_build_with_recovery(
                                    &mut tx,
                                    &recovery,
                                    &node,
                                    training.fence,
                                    training.request,
                                    training.formula.as_ref(),
                                )
                                .await
                                {
                                    Ok(value) => value,
                                    Err(error) => return Ok(Err(SpellItemError::Training(error))),
                                };
                            if pending.historical_outcome().is_none() {
                                return Ok(Err(SpellItemError::Rejected(
                                    "missing original committed training source",
                                )));
                            }
                            match pending.after_commit(&committed) {
                                Ok(value) => Some(value),
                                Err(error) => return Ok(Err(SpellItemError::Training(error))),
                            }
                        } else {
                            None
                        };
                        super::db::commit_semantic_transaction(tx, deadline).await?;
                        return Ok(Ok(WorldItemSpellCommit {
                            committed,
                            training,
                            replayed: true,
                        }));
                    }
                    let SpellItemTransactionOutcome::Applied(items) = items else {
                        unreachable!()
                    };
                    let companion = if request.companion.is_some() {
                        match record_prepared_companion_acquisition_in_transaction(
                            &mut tx, &authority, &request,
                        )
                        .await
                        {
                            Ok(value) => Some(value),
                            Err(error) => return Ok(Err(error)),
                        }
                    } else {
                        None
                    };
                    let direct = if request.direct_companion.is_some() {
                        match record_prepared_direct_companion_acquisition_in_transaction(&mut tx,&authority,&request).await {
                            Ok(value) => Some(value), Err(error) => return Ok(Err(error)),
                        }
                    } else { None };
                    let training = if let Some(training) = training {
                        if training.fence.character_id != fence.character_id
                            || training.fence.game_session_id != fence.game_session_id
                            || training.fence.connection_generation != fence.connection_generation
                            || training.fence.character_lease_generation
                                != fence.character_lease_generation
                            || training.fence.runtime_scope != fence.runtime_scope
                            || training.fence.scope_ownership_generation
                                != fence.scope_ownership_generation
                        {
                            return Ok(Err(SpellItemError::Rejected(
                                "training current caster fence mismatch",
                            )));
                        }
                        match super::character_build::prepare_character_build_with_recovery(
                            &mut tx,
                            &recovery,
                            &node,
                            training.fence,
                            training.request,
                            training.formula.as_ref(),
                        )
                        .await
                        {
                            Ok(value) => Some(value),
                            Err(error) => return Ok(Err(SpellItemError::Training(error))),
                        }
                    } else {
                        None
                    };
                    let pending = match super::spell_owner_commit::prepare_pending_spell_owner_transaction_with_direct(
                        &mut tx, items, companion, direct, None, deadline,
                    )
                    .await
                    {
                        Ok(value) => value,
                        Err(error) => return Ok(Err(SpellItemError::Durability(error))),
                    };
                    let committed = super::spell_owner_commit::commit_spell_owner_transaction(
                        tx, pending, window,
                    )
                    .await?;
                    let training = match training
                        .map(|pending| pending.after_commit(&committed))
                        .transpose()
                    {
                        Ok(value) => value,
                        Err(error) => return Ok(Err(SpellItemError::Training(error))),
                    };
                    Ok(Ok(WorldItemSpellCommit {
                        committed,
                        training,
                        replayed: false,
                    }))
                })
            })
            .await?
    }
}

pub mod companion_source_seal {
    pub trait Sealed {}
}
pub trait CompanionAcquisitionSource: companion_source_seal::Sealed {
    fn actor(&self) -> crate::foundation::ExactActorRef;
    fn master_actor(&self) -> crate::foundation::ExactActorRef;
    fn character_id(&self) -> crate::domain::CharacterId;
    fn game_session_id(&self) -> crate::foundation::GameSessionId;
    fn corpse_item_instance_id(&self) -> &[u8; 16];
    fn corpse_state_revision(&self) -> u64;
    fn spawn_cell(&self) -> SpellItemCell;
    fn creature_definition_key(&self) -> &str;
    fn creature_definition_revision(&self) -> &str;
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CompanionBinding {
    transaction: [u8; 16],
    corpse: [u8; 16],
    corpse_revision: u64,
    world: [u8; 16],
    channel: [u8; 16],
    ownership_generation: u64,
    actor_id: u32,
    actor_generation: u64,
    master_id: u32,
    master_generation: u64,
    character: [u8; 16],
    session: [u8; 16],
    cell: SpellItemCell,
    creature_key: String,
    creature_revision: String,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedCompanionAcquisition {
    binding: CompanionBinding,
    master_scope_matches: bool,
}
impl PreparedCompanionAcquisition {
    pub fn from_spawn(
        transaction: [u8; 16],
        spawn: &impl CompanionAcquisitionSource,
    ) -> Result<Self> {
        Ok(Self {
            binding: companion_binding(transaction, spawn)?,
            master_scope_matches: spawn.actor().runtime_scope()
                == spawn.master_actor().runtime_scope()
                && spawn.actor().scope_generation() == spawn.master_actor().scope_generation(),
        })
    }
}
impl CompanionBinding {
    fn json(&self) -> serde_json::Value {
        serde_json::json!({"transaction":self.transaction,"corpse":self.corpse,"corpse_revision":self.corpse_revision,"world":self.world,"channel":self.channel,"ownership_generation":self.ownership_generation,"actor_id":self.actor_id,"actor_generation":self.actor_generation,"master_id":self.master_id,"master_generation":self.master_generation,"character":self.character,"session":self.session,"cell":[self.cell.x,self.cell.y,self.cell.z],"creature_key":self.creature_key,"creature_revision":self.creature_revision})
    }
}
pub struct PendingCompanionAcquisition {
    binding: CompanionBinding,
}
impl PendingCompanionAcquisition {
    pub(super) fn matches_transaction(&self, transaction: &[u8; 16]) -> bool {
        &self.binding.transaction == transaction
    }
    pub(super) async fn verify_staged_row(
        &self,
        tx: &mut Transaction<'_, Postgres>,
    ) -> std::result::Result<(), DurabilityError> {
        let b = &self.binding;
        let valid:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_spell_companion_acquisition_receipts c WHERE c.transaction_id=encode($1,'hex')::uuid AND c.corpse_item_instance_id=encode($2,'hex')::uuid AND c.corpse_state_revision=$3::text::numeric(20,0) AND c.actor_local_id=$4 AND c.actor_local_generation=$5::text::numeric(20,0) AND c.master_actor_local_id=$6 AND c.master_actor_local_generation=$7::text::numeric(20,0) AND c.creature_key=$8 AND c.creature_revision=$9 AND c.spawn_x=$10 AND c.spawn_y=$11 AND c.spawn_z=$12 AND c.created_xact_id=pg_current_xact_id())")
            .bind(b.transaction.as_slice()).bind(b.corpse.as_slice()).bind(b.corpse_revision.to_string()).bind(i64::from(b.actor_id)).bind(b.actor_generation.to_string()).bind(i64::from(b.master_id)).bind(b.master_generation.to_string()).bind(&b.creature_key).bind(&b.creature_revision).bind(b.cell.x).bind(b.cell.y).bind(b.cell.z).fetch_one(&mut **tx).await?;
        if !valid {
            return Err(DurabilityError::InvalidStoredState);
        }
        Ok(())
    }
}
/// Constructed only from an observed committed DB receipt. A staged row or a
/// caller-supplied receipt id cannot authorize installing a physical creature.
pub struct CommittedCompanionAcquisition {
    binding: CompanionBinding,
}
impl CommittedCompanionAcquisition {
    /// Called exclusively by the real commit owner after observed COMMIT.
    pub(super) fn after_successful_commit(pending: PendingCompanionAcquisition) -> Self {
        Self {
            binding: pending.binding,
        }
    }
    pub fn matches_spawn(&self, spawn: &impl CompanionAcquisitionSource) -> bool {
        let b = &self.binding;
        let actor = spawn.actor();
        let master = spawn.master_actor();
        b.corpse == *spawn.corpse_item_instance_id()
            && b.corpse_revision == spawn.corpse_state_revision()
            && b.world == *actor.world_id().as_bytes()
            && actor
                .channel_id()
                .is_some_and(|channel| b.channel == *channel.as_bytes())
            && b.ownership_generation == actor.scope_generation().get()
            && actor.runtime_scope() == master.runtime_scope()
            && actor.scope_generation() == master.scope_generation()
            && b.actor_id == actor.actor_local_id()
            && b.actor_generation == actor.actor_local_generation()
            && b.master_id == master.actor_local_id()
            && b.master_generation == master.actor_local_generation()
            && b.character == *spawn.character_id().as_bytes()
            && b.session == *spawn.game_session_id().as_bytes()
            && b.cell == spawn.spawn_cell()
            && b.creature_key == spawn.creature_definition_key()
            && b.creature_revision == spawn.creature_definition_revision()
    }
}

pub async fn stage_spell_owner_commit(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    items: CommittedSpellItems,
    companion: Option<PendingCompanionAcquisition>,
    familiar: Option<super::character_familiar::PendingCharacterFamiliar>,
    deadline: tokio::time::Instant,
) -> Result<super::spell_owner_commit::PendingSpellOwnerTransaction> {
    check_transaction(tx, authority).await?;
    if items.command != authority.command {
        return Err(SpellItemError::Rejected(
            "staged receipt command/current authority",
        ));
    }
    Ok(
        super::spell_owner_commit::prepare_pending_spell_owner_transaction(
            tx, items, companion, familiar, deadline,
        )
        .await?,
    )
}

pub async fn reconcile_spell_owner_commit_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    items: CommittedSpellItems,
    companion: Option<CommittedCompanionAcquisition>,
) -> Result<super::spell_owner_commit::CommittedSpellOwnerTransaction> {
    check_transaction(tx, authority).await?;
    if items.command != authority.command {
        return Err(SpellItemError::Rejected(
            "historical receipt/current read command mismatch",
        ));
    }
    Ok(
        super::spell_owner_commit::reconcile_committed_spell_owner_transaction(
            tx, items, companion,
        )
        .await?,
    )
}

pub async fn stage_spell_owner_commit_with_direct(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    items: CommittedSpellItems,
    direct: PendingDirectCompanionAcquisition,
    deadline: tokio::time::Instant,
) -> Result<super::spell_owner_commit::PendingSpellOwnerTransaction> {
    check_transaction(tx, authority).await?;
    if items.command != authority.command {
        return Err(SpellItemError::Rejected(
            "direct receipt/current authority command",
        ));
    }
    Ok(
        super::spell_owner_commit::prepare_pending_spell_owner_transaction_with_direct(
            tx,
            items,
            None,
            Some(direct),
            None,
            deadline,
        )
        .await?,
    )
}

pub async fn reconcile_spell_owner_commit_with_direct_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    items: CommittedSpellItems,
    direct: CommittedDirectCompanionAcquisition,
) -> Result<super::spell_owner_commit::CommittedSpellOwnerTransaction> {
    check_transaction(tx, authority).await?;
    if items.command != authority.command {
        return Err(SpellItemError::Rejected(
            "historical direct receipt/current authority command",
        ));
    }
    Ok(
        super::spell_owner_commit::reconcile_committed_spell_owner_transaction_with_direct(
            tx,
            items,
            None,
            Some(direct),
        )
        .await?,
    )
}
fn companion_binding(
    transaction: [u8; 16],
    spawn: &impl CompanionAcquisitionSource,
) -> Result<CompanionBinding> {
    let actor = spawn.actor();
    let master = spawn.master_actor();
    Ok(CompanionBinding {
        transaction,
        corpse: *spawn.corpse_item_instance_id(),
        corpse_revision: spawn.corpse_state_revision(),
        world: *actor.world_id().as_bytes(),
        channel: *actor
            .channel_id()
            .ok_or(SpellItemError::Rejected("Instance companion unsupported"))?
            .as_bytes(),
        ownership_generation: actor.scope_generation().get(),
        actor_id: actor.actor_local_id(),
        actor_generation: actor.actor_local_generation(),
        master_id: master.actor_local_id(),
        master_generation: master.actor_local_generation(),
        character: *spawn.character_id().as_bytes(),
        session: *spawn.game_session_id().as_bytes(),
        cell: spawn.spawn_cell(),
        creature_key: spawn.creature_definition_key().into(),
        creature_revision: spawn.creature_definition_revision().into(),
    })
}

pub async fn record_companion_acquisition_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    request: &SpellItemTransactionRequest,
    spawn: &impl CompanionAcquisitionSource,
) -> Result<PendingCompanionAcquisition> {
    let binding = companion_binding(request.transaction_id, spawn)?;
    if request.companion.as_ref().map(|p| &p.binding) != Some(&binding) {
        return Err(SpellItemError::Rejected(
            "companion absent from the exact compound cast intent",
        ));
    }
    record_prepared_companion_acquisition_in_transaction(tx, authority, request).await
}

pub(super) async fn record_prepared_companion_acquisition_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    request: &SpellItemTransactionRequest,
) -> Result<PendingCompanionAcquisition> {
    check_transaction(tx, authority).await?;
    let prepared = request
        .companion
        .as_ref()
        .ok_or(SpellItemError::Rejected("missing sealed companion intent"))?;
    let binding = prepared.binding.clone();
    if binding.world!=authority.world || Some(binding.channel)!=authority.channel || binding.ownership_generation!=authority.ownership_generation
        || binding.character!=authority.character || binding.session!=*authority.command.game_session_id().as_bytes()
        || !prepared.master_scope_matches
        || !request.operations.iter().any(|op|matches!(op,SpellItemOperation::ConsumeCorpse(c) if c.item_instance_id==binding.corpse && c.state_revision==binding.corpse_revision)) {return Err(SpellItemError::Rejected("companion source/current owner binding"));}
    sqlx::query("INSERT INTO game_spell_companion_acquisition_receipts(transaction_id,corpse_item_instance_id,corpse_state_revision,world_id,channel_id,ownership_generation,actor_local_id,actor_local_generation,master_character_id,master_game_session_id,master_actor_local_id,master_actor_local_generation,creature_key,creature_revision,spawn_x,spawn_y,spawn_z,binding_json) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric(20,0),encode($4,'hex')::uuid,encode($5,'hex')::uuid,$6::text::numeric(20,0),$7,$8::text::numeric(20,0),encode($9,'hex')::uuid,encode($10,'hex')::uuid,$11,$12::text::numeric(20,0),$13,$14,$15,$16,$17,$18::text::jsonb)")
        .bind(binding.transaction.as_slice()).bind(binding.corpse.as_slice()).bind(binding.corpse_revision.to_string()).bind(binding.world.as_slice()).bind(binding.channel.as_slice()).bind(binding.ownership_generation.to_string()).bind(i64::from(binding.actor_id)).bind(binding.actor_generation.to_string()).bind(binding.character.as_slice()).bind(binding.session.as_slice()).bind(i64::from(binding.master_id)).bind(binding.master_generation.to_string()).bind(&binding.creature_key).bind(&binding.creature_revision).bind(binding.cell.x).bind(binding.cell.y).bind(binding.cell.z).bind(binding.json().to_string()).execute(&mut **tx).await?;
    Ok(PendingCompanionAcquisition { binding })
}

pub async fn reconcile_committed_companion_acquisition_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    transaction: [u8; 16],
) -> Result<Option<CommittedCompanionAcquisition>> {
    check_transaction(tx, authority).await?;
    let row=sqlx::query("SELECT c.*,c.corpse_item_instance_id::text AS corpse_text,c.world_id::text AS world_text,c.channel_id::text AS channel_text,c.master_character_id::text AS character_text,c.master_game_session_id::text AS session_text,c.corpse_state_revision::text AS corpse_revision_text,c.ownership_generation::text AS ownership_text,c.actor_local_generation::text AS actor_generation_text,c.master_actor_local_generation::text AS master_generation_text FROM game_spell_companion_acquisition_receipts c JOIN game_spell_item_receipts r USING(transaction_id) WHERE c.transaction_id=encode($1,'hex')::uuid AND c.created_xact_id<>pg_current_xact_id() AND pg_xact_status(c.created_xact_id)='committed' AND r.created_xact_id=c.created_xact_id")
        .bind(transaction.as_slice()).fetch_optional(&mut **tx).await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let binding = CompanionBinding {
        transaction,
        corpse: uuid(&row.try_get::<String, _>("corpse_text")?)?,
        corpse_revision: integer(row.try_get("corpse_revision_text")?)?,
        world: uuid(&row.try_get::<String, _>("world_text")?)?,
        channel: uuid(&row.try_get::<String, _>("channel_text")?)?,
        ownership_generation: integer(row.try_get("ownership_text")?)?,
        actor_id: u32::try_from(row.try_get::<i64, _>("actor_local_id")?)
            .map_err(|_| SpellItemError::Rejected("actor id"))?,
        actor_generation: integer(row.try_get("actor_generation_text")?)?,
        master_id: u32::try_from(row.try_get::<i64, _>("master_actor_local_id")?)
            .map_err(|_| SpellItemError::Rejected("master id"))?,
        master_generation: integer(row.try_get("master_generation_text")?)?,
        character: uuid(&row.try_get::<String, _>("character_text")?)?,
        session: uuid(&row.try_get::<String, _>("session_text")?)?,
        cell: SpellItemCell {
            x: row.try_get("spawn_x")?,
            y: row.try_get("spawn_y")?,
            z: row.try_get("spawn_z")?,
        },
        creature_key: row.try_get("creature_key")?,
        creature_revision: row.try_get("creature_revision")?,
    };
    if binding.world != authority.world
        || Some(binding.channel) != authority.channel
        || binding.ownership_generation != authority.ownership_generation
        || binding.character != authority.character
        || binding.session != *authority.command.game_session_id().as_bytes()
    {
        return Err(SpellItemError::Rejected(
            "committed historical acquisition is not current install authority",
        ));
    }
    Ok(Some(CommittedCompanionAcquisition { binding }))
}

/// Current, sealed proof for one physical transaction. A previous receipt or
/// frozen reservation cannot construct this proof, and a different transaction
/// cannot reuse it. The root compositor owns the transaction's lifetime.
pub struct SpellItemAuthority {
    pub(super) root: DurabilityRoot,
    due_read_only: bool,
    pub(super) physical_transaction: String,
    /// See `SpellItemAuthority::serve_tiles`.
    pub(super) served_tiles: std::sync::Mutex<Option<super::native_world_read::CombatTilePrefetch>>,
    kept: std::sync::Mutex<KeptReads>,
    world: [u8; 16],
    channel: Option<[u8; 16]>,
    character: [u8; 16],
    ownership_generation: u64,
    command: CommandRef,
    compatible_content_digest: [u8; 32],
    runtime_scope: crate::foundation::RuntimeScopeRefV1,
    character_lease_generation: u64,
    connection_generation: crate::foundation::ConnectionGeneration,
}

pub mod due_read_seal {
    pub trait Sealed {}
}
/// Implemented only by the actual timer owner holding its committed payload
/// and retained original physical source batch. Stored payload data alone is
/// insufficient to produce this current-owner observation.
pub trait CommittedSpellDueEvidence: due_read_seal::Sealed {
    fn command(&self) -> CommandRef;
    fn caster_placement_identity(&self) -> [u8; 16];
    fn spell(&self) -> &TypedDefinitionRef;
    fn content_digest(&self) -> [u8; 32];
    fn verify_current_retained_source(&self) -> std::result::Result<(), &'static str>;
}
pub struct DueSpellItemReadAuthority {
    authority: SpellItemAuthority,
}
impl DueSpellItemReadAuthority {
    pub fn read_authority(&self) -> &SpellItemAuthority {
        &self.authority
    }
}

/// Read-only due callback authority. Reconnectable is admitted only after a
/// freshly observed complete canonical session and an originally committed
/// source cost are independently matched to the actual retained timer owner.
#[allow(clippy::too_many_arguments)]
pub async fn assert_due_spell_item_read_authority_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    permit: &SpellLanePermit,
    root: &DurabilityRoot,
    recovery: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
    compatible_content_digest: [u8; 32],
    evidence: &impl CommittedSpellDueEvidence,
) -> Result<DueSpellItemReadAuthority> {
    evidence
        .verify_current_retained_source()
        .map_err(SpellItemError::Rejected)?;
    if evidence.command() != command
        || evidence.content_digest() != compatible_content_digest
        || evidence.spell().family != "Spell"
        || evidence.caster_placement_identity() == [0; 16]
    {
        return Err(SpellItemError::Rejected("due callback source identity"));
    }
    let mut authority = assert_spell_item_authority_in_transaction(
        tx,
        permit,
        root,
        recovery,
        node,
        fence,
        command,
        compatible_content_digest,
    )
    .await?;
    let current = super::fresh_admission::FreshAdmissionStore::from_root(root.clone())
        .current_session_in_transaction(tx, fence.game_session_id)
        .await?;
    if !matches!(
        current.session_state(),
        crate::foundation::GameSessionState::Active
            | crate::foundation::GameSessionState::Reconnectable
    ) || current.commit().game_session_id() != fence.game_session_id
        || current.current_connection_generation() != fence.connection_generation
        || current.current_character_lease().generation() != fence.character_lease_generation
        || current.current_runtime_scope() != fence.runtime_scope
        || current.current_scope_generation() != fence.scope_ownership_generation
        || current.commit().character_id().as_bytes() != fence.character_id.as_bytes()
    {
        return Err(SpellItemError::Rejected(
            "due callback current canonical session",
        ));
    }
    verify_paid_due_source(tx, &authority, evidence).await?;
    evidence
        .verify_current_retained_source()
        .map_err(SpellItemError::Rejected)?;
    authority.due_read_only = true;
    Ok(DueSpellItemReadAuthority { authority })
}
async fn verify_paid_due_source(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    evidence: &impl CommittedSpellDueEvidence,
) -> Result<()> {
    check_transaction(tx, authority).await?;
    let paid:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_spell_item_receipts r WHERE r.game_session_id=encode($1,'hex')::uuid AND r.command_id=$2::text::numeric(20,0) AND r.character_id=encode($3,'hex')::uuid AND r.world_id=encode($4,'hex')::uuid AND r.channel_id IS NOT DISTINCT FROM encode($5,'hex')::uuid AND r.runtime_scope_kind=$12 AND r.instance_id IS NOT DISTINCT FROM encode($13,'hex')::uuid AND r.ownership_generation=$6::text::numeric(20,0) AND r.caster_lease_generation=$7::text::numeric(20,0) AND r.caster_placement_digest=$8 AND r.catalog_digest=$9 AND r.spell_family='Spell' AND r.spell_production_key=$10 AND r.spell_revision=$11 AND r.binding=sha256(r.intent) AND r.cost_binding=sha256(r.cost) AND game_spell_cost_binding_valid(r.cost) AND r.created_xact_id<>pg_current_xact_id() AND pg_xact_status(r.created_xact_id)='committed')")
        .bind(authority.command.game_session_id().as_bytes().as_slice()).bind(authority.command.command_id().get().to_string())
        .bind(authority.character.as_slice()).bind(authority.world.as_slice()).bind(authority.channel.as_ref().map(|value| value.as_slice()))
        .bind(authority.ownership_generation.to_string()).bind(authority.character_lease_generation.to_string())
        .bind(evidence.caster_placement_identity().as_slice()).bind(authority.compatible_content_digest.as_slice())
        .bind(&evidence.spell().production_key).bind(&evidence.spell().revision_ref).bind(authority.scope_kind()).bind(authority.instance_bytes().as_ref().map(|value| value.as_slice())).fetch_one(&mut **tx).await?;
    if !paid {
        return Err(SpellItemError::Rejected(
            "due callback original committed source absent",
        ));
    }
    Ok(())
}

pub struct SpellItemScopeAuthority {
    physical_transaction: String,
    runtime_scope: crate::foundation::RuntimeScopeRefV1,
    world: [u8; 16],
    channel: Option<[u8; 16]>,
    ownership_generation: u64,
}
impl SpellItemScopeAuthority {
    pub fn world_bytes(&self) -> [u8; 16] {
        self.world
    }
    pub fn channel_bytes(&self) -> Option<[u8; 16]> {
        self.channel
    }
    pub fn runtime_scope(&self) -> crate::foundation::RuntimeScopeRefV1 {
        self.runtime_scope
    }
    fn ground_channel(&self) -> Result<[u8; 16]> {
        self.channel.ok_or(SpellItemError::Rejected(
            "Instance Ground custody is unavailable",
        ))
    }
    pub fn generation(&self) -> u64 {
        self.ownership_generation
    }
    pub(super) fn source_read_scope(&self) -> SourceReadScope<'_> {
        SourceReadScope {
            physical_transaction: &self.physical_transaction,
            runtime_scope: self.runtime_scope,
            ownership_generation: self.ownership_generation,
        }
    }
}

/// A fenced transaction and runtime scope for reading source data.
pub(super) struct SourceReadScope<'a> {
    physical_transaction: &'a str,
    runtime_scope: crate::foundation::RuntimeScopeRefV1,
    ownership_generation: u64,
}

impl SourceReadScope<'_> {
    pub(super) fn matches_scope(
        &self,
        scope: crate::foundation::RuntimeScopeRefV1,
        generation: u64,
    ) -> bool {
        self.runtime_scope == scope && self.ownership_generation == generation
    }

    pub(super) async fn check_transaction(&self, tx: &mut Transaction<'_, Postgres>) -> Result<()> {
        check_scope_transaction_id(tx, self.physical_transaction).await
    }
}

pub async fn check_scope_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemScopeAuthority,
) -> Result<()> {
    check_scope_transaction_id(tx, &authority.physical_transaction).await
}

async fn check_scope_transaction_id(
    tx: &mut Transaction<'_, Postgres>,
    physical_transaction: &str,
) -> Result<()> {
    let current: String = sqlx::query_scalar("SELECT pg_current_xact_id()::text")
        .fetch_one(&mut **tx)
        .await?;
    if current != physical_transaction {
        return Err(SpellItemError::Rejected(
            "scope authority belongs to another transaction",
        ));
    }
    Ok(())
}

/// A current fenced read result, sealed by this reader. Its detached data is
/// not permission to advance a player; the actual periodic owner independently
/// compares all bindings and retains its owner borrow through consumption.
pub struct StandingTileRead {
    authority: SpellItemScopeAuthority,
    lane: SpellLaneReadFence,
    allow_forced_grace: bool,
    fence: CurrentCharacterItemFence,
    content_digest: [u8; 32],
    items: DurableTileItems,
    observed_at_unix_ms: i64,
}
impl StandingTileRead {
    /// A detached/historical read cannot be replayed as a new owner pass.
    pub async fn check_transaction(&self, tx: &mut Transaction<'_, Postgres>) -> Result<()> {
        check_scope_transaction(tx, &self.authority).await
    }
    /// Bind the read to the live lane and recheck the Character fence before
    /// handing the transaction's field writers a capability.
    pub async fn authorize_write<'a>(
        &'a self,
        tx: &mut Transaction<'_, Postgres>,
        permit: &'a SpellLanePermit,
        root: &DurabilityRoot,
    ) -> Result<StandingTileWrite<'a>> {
        permit.check_scope(self.fence.runtime_scope)?;
        if !permit.continues_read(&self.lane) {
            return Err(SpellItemError::Rejected("standing write lane changed"));
        }
        self.check_transaction(tx).await?;
        check_standing_player_fence(tx, root, &self.fence, self.allow_forced_grace).await?;
        Ok(StandingTileWrite { read: self, permit })
    }
    pub fn observed_at_unix_ms(&self) -> i64 {
        self.observed_at_unix_ms
    }
    pub fn fence(&self) -> &CurrentCharacterItemFence {
        &self.fence
    }
    pub fn content_digest(&self) -> [u8; 32] {
        self.content_digest
    }
    pub fn target(&self) -> &SpellGroundTarget {
        &self.items.target
    }
    pub fn items(&self) -> &[DurableTileItem] {
        &self.items.items
    }
}

/// A transaction-bound standing read with a borrow of its current lane permit.
pub struct StandingTileWrite<'a> {
    read: &'a StandingTileRead,
    permit: &'a SpellLanePermit,
}

impl StandingTileWrite<'_> {
    pub fn read(&self) -> &StandingTileRead {
        self.read
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn read_standing_player_tile_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    permit: &SpellLanePermit,
    root: &DurabilityRoot,
    recovery: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    content_digest: [u8; 32],
    target: &SpellGroundTarget,
) -> Result<StandingTileRead> {
    let record = recovery
        .record_for(root)
        .map_err(|_| SpellItemError::Rejected("standing read recovery authority"))?;
    read_standing_player_tile_with_recovery(
        tx,
        permit,
        root,
        &record,
        node,
        fence,
        content_digest,
        target,
        false,
    )
    .await
}

impl<T: Send + 'static> DetachedSpellReceipt<T> {
    /// Reconcile the standing tile under the exact lane marker that owns this
    /// attempt. The lane guard is released after the read.
    #[allow(clippy::too_many_arguments, reason = "the standing read keeps its full fence")]
    pub async fn read_standing_player_tile(
        &mut self,
        tx: &mut Transaction<'_, Postgres>,
        root: &DurabilityRoot,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &CurrentCharacterItemFence,
        content_digest: [u8; 32],
        target: &SpellGroundTarget,
    ) -> Result<StandingTileRead> {
        let permit = self.try_permit().ok_or(DurabilityError::Unavailable)?;
        read_standing_player_tile_in_transaction(
            tx, &permit, root, recovery, node, fence, content_digest, target,
        ).await
    }
}

#[allow(clippy::too_many_arguments)]
async fn read_standing_player_tile_with_recovery(
    tx: &mut Transaction<'_, Postgres>,
    permit: &SpellLanePermit,
    root: &DurabilityRoot,
    record: &crate::character_recovery_fence::CharacterRecoveryFenceV1,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    content_digest: [u8; 32],
    target: &SpellGroundTarget,
    allow_forced_grace: bool,
) -> Result<StandingTileRead> {
    if content_digest == [0; 32] {
        return Err(SpellItemError::Rejected(
            "standing read missing Content pin",
        ));
    }
    let authority = assert_spell_item_scope_with_recovery(
        tx,
        permit,
        record,
        node,
        fence.runtime_scope,
        fence.scope_ownership_generation.get(),
    )
    .await?;
    check_standing_player_fence(tx, root, fence, allow_forced_grace).await?;
    let rows = locked_tile_rows_for_scope(tx, &authority, target).await?;
    let items = decode_tile_rows(rows, authority.ownership_generation, target)?;
    let observed_at_unix_ms: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM statement_timestamp())*1000)::bigint")
            .fetch_one(&mut **tx)
            .await?;
    Ok(StandingTileRead {
        authority,
        lane: permit.read_fence(),
        allow_forced_grace,
        fence: *fence,
        content_digest,
        items,
        observed_at_unix_ms,
    })
}

async fn check_standing_player_fence(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    fence: &CurrentCharacterItemFence,
    allow_forced_grace: bool,
) -> Result<()> {
    let session = super::fresh_admission::FreshAdmissionStore::from_root(root.clone())
        .current_session_in_transaction(tx, fence.game_session_id)
        .await?;
    if (session.session_state() != crate::foundation::GameSessionState::Active
        && !(allow_forced_grace
            && session.session_state() == crate::foundation::GameSessionState::Reconnectable))
        || session.current_connection_generation() != fence.connection_generation
        || session.current_character_lease().generation() != fence.character_lease_generation
        || session.current_runtime_scope() != fence.runtime_scope
        || session.current_scope_generation() != fence.scope_ownership_generation
        || session.commit().character_id().as_bytes() != fence.character_id.as_bytes()
    {
        return Err(SpellItemError::Rejected(
            "standing read current player fence mismatch",
        ));
    }
    let live:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_roots r JOIN game_durability_admission_character_guards g USING(character_id) WHERE r.character_id=encode($1,'hex')::uuid AND r.lifecycle=1 AND g.eligible AND g.holder_game_session_id=encode($2,'hex')::uuid AND g.lease_generation=$3::text::numeric(20,0))")
        .bind(fence.character_id.as_bytes().as_slice()).bind(fence.game_session_id.as_bytes().as_slice()).bind(fence.character_lease_generation.to_string()).fetch_one(&mut **tx).await?;
    if !live {
        return Err(SpellItemError::Rejected(
            "standing player root/lease is not current",
        ));
    }
    Ok(())
}


pub async fn assert_spell_item_scope_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    permit: &SpellLanePermit,
    root: &DurabilityRoot,
    recovery: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    scope: crate::foundation::RuntimeScopeRefV1,
    generation: u64,
) -> Result<SpellItemScopeAuthority> {
    let record = recovery
        .record_for(root)
        .map_err(|_| SpellItemError::Rejected("recovery authority"))?;
    assert_spell_item_scope_with_recovery(tx, permit, &record, node, scope, generation).await
}

pub async fn assert_spell_item_scope_with_recovery(
    tx: &mut Transaction<'_, Postgres>,
    permit: &SpellLanePermit,
    record: &crate::character_recovery_fence::CharacterRecoveryFenceV1,
    node: &NodeIncarnationProof,
    scope: crate::foundation::RuntimeScopeRefV1,
    generation: u64,
) -> Result<SpellItemScopeAuthority> {
    permit.check_scope(scope)?;
    assert_recovery_fence(tx, record).await?;
    assert_creature_event_scope_in_transaction(tx, permit, node, scope, generation).await
}

/// Durability-private source owner entry. Its caller supplies a sealed actual
/// Creature event; no Character session or resource debit is manufactured.
pub(super) async fn assert_creature_event_scope_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    permit: &SpellLanePermit,
    node: &NodeIncarnationProof,
    scope: crate::foundation::RuntimeScopeRefV1,
    generation: u64,
) -> Result<SpellItemScopeAuthority> {
    permit.check_scope(scope)?;
    assert_creature_drop_scope_in_transaction(tx, node, scope, generation).await
}

/// The same scope, for an item that a creature leaves on the Ground outside its turn. It only
/// adds a new item: nothing that a holder of the spell lane read can be taken away or changed,
/// and the Ground scope is locked as for every other writer.
pub(super) async fn assert_creature_drop_scope_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    node: &NodeIncarnationProof,
    scope: crate::foundation::RuntimeScopeRefV1,
    generation: u64,
) -> Result<SpellItemScopeAuthority> {
    let physical_transaction = lock_scope_fence_in_transaction(tx, node, scope, generation).await?;
    Ok(SpellItemScopeAuthority {
        physical_transaction,
        runtime_scope: scope,
        world: *scope.world_id().as_bytes(),
        channel: scope.channel_id().map(|channel| *channel.as_bytes()),
        ownership_generation: generation,
    })
}

/// Lock admission and the current Channel's Ground scope under its node fence.
/// Returns the physical transaction id only: it mints no Item authority, so a
/// permit-less caller (the read-only operator census) gains no write power.
async fn lock_scope_fence_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    node: &NodeIncarnationProof,
    scope: crate::foundation::RuntimeScopeRefV1,
    generation: u64,
) -> Result<String> {
    assert_scope_node_fence(tx, node, scope, generation).await?;
    lock_ground_scope(tx, scope).await?;
    Ok(sqlx::query_scalar("SELECT pg_current_xact_id()::text")
        .fetch_one(&mut **tx)
        .await?)
}

async fn assert_scope_node_fence(
    tx: &mut Transaction<'_, Postgres>,
    node: &NodeIncarnationProof,
    scope: crate::foundation::RuntimeScopeRefV1,
    generation: u64,
) -> Result<()> {
    super::db::lock_admission_relations(tx).await?;
    let ownership = crate::foundation::ScopeOwnershipGeneration::new(generation)
        .map_err(|_| SpellItemError::Rejected("scope generation"))?;
    if !super::character_progression::assert_runtime_scope_fence(tx, scope, ownership, node).await?
    {
        return Err(SpellItemError::Rejected(
            "current timer scope/node authority",
        ));
    }
    Ok(())
}

/// The auto-attack taint lookup needs the current recovery, runtime scope and
/// session fences. It returns only DATA and takes neither the spell lane nor
/// the Ground/item lock, so it can run before the Channel runtime is locked.
pub async fn read_auto_attack_soul_war_taints(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    recovery: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    scope: crate::foundation::RuntimeScopeRefV1,
    generation: u64,
    observations: &[super::admission_journal::party_target_binding::CurrentVisibleActorObservation],
) -> std::result::Result<Vec<super::quest_state::soul_war::CurrentSoulWarTaintFacts>, DurabilityError>
{
    let record = recovery
        .record_for(root)
        .map_err(|_| DurabilityError::Unavailable)?;
    assert_recovery_fence(tx, &record).await?;
    assert_scope_node_fence(tx, node, scope, generation)
        .await
        .map_err(|_| DurabilityError::Unavailable)?;
    let physical_transaction: String = sqlx::query_scalar("SELECT pg_current_xact_id()::text")
        .fetch_one(&mut **tx)
        .await?;
    let read_scope = SourceReadScope {
        physical_transaction: &physical_transaction,
        runtime_scope: scope,
        ownership_generation: generation,
    };
    super::quest_state::soul_war::read_current_soul_war_taints_for_observations(
        tx,
        root,
        &read_scope,
        observations,
    )
    .await
}

/// Ground DATA from a scoped read. The transaction stays inside this
/// reader so the observation cannot be used as a physical Item authority.
pub struct SpellItemScopeObservation<'a, 'connection> {
    tx: &'a mut Transaction<'connection, Postgres>,
    scope: crate::foundation::RuntimeScopeRefV1,
    generation: u64,
}

/// Use the root's bounded secondary holder so STEP can keep using the ordinary
/// holder. The gameplay owner rechecks the exact live runtime and excludes
/// intervening spell-lane owners before publishing a detached observation.
pub async fn run_detached_spell_map_read<C, F>(
    root: &DurabilityRoot,
    recovery: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    scope: crate::foundation::RuntimeScopeRefV1,
    generation: u64,
    context: &mut C,
    read: F,
) -> std::result::Result<(), DurabilityError>
where
    C: Send,
    F: for<'a> FnOnce(
            &'a mut SpellItemScopeObservation<'_, '_>,
            &'a mut C,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<Output = std::result::Result<(), DurabilityError>>
                    + Send
                    + 'a,
            >,
        > + Send,
{
    use super::db::{DB_PASS_DEADLINE, begin_semantic_transaction};
    let record = recovery
        .record_for(root)
        .map_err(|_| DurabilityError::Unavailable)?;
    let deadline = tokio::time::Instant::now() + DB_PASS_DEADLINE;
    let pool = root.retained_receipt_publisher_pool()?;
    let mut holder = tokio::time::timeout_at(deadline, pool.acquire())
        .await
        .map_err(|_| DurabilityError::RootPassDeadlineExceeded)??;
    let result = tokio::time::timeout_at(deadline, async {
        let mut tx = begin_semantic_transaction(&mut holder, deadline).await?;
        assert_recovery_fence(&mut tx, &record).await?;
        let ownership = crate::foundation::ScopeOwnershipGeneration::new(generation)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        if !super::character_progression::assert_detached_runtime_scope_fence(
            &mut tx, scope, ownership, node,
        )
        .await?
        {
            return Err(DurabilityError::Unavailable);
        }
        let mut observation = SpellItemScopeObservation {
            tx: &mut tx,
            scope,
            generation,
        };
        read(&mut observation, context).await?;
        tx.rollback().await?;
        Ok(())
    })
    .await;
    match result {
        Ok(result) => result,
        Err(_) => {
            holder.close_on_drop();
            Err(DurabilityError::RootPassDeadlineExceeded)
        }
    }
}

impl SpellItemScopeObservation<'_, '_> {
    pub(super) fn matches(
        &self,
        scope: crate::foundation::RuntimeScopeRefV1,
        generation: u64,
    ) -> bool {
        self.scope == scope && self.generation == generation
    }

    /// Keep the scope's Ground custody stable until the caller's synchronous
    /// relocation. The caller resumes the lane only after this read returns.
    pub async fn read_locked_tile(&mut self, target: &SpellGroundTarget) -> Result<DurableTileItems> {
        lock_ground_scope(self.tx, self.scope).await?;
        decode_tile_rows(
            scoped_tile_rows(self.tx, self.scope, self.generation, target, true).await?,
            self.generation,
            target,
        )
    }

    pub(super) async fn read_tile(
        &mut self,
        target: &SpellGroundTarget,
    ) -> Result<DurableTileItems> {
        decode_tile_rows(
            scoped_tile_rows(self.tx, self.scope, self.generation, target, false).await?,
            self.generation,
            target,
        )
    }
}

/// Same physical-owner lock for all callers. Channel keys retain their original encoding;
/// activity keys include their separate assignment namespace and exact Instance identity.
/// Custody readers may synchronize with a writer using this same lock.
/// Callers that write Ground must independently hold their checked lane permit.
pub(super) async fn lock_ground_scope(
    tx: &mut Transaction<'_, Postgres>,
    scope: crate::foundation::RuntimeScopeRefV1,
) -> std::result::Result<(), sqlx::Error> {
    match scope {
        crate::foundation::RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } => {
            sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended(encode($1,'hex') || encode($2,'hex'), 33))")
                .bind(world_id.as_bytes().as_slice()).bind(channel_id.as_bytes().as_slice())
                .execute(&mut **tx).await?;
        }
        crate::foundation::RuntimeScopeRefV1::Instance { .. } => {
            sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended(encode($1,'hex'), 33))")
                .bind(super::runtime_scope_assignment::assignment_scope_key(scope).as_slice())
                .execute(&mut **tx)
                .await?;
        }
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
pub struct ExpiredSpellItem {
    pub item_instance_id: [u8; 16],
    pub state_revision_before: u64,
    pub transaction_id: [u8; 16],
    pub event_id: [u8; 16],
}

/// A bounded durable timer pass. Expiry uses the DB clock and a fresh scope
/// owner/node/recovery fence, including after handoff. No original caster
/// session, creature death, or fake Character cost is required.
pub async fn expire_due_spell_items_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemScopeAuthority,
) -> Result<Vec<ExpiredSpellItem>> {
    expire_due_spell_items_bounded(tx, authority, 500).await
}

async fn expire_due_spell_items_bounded(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemScopeAuthority,
    limit: usize,
) -> Result<Vec<ExpiredSpellItem>> {
    if limit > 500 {
        return Err(SpellItemError::Rejected("field expiry batch bound"));
    }
    if limit == 0 {
        return Ok(Vec::new());
    }
    let physical: String = sqlx::query_scalar("SELECT pg_current_xact_id()::text")
        .fetch_one(&mut **tx)
        .await?;
    if physical != authority.physical_transaction {
        return Err(SpellItemError::Rejected(
            "timer authority belongs to another transaction",
        ));
    }
    let rows=sqlx::query("SELECT i.item_instance_id::text,i.state_revision::text,g.stack_ordinal,l.transaction_id::text AS source_transaction_id,l.ordinal AS source_ordinal,l.expires_at_unix_ms,game_character_uuid_v7()::text AS transaction_id,game_character_uuid_v7()::text AS event_id FROM game_item_instances i JOIN game_item_ground_locations g USING(item_instance_id) JOIN game_spell_item_lines l USING(item_instance_id) WHERE i.lifecycle=1 AND l.operation_kind=1 AND l.expires_at_unix_ms<=floor(extract(epoch FROM statement_timestamp())*1000)::bigint AND g.world_id=encode($1,'hex')::uuid AND g.channel_id=encode($2,'hex')::uuid ORDER BY l.expires_at_unix_ms,i.item_instance_id LIMIT $3 FOR UPDATE OF i")
        .bind(authority.world.as_slice()).bind(authority.ground_channel()?.as_slice()).bind(i64::try_from(limit).map_err(|_|SpellItemError::Rejected("field expiry batch bound"))?).fetch_all(&mut **tx).await?;
    let mut output = Vec::new();
    for row in rows {
        let item = uuid(&row.try_get::<String, _>("item_instance_id")?)?;
        let transaction = uuid(&row.try_get::<String, _>("transaction_id")?)?;
        let event = uuid(&row.try_get::<String, _>("event_id")?)?;
        let source = uuid(&row.try_get::<String, _>("source_transaction_id")?)?;
        let revision = integer(row.try_get("state_revision")?)?;
        sqlx::query("INSERT INTO game_spell_item_expiry_receipts(item_instance_id,transaction_id,event_id,source_transaction_id,source_ordinal,state_revision_before,source_stack_ordinal,world_id,channel_id,ownership_generation,expires_at_unix_ms,occurred_at_unix_ms) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5,$6::text::numeric(20,0),$7,encode($8,'hex')::uuid,encode($9,'hex')::uuid,$10::text::numeric(20,0),$11,floor(extract(epoch FROM statement_timestamp())*1000)::bigint)")
            .bind(item.as_slice()).bind(transaction.as_slice()).bind(event.as_slice()).bind(source.as_slice()).bind(row.try_get::<i32,_>("source_ordinal")?).bind(revision.to_string()).bind(row.try_get::<i64,_>("stack_ordinal")?).bind(authority.world.as_slice()).bind(authority.ground_channel()?.as_slice()).bind(authority.ownership_generation.to_string()).bind(row.try_get::<i64,_>("expires_at_unix_ms")?).execute(&mut **tx).await?;
        let update=sqlx::query("UPDATE game_item_instances SET lifecycle=2,quantity=0,last_transaction_id=encode($1,'hex')::uuid WHERE item_instance_id=encode($2,'hex')::uuid AND lifecycle=1 AND state_revision=$3::text::numeric(20,0)").bind(transaction.as_slice()).bind(item.as_slice()).bind(revision.to_string()).execute(&mut **tx).await?;
        if update.rows_affected() != 1 {
            return Err(SpellItemError::Rejected("expiry item compare-and-retire"));
        }
        let removed=sqlx::query("DELETE FROM game_item_ground_locations WHERE item_instance_id=encode($1,'hex')::uuid AND stack_ordinal=$2").bind(item.as_slice()).bind(row.try_get::<i64,_>("stack_ordinal")?).execute(&mut **tx).await?;
        if removed.rows_affected() != 1 {
            return Err(SpellItemError::Rejected("expiry exact Ground remove"));
        }
        output.push(ExpiredSpellItem {
            item_instance_id: item,
            state_revision_before: revision,
            transaction_id: transaction,
            event_id: event,
        });
    }
    Ok(output)
}

impl SpellItemAuthority {
    fn channel_bytes(&self) -> Result<[u8; 16]> {
        self.channel.ok_or(SpellItemError::Rejected(
            "Instance ground custody is unavailable",
        ))
    }
    fn instance_bytes(&self) -> Option<[u8; 16]> {
        match self.runtime_scope {
            crate::foundation::RuntimeScopeRefV1::Channel { .. } => None,
            crate::foundation::RuntimeScopeRefV1::Instance { instance_id, .. } => Some(instance_id),
        }
    }
    fn scope_kind(&self) -> i16 {
        if self.instance_bytes().is_some() {
            2
        } else {
            1
        }
    }
    pub fn connection_generation(&self) -> crate::foundation::ConnectionGeneration {
        self.connection_generation
    }
    pub fn character_lease_generation(&self) -> u64 {
        self.character_lease_generation
    }
    pub fn character_id_bytes(&self) -> [u8; 16] {
        self.character
    }
    pub fn command(&self) -> CommandRef {
        self.command
    }
    pub fn game_session_id(&self) -> crate::foundation::GameSessionId {
        self.command.game_session_id()
    }
    pub fn runtime_scope(&self) -> crate::foundation::RuntimeScopeRefV1 {
        self.runtime_scope
    }
    pub fn scope_generation(&self) -> u64 {
        self.ownership_generation
    }
    pub fn compatible_content_digest(&self) -> [u8; 32] {
        self.compatible_content_digest
    }
}

/// Observe the current identity for a terminal command result, without producing
/// a capability that can be passed to a spell or item mutation.
pub async fn observe_spell_item_replay(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    recovery: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
) -> Result<()> {
    let record = recovery
        .record_for(root)
        .map_err(|_| SpellItemError::Rejected("recovery authority"))?;
    assert_recovery_fence(tx, &record).await?;
    super::db::lock_admission_relations(tx).await?;
    if command.game_session_id() != fence.game_session_id
        || super::character_progression::observe_item_only_fence(tx, fence, node)
            .await?
            .is_err()
    {
        return Err(SpellItemError::Rejected("current Character item fence"));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn assert_spell_item_authority_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    permit: &SpellLanePermit,
    root: &DurabilityRoot,
    recovery: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
    compatible_content_digest: [u8; 32],
) -> Result<SpellItemAuthority> {
    let record = recovery
        .record_for(root)
        .map_err(|_| SpellItemError::Rejected("recovery authority"))?;
    assert_spell_item_authority_with_recovery(
        tx,
        permit,
        root,
        &record,
        node,
        fence,
        command,
        compatible_content_digest,
    )
    .await
}

/// A field source may record harm in the transaction of a sealed standing
/// read. The read already owns Ground serialization; the source still has to
/// qualify independently against the canonical current Character and node.
#[allow(clippy::too_many_arguments, reason = "scope and Character authority are proved independently")]
pub async fn assert_standing_field_source(
    tx: &mut Transaction<'_, Postgres>,
    write: &StandingTileWrite<'_>,
    root: &DurabilityRoot,
    recovery: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
) -> Result<SpellItemAuthority> {
    let standing = write.read();
    if !standing.items().iter().any(|item| {
        item.field_origin.as_ref().is_some_and(|origin| {
            origin.character_id == *fence.character_id.as_bytes()
                && origin.game_session_id == *fence.game_session_id.as_bytes()
                && origin.character_lease_generation == fence.character_lease_generation
                && origin.creation_command_id == command.command_id().get()
        })
    }) {
        return Err(SpellItemError::Rejected("current standing field source"));
    }
    assert_delayed_condition_source(tx, write, root, recovery, node, fence, command).await
}

/// Delayed condition lineage already has a fenced victim standing read. The
/// source still needs its independent current SQL authority in that scope.
pub async fn assert_delayed_condition_source(
    tx: &mut Transaction<'_, Postgres>,
    write: &StandingTileWrite<'_>,
    root: &DurabilityRoot,
    recovery: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
) -> Result<SpellItemAuthority> {
    let standing = write.read();
    standing.check_transaction(tx).await?;
    if fence.runtime_scope != standing.fence.runtime_scope
        || fence.scope_ownership_generation != standing.fence.scope_ownership_generation
    {
        return Err(SpellItemError::Rejected("standing source scope mismatch"));
    }
    let record = recovery
        .record_for(root)
        .map_err(|_| SpellItemError::Rejected("recovery authority"))?;
    assert_spell_item_authority_with_recovery(
        tx,
        write.permit,
        root,
        &record,
        node,
        fence,
        command,
        standing.content_digest(),
    )
    .await
}

#[allow(
    clippy::too_many_arguments,
    reason = "the shared transaction ingress checks the complete item fence"
)]
pub(super) async fn assert_spell_item_authority_with_recovery(
    tx: &mut Transaction<'_, Postgres>,
    permit: &SpellLanePermit,
    root: &DurabilityRoot,
    record: &crate::character_recovery_fence::CharacterRecoveryFenceV1,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
    compatible_content_digest: [u8; 32],
) -> Result<SpellItemAuthority> {
    permit.check_scope(fence.runtime_scope)?;
    assert_current_spell_item_fence(tx, record, node, fence, command, compatible_content_digest)
        .await?;
    let physical_transaction: String = sqlx::query_scalar("SELECT pg_current_xact_id()::text")
        .fetch_one(&mut **tx)
        .await?;
    Ok(SpellItemAuthority::bound(
        root,
        fence,
        command,
        compatible_content_digest,
        physical_transaction,
    ))
}

pub(super) async fn assert_current_spell_item_fence(
    tx: &mut Transaction<'_, Postgres>,
    record: &crate::character_recovery_fence::CharacterRecoveryFenceV1,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
    compatible_content_digest: [u8; 32],
) -> Result<()> {
    if compatible_content_digest == [0; 32] {
        return Err(SpellItemError::Rejected(
            "missing compatible Content binding",
        ));
    }
    assert_recovery_fence(tx, record).await?;
    super::db::lock_admission_relations(tx).await?;
    if command.game_session_id() != fence.game_session_id
        || super::character_progression::assert_item_only_fence(tx, fence, node)
            .await?
            .is_err()
    {
        return Err(SpellItemError::Rejected("current Character item fence"));
    }
    // Channel ground triggers keep their original lock. Instance locks retain the tagged
    // assignment key and cannot collide with a Channel having the same UUID bytes.
    lock_ground_scope(tx, fence.runtime_scope).await?;
    Ok(())
}

impl SpellItemAuthority {
    /// Whether a read that kept its `pg_current_xact_id` ran in this authority's transaction.
    pub fn owns_transaction(&self, transaction: &str) -> bool {
        self.physical_transaction == transaction
    }
}

pub async fn check_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
) -> Result<()> {
    let current: String = sqlx::query_scalar("SELECT pg_current_xact_id()::text")
        .fetch_one(&mut **tx)
        .await?;
    if current != authority.physical_transaction {
        return Err(SpellItemError::Rejected(
            "authority belongs to another physical transaction",
        ));
    }
    Ok(())
}

pub fn uuid(value: &str) -> Result<[u8; 16]> {
    let compact: String = value.chars().filter(|c| *c != '-').collect();
    if compact.len() != 32 {
        return Err(SpellItemError::Rejected("stored UUID"));
    }
    let mut output = [0; 16];
    for (index, out) in output.iter_mut().enumerate() {
        *out = u8::from_str_radix(&compact[index * 2..index * 2 + 2], 16)
            .map_err(|_| SpellItemError::Rejected("stored UUID"))?;
    }
    Ok(output)
}
pub fn integer(value: String) -> Result<u64> {
    value
        .parse()
        .map_err(|_| SpellItemError::Rejected("stored unsigned value"))
}
pub fn decoded_definition(row: &sqlx::postgres::PgRow) -> Result<TypedDefinitionRef> {
    Ok(TypedDefinitionRef {
        family: row.try_get("definition_family")?,
        production_key: row.try_get("definition_production_key")?,
        revision_ref: row.try_get("definition_revision_ref")?,
    })
}
pub fn decoded_placement(row: &sqlx::postgres::PgRow) -> Result<GroundPlacement> {
    Ok(GroundPlacement {
        spatial_position: row.try_get("spatial_position")?,
        corpse_ref: row.try_get("corpse_ref")?,
        map_revision: row.try_get("map_revision")?,
        content_revision: row.try_get("content_revision")?,
        native_room_placement_context: row.try_get("native_room_placement_context")?,
    })
}

// The Channel owner lock serializes Ground custody; retain row locks on
// mutable ItemInstances without requiring UPDATE on immutable locations.
// WP3 permits at most 32 result columns, including for an empty tile.
// Pack the four current corpse scope values together; keep every proof below.
const TILE_ROWS: &str = r"
SELECT ARRAY[r.world_id::text,r.channel_id::text,r.creature_actor_generation::text,
             r.creature_definition_key,r.creature_definition_revision,r.spell_production_key,
             r.spell_revision,r.character_id::text,r.game_session_id::text,r.command_id::text,
             r.ownership_generation::text,r.caster_lease_generation::text] AS origin_text,
       i.item_instance_id::text,i.definition_family,i.definition_production_key,
       i.definition_revision_ref,i.quantity,i.state_revision::text,i.minted_transaction_id::text,
       g.stack_ordinal::text,
       ARRAY[octet_length(g.spatial_position)=10 AND axes.cell_matches
               AND (body.proven
                    OR ((g.native_room_placement_context=$6
                         OR (map.in_place_mint AND (g.map_revision=$4 OR map.native_map=$4)))
                        AND (g.content_revision=$5 OR retained.ordinary_drop))),
             g.runtime_scope_ownership_generation=$11::text::numeric
               OR CASE WHEN g.runtime_scope_ownership_generation<$11::text::numeric
                   THEN retained.ordinary_drop OR body.proven
                       OR COALESCE(game_dragged_rat_ground_current(i.item_instance_id,g.world_id,g.channel_id,$11::text::numeric,g.stack_ordinal),false)
                       OR ($9 IS NOT NULL AND game_ordinary_corpse_drag_source(g.item_instance_id))
                   ELSE false END] AS ground_admission,
       g.spatial_position,g.corpse_ref,g.map_revision,g.content_revision,g.native_room_placement_context,
       ARRAY[COALESCE(fc.blocks_movement,l.blocks_movement,nm.blocks_movement,mp.blocks_movement,CASE WHEN ef.transaction_id IS NOT NULL THEN false END),
             COALESCE(fc.blocks_projectile,l.blocks_projectile,nm.blocks_projectile,mp.blocks_projectile,CASE WHEN ef.transaction_id IS NOT NULL THEN false END),
             COALESCE(fc.immovable_block_solid,l.immovable_block_solid,nm.immovable_block_solid,mp.immovable_block_solid,CASE WHEN ef.transaction_id IS NOT NULL THEN false END),
             nm.transaction_id IS NOT NULL,(ef.transaction_id IS NOT NULL OR hf.proven IS TRUE),
             COALESCE(game_item_loop_drop_ref(g.corpse_ref),false),
             lm.transaction_id IS NOT NULL, map.in_place_mint] AS collision_flags,
       cm.envelope AS corpse_mint_envelope,
       ARRAY[g.world_id::text,g.channel_id::text,g.instance_id::text,g.scope_kind::text] AS corpse_current_scope,
       l.expires_at_unix_ms,l.definition_production_key AS origin_item_key,r.cause_kind AS origin_cause_kind,
       r.creature_placement AS creature_origin_placement,r.creature_occurrence AS creature_origin_occurrence,
       r.creature_map_digest AS creature_origin_map,r.creature_frame_digest AS creature_origin_frame,
       r.creature_source_body_digest AS creature_origin_body,r.creature_cast_digest AS creature_origin_cast,
       r.occurred_at_unix_ms AS origin_created_unix_ms,r.caster_placement_digest AS origin_placement,
       r.catalog_digest AS origin_catalog,l.content_generation_digest AS origin_content,
       m.item_instance_id IS NOT NULL AS corpse
FROM game_item_ground_locations g
JOIN game_item_instances i USING(item_instance_id,world_id)
LEFT JOIN game_item_mint_receipts m ON m.item_instance_id=i.item_instance_id
  AND m.loot_purpose_key='CORPSE_MATERIALIZATION'
-- The Ground row carries the exact placement receipt through later item-state changes.
LEFT JOIN LATERAL (
    SELECT lr.transaction_id
    FROM game_item_loop_move_receipts lr
    JOIN game_item_loop_move_lines ll USING(transaction_id)
    WHERE lr.transaction_id=CASE
        WHEN game_item_loop_drop_ref(g.corpse_ref)
         AND octet_length(g.corpse_ref)=octet_length('OTERYN_ITEM_LOOP_DROP/v1:')+16
        THEN right(encode(g.corpse_ref,'hex'),32)::uuid END
      AND ll.item_instance_id=i.item_instance_id AND ll.to_kind=3
      AND ((lr.operation=4 AND ll.from_kind IN(0,1,2)) OR (lr.operation=1 AND ll.from_kind=3))
      AND (lr.world_id,lr.scope_kind,lr.channel_id,lr.instance_id)
          IS NOT DISTINCT FROM (g.world_id,g.scope_kind,g.channel_id,g.instance_id)
      AND lr.scope_generation=g.runtime_scope_ownership_generation
      AND ll.to_spatial_position=g.spatial_position
      AND g.content_revision='sha256:'||encode(lr.content_digest,'hex')
      AND lr.created_xact_id=ll.created_xact_id AND lr.intent_sha256=sha256(lr.intent)
      AND (ll.from_kind<>0 OR i.minted_transaction_id=lr.transaction_id)
      AND (i.state_revision>COALESCE(ll.state_revision_before+1,1)
           OR (i.state_revision=COALESCE(ll.state_revision_before+1,1)
               AND i.last_transaction_id IS NOT DISTINCT FROM
                   CASE WHEN ll.from_kind<>0 THEN lr.transaction_id END
               AND i.quantity=ll.quantity_after
               AND (i.definition_family,i.definition_production_key,i.definition_revision_ref)
                   =(ll.definition_family,ll.definition_production_key,ll.definition_revision_ref)))
) lm ON true
CROSS JOIN LATERAL (
    SELECT 'sha256:'||encode(sha256(convert_to(g.map_revision,'UTF8')),'hex') AS native_map,
           g.map_revision='sha256:'||encode(g.native_room_placement_context,'hex')
             AND game_item_loop_map_mint_source(g.item_instance_id) AS in_place_mint
) map
CROSS JOIN LATERAL (
    -- A player's body keeps the placement of its death receipt: the native cell, the
    -- death's own 'map:' revision and Content, and the death occurrence as its context.
    -- Nothing moves it, so the receipt also proves it in a later generation of its scope.
    SELECT COALESCE(m.loot_table_family='PlayerDeath' AND m.draw_ordinal=0
        AND m.materialized_at IS NOT NULL AND m.transaction_id=i.minted_transaction_id
        AND m.death_world_id=g.world_id
        AND (m.death_scope_kind,m.death_channel_id,m.death_instance_id)
            IS NOT DISTINCT FROM (g.scope_kind,g.channel_id,g.instance_id)
        AND m.death_scope_ownership_generation<=g.runtime_scope_ownership_generation
        AND g.native_room_placement_context=g.corpse_ref
        AND m.loot_table_production_key='oteryn:death.'||encode(g.corpse_ref,'hex'),false) AS proven
) body
CROSS JOIN LATERAL (
    SELECT CASE WHEN body.proven
                  THEN g.spatial_position=$3 AND g.map_revision='map:'||substr($4::text,8)
                WHEN g.map_revision=$4 THEN g.spatial_position=$3
                WHEN $9 IS NOT NULL AND (g.map_revision=$10 OR $4=map.native_map)
                  THEN g.spatial_position=$9
                ELSE false END AS cell_matches
) axes
CROSS JOIN LATERAL (
    -- Current ownership is resolved by the transaction caller. This predicate
    -- admits only retained ordinary drops on the same physical map and frame.
    SELECT lm.transaction_id IS NOT NULL AND m.item_instance_id IS NULL
        AND axes.cell_matches AND (g.map_revision=$4 OR $4=map.native_map)
        AND g.native_room_placement_context=$6 AS ordinary_drop
) retained
LEFT JOIN LATERAL (
    SELECT v.envelope
    FROM game_item_mint_reservations v
    JOIN game_item_audit_outbox a ON a.transaction_id=v.transaction_id
      AND a.item_instance_id=v.item_instance_id AND a.event_id=v.event_id AND a.envelope=v.envelope
    WHERE m.transaction_id=i.minted_transaction_id AND m.draw_ordinal=0
      AND m.materialized_at IS NOT NULL AND (m.loot_table_family='Item' OR body.proven)
      AND i.quantity=1 AND m.death_world_id=g.world_id
      AND (((m.death_scope_kind,m.death_channel_id,m.death_instance_id)
             IS NOT DISTINCT FROM (g.scope_kind,g.channel_id,g.instance_id)
             AND m.death_scope_ownership_generation<=g.runtime_scope_ownership_generation)
           OR (lm.transaction_id IS NOT NULL AND game_ordinary_corpse_drag_source(i.item_instance_id)))
      AND v.transaction_id=m.transaction_id AND v.item_instance_id=m.item_instance_id
      AND v.event_id=m.event_id AND v.intent_binding=m.intent_binding
      AND sha256(v.envelope)=m.envelope_sha256
      AND a.envelope_sha256=m.envelope_sha256 AND a.occurred_at=m.occurred_at
) cm ON true
LEFT JOIN game_spell_item_lines l ON l.item_instance_id=i.item_instance_id
  AND l.operation_kind=1 AND l.transaction_id=i.minted_transaction_id
LEFT JOIN game_spell_item_receipts r ON r.transaction_id=l.transaction_id
LEFT JOIN game_spell_field_temporal_schedules fc ON fc.item_instance_id=i.item_instance_id
  AND fc.source_transaction_id=l.transaction_id AND fc.source_ordinal=l.ordinal
  AND (fc.definition_family,fc.definition_production_key,fc.definition_revision)
      =(i.definition_family,i.definition_production_key,i.definition_revision_ref)
  AND fc.content_digest=l.content_generation_digest
LEFT JOIN LATERAL (
 SELECT true AS proven
 WHERE r.cause_kind=3 AND g.scope_kind=2 AND i.world_id=g.world_id
   AND i.quantity=1 AND i.definition_family='Item' AND i.definition_revision_ref='definition-r1'
   AND game_herald_field_ground_source(i.item_instance_id,g.world_id,g.instance_id,g.runtime_scope_ownership_generation,g.stack_ordinal)
   AND ((i.definition_production_key='oteryn:item.tibia.i2118' AND i.state_revision=1 AND i.last_transaction_id IS NULL)
     OR (i.definition_production_key IN ('oteryn:item.tibia.i2119','oteryn:item.tibia.i2120')
         AND fc.source_stage=CASE i.definition_production_key WHEN 'oteryn:item.tibia.i2119' THEN 2 ELSE 3 END
         AND EXISTS (SELECT 1 FROM game_spell_field_temporal_receipts t
            JOIN game_spell_field_temporal_audit a ON a.transaction_id=t.transaction_id AND a.event_id=t.event_id
                  AND a.created_xact_id=t.created_xact_id
            WHERE t.transaction_id=i.last_transaction_id AND t.item_instance_id=i.item_instance_id
              AND t.source_stage=fc.source_stage-1 AND t.custody_kind=1 AND t.channel_id IS NULL
              AND (t.world_id,t.instance_id,t.ownership_generation,t.source_stack_ordinal,t.state_revision_before+1)=
                  (g.world_id,g.instance_id,g.runtime_scope_ownership_generation,g.stack_ordinal,i.state_revision))))
 ) hf ON true
LEFT JOIN game_elemental_energy_field_receipts ef ON ef.item_instance_id=i.item_instance_id
  AND game_elemental_energy_field_source(i.item_instance_id)
LEFT JOIN game_monster_item_push_receipts mp ON mp.transaction_id=i.last_transaction_id
    AND i.item_instance_id IN(mp.item_instance_id,mp.receiver_id)
    AND game_monster_item_push_ground_current(i.item_instance_id)
LEFT JOIN game_native_map_item_receipts nm ON nm.item_instance_id=i.item_instance_id
  AND nm.transaction_id=i.minted_transaction_id
  AND nm.reset_epoch=coalesce((SELECT reset_epoch FROM game_world_reset_active WHERE world_id=g.world_id),0)
  AND (nm.definition_family,nm.definition_key,nm.definition_revision)
      =(i.definition_family,i.definition_production_key,i.definition_revision_ref)
  AND nm.quantity=i.quantity AND i.state_revision=1 AND i.last_transaction_id IS NULL
  AND (nm.world_id,nm.channel_id,nm.spatial_position,nm.map_revision,nm.content_revision,nm.placement_context)
      =(g.world_id,g.channel_id,g.spatial_position,g.map_revision,g.content_revision,g.native_room_placement_context)
  AND (nm.scope_generation=g.runtime_scope_ownership_generation OR EXISTS(SELECT 1 FROM game_native_map_scope_adoptions ad
      WHERE ad.source_transaction_id=nm.transaction_id AND ad.ownership_generation=g.runtime_scope_ownership_generation))
  AND nm.content_revision='sha256:'||encode(nm.content_digest,'hex')
  AND nm.map_revision='sha256:'||encode(nm.map_digest,'hex')
  AND nm.placement_context=nm.frame_digest
  AND (nm.owner_kind IS NULL OR nm.owner_kind IN('container','door'))
  AND EXISTS(SELECT 1 FROM game_native_map_item_audit na
      WHERE na.transaction_id=nm.transaction_id AND na.item_instance_id=nm.item_instance_id
        AND na.event_id=nm.event_id AND na.envelope=nm.source_intent
        AND na.envelope_digest=nm.binding AND na.created_xact_id=nm.created_xact_id)
WHERE g.world_id=encode($1,'hex')::uuid AND g.scope_kind=$7
  AND g.channel_id IS NOT DISTINCT FROM encode($2,'hex')::uuid
  AND g.instance_id IS NOT DISTINCT FROM encode($8,'hex')::uuid AND i.lifecycle=1
  -- A body of another map revision occupies no cell of this one, as in the Ground view.
  AND (octet_length(g.spatial_position)<>10 OR axes.cell_matches
       OR NOT body.proven AND (g.spatial_position=$3 OR g.spatial_position=$9)
          AND g.map_revision<>$4
          AND NOT ($9 IS NOT NULL AND (g.map_revision=$10 OR $4=map.native_map)))
  -- WORLD-INTERACTION-0 section 9: fields are volatile across a channel restart. A Spite
  -- fire (cause 4) has no stored deadline, so the restart retirement misses it once its
  -- registration's in-memory timer is gone. It occupies no tile of a later generation.
  AND NOT COALESCE(r.cause_kind=4 AND g.runtime_scope_ownership_generation<$11::text::numeric,false)
ORDER BY g.stack_ordinal DESC NULLS FIRST LIMIT 501 FOR UPDATE OF i";

async fn locked_tile_rows(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    target: &SpellGroundTarget,
) -> Result<Vec<sqlx::postgres::PgRow>> {
    check_transaction(tx, authority).await?;
    scoped_tile_rows(
        tx, authority.runtime_scope(), authority.scope_generation(), target, true,
    ).await
}

fn opposite_ground_floor(position: &[u8]) -> Option<Vec<u8>> {
    let cell = decode_ground_cell(position).ok()?;
    let floor = i16::try_from(-cell.z).ok()?;
    let mut opposite = position.to_vec();
    opposite[8..].copy_from_slice(&floor.to_be_bytes());
    Some(opposite)
}

pub(super) fn alternate_ground_cell(target: &SpellGroundTarget) -> Option<(Vec<u8>, String)> {
    let position = opposite_ground_floor(&target.spatial_position)?;
    // Native writers hash the bundle revision string and invert the floor.
    // The shared census also tests the reverse revision relation in SQL.
    let revision = super::map_item_mint_audit::map_revision_of(
        Sha256::digest(target.map_revision.as_bytes()).as_slice(),
    );
    Some((position, revision))
}

/// Native readers and Ground admission share the physical order across both
/// encodings. An ordinary drop can sit above a corpse on the same tile.
pub async fn locked_tile_rows_for_scope(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemScopeAuthority,
    target: &SpellGroundTarget,
) -> Result<Vec<sqlx::postgres::PgRow>> {
    let current: String = sqlx::query_scalar("SELECT pg_current_xact_id()::text")
        .fetch_one(&mut **tx)
        .await?;
    if current != authority.physical_transaction {
        return Err(SpellItemError::Rejected(
            "tile read requires same physical owner transaction",
        ));
    }
    scoped_tile_rows(
        tx,
        authority.runtime_scope(),
        authority.generation(),
        target,
        true,
    )
    .await
}

pub(super) async fn scoped_tile_rows(
    tx: &mut Transaction<'_, Postgres>,
    scope: crate::foundation::RuntimeScopeRefV1,
    generation: u64,
    target: &SpellGroundTarget,
    lock: bool,
) -> Result<Vec<sqlx::postgres::PgRow>> {
    let (scope_kind, channel, instance) = super::item_mint::ground_scope_columns(scope);
    let alternate = alternate_ground_cell(target);
    let (other_cell, other_map) = alternate
        .as_ref()
        .map(|(cell, map)| (cell.as_slice(), map.as_str()))
        .unzip();
    let query = if lock {
        TILE_ROWS
    } else {
        TILE_ROWS.trim_end_matches(" FOR UPDATE OF i")
    };
    let rows = sqlx::query(query)
        .bind(scope.world_id().as_bytes().as_slice())
        .bind(channel.map(|id| id.to_vec()))
        .bind(&target.spatial_position)
        .bind(&target.map_revision)
        .bind(&target.content_revision)
        .bind(&target.placement_context)
        .bind(scope_kind)
        .bind(instance.map(|id| id.to_vec()))
        .bind(other_cell)
        .bind(other_map)
        .bind(generation.to_string())
        .fetch_all(&mut **tx)
        .await?;
    if rows.len() > 500 {
        return Err(SpellItemError::Rejected(
            "tile item snapshot exceeds 500 visited items",
        ));
    }
    for row in &rows {
        let admission: Vec<bool> = row.try_get("ground_admission")?;
        match admission.as_slice() {
            [true, true] => {}
            [false, _] => {
                return Err(SpellItemError::Rejected(
                    "unreconciled opaque or incompatible Ground placement",
                ));
            }
            _ => {
                return Err(SpellItemError::Rejected(
                    "Ground custody belongs to an unreconciled scope generation",
                ));
            }
        }
    }
    if rows.iter().any(|r| {
        r.try_get::<Option<String>, _>("stack_ordinal")
            .ok()
            .flatten()
            .is_none()
    }) {
        return Err(SpellItemError::Rejected(
            "legacy ground ordering has not been reconciled",
        ));
    }
    Ok(rows)
}

pub async fn prepare_corpse_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    target: &SpellGroundTarget,
    qualified: &QualifiedItemDefinition,
) -> Result<DurableCorpseReservation> {
    if !qualified.materializable || !qualified.movable || qualified.definition.family != "Item" {
        return Err(SpellItemError::Rejected(
            "corpse requires proven materializable movable Item",
        ));
    }
    let rows = locked_tile_rows(tx, authority, target).await?;
    let row = rows
        .first()
        .ok_or(SpellItemError::Rejected("no top item"))?;
    if !row.try_get::<bool, _>("corpse")? || decoded_definition(row)? != qualified.definition {
        return Err(SpellItemError::Rejected(
            "top item is not the qualified real corpse",
        ));
    }
    let item = uuid(&row.try_get::<String, _>("item_instance_id")?)?;
    let placement = decoded_placement(row)?;
    let contents = prepare_contained_retirements(tx, authority, item, &placement).await?;
    Ok(DurableCorpseReservation {
        item_instance_id: item,
        definition: decoded_definition(row)?,
        state_revision: integer(row.try_get("state_revision")?)?,
        top_down_ordinal: integer(row.try_get("stack_ordinal")?)?,
        placement,
        mint_transaction_id: uuid(&row.try_get::<String, _>("minted_transaction_id")?)?,
        quantity: u32::try_from(row.try_get::<i64, _>("quantity")?)
            .map_err(|_| SpellItemError::Rejected("quantity"))?,
        contents,
    })
}

/// An item-arrival consequence must consume the exact arrived root, never a
/// same-definition corpse substituted at the top of the destination stack.
/// Reuse the real corpse/subtree reader and retain its locks in this transaction.
/// This reservation is preparation data; the arrival receipt must still prove
/// its ordinary move and commit retirement and the summon in the same fence.
pub async fn prepare_arrival_corpse_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    target: &SpellGroundTarget,
    qualified: &QualifiedItemDefinition,
    arrived: ([u8; 16], u64),
) -> Result<DurableCorpseReservation> {
    if arrived.0 == [0; 16]
        || arrived.1 == 0
        || arrived.1 == u64::MAX
        || qualified.content_generation_digest != authority.compatible_content_digest
        || !qualified.ground_destination
        || qualified.stack_maximum != 1
    {
        return Err(SpellItemError::Rejected(
            "arrival corpse identity or Content",
        ));
    }
    let reservation = prepare_corpse_in_transaction(tx, authority, target, qualified).await?;
    if reservation.item_instance_id != arrived.0
        || reservation.state_revision != arrived.1
        || reservation.quantity != 1
    {
        return Err(SpellItemError::Rejected(
            "arrived corpse no longer current top root",
        ));
    }
    Ok(reservation)
}

/// Reserve a corpse only after its ordinary move reached this tile in the
/// current physical transaction. Historical receipts cannot start a summon.
/// The compositor must still retire the reservation and record the boss latch
/// before committing this same transaction (the M49 arrival compositor does so).
pub async fn prepare_moved_arrival_corpse_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    target: &SpellGroundTarget,
    qualified: &QualifiedItemDefinition,
    arrived: ([u8; 16], u64),
    moved: &super::item_loop_move::LoopMoveReceipt,
) -> Result<DurableCorpseReservation> {
    check_transaction(tx, authority).await?;
    if authority.due_read_only || moved.replayed || !matches!(moved.operation, 1 | 4) {
        return Err(SpellItemError::Rejected(
            "arrival requires a fresh Ground drop",
        ));
    }
    let valid: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1 FROM game_item_loop_move_receipts r
            JOIN game_item_loop_move_lines l USING(transaction_id)
            JOIN game_item_instances i USING(item_instance_id)
            WHERE r.transaction_id=encode($1,'hex')::uuid
              AND r.event_id=encode($2,'hex')::uuid AND r.operation IN(1,4)
              AND r.character_id=encode($3,'hex')::uuid
              AND r.game_session_id=encode($4,'hex')::uuid
              AND r.command_id=$5::text::numeric
              AND r.world_id=encode($6,'hex')::uuid
              AND r.channel_id=encode($7,'hex')::uuid
              AND r.scope_generation=$8::text::numeric
              AND r.content_digest=$9
              AND r.lease_generation=$10::text::numeric
              AND r.connection_generation=$11::text::numeric
              AND r.created_xact_id=pg_current_xact_id()
              AND l.created_xact_id=r.created_xact_id
              AND l.item_instance_id=encode($12,'hex')::uuid
              AND l.to_kind=3 AND ((r.operation=4 AND l.from_kind IN (1,2)) OR (r.operation=1 AND l.from_kind=3))
              AND l.to_spatial_position=$13
              AND l.quantity_before=1 AND l.quantity_after=1
              AND i.state_revision=$14::text::numeric
              AND i.state_revision=l.state_revision_before+1
              AND i.last_transaction_id=r.transaction_id
              AND (l.definition_family,l.definition_production_key,l.definition_revision_ref)
                  =(i.definition_family,i.definition_production_key,i.definition_revision_ref)
        )"
    )
    .bind(moved.transaction_id.as_slice()).bind(moved.event_id.as_slice())
    .bind(authority.character.as_slice())
    .bind(authority.command.game_session_id().as_bytes().as_slice())
    .bind(authority.command.command_id().get().to_string())
    .bind(authority.world.as_slice()).bind(authority.channel_bytes()?.as_slice())
    .bind(authority.ownership_generation.to_string())
    .bind(authority.compatible_content_digest.as_slice())
    .bind(authority.character_lease_generation.to_string())
    .bind(authority.connection_generation.get().to_string())
    .bind(arrived.0.as_slice()).bind(&target.spatial_position).bind(arrived.1.to_string())
    .fetch_one(&mut **tx).await?;
    if !valid {
        return Err(SpellItemError::Rejected(
            "arrival move is not current in this transaction",
        ));
    }
    prepare_arrival_corpse_in_transaction(tx, authority, target, qualified, arrived).await
}

pub async fn read_spell_tile_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    target: &SpellGroundTarget,
) -> Result<DurableTileItems> {
    decode_tile_rows(
        locked_tile_rows(tx, authority, target).await?,
        authority.ownership_generation,
        target,
    )
}

/// Read a utility-rune tile and retain which item origins prove an audited
/// corpse mint. Those items have no authored map action or unique tag.
pub async fn read_utility_rune_tile_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    target: &SpellGroundTarget,
) -> Result<(DurableTileItems, std::collections::BTreeSet<[u8; 16]>)> {
    let rows = locked_tile_rows(tx, authority, target).await?;
    // Decoding checks the full mint, placement and definition chain before
    // a row with a corpse envelope can contribute a tag decision.
    let tile = decode_locked_tile_rows(&rows, authority.ownership_generation, target)?;
    let mut corpse_origins = std::collections::BTreeSet::new();
    for (row, item) in rows.iter().zip(&tile.items) {
        if row.try_get::<Option<&[u8]>, _>("corpse_mint_envelope")?.is_some() {
            corpse_origins.insert(item.item_instance_id);
        }
    }
    Ok((tile, corpse_origins))
}

/// Read one exact field operand without requiring unrelated ordinary items on
/// its tile to have spell collision metadata. The same bounded tile locks and
/// independently current authority checks apply before selecting its UUID.
pub async fn read_spell_field_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    target: &SpellGroundTarget,
    item: [u8; 16],
) -> Result<Option<DurableTileItem>> {
    for row in locked_tile_rows(tx, authority, target).await? {
        if uuid(&row.try_get::<String, _>("item_instance_id")?)? == item {
            let mut tile = decode_tile_rows(vec![row], authority.ownership_generation, target)?;
            return Ok(tile.items.pop());
        }
    }
    Ok(None)
}

/// Native qualification spawn reads the actual scope-owned Item tile, without
/// fabricating a player command or describing it as a standing-player read.
#[cfg(any(test, feature = "test-support"))]
pub async fn read_qualification_scope_tile_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemScopeAuthority,
    target: &SpellGroundTarget,
) -> Result<DurableTileItems> {
    check_scope_transaction(tx, authority).await?;
    decode_tile_rows(
        locked_tile_rows_for_scope(tx, authority, target).await?,
        authority.ownership_generation,
        target,
    )
}

pub fn decode_tile_rows(
    rows: Vec<sqlx::postgres::PgRow>,
    ownership_generation: u64,
    target: &SpellGroundTarget,
) -> Result<DurableTileItems> {
    decode_locked_tile_rows(&rows, ownership_generation, target)
}

fn decode_locked_tile_rows(
    rows: &[sqlx::postgres::PgRow],
    ownership_generation: u64,
    target: &SpellGroundTarget,
) -> Result<DurableTileItems> {
    let mut items = Vec::new();
    for row in rows {
        let origin: [Option<String>; 12] = row
            .try_get::<Vec<Option<String>>, _>("origin_text")?
            .try_into()
            .map_err(|_| SpellItemError::Rejected("field origin text width"))?;
        // Keep all collision and provenance facts within the bounded SQL wire projection.
        let mut flags: [Option<bool>; 8] = row
            .try_get::<Vec<Option<bool>>, _>("collision_flags")?
            .try_into()
            .map_err(|_| SpellItemError::Rejected("tile collision flags width"))?;
        let loop_receipt = flags[6] == Some(true);
        corpse_projection::project_current_corpse_flags(
            row,
            ownership_generation,
            target,
            loop_receipt,
            &mut flags[..3],
        )?;
        if (flags[5] == Some(true) || flags[7] == Some(true))
            && !row.try_get::<bool, _>("corpse")?
            && flags[..3].contains(&None)
        {
            corpse_projection::project_loop_drop_flags(
                row,
                target,
                loop_receipt,
                &mut flags[..3],
            )?;
        }
        let blocks_movement = flags[0].ok_or(SpellItemError::Rejected(
            "item has no qualified current movement flags",
        ))?;
        let blocks_projectile = flags[1].ok_or(SpellItemError::Rejected(
            "item has no qualified current projectile flags",
        ))?;
        items.push(DurableTileItem {
            item_instance_id: uuid(&row.try_get::<String, _>("item_instance_id")?)?,
            definition: decoded_definition(row)?,
            state_revision: integer(row.try_get("state_revision")?)?,
            top_down_ordinal: integer(row.try_get("stack_ordinal")?)?,
            blocks_movement,
            blocks_projectile,
            immovable_block_solid: flags[2]
                .ok_or(SpellItemError::Rejected("unknown immovable blocking fact"))?,
            expires_at_unix_ms: row.try_get("expires_at_unix_ms")?,
            creature_field_origin: decode_creature_field_origin(row, &origin)?,
            native_map_origin: flags[3]
                .ok_or(SpellItemError::Rejected("unknown native map provenance"))?,
            environment_field_origin: flags[4].ok_or(SpellItemError::Rejected(
                "unknown environment field provenance",
            ))?,
            field_origin: match origin[11].clone() {
                None => None,
                Some(lease) => Some(DurableFieldOrigin {
                    source_item_key: row.try_get("origin_item_key")?,
                    created_at_unix_ms: row.try_get("origin_created_unix_ms")?,
                    character_id: uuid(&tile_origin_text(&origin, 7)?)?,
                    game_session_id: uuid(&tile_origin_text(&origin, 8)?)?,
                    character_lease_generation: integer(lease)?,
                    actor_placement_digest: row
                        .try_get::<Vec<u8>, _>("origin_placement")?
                        .try_into()
                        .map_err(|_| SpellItemError::Rejected("field origin placement bytes"))?,
                    source_scope_generation: integer(tile_origin_text(&origin, 10)?)?,
                    content_digest: row
                        .try_get::<Vec<u8>, _>("origin_content")?
                        .try_into()
                        .map_err(|_| SpellItemError::Rejected("field origin content digest"))?,
                    catalog_digest: row
                        .try_get::<Vec<u8>, _>("origin_catalog")?
                        .try_into()
                        .map_err(|_| SpellItemError::Rejected("field origin catalog digest"))?,
                    creation_command_id: integer(tile_origin_text(&origin, 9)?)?,
                }),
            },
        });
    }
    Ok(DurableTileItems {
        items,
        ownership_generation,
        target: target.clone(),
    })
}

/// Qualify source action/unique protection on a currently locked tile instance.
pub async fn current_tile_protection_tags_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    item: &super::spell_items_abi::DurableTileItem,
) -> Result<(bool, bool)> {
    check_transaction(tx, authority).await?;
    item_protection_tags_in_transaction(tx, authority.world, item)
        .await?
        .ok_or(SpellItemError::Rejected("source tile instance changed"))
}

/// The item `$1` with the facts of its whole origin. Only an item that the map placed carries
/// an action or unique id, and a key carries its number as its action id. An item keeps its
/// instance and its mint when it is moved, traded or transformed in place, so three mints can
/// descend from another item: the split of a stack, the split of an auctioned stack and the
/// output of a used-up item. The walk follows them back to the first mint; every other mint
/// (shop, loot, craft, reward, spell) makes a plain item. A stack that takes in another one
/// stays the item it was. `unproven` is a split without the stack it came from.
const ITEM_ORIGIN: &str = "SELECT (WITH RECURSIVE origin(item, mint) AS (
        SELECT i.item_instance_id, i.minted_transaction_id
        UNION
        SELECT p.item_instance_id, p.minted_transaction_id
        FROM origin o
        CROSS JOIN LATERAL (
            SELECT s.item_instance_id
            FROM game_item_loop_move_lines f
            JOIN game_item_loop_move_lines s ON s.transaction_id=f.transaction_id
            WHERE f.transaction_id=o.mint AND f.item_instance_id=o.item AND f.from_kind=0
              AND s.from_kind<>0 AND s.quantity_after<s.quantity_before
            UNION ALL
            SELECT b.source_item_instance_id FROM game_bazaar_item_transitions b
            WHERE b.transaction_id=o.mint AND b.item_instance_id=o.item AND b.split
            UNION ALL
            SELECT c.source_item_instance_id FROM game_item_consume_transform_records c
            WHERE c.transaction_id=o.mint
        ) parent(item)
        JOIN game_item_instances p ON p.item_instance_id=parent.item
    )
    SELECT jsonb_build_object(
        'maps', coalesce(jsonb_agg(m.source_attributes) FILTER (WHERE m.item_instance_id IS NOT NULL), '[]'::jsonb),
        'keyed', bool_or(k.item_instance_id IS NOT NULL),
        'unproven', bool_or(EXISTS(
            SELECT 1 FROM game_item_loop_move_lines f
            WHERE f.transaction_id=o.mint AND f.item_instance_id=o.item AND f.from_kind=0
              AND NOT EXISTS(
                  SELECT 1 FROM game_item_loop_move_lines s
                  WHERE s.transaction_id=f.transaction_id AND s.from_kind<>0
                    AND s.quantity_after<s.quantity_before))))
    FROM origin o
    LEFT JOIN game_native_map_item_receipts m ON m.transaction_id=o.mint AND m.item_instance_id=o.item
    LEFT JOIN game_item_keys k ON k.item_instance_id=o.item)
    FROM game_item_instances i
    WHERE i.item_instance_id=encode($1,'hex')::uuid AND i.world_id=encode($2,'hex')::uuid
      AND i.lifecycle=1 AND i.state_revision=$3::text::numeric(20,0) AND i.definition_family=$4
      AND i.definition_production_key=$5 AND i.definition_revision_ref=$6
    FOR UPDATE OF i";

/// Whether the item carries a unique id and an action id, `None` when it is no longer the
/// observed one. A descendant of a map item keeps the protection of its origin.
pub(in crate::durability) async fn item_protection_tags_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    world: [u8; 16],
    item: &super::spell_items_abi::DurableTileItem,
) -> Result<Option<(bool, bool)>> {
    let origin: Option<serde_json::Value> = sqlx::query_scalar(ITEM_ORIGIN)
        .bind(item.item_instance_id.as_slice())
        .bind(world.as_slice())
        .bind(item.state_revision.to_string())
        .bind(&item.definition.family)
        .bind(&item.definition.production_key)
        .bind(&item.definition.revision_ref)
        .fetch_optional(&mut **tx)
        .await?;
    origin.as_ref().map(origin_protection_tags).transpose()
}

fn origin_protection_tags(origin: &serde_json::Value) -> Result<(bool, bool)> {
    let shape = || SpellItemError::Rejected("source Item origin shape");
    let fact = |name: &str| {
        origin
            .get(name)
            .and_then(serde_json::Value::as_bool)
            .ok_or_else(shape)
    };
    if fact("unproven")? {
        return Err(SpellItemError::Rejected(
            "source Item protection tags unknown",
        ));
    }
    let maps = origin
        .get("maps")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(shape)?;
    let mut tags = (false, fact("keyed")?);
    for attributes in maps {
        let (unique, action) = source_map_protection_tags(attributes)?;
        tags = (tags.0 || unique, tags.1 || action);
    }
    Ok(tags)
}

pub async fn prepare_ground_removal_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    target: &SpellGroundTarget,
    item: [u8; 16],
) -> Result<DurableGroundItemReservation> {
    let rows = locked_tile_rows(tx, authority, target).await?;
    for row in rows {
        if uuid(&row.try_get::<String, _>("item_instance_id")?)? == item {
            let placement = decoded_placement(&row)?;
            let contents = prepare_contained_retirements(tx, authority, item, &placement).await?;
            return Ok(DurableGroundItemReservation {
                item_instance_id: item,
                definition: decoded_definition(&row)?,
                state_revision: integer(row.try_get("state_revision")?)?,
                top_down_ordinal: integer(row.try_get("stack_ordinal")?)?,
                placement,
                quantity: u32::try_from(row.try_get::<i64, _>("quantity")?)
                    .map_err(|_| SpellItemError::Rejected("quantity"))?,
                contents,
            });
        }
    }
    Err(SpellItemError::Rejected("item no longer in target custody"))
}

pub fn reference(value: &TypedDefinitionRef) -> serde_json::Value {
    serde_json::json!({"family":value.family,"key":value.production_key,"revision":value.revision_ref})
}
pub fn ground(value: &GroundPlacement) -> serde_json::Value {
    serde_json::json!({"position":value.spatial_position,"corpse_ref":value.corpse_ref,"map_revision":value.map_revision,"content_revision":value.content_revision,"context":value.native_room_placement_context})
}
pub fn encode_cast_cost(cost: &CastCostBinding) -> Result<Vec<u8>> {
    let valid_cooldowns = |values: &[(String, u64)]| {
        values.windows(2).all(|pair| pair[0].0 < pair[1].0)
            && values.iter().all(|(key, _)| {
                (key.starts_with("spell:") && key.len() > 6)
                    || (key.starts_with("group:") && key.len() > 6)
            })
    };
    if cost.vitals_revision_before.checked_add(1) != Some(cost.vitals_revision_after)
        || cost.mana_after > cost.mana_before
        || cost.soul_after > cost.soul_before
        || !valid_cooldowns(&cost.cooldowns_before)
        || !valid_cooldowns(&cost.cooldowns_after)
        || cost.caster_digest_before == [0; 32]
        || cost.caster_digest_after == [0; 32]
        || cost.caster_digest_before == cost.caster_digest_after
    {
        return Err(SpellItemError::Rejected(
            "invalid complete caster cost successor",
        ));
    }
    serde_json::to_vec(&serde_json::json!({"version":1,"before_revision":cost.vitals_revision_before,"after_revision":cost.vitals_revision_after,"mana_before":cost.mana_before,"mana_after":cost.mana_after,"soul_before":cost.soul_before,"soul_after":cost.soul_after,"cooldowns_before":cost.cooldowns_before,"cooldowns_after":cost.cooldowns_after,"caster_before":cost.caster_digest_before.as_slice(),"caster_after":cost.caster_digest_after.as_slice()})).map_err(|_|SpellItemError::Rejected("cost encoding"))
}
pub fn uuid_v7(value: &[u8; 16]) -> bool {
    value[6] >> 4 == 7 && value[8] & 0xc0 == 0x80
}
pub fn item_definition_valid(value: &TypedDefinitionRef) -> bool {
    value.family == "Item"
        && value
            .production_key
            .strip_prefix("oteryn:item.tibia.i")
            .and_then(|n| n.parse::<u32>().ok())
            .is_some_and(|id| id > 0)
        && !value.revision_ref.is_empty()
        && value.revision_ref.len() <= 512
}

// Preserve old intents for non-chain grants; freeze complete ordinary chains at creation.
fn with_item_decay_chain(
    mut intent: serde_json::Value,
    definition: &QualifiedItemDefinition,
) -> serde_json::Value {
    if !definition.decay_chain.is_empty() {
        intent["decay_chain"] = serde_json::Value::Array(definition.decay_chain.iter().map(|stage| serde_json::json!({
            "definition": reference(&stage.definition), "duration_millis": stage.duration_millis,
            "target": stage.target.as_ref().map(reference), "blocks_movement": stage.blocks_movement,
            "blocks_projectile": stage.blocks_projectile, "immovable_block_solid": stage.immovable_block_solid
        })).collect());
        if definition.field_class == SpellFieldClass::NotField {
            intent["general_decay"] = serde_json::Value::Bool(true);
        }
    }
    intent
}

#[allow(
    clippy::expect_used,
    reason = "post-validation commit invariant; a fallible exit here would leave a partial owner write"
)]
fn encode_intent(
    authority: &SpellItemAuthority,
    request: &SpellItemTransactionRequest,
    cost: &[u8],
) -> Result<Vec<u8>> {
    if request.command != authority.command
        || !matches!(
            (request.spell.family.as_str(), request.swing_ordinal),
            ("Spell", None) | ("Item", Some(_))
        )
        || request.spell.production_key.is_empty()
        || request.spell.revision_ref.is_empty()
        || request.catalog_digest == [0; 32]
        || !uuid_v7(&request.transaction_id)
        || !uuid_v7(&request.event_id)
        || request.operations.len() > 500
    {
        return Err(SpellItemError::Rejected("spell item request shape"));
    }
    if request.swing_ordinal.is_some() {
        let valid_source = request.operations.len() == 1
            && matches!(&request.operations[0],
            SpellItemOperation::ConsumeInventory(source)
                if matches!(source.custody, InventoryCustody::Equipment { slot: 5 | 6 | 10, .. } | InventoryCustody::Container { .. })
                && source.quantity_after.checked_add(1) == Some(source.quantity_before));
        if !valid_source
            || request.caster_origin.is_none()
            || request.companion.is_some()
            || request.direct_companion.is_some()
            || request.cost.mana_before != request.cost.mana_after
            || request.cost.soul_before != request.cost.soul_after
            || request.cost.cooldowns_before != request.cost.cooldowns_after
        {
            return Err(SpellItemError::Rejected(
                "ranged shot requires one carried projectile and no spell cost",
            ));
        }
    }
    // The only portable Instance mutation is the already-validated ranged
    // source above: one actual carried projectile, one swing, no spell payment.
    // Ground, container retirement, summons and ordinary spell custody stay closed.
    if authority.instance_bytes().is_some()
        && ((!request.operations.is_empty() && request.swing_ordinal.is_none())
            || request.companion.is_some()
            || request.direct_companion.is_some())
    {
        return Err(SpellItemError::Rejected(
            "Instance physical Item custody is unavailable",
        ));
    }
    if let Some(origin) = &request.caster_origin
        && (origin.actor.runtime_scope() != authority.runtime_scope
            || origin.actor.scope_generation().get() != authority.ownership_generation
            || origin.character_lease_generation != authority.character_lease_generation)
    {
        return Err(SpellItemError::Rejected(
            "caster creation source/current fence mismatch",
        ));
    }
    let corpse_ops: Vec<_> = request
        .operations
        .iter()
        .filter_map(|op| {
            if let SpellItemOperation::ConsumeCorpse(c) = op {
                Some(c)
            } else {
                None
            }
        })
        .collect();
    match (&request.companion, corpse_ops.as_slice()) {
        (None, []) => {}
        (Some(p), [corpse])
            if p.binding.transaction == request.transaction_id
                && p.binding.corpse == corpse.item_instance_id
                && p.binding.corpse_revision == corpse.state_revision => {}
        _ => {
            return Err(SpellItemError::Rejected(
                "complete paired corpse/companion intent",
            ));
        }
    }
    if request
        .direct_companion
        .as_ref()
        .is_some_and(|p| !p.valid_intent(request))
    {
        return Err(SpellItemError::Rejected(
            "complete sealed direct acquisition intent",
        ));
    }
    let mut identities = std::collections::BTreeSet::new();
    let mut operations = Vec::new();
    for op in &request.operations {
        let (identity, value) = match op {
            SpellItemOperation::TransformGround(_) => {
                return Err(SpellItemError::Rejected("source-only Ground transform"));
            }
            SpellItemOperation::ConsumeInventory(r) => {
                if !r.definition.materializable
                    || !r.definition.inventory_destination
                    || !r.definition.movable
                    || !item_definition_valid(&r.definition.definition)
                    || r.definition.content_generation_digest != authority.compatible_content_digest
                    || r.quantity_before <= r.quantity_after
                    || r.quantity_before > r.definition.stack_maximum
                    || r.state_revision == 0
                {
                    return Err(SpellItemError::Rejected(
                        "unqualified inventory consumption",
                    ));
                }
                let custody = match r.custody {
                    InventoryCustody::Container { parent, ordinal } if ordinal > 0 => {
                        serde_json::json!({"container":parent,"ordinal":ordinal})
                    }
                    InventoryCustody::Equipment {
                        slot,
                        equipment_revision,
                    } if (1..=10).contains(&slot) && slot != 9 && equipment_revision > 0 => {
                        serde_json::json!({"equipment_slot":slot,"equipment_revision":equipment_revision})
                    }
                    _ => return Err(SpellItemError::Rejected("invalid source inventory custody")),
                };
                (
                    r.item_instance_id,
                    serde_json::json!({"kind":"consume_inventory","id":r.item_instance_id,
                    "definition":reference(&r.definition.definition),"content_digest":r.definition.content_generation_digest,
                    "revision":r.state_revision,"before":r.quantity_before,"after":r.quantity_after,
                    "custody":custody,"caster_ground":ground(&r.caster_ground)}),
                )
            }
            SpellItemOperation::RetireContained(r) => {
                if r.item_instance_id == r.root
                    || r.item_instance_id == r.parent
                    || r.ordinal == 0
                    || r.quantity == 0
                    || r.state_revision == 0
                    || r.depth == 0
                    || r.depth > 500
                    || !item_definition_valid(&r.definition)
                    || !request.operations.iter().any(|op| match op {
                        SpellItemOperation::ConsumeCorpse(root) => {
                            root.item_instance_id == r.root && root.placement == r.root_placement
                        }
                        SpellItemOperation::RemoveGround(root) => {
                            root.item_instance_id == r.root && root.placement == r.root_placement
                        }
                        _ => false,
                    })
                {
                    return Err(SpellItemError::Rejected(
                        "contained retirement lacks its exact source root",
                    ));
                }
                (
                    r.item_instance_id,
                    serde_json::json!({"kind":"retire_contained","id":r.item_instance_id,
                    "definition":reference(&r.definition),"revision":r.state_revision,"quantity":r.quantity,
                    "parent":r.parent,"ordinal":r.ordinal,"root":r.root,"depth":r.depth,
                    "placement":ground(&r.root_placement),"corpse_entry":r.corpse_entry}),
                )
            }
            SpellItemOperation::MergeInventory(r) => {
                if !r.definition.materializable
                    || !r.definition.inventory_destination
                    || !r.definition.movable
                    || !item_definition_valid(&r.definition.definition)
                    || r.quantity_before == 0
                    || r.quantity_after <= r.quantity_before
                    || r.quantity_after > r.definition.stack_maximum
                    || r.definition.stack_maximum > 100
                    || r.state_revision == 0
                    || r.placement_ordinal == 0
                    || r.definition.content_generation_digest != authority.compatible_content_digest
                {
                    return Err(SpellItemError::Rejected(
                        "unqualified existing-stack inventory grant",
                    ));
                }
                (
                    r.item_instance_id,
                    serde_json::json!({"kind":"merge_inventory","id":r.item_instance_id,"definition":reference(&r.definition.definition),"content_digest":r.definition.content_generation_digest,"revision":r.state_revision,"before":r.quantity_before,"after":r.quantity_after,"parent":r.parent,"ordinal":r.placement_ordinal,"caster_ground":ground(&r.caster_ground)}),
                )
            }
            SpellItemOperation::ConsumeCorpse(r) => (
                r.item_instance_id,
                serde_json::json!({"kind":"consume_corpse","id":r.item_instance_id,"definition":reference(&r.definition),"revision":r.state_revision,"ordinal":r.top_down_ordinal,"placement":ground(&r.placement),"mint":r.mint_transaction_id,"quantity":r.quantity}),
            ),
            SpellItemOperation::RemoveGround(r) => (
                r.item_instance_id,
                serde_json::json!({"kind":"remove_ground","id":r.item_instance_id,"definition":reference(&r.definition),"revision":r.state_revision,"ordinal":r.top_down_ordinal,"placement":ground(&r.placement),"quantity":r.quantity}),
            ),
            SpellItemOperation::MintInventory {
                item_instance_id,
                definition,
                quantity,
                backpack,
                overflow_placement,
                allow_ground_overflow,
            } => {
                if !definition.materializable
                    || !definition.inventory_destination
                    || (*allow_ground_overflow && !definition.ground_destination)
                    || !item_definition_valid(&definition.definition)
                    || *quantity == 0
                    || *quantity > definition.stack_maximum
                    || definition.stack_maximum > 100
                    || definition.content_generation_digest != authority.compatible_content_digest
                    || backpack.content_generation_digest != authority.compatible_content_digest
                    || backpack.container_capacity.is_none_or(|n| n == 0 || n > 20)
                {
                    return Err(SpellItemError::Rejected(
                        "unqualified bounded inventory grant",
                    ));
                }
                (
                    *item_instance_id,
                    with_item_decay_chain(
                        serde_json::json!({"kind":"mint_inventory","id":item_instance_id,"definition":reference(&definition.definition),"content_digest":definition.content_generation_digest.as_slice(),"quantity":quantity,"backpack":reference(&backpack.definition),"capacity":backpack.container_capacity,"overflow":allow_ground_overflow,"overflow_placement":ground(overflow_placement),"decay":definition.decay.as_ref().map(|d|serde_json::json!({"duration_millis":d.duration_millis,"target":d.target.as_ref().map(reference)}))}),
                        definition,
                    ),
                )
            }
            SpellItemOperation::MintGround {
                item_instance_id,
                definition,
                quantity,
                placement,
                lifetime_millis,
                blocks_movement,
                blocks_projectile,
                description,
            } => {
                if !definition.materializable
                    || !definition.ground_destination
                    || request.caster_origin.is_none()
                    || !item_definition_valid(&definition.definition)
                    || *quantity == 0
                    || *quantity > definition.stack_maximum
                    || definition.stack_maximum > 100
                    || definition.content_generation_digest != authority.compatible_content_digest
                    || matches!(lifetime_millis, Some(0))
                    || description.as_ref().is_some_and(|text| {
                        text.len() > 1024
                            || !text.starts_with("Casted by: ")
                            || text.as_bytes().contains(&0)
                    })
                {
                    return Err(SpellItemError::Rejected(
                        "unqualified or unbounded spell Item MINT",
                    ));
                }
                (
                    *item_instance_id,
                    with_item_decay_chain(
                        serde_json::json!({"kind":"mint_ground","id":item_instance_id,"definition":reference(&definition.definition),"content_digest":definition.content_generation_digest.as_slice(),"quantity":quantity,"placement":ground(placement),"lifetime_millis":lifetime_millis,"blocks_movement":blocks_movement,"blocks_projectile":blocks_projectile,"description":description,"decay_chain":definition.decay_chain.iter().map(|stage|serde_json::json!({"definition":reference(&stage.definition),"duration_millis":stage.duration_millis,"target":stage.target.as_ref().map(reference),"blocks_movement":stage.blocks_movement,"blocks_projectile":stage.blocks_projectile,"immovable_block_solid":stage.immovable_block_solid})).collect::<Vec<_>>()}),
                        definition,
                    ),
                )
            }
        };
        if !uuid_v7(&identity) || !identities.insert(identity) {
            return Err(SpellItemError::Rejected(
                "duplicate or invalid item identity",
            ));
        }
        operations.push(value);
    }
    let mut intent = serde_json::json!({"version":1,"world":authority.world,"channel":authority.channel,"character":authority.character,"session":authority.command.game_session_id().as_bytes(),"command":authority.command.command_id().get(),"ownership_generation":authority.ownership_generation,"spell":reference(&request.spell),"catalog_digest":request.catalog_digest.as_slice(),"transaction":request.transaction_id,"event":request.event_id,"cost":cost,"operations":operations,"companion":request.companion.as_ref().map(|p|p.binding.json()),"caster_origin":request.caster_origin.as_ref().map(|o|serde_json::json!({"placement":o.actor.placement_identity(),"lease":o.character_lease_generation}))});
    if let Some(instance) = authority.instance_bytes() {
        // Preserve existing Channel intent bytes exactly. Instance v2 has an explicit kind
        // and identity, with channel=null; an origin Channel never stands in for its scope.
        intent["version"] = serde_json::json!(2);
        intent["runtime_scope_kind"] = serde_json::json!(2);
        let mut key = String::with_capacity(32);
        const HEX: &[u8; 16] = b"0123456789abcdef";
        for byte in instance {
            key.push(char::from(HEX[usize::from(byte >> 4)]));
            key.push(char::from(HEX[usize::from(byte & 15)]));
        }
        intent["instance"] = serde_json::json!(key);
    }
    if let Some(ordinal) = request.swing_ordinal {
        intent["swing_ordinal"] = serde_json::json!(ordinal);
    }
    if let Some(direct) = &request.direct_companion {
        intent
            .as_object_mut()
            .expect("intent object")
            .insert("direct_companion".into(), direct.binding.json());
    }
    let bytes =
        serde_json::to_vec(&intent).map_err(|_| SpellItemError::Rejected("intent encoding"))?;
    if bytes.len() > 524288 {
        return Err(SpellItemError::Rejected(
            "spell item audit resource ceiling",
        ));
    }
    Ok(bytes)
}

/// The caller commits this transaction together with all companion/caster
/// source receipts. Errors require rollback. An AlreadyCommitted result is a
/// historical classification, never authorization to reapply runtime effects.
pub async fn apply_spell_items_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    request: &SpellItemTransactionRequest,
    origin: &SpellFieldOrigin,
) -> Result<SpellItemTransactionOutcome> {
    apply_spell_items_in_transaction_guarded(tx, authority, request, Ok(()), origin).await
}

/// Current eligibility gates new source writes. An exact prior occurrence is
/// classified first and still requires its original sealed COMMIT proof before
/// physical reconciliation; historical success does not reacquire authority.
/// `new_write_verdict` is the `validate_new_write` verdict the caller computed in its stage
/// section S (ARCH-SPELL-LOCK-2 §1.1); it is never re-read from the runtime here.
pub async fn apply_spell_items_in_transaction_guarded(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    request: &SpellItemTransactionRequest,
    new_write_verdict: Result<()>,
    origin: &SpellFieldOrigin,
) -> Result<SpellItemTransactionOutcome> {
    if authority.due_read_only {
        return Err(SpellItemError::Rejected(
            "due callback cannot grant a new cast or Item mutation",
        ));
    }
    check_transaction(tx, authority).await?;
    let expanded = expand_retirement_operations(request)?;
    let request = &expanded;
    let cost = encode_cast_cost(&request.cost)?;
    let cost_binding: [u8; 32] = Sha256::digest(&cost).into();
    let intent = encode_intent(authority, request, &cost)?;
    let binding: [u8; 32] = Sha256::digest(&intent).into();
    // A prior unknown COMMIT may still be in flight. Serialize the exact
    // occurrence before reading its receipt or rejecting a new source write.
    // The existing Channel owner lock is acquired first by every caller.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended(encode($1,'hex') || ':' || $2,44))")
        .bind(authority.command.game_session_id().as_bytes().as_slice())
        .bind(authority.command.command_id().get().to_string())
        .execute(&mut **tx)
        .await?;
    let previous=sqlx::query("SELECT transaction_id::text,event_id::text,binding,cost_binding FROM game_spell_item_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric(20,0) AND COALESCE(swing_ordinal,-1)=COALESCE($3,-1)")
        .bind(authority.command.game_session_id().as_bytes().as_slice()).bind(authority.command.command_id().get().to_string()).bind(request.swing_ordinal.map(i32::from)).fetch_optional(&mut **tx).await?;
    let ids: Vec<[u8; 16]> = request
        .operations
        .iter()
        .map(|op| match op {
            SpellItemOperation::TransformGround(r) => r.current.item_instance_id,
            SpellItemOperation::ConsumeInventory(r) => r.item_instance_id,
            SpellItemOperation::RetireContained(r) => r.item_instance_id,
            SpellItemOperation::ConsumeCorpse(r) => r.item_instance_id,
            SpellItemOperation::RemoveGround(r) => r.item_instance_id,
            SpellItemOperation::MergeInventory(r) => r.item_instance_id,
            SpellItemOperation::MintGround {
                item_instance_id, ..
            } => *item_instance_id,
            SpellItemOperation::MintInventory {
                item_instance_id, ..
            } => *item_instance_id,
        })
        .collect();
    let receipt = CommittedSpellItems {
        transaction_id: request.transaction_id,
        event_id: request.event_id,
        command: request.command,
        binding,
        cost_binding,
        item_instance_ids: ids,
    };
    if let Some(row) = previous {
        if uuid(&row.try_get::<String, _>("transaction_id")?)? != request.transaction_id
            || uuid(&row.try_get::<String, _>("event_id")?)? != request.event_id
            || row.try_get::<Vec<u8>, _>("binding")?.as_slice() != binding
            || row.try_get::<Vec<u8>, _>("cost_binding")?.as_slice() != cost_binding
        {
            return Err(SpellItemError::Rejected(
                "conflicting spell CommandRef replay",
            ));
        }
        return Ok(SpellItemTransactionOutcome::AlreadyCommitted(receipt));
    }
    new_write_verdict?;
    super::field_capability_port::validate_new_write(tx, authority, request, origin).await?;
    if matches!(origin, SpellFieldOrigin::Player(_))
        && request.operations.iter().any(|operation| {
            matches!(operation, SpellItemOperation::MintGround { definition, .. }
                if definition.field_class != SpellFieldClass::NotField)
        })
    {
        // PARTY-PVP-0: casting a field starts a PZ/logout block even without a
        // hit, but never a skull. This is after the exact-receipt replay branch
        // and in the same transaction as the charge and Ground mutations.
        let crate::foundation::RuntimeScopeRefV1::Channel { world_id, .. } =
            authority.runtime_scope()
        else {
            return Err(SpellItemError::Rejected("field caster World unavailable"));
        };
        super::pvp_state::write_deadline_in_transaction(
            tx,
            world_id,
            &super::pvp_state::PvpWriteAhead {
                character_id: crate::domain::CharacterId::from_bytes(authority.character)
                    .map_err(|_| SpellItemError::Rejected("field caster identity"))?,
                kinds: super::pvp_state::PvpDeadlineKinds {
                    logout_block: true,
                    pz_block: true,
                    ..Default::default()
                },
            },
        )
        .await
        .map_err(|error| match error {
            super::character_progression::CharacterProgressionError::Unavailable(error) => {
                SpellItemError::Durability(error)
            }
            _ => SpellItemError::Rejected("field caster lock refused"),
        })?;
    }
    let occurred_at: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM statement_timestamp())*1000)::bigint")
            .fetch_one(&mut **tx)
            .await?;
    sqlx::query("INSERT INTO game_spell_item_receipts(swing_ordinal,transaction_id,event_id,game_session_id,command_id,character_id,world_id,channel_id,ownership_generation,spell_family,spell_production_key,spell_revision,catalog_digest,binding,intent,cost,cost_binding,operation_count,occurred_at_unix_ms,caster_lease_generation,caster_placement_digest,runtime_scope_kind,instance_id) VALUES($21,encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4::text::numeric(20,0),encode($5,'hex')::uuid,encode($6,'hex')::uuid,encode($7,'hex')::uuid,$8::text::numeric(20,0),$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19::text::numeric(20,0),$20,$22,CASE WHEN $23::bytea IS NULL THEN NULL ELSE encode($23,'hex')::uuid END)")
        .bind(request.transaction_id.as_slice()).bind(request.event_id.as_slice()).bind(request.command.game_session_id().as_bytes().as_slice()).bind(request.command.command_id().get().to_string()).bind(authority.character.as_slice()).bind(authority.world.as_slice()).bind(authority.channel.as_ref().map(|value| value.as_slice())).bind(authority.ownership_generation.to_string()).bind(&request.spell.family).bind(&request.spell.production_key).bind(&request.spell.revision_ref).bind(request.catalog_digest.as_slice()).bind(binding.as_slice()).bind(&intent).bind(&cost).bind(cost_binding.as_slice()).bind(i32::try_from(request.operations.len()).map_err(|_|SpellItemError::Rejected("operation count"))?).bind(occurred_at).bind(request.caster_origin.as_ref().map(|o|o.character_lease_generation.to_string())).bind(request.caster_origin.as_ref().map(|o|o.actor.placement_identity().to_vec())).bind(request.swing_ordinal.map(i32::from)).bind(authority.scope_kind()).bind(authority.instance_bytes().as_ref().map(|value| value.as_slice())).execute(&mut **tx).await?;
    for (index, op) in request.operations.iter().enumerate() {
        apply_operation(tx, authority, request, index + 1, occurred_at, op).await?;
    }
    apply_consumed_equipment_epoch(tx, authority, request).await?;
    sqlx::query("INSERT INTO game_spell_item_audit_outbox(event_id,transaction_id,occurred_at_unix_ms,expires_at_unix_ms,envelope,envelope_sha256) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$3+7776000000,$4,$5)")
        .bind(request.event_id.as_slice()).bind(request.transaction_id.as_slice()).bind(occurred_at).bind(intent).bind(binding.as_slice()).execute(&mut **tx).await?;
    Ok(SpellItemTransactionOutcome::Applied(receipt))
}

async fn inventory_destination(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    definition: &QualifiedItemDefinition,
    quantity: u32,
    backpack: &QualifiedItemDefinition,
    overflow: bool,
) -> Result<Option<([u8; 16], u64)>> {
    let row=sqlx::query("SELECT i.item_instance_id::text,i.definition_family,i.definition_production_key,i.definition_revision_ref FROM game_item_container_slots s JOIN game_item_instances i USING(item_instance_id) WHERE s.character_id=encode($1,'hex')::uuid AND s.world_id=encode($2,'hex')::uuid AND i.lifecycle=1 FOR UPDATE OF i")
        .bind(authority.character.as_slice()).bind(authority.world.as_slice()).fetch_optional(&mut **tx).await?;
    let Some(row) = row else {
        return if overflow {
            Ok(None)
        } else {
            Err(SpellItemError::Rejected("no equipped main backpack"))
        };
    };
    if decoded_definition(&row)? != backpack.definition {
        return Err(SpellItemError::Rejected(
            "backpack Content revision mismatch",
        ));
    }
    let parent = uuid(&row.try_get::<String, _>("item_instance_id")?)?;
    // Source stack behavior must never silently allocate another slot/drop an
    // item when the actual compatible owner stack would receive it.
    if definition.stack_maximum > 1 {
        let merge:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id) WHERE e.parent_item_instance_id=encode($1,'hex')::uuid AND i.lifecycle=1 AND i.definition_family=$2 AND i.definition_production_key=$3 AND i.definition_revision_ref=$4 AND i.quantity+$5<=$6)")
            .bind(parent.as_slice()).bind(&definition.definition.family).bind(&definition.definition.production_key).bind(&definition.definition.revision_ref).bind(i64::from(quantity)).bind(i64::from(definition.stack_maximum)).fetch_one(&mut **tx).await?;
        if merge {
            return Err(SpellItemError::Rejected(
                "inventory grant requires exact existing-stack MINT line",
            ));
        }
    }
    let row=sqlx::query("SELECT count(*) AS count,COALESCE(max(placement_ordinal),0)::text AS last FROM game_item_container_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid").bind(parent.as_slice()).fetch_one(&mut **tx).await?;
    let capacity = backpack
        .container_capacity
        .ok_or(SpellItemError::Rejected("unknown backpack capacity"))?;
    if row.try_get::<i64, _>("count")? >= i64::from(capacity) {
        return if overflow {
            Ok(None)
        } else {
            Err(SpellItemError::Rejected("backpack capacity exceeded"))
        };
    }
    let next = integer(row.try_get("last")?)?
        .checked_add(1)
        .ok_or(SpellItemError::Rejected("backpack ordinal exhausted"))?;
    Ok(Some((parent, next)))
}

/// Reserve the real compatible direct backpack stack. Outputs of the same
/// definition in one source cast must first be grouped into one exact grant;
/// there is one quantity successor per actual ItemInstance per transaction.
pub async fn prepare_inventory_merge_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    definition: &QualifiedItemDefinition,
    quantity: u32,
    backpack: &QualifiedItemDefinition,
    caster_ground: &GroundPlacement,
) -> Result<Option<DurableInventoryGrantReservation>> {
    check_transaction(tx, authority).await?;
    if quantity == 0 || definition.stack_maximum <= 1 || quantity > definition.stack_maximum {
        return if quantity > 0 && definition.stack_maximum == 1 {
            Ok(None)
        } else {
            Err(SpellItemError::Rejected("invalid inventory merge amount"))
        };
    }
    if !definition.materializable
        || !definition.inventory_destination
        || !definition.movable
        || definition.content_generation_digest != authority.compatible_content_digest
        || backpack.content_generation_digest != authority.compatible_content_digest
    {
        return Err(SpellItemError::Rejected("inventory merge Content mismatch"));
    }
    let row=sqlx::query("SELECT i.item_instance_id::text,i.state_revision::text,i.quantity,e.placement_ordinal::text,e.parent_item_instance_id::text AS parent,b.definition_family AS backpack_family,b.definition_production_key AS backpack_key,b.definition_revision_ref AS backpack_revision FROM game_item_container_slots s JOIN game_item_instances b ON b.item_instance_id=s.item_instance_id JOIN game_item_container_entries e ON e.parent_item_instance_id=b.item_instance_id JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id WHERE s.character_id=encode($1,'hex')::uuid AND s.world_id=encode($2,'hex')::uuid AND e.character_id=s.character_id AND i.world_id=s.world_id AND b.lifecycle=1 AND i.lifecycle=1 AND i.definition_family=$3 AND i.definition_production_key=$4 AND i.definition_revision_ref=$5 AND i.quantity<$7 AND $6::bigint>0 ORDER BY e.placement_ordinal LIMIT 1 FOR UPDATE OF b,i")
        .bind(authority.character.as_slice()).bind(authority.world.as_slice()).bind(&definition.definition.family).bind(&definition.definition.production_key).bind(&definition.definition.revision_ref).bind(i64::from(quantity)).bind(i64::from(definition.stack_maximum)).fetch_optional(&mut **tx).await?;
    let Some(row) = row else { return Ok(None) };
    if row.try_get::<String, _>("backpack_family")? != backpack.definition.family
        || row.try_get::<String, _>("backpack_key")? != backpack.definition.production_key
        || row.try_get::<String, _>("backpack_revision")? != backpack.definition.revision_ref
    {
        return Err(SpellItemError::Rejected(
            "actual inventory merge backpack changed",
        ));
    }
    let before = u32::try_from(row.try_get::<i64, _>("quantity")?)
        .map_err(|_| SpellItemError::Rejected("corrupt inventory quantity"))?;
    Ok(Some(DurableInventoryGrantReservation {
        item_instance_id: uuid(&row.try_get::<String, _>("item_instance_id")?)?,
        definition: definition.clone(),
        state_revision: integer(row.try_get("state_revision")?)?,
        quantity_before: before,
        quantity_after: before
            .checked_add(quantity.min(definition.stack_maximum - before))
            .ok_or(SpellItemError::Rejected(
                "inventory merge quantity overflow",
            ))?,
        parent: uuid(&row.try_get::<String, _>("parent")?)?,
        placement_ordinal: integer(row.try_get("placement_ordinal")?)?,
        caster_ground: caster_ground.clone(),
    }))
}

/// Resolve all compatible direct-backpack stacks in source inventory order.
/// The remaining quantity is explicit; callers must mint it, never discard it.
/// One reservation per instance permits a single exact quantity successor even
/// when a cast produces two equal food items.
pub async fn prepare_inventory_merges_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    definition: &QualifiedItemDefinition,
    quantity: u32,
    backpack: &QualifiedItemDefinition,
    caster_ground: &GroundPlacement,
) -> Result<(Vec<DurableInventoryGrantReservation>, u32)> {
    check_transaction(tx, authority).await?;
    if quantity == 0
        || quantity > 50_000
        || definition.stack_maximum == 0
        || definition.stack_maximum > 100
        || !definition.materializable
        || !definition.inventory_destination
        || !definition.movable
        || definition.content_generation_digest != authority.compatible_content_digest
        || backpack.content_generation_digest != authority.compatible_content_digest
    {
        return Err(SpellItemError::Rejected("invalid bounded inventory grant"));
    }
    if definition.stack_maximum == 1 {
        return Ok((Vec::new(), quantity));
    }
    let rows=sqlx::query("SELECT i.item_instance_id::text,i.state_revision::text,i.quantity,e.placement_ordinal::text,e.parent_item_instance_id::text AS parent,b.definition_family AS backpack_family,b.definition_production_key AS backpack_key,b.definition_revision_ref AS backpack_revision FROM game_item_container_slots s JOIN game_item_instances b ON b.item_instance_id=s.item_instance_id JOIN game_item_container_entries e ON e.parent_item_instance_id=b.item_instance_id JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id WHERE s.character_id=encode($1,'hex')::uuid AND s.world_id=encode($2,'hex')::uuid AND e.character_id=s.character_id AND i.world_id=s.world_id AND b.lifecycle=1 AND i.lifecycle=1 AND i.definition_family=$3 AND i.definition_production_key=$4 AND i.definition_revision_ref=$5 AND i.quantity<$6 ORDER BY e.placement_ordinal LIMIT 501 FOR UPDATE OF b,i")
        .bind(authority.character.as_slice()).bind(authority.world.as_slice())
        .bind(&definition.definition.family).bind(&definition.definition.production_key)
        .bind(&definition.definition.revision_ref).bind(i64::from(definition.stack_maximum))
        .fetch_all(&mut **tx).await?;
    if rows.len() > 500 {
        return Err(SpellItemError::Rejected("inventory grant work bound"));
    }
    let mut remaining = quantity;
    let mut reservations = Vec::new();
    for row in rows {
        if row.try_get::<String, _>("backpack_family")? != backpack.definition.family
            || row.try_get::<String, _>("backpack_key")? != backpack.definition.production_key
            || row.try_get::<String, _>("backpack_revision")? != backpack.definition.revision_ref
        {
            return Err(SpellItemError::Rejected(
                "actual inventory grant backpack changed",
            ));
        }
        let before = u32::try_from(row.try_get::<i64, _>("quantity")?)
            .map_err(|_| SpellItemError::Rejected("corrupt inventory quantity"))?;
        if before == 0 || before >= definition.stack_maximum {
            return Err(SpellItemError::Rejected("invalid live inventory stack"));
        }
        if remaining == 0 {
            continue;
        }
        let granted = remaining.min(definition.stack_maximum - before);
        reservations.push(DurableInventoryGrantReservation {
            item_instance_id: uuid(&row.try_get::<String, _>("item_instance_id")?)?,
            definition: definition.clone(),
            state_revision: integer(row.try_get("state_revision")?)?,
            quantity_before: before,
            quantity_after: before + granted,
            parent: uuid(&row.try_get::<String, _>("parent")?)?,
            placement_ordinal: integer(row.try_get("placement_ordinal")?)?,
            caster_ground: caster_ground.clone(),
        });
        remaining -= granted;
    }
    Ok((reservations, remaining))
}

async fn apply_operation(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    request: &SpellItemTransactionRequest,
    ordinal: usize,
    occurred_at: i64,
    operation: &SpellItemOperation,
) -> Result<()> {
    if matches!(
        operation,
        SpellItemOperation::ConsumeInventory(_) | SpellItemOperation::RetireContained(_)
    ) {
        return apply_consumption_operation(tx, authority, request, ordinal, operation).await;
    }
    let destination = if let SpellItemOperation::MergeInventory(r) = operation {
        Some((r.parent, r.placement_ordinal))
    } else if let SpellItemOperation::MintInventory {
        definition,
        quantity,
        backpack,
        allow_ground_overflow,
        ..
    } = operation
    {
        inventory_destination(
            tx,
            authority,
            definition,
            *quantity,
            backpack,
            *allow_ground_overflow,
        )
        .await?
    } else {
        None
    };
    let (
        kind,
        item,
        definition,
        quantity_before,
        quantity_after,
        revision,
        stack,
        placement,
        content_digest,
        blocks_movement,
        blocks_projectile,
        lifetime,
    ) = match operation {
        SpellItemOperation::TransformGround(_)
        | SpellItemOperation::ConsumeInventory(_)
        | SpellItemOperation::RetireContained(_) => {
            return Err(SpellItemError::Rejected(
                "consumption must use its exact source owner route",
            ));
        }
        SpellItemOperation::MergeInventory(r) => (
            4,
            r.item_instance_id,
            &r.definition.definition,
            r.quantity_before,
            r.quantity_after,
            r.state_revision,
            None,
            &r.caster_ground,
            r.definition.content_generation_digest,
            false,
            false,
            None,
        ),
        SpellItemOperation::MintGround {
            item_instance_id,
            definition,
            quantity,
            placement,
            lifetime_millis,
            blocks_movement,
            blocks_projectile,
            ..
        } => (
            1i16,
            *item_instance_id,
            &definition.definition,
            0,
            *quantity,
            0,
            None,
            placement,
            definition.content_generation_digest,
            *blocks_movement,
            *blocks_projectile,
            *lifetime_millis,
        ),
        SpellItemOperation::ConsumeCorpse(r) => (
            3i16,
            r.item_instance_id,
            &r.definition,
            r.quantity,
            0,
            r.state_revision,
            Some(r.top_down_ordinal),
            &r.placement,
            authority.compatible_content_digest,
            false,
            false,
            None,
        ),
        SpellItemOperation::RemoveGround(r) => (
            2i16,
            r.item_instance_id,
            &r.definition,
            r.quantity,
            0,
            r.state_revision,
            Some(r.top_down_ordinal),
            &r.placement,
            authority.compatible_content_digest,
            false,
            false,
            None,
        ),
        SpellItemOperation::MintInventory {
            item_instance_id,
            definition,
            quantity,
            overflow_placement,
            ..
        } => (
            1,
            *item_instance_id,
            &definition.definition,
            0,
            *quantity,
            0,
            None,
            overflow_placement,
            definition.content_generation_digest,
            false,
            false,
            None,
        ),
    };
    if !item_definition_valid(definition) {
        return Err(SpellItemError::Rejected("unqualified Item identity"));
    }
    let expires = lifetime
        .map(|value| {
            occurred_at
                .checked_add(i64::from(value))
                .ok_or(SpellItemError::Rejected("field deadline overflow"))
        })
        .transpose()?;
    if let SpellItemOperation::MergeInventory(r) = operation {
        let valid:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) JOIN game_item_container_slots s ON s.item_instance_id=e.parent_item_instance_id WHERE i.item_instance_id=encode($1,'hex')::uuid AND i.world_id=encode($2,'hex')::uuid AND i.lifecycle=1 AND i.state_revision=$3::text::numeric(20,0) AND i.quantity=$4 AND i.definition_family=$5 AND i.definition_production_key=$6 AND i.definition_revision_ref=$7 AND e.character_id=encode($8,'hex')::uuid AND e.parent_item_instance_id=encode($9,'hex')::uuid AND e.placement_ordinal=$10::text::numeric(20,0) AND s.character_id=e.character_id)")
            .bind(item.as_slice()).bind(authority.world.as_slice()).bind(revision.to_string()).bind(i64::from(quantity_before)).bind(&definition.family).bind(&definition.production_key).bind(&definition.revision_ref).bind(authority.character.as_slice()).bind(r.parent.as_slice()).bind(r.placement_ordinal.to_string()).fetch_one(&mut **tx).await?;
        if !valid {
            return Err(SpellItemError::Rejected(
                "reserved existing stack/custody changed",
            ));
        }
    } else if kind != 1 {
        let target = SpellGroundTarget {
            item_profile_source: None,
            spatial_position: placement.spatial_position.clone(),
            map_revision: placement.map_revision.clone(),
            content_revision: placement.content_revision.clone(),
            placement_context: placement.native_room_placement_context.clone(),
        };
        let rows = locked_tile_rows(tx, authority, &target).await?;
        let index = rows
            .iter()
            .position(|row| {
                row.try_get::<String, _>("item_instance_id")
                    .ok()
                    .and_then(|s| uuid(&s).ok())
                    == Some(item)
            })
            .ok_or(SpellItemError::Rejected("reserved item left its Ground"))?;
        let row = &rows[index];
        if decoded_definition(row)? != *definition
            || decoded_placement(row)? != *placement
            || integer(row.try_get("state_revision")?)? != revision
            || Some(integer(row.try_get("stack_ordinal")?)?) != stack
            || row.try_get::<i64, _>("quantity")? != i64::from(quantity_before)
        {
            return Err(SpellItemError::Rejected(
                "reserved item state or exact custody changed",
            ));
        }
        if let SpellItemOperation::ConsumeCorpse(reservation) = operation
            && (index != 0
                || !row.try_get::<bool, _>("corpse")?
                || uuid(&row.try_get::<String, _>("minted_transaction_id")?)?
                    != reservation.mint_transaction_id)
        {
            return Err(SpellItemError::Rejected(
                "reserved corpse is no longer the exact top corpse",
            ));
        }
        let children:i64=sqlx::query_scalar("SELECT count(*) FROM game_item_corpse_container_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid").bind(item.as_slice()).fetch_one(&mut **tx).await?;
        if children != 0 {
            return Err(SpellItemError::Rejected(
                "item owns unretired corpse entries",
            ));
        }
    }
    apply_physical_item_line(
        tx,
        PhysicalItemOwner::Player(authority),
        PhysicalItemCause::Player(request),
        ordinal,
        occurred_at,
        operation,
        kind,
        item,
        definition,
        quantity_before,
        quantity_after,
        revision,
        stack,
        placement,
        content_digest,
        blocks_movement,
        blocks_projectile,
        expires,
        destination,
    )
    .await
}

/// Historical source integrity only. This cannot grant current gameplay,
/// session, scope, Content or recovery authority.
pub async fn verify_spell_item_chain(
    tx: &mut Transaction<'_, Postgres>,
) -> std::result::Result<(), DurabilityError> {
    let corrupt:bool=sqlx::query_scalar(concat!(include_str!("spell_item_transaction/source_move_history.sql"),r#"
      SELECT EXISTS(
        SELECT 1 FROM game_spell_item_receipts r
        LEFT JOIN game_spell_item_audit_outbox a USING(transaction_id)
        WHERE r.binding<>sha256(r.intent) OR r.cost_binding<>sha256(r.cost)
           OR a.event_id IS DISTINCT FROM r.event_id OR a.envelope IS DISTINCT FROM r.intent
           OR a.envelope_sha256 IS DISTINCT FROM r.binding OR a.created_xact_id IS DISTINCT FROM r.created_xact_id
           OR a.occurred_at_unix_ms IS DISTINCT FROM r.occurred_at_unix_ms
           OR (SELECT count(*) FROM game_spell_item_lines l WHERE l.transaction_id=r.transaction_id)<>r.operation_count
        UNION ALL
        SELECT 1 FROM game_spell_item_lines l
        LEFT JOIN game_spell_item_receipts r USING(transaction_id)
        LEFT JOIN game_item_instances i USING(item_instance_id)
        WHERE r.transaction_id IS NULL OR i.item_instance_id IS NULL
           OR l.created_xact_id<>r.created_xact_id OR l.ordinal>r.operation_count
           OR (l.world_id,l.channel_id)<>(r.world_id,r.channel_id)
           OR ((l.definition_family,l.definition_production_key,l.definition_revision)<>(i.definition_family,i.definition_production_key,i.definition_revision_ref)
               AND NOT EXISTS(SELECT 1 FROM game_spell_item_temporal_schedules p
                 JOIN game_spell_item_temporal_receipts t USING(item_instance_id)
                 JOIN game_spell_item_temporal_before b USING(transaction_id)
                 JOIN game_spell_item_temporal_audit a USING(transaction_id)
                 WHERE p.item_instance_id=i.item_instance_id AND p.target_family IS NOT NULL
                   AND (p.definition_family,p.definition_production_key,p.definition_revision)=(l.definition_family,l.definition_production_key,l.definition_revision)
                   AND (p.target_family,p.target_production_key,p.target_revision)=(i.definition_family,i.definition_production_key,i.definition_revision_ref)
                   AND b.item_instance_id=i.item_instance_id AND b.created_xact_id=t.created_xact_id
                   AND a.created_xact_id=t.created_xact_id AND a.envelope_sha256=sha256(a.envelope)
                   AND convert_from(a.envelope,'UTF8')::jsonb=jsonb_build_object('receipt',to_jsonb(t),'schedule',to_jsonb(p)))
               AND NOT EXISTS(SELECT 1 FROM game_spell_field_temporal_schedules p
                 JOIN game_spell_field_temporal_receipts t ON t.item_instance_id=p.item_instance_id AND t.source_stage=p.source_stage
                 JOIN game_spell_field_temporal_before b USING(transaction_id)
                 JOIN game_spell_field_temporal_audit a USING(transaction_id)
                 WHERE p.item_instance_id=i.item_instance_id AND p.source_transaction_id=i.minted_transaction_id
                   AND p.target_family IS NOT NULL
                   AND (p.target_family,p.target_production_key,p.target_revision)=(i.definition_family,i.definition_production_key,i.definition_revision_ref)
                   AND b.item_instance_id=i.item_instance_id AND b.created_xact_id=t.created_xact_id
                   AND a.created_xact_id=t.created_xact_id AND a.envelope_sha256=sha256(a.envelope)
                   AND convert_from(a.envelope,'UTF8')::jsonb=jsonb_build_object('receipt',game_spell_field_temporal_receipt_json(t),'schedule',to_jsonb(p))) AND NOT EXISTS(SELECT 1 FROM source_move_current p WHERE p.item_instance_id=l.item_instance_id AND l.transaction_id=ANY(p.transactions)))
           OR (l.operation_kind=7 AND NOT EXISTS(SELECT 1 FROM source_move_current p WHERE p.item_instance_id=l.item_instance_id AND l.transaction_id=ANY(p.transactions)))
           OR (l.operation_kind=1 AND i.minted_transaction_id<>l.transaction_id)
           OR (l.operation_kind IN(2,3,6) AND (i.lifecycle<>2 OR i.last_transaction_id<>l.transaction_id OR i.quantity<>0
               OR i.state_revision<>l.state_revision_before+1
               OR EXISTS(SELECT 1 FROM game_item_ground_locations g WHERE g.item_instance_id=i.item_instance_id)))
           OR (l.operation_kind IN(4,5) AND (i.state_revision<l.state_revision_before+1
               OR NOT EXISTS(SELECT 1 FROM game_item_transfer_quantity_evidence q WHERE q.transaction_id=l.transaction_id
                 AND q.item_instance_id=l.item_instance_id AND q.quantity_before=l.quantity_before)
               OR (i.last_transaction_id=l.transaction_id AND (i.quantity<>l.quantity_after
                 OR i.state_revision<>l.state_revision_before+1 OR i.lifecycle<>CASE WHEN l.quantity_after=0 THEN 2 ELSE 1 END))))
           OR (l.operation_kind IN(5,6) AND NOT EXISTS(SELECT 1 FROM game_spell_item_source_custody c
               WHERE c.transaction_id=l.transaction_id AND c.item_instance_id=l.item_instance_id AND c.quantity_before=l.quantity_before
                 AND c.state_revision_before=l.state_revision_before AND c.source_parent IS NOT DISTINCT FROM l.source_parent_item_instance_id
                 AND c.source_ordinal IS NOT DISTINCT FROM l.source_placement_ordinal AND c.source_slot IS NOT DISTINCT FROM l.source_equipment_slot
                 AND c.created_xact_id=l.created_xact_id))
           OR (l.operation_kind=5 AND l.quantity_after=0 AND (i.lifecycle<>2 OR i.last_transaction_id<>l.transaction_id
                 OR i.quantity<>0 OR i.state_revision<>l.state_revision_before+1))
           OR (l.operation_kind=3 AND NOT EXISTS(SELECT 1 FROM game_item_mint_receipts m WHERE m.item_instance_id=l.item_instance_id AND m.loot_purpose_key='CORPSE_MATERIALIZATION'))
        UNION ALL
        SELECT 1 FROM game_spell_equipment_consumptions c
        JOIN game_spell_item_receipts r USING(transaction_id)
        LEFT JOIN game_character_equipment_state s ON s.character_id=c.character_id
        WHERE c.created_xact_id<>r.created_xact_id OR c.character_id<>r.character_id
          OR s.character_id IS NULL OR s.revision<c.revision_after
          OR (s.last_transaction_id=c.transaction_id AND (s.revision<>c.revision_after OR s.combat_mode IS DISTINCT FROM c.combat_mode))
          OR NOT EXISTS(SELECT 1 FROM game_spell_item_lines l WHERE l.transaction_id=c.transaction_id AND l.operation_kind=5
               AND l.source_equipment_slot IS NOT NULL AND l.source_equipment_revision=c.revision_before AND l.created_xact_id=c.created_xact_id)
        UNION ALL
        SELECT 1 FROM game_spell_item_expiry_receipts e
        LEFT JOIN game_spell_item_lines l ON l.transaction_id=e.source_transaction_id AND l.ordinal=e.source_ordinal
        LEFT JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id
        WHERE l.operation_kind IS DISTINCT FROM 1 OR l.item_instance_id IS DISTINCT FROM e.item_instance_id
          OR l.expires_at_unix_ms IS DISTINCT FROM e.expires_at_unix_ms OR e.occurred_at_unix_ms<e.expires_at_unix_ms
          OR i.lifecycle IS DISTINCT FROM 2 OR i.quantity IS DISTINCT FROM 0 OR i.last_transaction_id IS DISTINCT FROM e.transaction_id
          OR i.state_revision IS DISTINCT FROM e.state_revision_before+1
          OR EXISTS(SELECT 1 FROM game_item_ground_locations g WHERE g.item_instance_id=e.item_instance_id)
        UNION ALL
        SELECT 1 FROM game_spell_field_temporal_receipts t
        LEFT JOIN game_spell_field_temporal_schedules p ON p.item_instance_id=t.item_instance_id AND p.source_stage=t.source_stage
        LEFT JOIN game_spell_field_temporal_before b USING(transaction_id)
        LEFT JOIN game_spell_field_temporal_audit a USING(transaction_id)
        WHERE p.item_instance_id IS NULL OR b.item_instance_id IS DISTINCT FROM t.item_instance_id
          OR b.state_revision_before IS DISTINCT FROM t.state_revision_before OR b.quantity_before IS DISTINCT FROM t.quantity_before
          OR (b.definition_family,b.definition_production_key,b.definition_revision) IS DISTINCT FROM (p.definition_family,p.definition_production_key,p.definition_revision)
          OR b.created_xact_id IS DISTINCT FROM t.created_xact_id OR a.created_xact_id IS DISTINCT FROM t.created_xact_id
          OR a.event_id IS DISTINCT FROM t.event_id OR a.envelope_sha256 IS DISTINCT FROM sha256(a.envelope)
          OR t.occurred_at_unix_ms<p.expires_at_unix_ms
          OR convert_from(a.envelope,'UTF8')::jsonb IS DISTINCT FROM jsonb_build_object('receipt',game_spell_field_temporal_receipt_json(t),'schedule',to_jsonb(p))
        UNION ALL
        SELECT 1 FROM game_spell_companion_acquisition_receipts c
        LEFT JOIN game_spell_item_receipts r USING(transaction_id)
        LEFT JOIN game_spell_item_lines l ON l.transaction_id=c.transaction_id AND l.operation_kind=3
        WHERE c.created_xact_id IS DISTINCT FROM r.created_xact_id OR l.created_xact_id IS DISTINCT FROM c.created_xact_id
          OR l.item_instance_id IS DISTINCT FROM c.corpse_item_instance_id OR l.state_revision_before IS DISTINCT FROM c.corpse_state_revision
          OR (r.world_id,r.channel_id,r.ownership_generation,r.character_id,r.game_session_id)
              IS DISTINCT FROM (c.world_id,c.channel_id,c.ownership_generation,c.master_character_id,c.master_game_session_id)
          OR (convert_from(r.intent,'UTF8')::jsonb)->'companion' IS DISTINCT FROM c.binding_json
      )
    "#)).fetch_one(&mut **tx).await?;
    if corrupt {
        return Err(DurabilityError::InvalidStoredState);
    }
    let mut cursor = String::from("00000000-0000-0000-0000-000000000000");
    loop {
        let rows=sqlx::query("SELECT transaction_id::text,cause_kind,cost,intent,binding,cost_binding FROM game_spell_item_receipts WHERE transaction_id>$1::uuid ORDER BY game_spell_item_receipts.transaction_id LIMIT 256")
        .bind(&cursor).fetch_all(&mut **tx).await?;
        if rows.is_empty() {
            break;
        }
        for row in rows {
            cursor = row.try_get("transaction_id")?;
            let intent: serde_json::Value =
                serde_json::from_slice(&row.try_get::<Vec<u8>, _>("intent")?)
                    .map_err(|_| DurabilityError::InvalidStoredState)?;
            let cause: i16 = row.try_get("cause_kind")?;
            let bytes: Option<Vec<u8>> = row.try_get("cost")?;
            let world_retirement = match cause {
                5 => Some(include_str!("spell_item_transaction/feroxa_history.sql")),
                7 => Some("SELECT game_server_save_retirement_history($1::uuid)"),
                _ => None,
            };
            if let Some(history) = world_retirement {
                let proven: bool = sqlx::query_scalar(history)
                    .bind(&cursor)
                    .fetch_one(&mut **tx)
                    .await?;
                if !proven {
                    return Err(DurabilityError::InvalidStoredState);
                }
                continue;
            }
            if cause != 0 {
                let schema = match cause {
                    1 => "OTERYN_CREATURE_GROUND_CAUSE/v1",
                    2 => "OTERYN_ENCOUNTER_GROUND_CAUSE/v2",
                    3 => "OTERYN_CREATURE_EVENT_GROUND_CAUSE/v1",
                    4 => "OTERYN_REGISTERED_GLOBAL_GROUND_CAUSE/v1",
                    6 => "OTERYN_SOURCE_GROUND_STEP/v1",
                    _ => return Err(DurabilityError::InvalidStoredState),
                };
                if bytes.is_some()
                    || row.try_get::<Option<Vec<u8>>, _>("cost_binding")?.is_some()
                    || intent.get("schema").and_then(serde_json::Value::as_str) != Some(schema)
                    || ["cost", "player", "caster_origin"]
                        .iter()
                        .any(|key| intent.get(*key) != Some(&serde_json::Value::Null))
                {
                    return Err(DurabilityError::InvalidStoredState);
                }
                // Source receipts have already passed the complete source,
                // line, custody and audit query above. They carry no Player
                // resource debit and cannot be decoded as a CastCostBinding.
                continue;
            }
            let bytes = bytes.ok_or(DurabilityError::InvalidStoredState)?;
            let value: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|_| DurabilityError::InvalidStoredState)?;
            let number = |key: &str| {
                value
                    .get(key)
                    .and_then(|v| v.as_u64())
                    .ok_or(DurabilityError::InvalidStoredState)
            };
            let digest = |key: &str| -> std::result::Result<[u8; 32], DurabilityError> {
                let bytes: Vec<u8> = serde_json::from_value(
                    value
                        .get(key)
                        .cloned()
                        .ok_or(DurabilityError::InvalidStoredState)?,
                )
                .map_err(|_| DurabilityError::InvalidStoredState)?;
                bytes
                    .try_into()
                    .map_err(|_| DurabilityError::InvalidStoredState)
            };
            let cooldowns = |key: &str| {
                serde_json::from_value(
                    value
                        .get(key)
                        .cloned()
                        .ok_or(DurabilityError::InvalidStoredState)?,
                )
                .map_err(|_| DurabilityError::InvalidStoredState)
            };
            let cost = CastCostBinding {
                vitals_revision_before: number("before_revision")?,
                vitals_revision_after: number("after_revision")?,
                mana_before: u32::try_from(number("mana_before")?)
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                mana_after: u32::try_from(number("mana_after")?)
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                soul_before: u32::try_from(number("soul_before")?)
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                soul_after: u32::try_from(number("soul_after")?)
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                cooldowns_before: cooldowns("cooldowns_before")?,
                cooldowns_after: cooldowns("cooldowns_after")?,
                caster_digest_before: digest("caster_before")?,
                caster_digest_after: digest("caster_after")?,
            };
            if encode_cast_cost(&cost).map_err(|_| DurabilityError::InvalidStoredState)? != bytes {
                return Err(DurabilityError::InvalidStoredState);
            }
            let intent_cost: Vec<u8> = serde_json::from_value(
                intent
                    .get("cost")
                    .cloned()
                    .ok_or(DurabilityError::InvalidStoredState)?,
            )
            .map_err(|_| DurabilityError::InvalidStoredState)?;
            if intent_cost != bytes {
                return Err(DurabilityError::InvalidStoredState);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "spell_item_transaction/tests/cast_cost.rs"]
mod tests;

async fn apply_consumption_operation(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    request: &SpellItemTransactionRequest,
    ordinal: usize,
    operation: &SpellItemOperation,
) -> Result<()> {
    let (
        kind,
        id,
        definition,
        before,
        after,
        revision,
        placement,
        parent,
        parent_ordinal,
        slot,
        equipment_revision,
        root,
        corpse_entry,
    ) = match operation {
        SpellItemOperation::ConsumeInventory(r) => {
            let (parent, parent_ordinal, slot, equipment_revision) = match r.custody {
                InventoryCustody::Container { parent, ordinal } => {
                    (Some(parent), Some(ordinal), None, None)
                }
                InventoryCustody::Equipment {
                    slot,
                    equipment_revision,
                } => (None, None, Some(slot), Some(equipment_revision)),
            };
            (
                5i16,
                r.item_instance_id,
                &r.definition.definition,
                r.quantity_before,
                r.quantity_after,
                r.state_revision,
                &r.caster_ground,
                parent,
                parent_ordinal,
                slot,
                equipment_revision,
                None,
                None,
            )
        }
        SpellItemOperation::RetireContained(r) => (
            6i16,
            r.item_instance_id,
            &r.definition,
            r.quantity,
            0,
            r.state_revision,
            &r.root_placement,
            Some(r.parent),
            Some(r.ordinal),
            None,
            None,
            Some(r.root),
            Some(r.corpse_entry),
        ),
        _ => return Err(SpellItemError::Rejected("wrong consumption route")),
    };
    if authority.instance_bytes().is_some() && (kind != 5 || request.swing_ordinal.is_none()) {
        return Err(SpellItemError::Rejected(
            "Instance consumption requires one ranged projectile",
        ));
    }
    let row=sqlx::query("SELECT definition_family,definition_production_key,definition_revision_ref,quantity,state_revision::text,lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid FOR UPDATE")
        .bind(id.as_slice()).bind(authority.world.as_slice()).fetch_optional(&mut **tx).await?
        .ok_or(SpellItemError::Rejected("source consumption ItemInstance missing"))?;
    if decoded_definition(&row)? != *definition
        || row.try_get::<i16, _>("lifecycle")? != 1
        || row.try_get::<i64, _>("quantity")? != i64::from(before)
        || integer(row.try_get("state_revision")?)? != revision
    {
        return Err(SpellItemError::Rejected(
            "source consumption ItemInstance changed",
        ));
    }
    if after == 0 {
        let has_children:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_item_container_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid UNION ALL SELECT 1 FROM game_item_corpse_container_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid)")
            .bind(id.as_slice()).fetch_one(&mut **tx).await?;
        if has_children {
            return Err(SpellItemError::Rejected(
                "retirement requires complete deepest-first contents plan",
            ));
        }
    }
    // The Item BEFORE UPDATE trigger captures actual OLD custody itself.
    // Payloads cannot fabricate a parent or slot in lieu of that evidence.
    sqlx::query("INSERT INTO game_spell_item_lines(transaction_id,ordinal,operation_kind,item_instance_id,definition_family,definition_production_key,definition_revision,quantity_before,quantity_after,state_revision_before,world_id,channel_id,spatial_position,map_revision,content_revision,placement_context,content_generation_digest,immovable_block_solid,source_parent_item_instance_id,source_placement_ordinal,source_equipment_slot,source_equipment_revision,source_corpse_root,source_entry_is_corpse,runtime_scope_kind,instance_id) VALUES(encode($1,'hex')::uuid,$2,$3,encode($4,'hex')::uuid,$5,$6,$7,$8,$9,$10::text::numeric(20,0),encode($11,'hex')::uuid,encode($12,'hex')::uuid,$13,$14,$15,$16,$17,false,CASE WHEN $18::bytea IS NULL THEN NULL ELSE encode($18,'hex')::uuid END,$19::text::numeric(20,0),$20,$21::text::numeric(20,0),CASE WHEN $22::bytea IS NULL THEN NULL ELSE encode($22,'hex')::uuid END,$23,$24,CASE WHEN $25::bytea IS NULL THEN NULL ELSE encode($25,'hex')::uuid END)")
        .bind(request.transaction_id.as_slice()).bind(i32::try_from(ordinal).map_err(|_|SpellItemError::Rejected("line work bound"))?)
        .bind(kind).bind(id.as_slice()).bind(&definition.family).bind(&definition.production_key).bind(&definition.revision_ref)
        .bind(i64::from(before)).bind(i64::from(after)).bind(revision.to_string()).bind(authority.world.as_slice()).bind(authority.channel.as_ref().map(|value|value.as_slice()))
        .bind(&placement.spatial_position).bind(&placement.map_revision).bind(&placement.content_revision).bind(&placement.native_room_placement_context)
        .bind(authority.compatible_content_digest.as_slice()).bind(parent.as_ref().map(|v|v.as_slice())).bind(parent_ordinal.map(|v|v.to_string()))
        .bind(slot.map(i16::from)).bind(equipment_revision.map(|v|v.to_string())).bind(root.as_ref().map(|v|v.as_slice())).bind(corpse_entry).bind(authority.scope_kind()).bind(authority.instance_bytes().as_ref().map(|value|value.as_slice()))
        .execute(&mut **tx).await?;
    let changed=sqlx::query("UPDATE game_item_instances SET quantity=$1,lifecycle=$2,last_transaction_id=encode($3,'hex')::uuid WHERE item_instance_id=encode($4,'hex')::uuid AND lifecycle=1 AND quantity=$5 AND state_revision=$6::text::numeric(20,0)")
        .bind(i64::from(after)).bind(if after==0{2i16}else{1i16}).bind(request.transaction_id.as_slice())
        .bind(id.as_slice()).bind(i64::from(before)).bind(revision.to_string()).execute(&mut **tx).await?;
    if changed.rows_affected() != 1 {
        return Err(SpellItemError::Rejected(
            "source consumption compare/update failed",
        ));
    }
    if after == 0 {
        let changed = if let Some(slot) = slot {
            sqlx::query("DELETE FROM game_character_equipment_slots WHERE item_instance_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid AND slot=$3")
                .bind(id.as_slice()).bind(authority.character.as_slice()).bind(i16::from(slot)).execute(&mut **tx).await?
        } else if corpse_entry == Some(true) {
            sqlx::query("DELETE FROM game_item_corpse_container_entries WHERE item_instance_id=encode($1,'hex')::uuid AND parent_item_instance_id=encode($2,'hex')::uuid AND placement_ordinal=$3::text::numeric(20,0)")
                .bind(id.as_slice()).bind(parent.ok_or(SpellItemError::Rejected("missing corpse parent"))?.as_slice())
                .bind(parent_ordinal.ok_or(SpellItemError::Rejected("missing corpse ordinal"))?.to_string()).execute(&mut **tx).await?
        } else if kind == 5 && sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid)").bind(id.as_slice()).fetch_one(&mut **tx).await? {
            sqlx::query("DELETE FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid AND parent_item_instance_id=encode($2,'hex')::uuid AND placement_ordinal=$3::text::numeric(20,0)")
                .bind(id.as_slice()).bind(parent.ok_or(SpellItemError::Rejected("missing quiver parent"))?.as_slice())
                .bind(parent_ordinal.ok_or(SpellItemError::Rejected("missing quiver ordinal"))?.to_string()).execute(&mut **tx).await?
        } else {
            sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid AND parent_item_instance_id=encode($2,'hex')::uuid AND placement_ordinal=$3::text::numeric(20,0)")
                .bind(id.as_slice()).bind(parent.ok_or(SpellItemError::Rejected("missing container parent"))?.as_slice())
                .bind(parent_ordinal.ok_or(SpellItemError::Rejected("missing container ordinal"))?.to_string()).execute(&mut **tx).await?
        };
        if changed.rows_affected() != 1 {
            return Err(SpellItemError::Rejected(
                "source consumption exact custody disappeared",
            ));
        }
    }
    Ok(())
}

async fn apply_consumed_equipment_epoch(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    request: &SpellItemTransactionRequest,
) -> Result<()> {
    let revisions: std::collections::BTreeSet<u64> = request
        .operations
        .iter()
        .filter_map(|op| match op {
            SpellItemOperation::ConsumeInventory(r) => match r.custody {
                InventoryCustody::Equipment {
                    equipment_revision, ..
                } => Some(equipment_revision),
                _ => None,
            },
            _ => None,
        })
        .collect();
    if revisions.is_empty() {
        return Ok(());
    }
    if revisions.len() != 1 {
        return Err(SpellItemError::Rejected(
            "inconsistent actual equipment source epochs",
        ));
    }
    let before = *revisions
        .first()
        .ok_or(SpellItemError::Rejected("missing equipment epoch"))?;
    let after = before
        .checked_add(1)
        .ok_or(SpellItemError::Rejected("equipment epoch exhausted"))?;
    let row=sqlx::query("SELECT revision::text,combat_mode FROM game_character_equipment_state WHERE character_id=encode($1,'hex')::uuid FOR UPDATE")
        .bind(authority.character.as_slice()).fetch_optional(&mut **tx).await?.ok_or(SpellItemError::Rejected("actual equipment state absent"))?;
    if integer(row.try_get("revision")?)? != before {
        return Err(SpellItemError::Rejected("actual equipment epoch changed"));
    }
    let mode: Option<i16> = row.try_get("combat_mode")?;
    sqlx::query("INSERT INTO game_spell_equipment_consumptions(transaction_id,character_id,revision_before,revision_after,combat_mode) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric(20,0),$4::text::numeric(20,0),$5)")
        .bind(request.transaction_id.as_slice()).bind(authority.character.as_slice()).bind(before.to_string()).bind(after.to_string()).bind(mode).execute(&mut **tx).await?;
    let changed=sqlx::query("UPDATE game_character_equipment_state SET revision=$1::text::numeric(20,0),last_transaction_id=encode($2,'hex')::uuid WHERE character_id=encode($3,'hex')::uuid AND revision=$4::text::numeric(20,0)")
        .bind(after.to_string()).bind(request.transaction_id.as_slice()).bind(authority.character.as_slice()).bind(before.to_string()).execute(&mut **tx).await?;
    if changed.rows_affected() != 1 {
        return Err(SpellItemError::Rejected(
            "equipment consumption epoch compare/update failed",
        ));
    }
    Ok(())
}

/// Existing real custody rows only. The root and every visited ItemInstance
/// stay locked; all corpse-entry writers share its Channel scope lock (0042).
async fn prepare_contained_retirements(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    root: [u8; 16],
    placement: &GroundPlacement,
) -> Result<Vec<DurableContainedRetirement>> {
    check_transaction(tx, authority).await?;
    let mut pending = std::collections::VecDeque::from([(root, 0u16)]);
    let mut seen = std::collections::BTreeSet::from([root]);
    let mut result = Vec::new();
    while let Some((parent, depth)) = pending.pop_front() {
        let rows=sqlx::query("SELECT item_instance_id::text,parent_item_instance_id::text,placement_ordinal::text,corpse_entry FROM (SELECT item_instance_id,parent_item_instance_id,placement_ordinal,true AS corpse_entry FROM game_item_corpse_container_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid UNION ALL SELECT item_instance_id,parent_item_instance_id,placement_ordinal,false FROM game_item_container_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid) AS entries ORDER BY entries.placement_ordinal LIMIT 501")
            .bind(parent.as_slice()).fetch_all(&mut **tx).await?;
        if result.len() + rows.len() > 499 {
            return Err(SpellItemError::Rejected(
                "complete contained retirement exceeds source transaction work bound",
            ));
        }
        for row in rows {
            let id = uuid(&row.try_get::<String, _>("item_instance_id")?)?;
            if !seen.insert(id) {
                return Err(SpellItemError::Rejected(
                    "actual container custody cycle or duplicate",
                ));
            }
            let item=sqlx::query("SELECT definition_family,definition_production_key,definition_revision_ref,quantity,state_revision::text FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid AND lifecycle=1 FOR UPDATE")
                .bind(id.as_slice()).bind(authority.world.as_slice()).fetch_optional(&mut **tx).await?
                .ok_or(SpellItemError::Rejected("contained ItemInstance no longer live in root World"))?;
            let definition = decoded_definition(&item)?;
            if !item_definition_valid(&definition) {
                return Err(SpellItemError::Rejected(
                    "unqualified contained Item identity",
                ));
            }
            let child_depth = depth
                .checked_add(1)
                .ok_or(SpellItemError::Rejected("container depth exhausted"))?;
            let corpse_entry: bool = row.try_get("corpse_entry")?;
            // Recheck exact immutable custody under the locked ItemInstance.
            // The Channel owner lock also prevents entry phantoms.
            let present=if corpse_entry{
                sqlx::query_scalar::<_,String>("SELECT placement_ordinal::text FROM game_item_corpse_container_entries WHERE item_instance_id=encode($1,'hex')::uuid AND parent_item_instance_id=encode($2,'hex')::uuid")
                    .bind(id.as_slice()).bind(parent.as_slice()).fetch_optional(&mut **tx).await?
            }else{
                sqlx::query_scalar::<_,String>("SELECT placement_ordinal::text FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid AND parent_item_instance_id=encode($2,'hex')::uuid")
                    .bind(id.as_slice()).bind(parent.as_slice()).fetch_optional(&mut **tx).await?
            }.ok_or(SpellItemError::Rejected("contained exact custody changed"))?;
            if present != row.try_get::<String, _>("placement_ordinal")? {
                return Err(SpellItemError::Rejected("contained ordinal changed"));
            }
            result.push(DurableContainedRetirement {
                item_instance_id: id,
                definition,
                state_revision: integer(item.try_get("state_revision")?)?,
                quantity: u32::try_from(item.try_get::<i64, _>("quantity")?)
                    .map_err(|_| SpellItemError::Rejected("contained quantity"))?,
                parent,
                ordinal: integer(present)?,
                root,
                depth: child_depth,
                root_placement: placement.clone(),
                corpse_entry,
            });
            pending.push_back((id, child_depth));
        }
    }
    if !result.is_empty() {
        let real:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_item_mint_receipts WHERE item_instance_id=encode($1,'hex')::uuid AND loot_purpose_key='CORPSE_MATERIALIZATION')")
            .bind(root.as_slice()).fetch_one(&mut **tx).await?;
        if !real {
            return Err(SpellItemError::Rejected(
                "contained retirement requires actual materialized corpse source",
            ));
        }
    }
    result.sort_by(|a, b| {
        b.depth
            .cmp(&a.depth)
            .then(a.ordinal.cmp(&b.ordinal))
            .then(a.item_instance_id.cmp(&b.item_instance_id))
    });
    Ok(result)
}

fn expand_retirement_operations(
    request: &SpellItemTransactionRequest,
) -> Result<SpellItemTransactionRequest> {
    let mut expanded = request.clone();
    expanded.operations.clear();
    for operation in &request.operations {
        let contents = match operation {
            SpellItemOperation::ConsumeCorpse(r) => r.contents.as_slice(),
            SpellItemOperation::RemoveGround(r) => r.contents.as_slice(),
            _ => &[],
        };
        expanded.operations.extend(
            contents
                .iter()
                .cloned()
                .map(SpellItemOperation::RetireContained),
        );
        let mut root = operation.clone();
        match &mut root {
            SpellItemOperation::ConsumeCorpse(r) => r.contents.clear(),
            SpellItemOperation::RemoveGround(r) => r.contents.clear(),
            _ => {}
        }
        expanded.operations.push(root);
        if expanded.operations.len() > 500 {
            return Err(SpellItemError::Rejected(
                "complete Item source transaction exceeds work bound",
            ));
        }
    }
    Ok(expanded)
}

/// Resolve an actual carried donor, including equipment. A missing wire Item
/// handle can only select a reagent by its explicit source-qualified type; rune
/// usage callers must provide the independently negotiated exact instance.
pub async fn prepare_inventory_consumption_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    qualified: &QualifiedItemDefinition,
    quantity: u32,
    exact_instance: Option<[u8; 16]>,
    caster_ground: &GroundPlacement,
) -> Result<DurableInventoryConsumption> {
    check_transaction(tx, authority).await?;
    if quantity == 0
        || !qualified.materializable
        || !qualified.inventory_destination
        || !qualified.movable
        || qualified.content_generation_digest != authority.compatible_content_digest
        || !item_definition_valid(&qualified.definition)
    {
        return Err(SpellItemError::Rejected(
            "unqualified carried consumption definition",
        ));
    }
    let row=sqlx::query("SELECT i.item_instance_id::text,i.quantity,i.state_revision::text,e.parent_item_instance_id::text AS parent,e.placement_ordinal::text AS ordinal,s.slot,es.revision::text AS equipment_revision FROM game_item_instances i LEFT JOIN LATERAL (SELECT e.item_instance_id,e.parent_item_instance_id,e.placement_ordinal,e.character_id FROM game_item_container_entries e WHERE e.item_instance_id=i.item_instance_id UNION ALL SELECT n.item_instance_id,n.parent_item_instance_id,n.placement_ordinal,q.character_id FROM game_item_nested_entries n JOIN game_character_equipment_slots q ON q.item_instance_id=n.parent_item_instance_id WHERE n.item_instance_id=i.item_instance_id AND q.slot IN(6,10)) e ON true LEFT JOIN game_item_container_slots bag ON bag.item_instance_id=e.parent_item_instance_id LEFT JOIN game_character_equipment_slots s ON s.item_instance_id=i.item_instance_id LEFT JOIN game_character_equipment_state es ON es.character_id=s.character_id WHERE i.world_id=encode($1,'hex')::uuid AND i.lifecycle=1 AND i.definition_family=$2 AND i.definition_production_key=$3 AND i.definition_revision_ref=$4 AND i.quantity>=$5 AND ($6::bytea IS NULL OR i.item_instance_id=encode($6,'hex')::uuid) AND ((e.character_id=encode($7,'hex')::uuid AND (bag.character_id=e.character_id OR game_quiver_entry($7::bytea,e.parent_item_instance_id,i.item_instance_id,e.placement_ordinal,i.world_id))) OR (s.character_id=encode($7,'hex')::uuid AND s.world_id=i.world_id)) ORDER BY s.slot ASC NULLS LAST,e.placement_ordinal DESC LIMIT 1 FOR UPDATE OF i")
        .bind(authority.world.as_slice()).bind(&qualified.definition.family).bind(&qualified.definition.production_key)
        .bind(&qualified.definition.revision_ref).bind(i64::from(quantity)).bind(exact_instance.as_ref().map(|v|v.as_slice()))
        .bind(authority.character.as_slice()).fetch_optional(&mut **tx).await?
        .ok_or(SpellItemError::Rejected("source carried donor absent"))?;
    let before = u32::try_from(row.try_get::<i64, _>("quantity")?)
        .map_err(|_| SpellItemError::Rejected("source donor quantity"))?;
    if before > qualified.stack_maximum {
        return Err(SpellItemError::Rejected(
            "source donor stack policy mismatch",
        ));
    }
    let parent: Option<String> = row.try_get("parent")?;
    let slot: Option<i16> = row.try_get("slot")?;
    let custody = match (parent, slot) {
        (Some(parent), None) => InventoryCustody::Container {
            parent: uuid(&parent)?,
            ordinal: integer(row.try_get("ordinal")?)?,
        },
        (None, Some(slot)) => InventoryCustody::Equipment {
            slot: u8::try_from(slot).map_err(|_| SpellItemError::Rejected("source donor slot"))?,
            equipment_revision: integer(row.try_get("equipment_revision")?)?,
        },
        _ => {
            return Err(SpellItemError::Rejected(
                "source donor custody missing or ambiguous",
            ));
        }
    };
    Ok(DurableInventoryConsumption {
        item_instance_id: uuid(&row.try_get::<String, _>("item_instance_id")?)?,
        definition: qualified.clone(),
        state_revision: integer(row.try_get("state_revision")?)?,
        quantity_before: before,
        quantity_after: before - quantity,
        custody,
        caster_ground: caster_ground.clone(),
    })
}

/// The pinned RuneSpell::executeUse consumes one actual ItemCount after a
/// successful cast when REMOVE_RUNE_CHARGES is enabled. Candidate source import
/// binds that configuration; quantity is the source counter, not invented loot.
pub async fn prepare_rune_instance_consumption_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    qualified: &QualifiedRuneDefinition,
    item_instance_id: [u8; 16],
    expected_state_revision: u64,
    caster_ground: &GroundPlacement,
    qualify_parent: &(dyn Fn(&TypedDefinitionRef) -> Option<QualifiedItemDefinition> + Send + Sync),
) -> Result<DurableRuneUseReservation> {
    resolve_rune_instance(
        tx,
        authority,
        qualified,
        item_instance_id,
        Some(expected_state_revision),
        caster_ground,
        qualify_parent,
    )
    .await
}

/// Snapshot the revision using the exact same custody proof as the eventual debit.
pub async fn current_rune_instance_revision(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    qualified: &QualifiedRuneDefinition,
    item_instance_id: [u8; 16],
    caster_ground: &GroundPlacement,
    qualify_parent: &(dyn Fn(&TypedDefinitionRef) -> Option<QualifiedItemDefinition> + Send + Sync),
) -> Result<u64> {
    Ok(resolve_rune_instance(
        tx,
        authority,
        qualified,
        item_instance_id,
        None,
        caster_ground,
        qualify_parent,
    )
    .await?
    .source
    .state_revision)
}

async fn resolve_rune_instance(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    qualified: &QualifiedRuneDefinition,
    item_instance_id: [u8; 16],
    expected_state_revision: Option<u64>,
    caster_ground: &GroundPlacement,
    qualify_parent: &(dyn Fn(&TypedDefinitionRef) -> Option<QualifiedItemDefinition> + Send + Sync),
) -> Result<DurableRuneUseReservation> {
    check_transaction(tx, authority).await?;
    if expected_state_revision == Some(0)
        || item_instance_id[6] >> 4 != 7
        || item_instance_id[8] & 192 != 128
        || qualified.source_item_id == 0
    {
        return Err(SpellItemError::Rejected("Rune exact identity/revision"));
    }
    let q = &qualified.item;
    if !q.materializable
        || !q.inventory_destination
        || !q.movable
        || q.content_generation_digest != authority.compatible_content_digest
    {
        return Err(SpellItemError::Rejected(
            "unqualified Rune source definition",
        ));
    }
    let row=sqlx::query("SELECT i.item_instance_id::text,i.quantity,i.state_revision::text,e.parent_item_instance_id::text AS parent,e.placement_ordinal::text AS ordinal,s.slot,es.revision::text AS equipment_revision FROM game_item_instances i LEFT JOIN LATERAL (
        SELECT parent_item_instance_id, placement_ordinal, character_id, world_id
        FROM game_item_container_entries WHERE item_instance_id=i.item_instance_id
        UNION ALL
        SELECT n.parent_item_instance_id, n.placement_ordinal, o.owner_character, n.world_id
        FROM game_item_nested_entries n CROSS JOIN LATERAL game_item_loop_owner(n.parent_item_instance_id) o
        WHERE n.item_instance_id=i.item_instance_id AND o.depth BETWEEN 1 AND 7
    ) e ON true LEFT JOIN game_character_equipment_slots s ON s.item_instance_id=i.item_instance_id LEFT JOIN game_character_equipment_state es ON es.character_id=s.character_id WHERE i.item_instance_id=encode($1,'hex')::uuid AND i.world_id=encode($2,'hex')::uuid AND i.lifecycle=1 AND (i.definition_family,i.definition_production_key,i.definition_revision_ref)=($3,$4,$5) AND i.quantity>=1 AND ((e.character_id=encode($6,'hex')::uuid AND e.world_id=i.world_id) OR (s.character_id=encode($6,'hex')::uuid AND s.world_id=i.world_id)) FOR UPDATE OF i")
        .bind(item_instance_id.as_slice()).bind(authority.world.as_slice()).bind(&q.definition.family)
        .bind(&q.definition.production_key).bind(&q.definition.revision_ref).bind(authority.character.as_slice())
        .fetch_optional(&mut **tx).await?.ok_or(SpellItemError::Rejected("exact carried Rune absent"))?;
    let parent: Option<String> = row.try_get("parent")?;
    let slot: Option<i16> = row.try_get("slot")?;
    let custody = match (parent, slot) {
        (Some(parent), None) => {
            verify_rune_container_chain(tx, authority, uuid(&parent)?, qualify_parent).await?;
            InventoryCustody::Container {
                parent: uuid(&parent)?,
                ordinal: integer(row.try_get("ordinal")?)?,
            }
        }
        (None, Some(slot)) => InventoryCustody::Equipment {
            slot: u8::try_from(slot)
                .map_err(|_| SpellItemError::Rejected("Rune equipment slot"))?,
            equipment_revision: integer(row.try_get("equipment_revision")?)?,
        },
        _ => {
            return Err(SpellItemError::Rejected(
                "Rune custody is missing or ambiguous",
            ));
        }
    };
    let quantity = u32::try_from(row.try_get::<i64, _>("quantity")?)
        .map_err(|_| SpellItemError::Rejected("Rune source ItemCount"))?;
    if quantity == 0 || quantity > q.stack_maximum {
        return Err(SpellItemError::Rejected(
            "Rune source ItemCount violates policy",
        ));
    }
    let source = DurableInventoryConsumption {
        item_instance_id,
        definition: q.clone(),
        state_revision: integer(row.try_get("state_revision")?)?,
        quantity_before: quantity,
        quantity_after: quantity - 1,
        custody,
        caster_ground: caster_ground.clone(),
    };
    if expected_state_revision.is_some_and(|expected| source.state_revision != expected) {
        return Err(SpellItemError::Rejected(
            "Rune source state revision changed",
        ));
    }
    Ok(DurableRuneUseReservation {
        physical_transaction: authority.physical_transaction.clone(),
        command: authority.command,
        source,
    })
}

pub async fn validate_rune_reservation_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    reservation: &DurableRuneUseReservation,
) -> Result<()> {
    check_transaction(tx, authority).await?;
    check_rune_reservation(authority, reservation)
}

/// The part of [`validate_rune_reservation_in_transaction`] that asks the database nothing.
pub fn check_rune_reservation(
    authority: &SpellItemAuthority,
    reservation: &DurableRuneUseReservation,
) -> Result<()> {
    if reservation.physical_transaction != authority.physical_transaction
        || reservation.command != authority.command
    {
        return Err(SpellItemError::Rejected(
            "Rune reservation transaction/command mismatch",
        ));
    }
    Ok(())
}

/// Every container ancestry hop is an actual locked live Item and exact current
/// Character custody. The native compositor's callback resolves each actual
/// DefinitionRef from the same activated Content; a missing policy is unknown.
async fn verify_rune_container_chain(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    mut parent: [u8; 16],
    qualify_parent: &(dyn Fn(&TypedDefinitionRef) -> Option<QualifiedItemDefinition> + Send + Sync),
) -> Result<()> {
    let mut visited = std::collections::BTreeSet::new();
    for _ in 0..500 {
        if !visited.insert(parent) {
            return Err(SpellItemError::Rejected("Rune container ancestry cycle"));
        }
        let row=sqlx::query("SELECT i.definition_family,i.definition_production_key,i.definition_revision_ref,bag.item_instance_id::text AS root,e.parent_item_instance_id::text AS parent,((SELECT count(*) FROM game_item_container_entries WHERE parent_item_instance_id=i.item_instance_id)
        + (SELECT count(*) FROM game_item_nested_entries WHERE parent_item_instance_id=i.item_instance_id)) AS children FROM game_item_instances i LEFT JOIN game_item_container_slots bag ON bag.item_instance_id=i.item_instance_id AND bag.character_id=encode($3,'hex')::uuid AND bag.world_id=i.world_id LEFT JOIN LATERAL (
        SELECT parent_item_instance_id FROM game_item_container_entries
        WHERE item_instance_id=i.item_instance_id AND character_id=encode($3,'hex')::uuid AND world_id=i.world_id
        UNION ALL
        SELECT parent_item_instance_id FROM game_item_nested_entries
        WHERE item_instance_id=i.item_instance_id AND world_id=i.world_id
    ) e ON true WHERE i.item_instance_id=encode($1,'hex')::uuid AND i.world_id=encode($2,'hex')::uuid AND i.lifecycle=1 AND i.quantity=1 FOR UPDATE OF i")
            .bind(parent.as_slice()).bind(authority.world.as_slice()).bind(authority.character.as_slice())
            .fetch_optional(&mut **tx).await?.ok_or(SpellItemError::Rejected("Rune ancestor Item not live/current"))?;
        let definition = decoded_definition(&row)?;
        let policy = qualify_parent(&definition)
            .ok_or(SpellItemError::Rejected("Rune ancestor Content unknown"))?;
        let capacity =
            policy
                .container_capacity
                .filter(|c| *c > 0)
                .ok_or(SpellItemError::Rejected(
                    "Rune ancestor is not qualified container",
                ))?;
        if policy.definition != definition
            || policy.content_generation_digest != authority.compatible_content_digest
            || !policy.materializable
            || !policy.inventory_destination
            || row.try_get::<i64, _>("children")? > i64::from(capacity)
        {
            return Err(SpellItemError::Rejected(
                "Rune ancestor exact policy/capacity mismatch",
            ));
        }
        let root: Option<String> = row.try_get("root")?;
        let next: Option<String> = row.try_get("parent")?;
        match (root, next) {
            (Some(_), None) => return Ok(()),
            (None, Some(next)) => parent = uuid(&next)?,
            _ => {
                return Err(SpellItemError::Rejected(
                    "Rune ancestor custody missing/ambiguous",
                ));
            }
        }
    }
    Err(SpellItemError::Rejected(
        "Rune ancestry exceeds bounded source owner pass",
    ))
}

/// Exact current carried target, minted by the Item reader in this transaction.
/// It describes custody; it cannot debit, mint or authorize a cast by itself.
#[derive(Debug)]
pub struct CarriedSpellTarget {
    definition: TypedDefinitionRef,
    instance: [u8; 16],
    state_revision: u64,
    custody: InventoryCustody,
    physical_transaction: String,
    command: CommandRef,
}
impl CarriedSpellTarget {
    pub fn definition(&self) -> &TypedDefinitionRef {
        &self.definition
    }
    pub fn item_instance(&self) -> [u8; 16] {
        self.instance
    }
    pub fn state_revision(&self) -> u64 {
        self.state_revision
    }
    pub fn custody(&self) -> &InventoryCustody {
        &self.custody
    }
    pub async fn check_transaction(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        authority: &SpellItemAuthority,
    ) -> Result<()> {
        check_transaction(tx, authority).await?;
        if self.physical_transaction != authority.physical_transaction
            || self.command != authority.command
        {
            return Err(SpellItemError::Rejected(
                "carried Item target transaction changed",
            ));
        }
        Ok(())
    }
}
/// No client slot/ownership assertion is accepted. Every current parent is
/// locked and qualified to its actual activated container policy, including
/// nested custody, cycle, capacity, live world and Character binding.
pub async fn read_carried_spell_target_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    item_instance: [u8; 16],
    expected_state_revision: u64,
    qualify_parent: &(dyn Fn(&TypedDefinitionRef) -> Option<QualifiedItemDefinition> + Send + Sync),
) -> Result<CarriedSpellTarget> {
    check_transaction(tx, authority).await?;
    if expected_state_revision == 0 || !uuid_v7(&item_instance) {
        return Err(SpellItemError::Rejected("carried target identity/revision"));
    }
    let row=sqlx::query("SELECT i.definition_family,i.definition_production_key,i.definition_revision_ref,i.quantity,i.state_revision::text,e.parent_item_instance_id::text AS parent,e.placement_ordinal::text AS ordinal,s.slot,es.revision::text AS equipment_revision FROM game_item_instances i LEFT JOIN game_item_container_entries e ON e.item_instance_id=i.item_instance_id LEFT JOIN game_character_equipment_slots s ON s.item_instance_id=i.item_instance_id LEFT JOIN game_character_equipment_state es ON es.character_id=s.character_id WHERE i.item_instance_id=encode($1,'hex')::uuid AND i.world_id=encode($2,'hex')::uuid AND i.lifecycle=1 AND i.quantity>0 AND ((e.character_id=encode($3,'hex')::uuid AND e.world_id=i.world_id) OR (s.character_id=encode($3,'hex')::uuid AND s.world_id=i.world_id)) FOR UPDATE OF i")
        .bind(item_instance.as_slice()).bind(authority.world.as_slice()).bind(authority.character.as_slice()).fetch_optional(&mut **tx).await?.ok_or(SpellItemError::Rejected("current carried target absent"))?;
    let definition = decoded_definition(&row)?;
    let policy = qualify_parent(&definition).ok_or(SpellItemError::Rejected(
        "carried target active Item policy missing",
    ))?;
    let quantity = u32::try_from(row.try_get::<i64, _>("quantity")?)
        .map_err(|_| SpellItemError::Rejected("carried target quantity"))?;
    let state_revision = integer(row.try_get("state_revision")?)?;
    if policy.definition != definition
        || !policy.inventory_destination
        || !policy.movable
        || policy.content_generation_digest != authority.compatible_content_digest
        || quantity > policy.stack_maximum
        || state_revision != expected_state_revision
    {
        return Err(SpellItemError::Rejected(
            "carried target exact policy/predecessor changed",
        ));
    }
    let parent: Option<String> = row.try_get("parent")?;
    let slot: Option<i16> = row.try_get("slot")?;
    let custody = match (parent, slot) {
        (Some(parent), None) => {
            let parent = uuid(&parent)?;
            verify_rune_container_chain(tx, authority, parent, qualify_parent).await?;
            InventoryCustody::Container {
                parent,
                ordinal: integer(row.try_get("ordinal")?)?,
            }
        }
        (None, Some(slot)) => InventoryCustody::Equipment {
            slot: u8::try_from(slot)
                .map_err(|_| SpellItemError::Rejected("carried target slot"))?,
            equipment_revision: integer(row.try_get("equipment_revision")?)?,
        },
        _ => return Err(SpellItemError::Rejected("carried target custody ambiguous")),
    };
    Ok(CarriedSpellTarget {
        definition,
        instance: item_instance,
        state_revision,
        custody,
        physical_transaction: authority.physical_transaction.clone(),
        command: authority.command,
    })
}

/// Read the exact top-down source corpse Definition under the current tile
/// locks. Qualification and the later consumption reservation remain separate.
pub async fn current_top_corpse_definition_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    target: &SpellGroundTarget,
) -> Result<TypedDefinitionRef> {
    let rows = locked_tile_rows(tx, authority, target).await?;
    let row = rows
        .first()
        .ok_or(SpellItemError::Rejected("source corpse tile empty"))?;
    if !row.try_get::<bool, _>("corpse")? {
        return Err(SpellItemError::Rejected(
            "source top Item is not a materialized corpse",
        ));
    }
    decoded_definition(row)
}

/// build_source_world preserves numeric OTBM tags as decimal JSON keys:
/// ATTR_ACTION_ID=4 and ATTR_UNIQUE_ID=5, not the separate region-codec names.
pub fn source_map_protection_tags(attributes: &serde_json::Value) -> Result<(bool, bool)> {
    let attributes = attributes
        .as_object()
        .ok_or(SpellItemError::Rejected("source item attributes shape"))?;
    if attributes.contains_key("unique") || attributes.contains_key("action") {
        return Err(SpellItemError::Rejected(
            "source map attribute codec substitution",
        ));
    }
    let tag = |name: &str| -> Result<bool> {
        match attributes.get(name) {
            None => Ok(false),
            Some(value) => value
                .as_u64()
                .filter(|n| *n <= u64::from(u16::MAX))
                .map(|n| n != 0)
                .ok_or(SpellItemError::Rejected("source item tag shape")),
        }
    };
    Ok((tag("5")?, tag("4")?))
}
#[cfg(test)]
#[path = "spell_item_transaction/tests/map_protection_tags.rs"]
mod map_protection_tag_tests;

// Single physical ItemInstance/ground-custody mutation implementation. Creature writers never
// manufacture a Player authority, cost, command or inventory destination.
#[derive(Clone, Copy)]
pub enum PhysicalItemOwner<'a> {
    Player(&'a SpellItemAuthority),
    Creature(&'a SpellItemScopeAuthority),
    RegisteredGlobal(&'a SpellItemScopeAuthority),
    SourceStep(&'a SpellItemScopeAuthority),
}
// Serialized scope tag and its mutually exclusive Channel/Instance columns.
type PhysicalItemScopeColumns = (i16, Option<[u8; 16]>, Option<[u8; 16]>);

impl PhysicalItemOwner<'_> {
    fn world(&self) -> &[u8; 16] {
        match self {
            Self::Player(a) => &a.world,
            Self::Creature(a) | Self::RegisteredGlobal(a) | Self::SourceStep(a) => &a.world,
        }
    }
    fn scope_parts(&self) -> Result<PhysicalItemScopeColumns> {
        let scope = match self {
            Self::Player(a) => {
                // Physical Player operations retain their existing Channel-only
                // boundary; Instance Player receipts remain cost-only.
                if a.channel.is_none() {
                    return Err(SpellItemError::Rejected(
                        "Player Instance physical Items unsupported",
                    ));
                }
                a.runtime_scope
            }
            Self::Creature(a) | Self::RegisteredGlobal(a) | Self::SourceStep(a) => a.runtime_scope,
        };
        Ok(match scope {
            crate::foundation::RuntimeScopeRefV1::Channel { channel_id, .. } => {
                (1, Some(*channel_id.as_bytes()), None)
            }
            crate::foundation::RuntimeScopeRefV1::Instance { instance_id, .. } => {
                (2, None, Some(instance_id))
            }
        })
    }
    fn generation(&self) -> u64 {
        match self {
            Self::Player(a) => a.ownership_generation,
            Self::Creature(a) | Self::RegisteredGlobal(a) | Self::SourceStep(a) => {
                a.ownership_generation
            }
        }
    }
    fn player(&self) -> Result<&SpellItemAuthority> {
        match self {
            Self::Player(a) => Ok(a),
            _ => Err(SpellItemError::Rejected(
                "Creature cause cannot mutate Player inventory",
            )),
        }
    }
}
#[derive(Clone, Copy)]
pub enum PhysicalItemCause<'a> {
    Player(&'a SpellItemTransactionRequest),
    Creature([u8; 16]),
    RegisteredGlobal([u8; 16]),
    SourceStep([u8; 16]),
}
impl PhysicalItemCause<'_> {
    fn transaction_id(&self) -> &[u8; 16] {
        match self {
            Self::Player(r) => &r.transaction_id,
            Self::Creature(id) | Self::RegisteredGlobal(id) | Self::SourceStep(id) => id,
        }
    }
    fn player(&self) -> Result<&SpellItemTransactionRequest> {
        match self {
            Self::Player(r) => Ok(r),
            _ => Err(SpellItemError::Rejected(
                "Creature cause has no Player cost request",
            )),
        }
    }
}
#[allow(clippy::too_many_arguments)]
pub async fn apply_physical_item_line(
    tx: &mut Transaction<'_, Postgres>,
    owner: PhysicalItemOwner<'_>,
    cause: PhysicalItemCause<'_>,
    ordinal: usize,
    occurred_at: i64,
    operation: &SpellItemOperation,
    kind: i16,
    item: [u8; 16],
    definition: &TypedDefinitionRef,
    quantity_before: u32,
    quantity_after: u32,
    revision: u64,
    stack: Option<u64>,
    placement: &GroundPlacement,
    content_digest: [u8; 32],
    blocks_movement: bool,
    blocks_projectile: bool,
    expires: Option<i64>,
    destination: Option<([u8; 16], u64)>,
) -> Result<()> {
    match (&owner, &cause) {
        (PhysicalItemOwner::Player(authority), PhysicalItemCause::Player(_)) => {
            check_transaction(tx, authority).await?
        }
        (PhysicalItemOwner::SourceStep(authority), PhysicalItemCause::SourceStep(_)) => {
            check_scope_transaction(tx, authority).await?;
            if kind != 2
                || !matches!(operation, SpellItemOperation::RemoveGround(_))
                || quantity_before != 1
                || quantity_after != 0
                || destination.is_some()
                || expires.is_some()
                || blocks_movement
                || blocks_projectile
            {
                return Err(SpellItemError::Rejected(
                    "source STEP exact Ground-only removal",
                ));
            }
        }
        (PhysicalItemOwner::Creature(authority), PhysicalItemCause::Creature(_))
        | (
            PhysicalItemOwner::RegisteredGlobal(authority),
            PhysicalItemCause::RegisteredGlobal(_),
        ) => {
            check_scope_transaction(tx, authority).await?;
            if destination.is_some()
                || !matches!(
                    operation,
                    SpellItemOperation::MintGround { .. }
                        | SpellItemOperation::RemoveGround(_)
                        | SpellItemOperation::TransformGround(_)
                )
                || ![1, 2, 7].contains(&kind)
                || ((kind == 7) != matches!(operation, SpellItemOperation::TransformGround(_)))
            {
                return Err(SpellItemError::Rejected(
                    "Creature ground-only physical mutation",
                ));
            }
        }
        _ => return Err(SpellItemError::Rejected("physical cause/owner mismatch")),
    }
    // Charge exactly a newly materialized Ground root: actual Ground MINT or
    // the already-resolved inventory overflow. Merges, contained destinations
    // and removals add no roots. Only actual earlier removals free room.
    if kind == 1 && destination.is_none() {
        let player_scope;
        let scope = match owner {
            PhysicalItemOwner::Player(authority) => {
                // Same native projection as locked_tile_rows: independently
                // issued current Player authority, already checked in this TX.
                player_scope = SpellItemScopeAuthority {
                    physical_transaction: authority.physical_transaction.clone(),
                    runtime_scope: authority.runtime_scope,
                    world: authority.world,
                    channel: authority.channel,
                    ownership_generation: authority.ownership_generation,
                };
                &player_scope
            }
            PhysicalItemOwner::Creature(authority)
            | PhysicalItemOwner::RegisteredGlobal(authority)
            | PhysicalItemOwner::SourceStep(authority) => authority,
        };
        super::ground_cell_limit::check_ground_cell_root_insert_in_transaction(
            tx, scope, placement, &item,
        )
        .await
        .map_err(super::ground_cell_limit::GroundCellAdmissionError::into_spell_error)?;
    }
    let (scope_kind, scope_channel, scope_instance) = owner.scope_parts()?;
    sqlx::query("INSERT INTO game_spell_item_lines(transaction_id,ordinal,operation_kind,item_instance_id,definition_family,definition_production_key,definition_revision,quantity_before,quantity_after,state_revision_before,world_id,channel_id,spatial_position,map_revision,content_revision,placement_context,source_stack_ordinal,content_generation_digest,blocks_movement,blocks_projectile,expires_at_unix_ms,immovable_block_solid,destination_parent_item_instance_id,destination_ordinal,runtime_scope_kind,instance_id) VALUES(encode($1,'hex')::uuid,$2,$3,encode($4,'hex')::uuid,$5,$6,$7,$8,$9,$10::text::numeric(20,0),encode($11,'hex')::uuid,encode($12,'hex')::uuid,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,CASE WHEN $23::bytea IS NULL THEN NULL ELSE encode($23,'hex')::uuid END,$24::text::numeric(20,0),$25,encode($26,'hex')::uuid)")
        .bind(cause.transaction_id().as_slice()).bind(i32::try_from(ordinal).map_err(|_|SpellItemError::Rejected("line ordinal"))?).bind(kind).bind(item.as_slice()).bind(&definition.family).bind(&definition.production_key).bind(&definition.revision_ref).bind(i64::from(quantity_before)).bind(i64::from(quantity_after)).bind(revision.to_string()).bind(owner.world().as_slice()).bind(scope_channel.as_ref().map(|v|v.as_slice())).bind(&placement.spatial_position).bind(&placement.map_revision).bind(&placement.content_revision).bind(&placement.native_room_placement_context).bind(stack.map(|n|i64::try_from(n).map_err(|_|SpellItemError::Rejected("Ground ordinal overflow"))).transpose()?).bind(content_digest.as_slice()).bind(blocks_movement).bind(blocks_projectile).bind(expires).bind(match operation {SpellItemOperation::MintGround{definition,blocks_movement,..}=> !definition.movable && *blocks_movement, _=>false}).bind(destination.as_ref().map(|(id,_)|id.as_slice())).bind(destination.as_ref().map(|(_,n)|n.to_string())).bind(scope_kind).bind(scope_instance.as_ref().map(|value|value.as_slice())).execute(&mut **tx).await?;
    if kind == 1 {
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,$5,$6,1,encode($7,'hex')::uuid)")
            .bind(item.as_slice()).bind(owner.world().as_slice()).bind(&definition.family).bind(&definition.production_key).bind(&definition.revision_ref).bind(i64::from(quantity_after)).bind(cause.transaction_id().as_slice()).execute(&mut **tx).await?;
        if let SpellItemOperation::MintGround { definition, .. } = operation {
            async {             match (&owner, &cause) {
                (PhysicalItemOwner::Player(authority), PhysicalItemCause::Player(request)) => {
                    super::spell_item_temporal::schedule_field_chain_in_transaction(
                        tx, authority, request, definition, item,
                        u32::try_from(ordinal).map_err(|_| SpellItemError::Rejected("field stage ordinal"))?, occurred_at,
                    ).await?;
                }
                (PhysicalItemOwner::Creature(authority), PhysicalItemCause::Creature(transaction_id))
                | (PhysicalItemOwner::RegisteredGlobal(authority), PhysicalItemCause::RegisteredGlobal(transaction_id)) => {
                    super::spell_item_temporal::schedule_source_scope_field_chain_in_transaction(
                        tx, authority, *transaction_id, definition, item,
                        u32::try_from(ordinal).map_err(|_| SpellItemError::Rejected("field stage ordinal"))?, occurred_at,
                    ).await?;
                }
                _ => return Err(SpellItemError::Rejected("physical cause/owner mismatch")),
            }
            Ok::<(), SpellItemError>(()) }
            .await?;
        }
        if let SpellItemOperation::MintGround {
            description: Some(description),
            ..
        } = operation
        {
            sqlx::query("INSERT INTO game_spell_item_source_descriptions(item_instance_id,transaction_id,ordinal,description) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4)")
                .bind(item.as_slice())
                .bind(cause.transaction_id().as_slice())
                .bind(i32::try_from(ordinal).map_err(|_| SpellItemError::Rejected("description ordinal"))?)
                .bind(description)
                .execute(&mut **tx).await?;
        }
        if let SpellItemOperation::MintInventory { definition, .. } = operation {
            super::spell_item_temporal::schedule_minted_item_in_transaction(
                tx,
                owner.player()?,
                cause.player()?,
                definition,
                item,
                u32::try_from(ordinal)
                    .map_err(|_| SpellItemError::Rejected("temporal source ordinal"))?,
                occurred_at,
            )
            .await?;
        }
        if let Some((parent, ordinal)) = destination {
            sqlx::query("INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5::text::numeric(20,0),encode($6,'hex')::uuid)")
                .bind(item.as_slice()).bind(owner.world().as_slice()).bind(owner.player()?.character.as_slice()).bind(parent.as_slice()).bind(ordinal.to_string()).bind(cause.transaction_id().as_slice()).execute(&mut **tx).await?;
        } else {
            sqlx::query("INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,content_revision,native_room_placement_context,scope_kind,instance_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4::text::numeric(20,0),$5,$6,$7,$8,$9,$10,encode($11,'hex')::uuid)")
            .bind(item.as_slice()).bind(owner.world().as_slice()).bind(scope_channel.as_ref().map(|v|v.as_slice())).bind(owner.generation().to_string()).bind(&placement.spatial_position).bind(&placement.corpse_ref).bind(&placement.map_revision).bind(&placement.content_revision).bind(&placement.native_room_placement_context).bind(scope_kind).bind(scope_instance.as_ref().map(|v|v.as_slice())).execute(&mut **tx).await?;
        }
    } else if kind == 7 {
        let SpellItemOperation::TransformGround(transform) = operation else {
            return Err(SpellItemError::Rejected("Ground transform operation"));
        };
        let before = &transform.current;
        if quantity_before != quantity_after
            || quantity_before != 1
            || stack != Some(before.top_down_ordinal)
            || before.placement != *placement
            || before.state_revision != revision
            || transform.target.content_generation_digest != content_digest
        {
            return Err(SpellItemError::Rejected(
                "Ground transform exact custody/quantity",
            ));
        }
        let changed=sqlx::query("UPDATE game_item_instances SET definition_family=$1,definition_production_key=$2,definition_revision_ref=$3,last_transaction_id=encode($4,'hex')::uuid WHERE item_instance_id=encode($5,'hex')::uuid AND world_id=encode($6,'hex')::uuid AND lifecycle=1 AND quantity=1 AND state_revision=$7::text::numeric(20,0) AND definition_family=$8 AND definition_production_key=$9 AND definition_revision_ref=$10")
            .bind(&definition.family).bind(&definition.production_key).bind(&definition.revision_ref)
            .bind(cause.transaction_id().as_slice()).bind(item.as_slice()).bind(owner.world().as_slice())
            .bind(revision.to_string()).bind(&before.definition.family).bind(&before.definition.production_key).bind(&before.definition.revision_ref)
            .execute(&mut **tx).await?;
        if changed.rows_affected() != 1 {
            return Err(SpellItemError::Rejected(
                "Ground transform compare-and-commit refused",
            ));
        }
    } else if kind == 4 {
        let updated=sqlx::query("UPDATE game_item_instances SET quantity=$1,last_transaction_id=encode($2,'hex')::uuid WHERE item_instance_id=encode($3,'hex')::uuid AND lifecycle=1 AND state_revision=$4::text::numeric(20,0) AND quantity=$5")
            .bind(i64::from(quantity_after)).bind(cause.transaction_id().as_slice()).bind(item.as_slice()).bind(revision.to_string()).bind(i64::from(quantity_before)).execute(&mut **tx).await?;
        if updated.rows_affected() != 1 {
            return Err(SpellItemError::Rejected(
                "existing inventory stack compare-and-grant refused",
            ));
        }
    } else {
        let updated=sqlx::query("UPDATE game_item_instances SET lifecycle=2,quantity=0,last_transaction_id=encode($1,'hex')::uuid WHERE item_instance_id=encode($2,'hex')::uuid AND lifecycle=1 AND state_revision=$3::text::numeric(20,0)")
            .bind(cause.transaction_id().as_slice()).bind(item.as_slice()).bind(revision.to_string()).execute(&mut **tx).await?;
        if updated.rows_affected() != 1 {
            return Err(SpellItemError::Rejected("item compare-and-retire refused"));
        }
        let removed=sqlx::query("DELETE FROM game_item_ground_locations WHERE item_instance_id=encode($1,'hex')::uuid AND stack_ordinal=$2")
            .bind(item.as_slice()).bind(stack.map(|n|i64::try_from(n).map_err(|_|SpellItemError::Rejected("Ground ordinal overflow"))).transpose()?).execute(&mut **tx).await?;
        if removed.rows_affected() != 1 {
            return Err(SpellItemError::Rejected(
                "Ground compare-and-remove refused",
            ));
        }
    }
    Ok(())
}

/// Prove complete Ground absence under this transaction's scope Item lock.
pub async fn creature_ground_scope_empty_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemScopeAuthority,
) -> Result<bool> {
    check_scope_transaction(tx, authority).await?;
    let (scope_kind, channel, instance) =
        super::item_mint::ground_scope_columns(authority.runtime_scope());
    Ok(sqlx::query_scalar("SELECT NOT EXISTS (
        SELECT 1 FROM game_item_ground_locations
        WHERE world_id=encode($1,'hex')::uuid
          AND (($2=1 AND scope_kind=1 AND channel_id=encode($3,'hex')::uuid AND instance_id IS NULL)
            OR ($2=2 AND scope_kind=2 AND instance_id=encode($4,'hex')::uuid AND channel_id IS NULL)))")
        .bind(authority.world.as_slice())
        .bind(scope_kind)
        .bind(channel.as_ref().map(|id| id.as_slice()))
        .bind(instance.as_ref().map(|id| id.as_slice()))
        .fetch_one(&mut **tx)
        .await?)
}

/// Field positions of the whole scope in one read, by the same rules as
/// [`read_creature_field_positions_in_transaction`]. `None` when the scope holds more
/// than `visit_rows` ground items, or an opaque placement; the caller then
/// asks for its exact cells.
pub async fn read_creature_field_scope_positions_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemScopeAuthority,
    field_keys: &[&str],
    visit_rows: i64,
) -> Result<Option<Vec<Vec<u8>>>> {
    check_scope_transaction(tx, authority).await?;
    let (scope_kind, channel, instance) =
        super::item_mint::ground_scope_columns(authority.runtime_scope());
    let scope_id = channel
        .or(instance)
        .ok_or(SpellItemError::Rejected("creature field scope"))?;
    let (exact_cells, positions) = sqlx::query_as::<_, (bool, Vec<Vec<u8>>)>(
        "WITH stack AS MATERIALIZED (
            (SELECT g.item_instance_id,g.spatial_position FROM game_item_ground_locations g
             WHERE $2=1 AND g.scope_kind=1 AND g.world_id=encode($1,'hex')::uuid
               AND g.channel_id=encode($3,'hex')::uuid LIMIT $5+1)
            UNION ALL
            (SELECT g.item_instance_id,g.spatial_position FROM game_item_ground_locations g
             WHERE $2=2 AND g.scope_kind=2 AND g.world_id=encode($1,'hex')::uuid
               AND g.instance_id=encode($3,'hex')::uuid LIMIT $5+1)
         )
         SELECT (SELECT count(*)>$5 OR COALESCE(bool_or(octet_length(spatial_position)<>10),false)
                 FROM stack),
                ARRAY(SELECT stack.spatial_position FROM stack
                      LEFT JOIN game_item_instances i
                        ON i.item_instance_id=stack.item_instance_id AND i.lifecycle=1
                       AND i.definition_production_key=ANY($4::text[])
                      GROUP BY stack.spatial_position
                      HAVING count(*)>=501 OR count(i.item_instance_id)>0)",
    )
    .bind(authority.world.as_slice())
    .bind(scope_kind)
    .bind(scope_id.as_slice())
    .bind(field_keys)
    .bind(visit_rows)
    .fetch_one(&mut **tx)
    .await?;
    Ok((!exact_cells).then_some(positions))
}

/// Candidate positions only. The locked tile reader still qualifies the full
/// definition, ordering and provenance before the caller can use a recipe.
pub async fn read_creature_field_positions_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemScopeAuthority,
    requested: &[Vec<u8>],
    field_keys: &[&str],
) -> Result<Vec<Vec<u8>>> {
    if requested.len() > 256 || requested.iter().any(|position| position.len() != 10) {
        return Err(SpellItemError::Rejected(
            "creature field candidate read bound",
        ));
    }
    check_scope_transaction(tx, authority).await?;
    let (scope_kind, channel, instance) =
        super::item_mint::ground_scope_columns(authority.runtime_scope());
    let scope_id = channel
        .or(instance)
        .ok_or(SpellItemError::Rejected("creature field scope"))?;
    // Each branch uses the existing exact-cell index for its scope kind. At
    // the tile reader's visit limit we defer to that reader rather than infer
    // absence from an incomplete stack. Opaque placements also fail closed.
    Ok(sqlx::query_scalar(
        "WITH opaque AS MATERIALIZED (
            SELECT EXISTS(SELECT 1 FROM game_item_ground_locations g
             WHERE g.world_id=encode($1,'hex')::uuid AND g.scope_kind=$2
               AND COALESCE(g.channel_id,g.instance_id)=encode($3,'hex')::uuid
               AND octet_length(g.spatial_position)<>10) AS present
         )
         SELECT cell.position FROM unnest($4::bytea[]) AS cell(position), opaque
         WHERE opaque.present OR (
            SELECT count(*)>=501 OR COALESCE(bool_or(field.present),false)
            FROM LATERAL (
              (SELECT g.item_instance_id FROM game_item_ground_locations g
               WHERE $2=1 AND g.scope_kind=1 AND g.world_id=encode($1,'hex')::uuid
                 AND g.channel_id=encode($3,'hex')::uuid AND g.spatial_position=cell.position
               LIMIT 501)
              UNION ALL
              (SELECT g.item_instance_id FROM game_item_ground_locations g
               WHERE $2=2 AND g.scope_kind=2 AND g.world_id=encode($1,'hex')::uuid
                 AND g.instance_id=encode($3,'hex')::uuid AND g.spatial_position=cell.position
               LIMIT 501)
            ) stack
            LEFT JOIN LATERAL (
              SELECT true AS present FROM game_item_instances i
              WHERE i.item_instance_id=stack.item_instance_id AND i.lifecycle=1
                AND i.definition_production_key=ANY($5::text[])
              LIMIT 1
            ) field ON true
         )",
    )
    .bind(authority.world.as_slice())
    .bind(scope_kind)
    .bind(scope_id.as_slice())
    .bind(requested)
    .bind(field_keys)
    .fetch_all(&mut **tx)
    .await?)
}

/// Empty-cell projection for a read-only creature pass holding the scope Item lock.
/// Occupied cells still require the complete current Item qualification below.
/// The SQL projection retains at most 257 occupied addresses for 256 requested cells.
pub async fn read_creature_empty_tiles_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemScopeAuthority,
    positions: &[Vec<u8>],
) -> Result<Vec<Vec<u8>>> {
    if positions.len() > 256 || positions.iter().any(|position| position.len() != 10) {
        return Err(SpellItemError::Rejected("creature empty-cell read bound"));
    }
    check_scope_transaction(tx, authority).await?;
    empty_tiles_in_locked_scope(tx, authority.runtime_scope(), positions).await
}

/// The empty-cell query for a transaction that already holds the scope's
/// node fence and Ground lock. Bounds are checked by every caller.
async fn empty_tiles_in_locked_scope(
    tx: &mut Transaction<'_, Postgres>,
    scope: crate::foundation::RuntimeScopeRefV1,
    positions: &[Vec<u8>],
) -> Result<Vec<Vec<u8>>> {
    let world = *scope.world_id().as_bytes();
    let (scope_kind, channel, instance) = super::item_mint::ground_scope_columns(scope);
    // An opaque live placement invalidates emptiness everywhere, just as in
    // locked_tile_rows_for_scope. With <=256 distinct requested addresses,
    // LIMIT 257 cannot hide an opaque address behind requested cells.
    let loop_positions: Vec<_> = positions
        .iter()
        .map(|position| opposite_ground_floor(position))
        .collect();
    // The prefetch has no map pin to qualify axes. Either address requires the
    // full tile reader to decide occupancy.
    // Plan for the actual scope. A cached generic plan can scan both tables
    // when channel and instance populations are uneven.
    Ok(sqlx::query_scalar("WITH requested AS MATERIALIZED (
        SELECT * FROM unnest($3::bytea[], $6::bytea[]) AS addresses(native, loop)
    ), occupied AS MATERIALIZED (
        SELECT DISTINCT p.native
        FROM game_item_ground_locations g
        JOIN game_item_instances i USING(item_instance_id)
        LEFT JOIN requested p ON g.spatial_position=p.native
            OR g.spatial_position=p.loop
        WHERE g.world_id=encode($1,'hex')::uuid
          AND (($4=1 AND g.scope_kind=1 AND g.channel_id=encode($2,'hex')::uuid AND g.instance_id IS NULL)
            OR ($4=2 AND g.scope_kind=2 AND g.instance_id=encode($5,'hex')::uuid AND g.channel_id IS NULL))
          AND i.lifecycle=1
          AND (octet_length(g.spatial_position)<>10 OR g.spatial_position=ANY($3)
               OR g.spatial_position=ANY($6))
          AND (p.native IS NOT NULL OR octet_length(g.spatial_position)<>10)
        LIMIT 257
    )
    SELECT p.native FROM requested p
    WHERE NOT EXISTS(SELECT 1 FROM occupied WHERE native IS NULL OR native=p.native)")
        .persistent(false)
        .bind(world.as_slice())
        .bind(channel.map(|id| id.to_vec()))
        .bind(positions)
        .bind(scope_kind)
        .bind(instance.map(|id| id.to_vec()))
        .bind(loop_positions)
        .fetch_all(&mut **tx)
        .await?)
}

pub async fn read_creature_scope_tile_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemScopeAuthority,
    target: &SpellGroundTarget,
) -> Result<DurableTileItems> {
    check_scope_transaction(tx, authority).await?;
    decode_tile_rows(
        locked_tile_rows_for_scope(tx, authority, target).await?,
        authority.ownership_generation,
        target,
    )
}
pub async fn prepare_creature_scope_removal_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemScopeAuthority,
    target: &SpellGroundTarget,
    item: [u8; 16],
) -> Result<DurableGroundItemReservation> {
    check_scope_transaction(tx, authority).await?;
    let rows = locked_tile_rows_for_scope(tx, authority, target).await?;
    let row = rows
        .iter()
        .find(|r| {
            r.try_get::<String, _>("item_instance_id")
                .ok()
                .and_then(|s| uuid(&s).ok())
                == Some(item)
        })
        .ok_or(SpellItemError::Rejected("Creature Item left source Ground"))?;
    let children:i64=sqlx::query_scalar("SELECT count(*) FROM game_item_corpse_container_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid").bind(item.as_slice()).fetch_one(&mut **tx).await?;
    if children != 0 {
        return Err(SpellItemError::Rejected(
            "Creature source removal cannot acquire contained items",
        ));
    }
    Ok(DurableGroundItemReservation {
        item_instance_id: item,
        definition: decoded_definition(row)?,
        state_revision: integer(row.try_get("state_revision")?)?,
        top_down_ordinal: integer(row.try_get("stack_ordinal")?)?,
        placement: decoded_placement(row)?,
        quantity: u32::try_from(row.try_get::<i64, _>("quantity")?)
            .map_err(|_| SpellItemError::Rejected("Creature Item quantity"))?,
        contents: Vec::new(),
    })
}

/// Native composition borrows the existing recovery record without exposing a constructor.
pub fn creature_item_recovery_record(
    recovery: &ReconciledCharacterAuthority<'_, '_>,
    root: &DurabilityRoot,
) -> Result<crate::character_recovery_fence::CharacterRecoveryFenceV1> {
    recovery
        .record_for(root)
        .map_err(|_| SpellItemError::Rejected("Creature source recovery authority"))
}
pub async fn commit_creature_item_owner_transaction(
    tx: Transaction<'_, Postgres>,
    deadline: tokio::time::Instant,
) -> std::result::Result<(), DurabilityError> {
    // The callback stays pending after a passing failure of the COMMIT and is sent again under the
    // same id. `CommitRejected` would end it.
    super::db::commit_holder_transaction(tx, deadline)
        .await
        .map_err(super::db::HolderCommitError::repeatable)
}

// SQL ARRAY order is the twelve nullable text fields at the start of TILE_ROWS.
fn tile_origin_text(text: &[Option<String>; 12], index: usize) -> Result<String> {
    text[index]
        .clone()
        .ok_or(SpellItemError::Rejected("missing field origin text"))
}

fn decode_creature_field_origin(
    row: &sqlx::postgres::PgRow,
    text: &[Option<String>; 12],
) -> Result<Option<DurableCreatureFieldOrigin>> {
    if row.try_get::<Option<i16>, _>("origin_cause_kind")? != Some(1) {
        return Ok(None);
    }
    let digest = |name: &str| -> Result<[u8; 32]> {
        row.try_get::<Vec<u8>, _>(name)?
            .try_into()
            .map_err(|_| SpellItemError::Rejected("Creature field digest width"))
    };
    let origin = DurableCreatureFieldOrigin {
        world: uuid(&tile_origin_text(text, 0)?)?,
        channel: uuid(&tile_origin_text(text, 1)?)?,
        created_at_unix_ms: row.try_get("origin_created_unix_ms")?,
        source_scope_generation: integer(tile_origin_text(text, 10)?)?,
        content_digest: digest("origin_content")?,
        catalog_digest: digest("origin_catalog")?,
        map_digest: digest("creature_origin_map")?,
        frame_digest: digest("creature_origin_frame")?,
        source_body_digest: digest("creature_origin_body")?,
        source_cast_digest: digest("creature_origin_cast")?,
        actor_placement: row
            .try_get::<Vec<u8>, _>("creature_origin_placement")?
            .try_into()
            .map_err(|_| SpellItemError::Rejected("Creature field placement width"))?,
        actor_generation: integer(tile_origin_text(text, 2)?)?,
        creature_key: tile_origin_text(text, 3)?,
        creature_revision: tile_origin_text(text, 4)?,
        ability_key: tile_origin_text(text, 5)?,
        ability_revision: tile_origin_text(text, 6)?,
        occurrence: row.try_get("creature_origin_occurrence")?,
        item_instance: uuid(&row.try_get::<String, _>("item_instance_id")?)?,
        item_key: row.try_get("definition_production_key")?,
        item_revision: row.try_get("definition_revision_ref")?,
    };
    if origin.condition_source_key().is_none() || text[11].is_some() {
        return Err(SpellItemError::Rejected(
            "Creature field typed cause metadata",
        ));
    }
    Ok(Some(origin))
}
