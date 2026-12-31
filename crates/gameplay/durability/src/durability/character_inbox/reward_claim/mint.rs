//! Native fresh-mint bridge consumed inside MAIL's real Root transaction.
//! The source owns claim/line/binding writes; this module owns frozen mint
//! metadata, fresh identities, the Inbox destination receipt and tag-4 audit.
//! No value write opens a second transaction or delegates authority to input.

use crate::durability::item_loop_move::CUSTODY_ITEMS;
use super::*;
use crate::durability::character_authority::SERVER_BUILD_ID;
use crate::durability::db::FinalSemanticPass;
use crate::durability::item_mint::{TypedDefinitionRef, uuid_text};
use crate::durability::item_mint_audit::{
    self as common, AuditError, OneItemStateV1, OneItemTypedDefinitionRevisionV1,
    RL08_RETRY_WORK_UNITS_MAX, SelectedType2Tuple,
};
use crate::durability::item_transfer::{
    ItemDefinitionFacts, ItemStackClass, stack_maximum, validate_facts,
};
use crate::durability::item_transfer_audit::OneItemCommandRefV1;
use crate::durability::reward_claim_mint_audit::{
    self as audit, OneItemRewardClaimCauseV1, OneItemRewardClaimMintV1,
    RewardClaimInboxMintOutputV1, RewardClaimInboxMintV1, RewardClaimMintEventIdentity,
};
use serde_json::json;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewardClaimInboxMintOutput {
    pub source_line: u32,
    pub item: ItemDefinitionFacts,
    pub quantity: u32,
    pub key_number: Option<u16>,
}

/// Server-resolved source facts. This is semantic input, never a Root or claim
/// capability. All fields are frozen into the durable reservation's exact spec.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewardClaimInboxMintRequest {
    pub claim: TypedDefinitionRef,
    pub content_revision: String,
    pub ruleset_revision: String,
    pub sim_revision: String,
    pub outputs: Vec<RewardClaimInboxMintOutput>,
}

#[derive(Debug)]
pub struct RewardClaimInboxMintCandidate {
    frozen: FrozenInboxMint,
    work_units_used: u8,
}

impl RewardClaimInboxMintCandidate {
    pub fn plan(&self) -> &RewardClaimInboxPlan {
        &self.frozen.plan
    }
    pub const fn event_id(&self) -> &[u8; 16] {
        &self.frozen.event_id
    }
    pub const fn occurred_at_unix_ms(&self) -> i64 {
        self.frozen.occurred_at
    }
    pub const fn work_units_used(&self) -> u8 {
        self.work_units_used
    }
    pub const fn source_binding(&self) -> &[u8; 32] {
        &self.frozen.source_binding
    }
}

#[derive(Debug, Clone)]
struct FrozenInboxMint {
    plan: RewardClaimInboxPlan,
    request: RewardClaimInboxMintRequest,
    source_binding: [u8; 32],
    mint_intent_sha256: [u8; 32],
    event_id: [u8; 16],
    occurred_at: i64,
}

fn audit_error(error: AuditError) -> RewardClaimInboxError {
    match error {
        AuditError::CapacityExceeded => RewardClaimInboxError::CapacityExceeded,
        AuditError::InvalidInput => RewardClaimInboxError::InvalidPlan,
    }
}

fn mint_sql_error(error: sqlx::Error) -> RewardClaimInboxError {
    if error.as_database_error().and_then(|e| e.code()).as_deref() == Some("OTI05") {
        RewardClaimInboxError::ConflictingDelivery
    } else {
        error.into()
    }
}

fn definition(value: &TypedDefinitionRef) -> OneItemTypedDefinitionRevisionV1 {
    OneItemTypedDefinitionRevisionV1 {
        family: value.family.clone(),
        production_key: value.production_key.clone(),
        revision_ref: value.revision_ref.clone(),
    }
}

fn mint_spec(request: &RewardClaimInboxMintRequest) -> Result<Vec<u8>, RewardClaimInboxError> {
    audit::reward_inbox_usage(request.outputs.len()).map_err(audit_error)?;
    common::check_definition(Some(&definition(&request.claim))).map_err(audit_error)?;
    for text in [
        &request.content_revision,
        &request.ruleset_revision,
        &request.sim_revision,
    ] {
        common::check_content_key(text).map_err(audit_error)?;
    }
    let mut outputs = Vec::with_capacity(request.outputs.len());
    for output in &request.outputs {
        validate_facts(&output.item).map_err(|_| RewardClaimInboxError::InvalidPlan)?;
        let item = &output.item;
        // Keep this exception aligned with the SQL reservation guard in migration 3915.
        let is_gold_pouch = item.definition.family == "Item"
            && item.definition.production_key == CUSTODY_ITEMS.pouch
            && item.definition.revision_ref == "definition-r1"
            && item.container_capacity == Some(20)
            && item.stack == ItemStackClass::NonStackable
            && output.key_number.is_none();
        if item.container_slot_equip_pattern || (item.container_capacity.is_some() && !is_gold_pouch) {
            return Err(RewardClaimInboxError::InvalidPlan);
        }
        let (maximum, _) =
            stack_maximum(output.item.stack).map_err(|_| RewardClaimInboxError::InvalidPlan)?;
        if output.quantity == 0
            || output.quantity > maximum
            || output.key_number.is_some_and(|key| {
                key == 0
                    || output.quantity != 1
                    || output.item.stack != ItemStackClass::NonStackable
            })
        {
            return Err(RewardClaimInboxError::InvalidPlan);
        }
        let (stack_kind, proven_maximum) = match output.item.stack {
            ItemStackClass::NonStackable => (0, None),
            ItemStackClass::Stackable { proven_maximum } => (1, proven_maximum),
            ItemStackClass::Unknown => return Err(RewardClaimInboxError::InvalidPlan),
        };
        outputs.push(json!({
            "source_line": output.source_line,
            "family": output.item.definition.family,
            "key": output.item.definition.production_key,
            "revision": output.item.definition.revision_ref,
            "quantity": output.quantity,
            "stack_kind": stack_kind,
            "stack_maximum": maximum,
            "proven_stack_maximum": proven_maximum,
            "container_capacity": output.item.container_capacity,
            "container_slot_equip_pattern": output.item.container_slot_equip_pattern,
            "key_number": output.key_number,
        }));
    }
    let spec = serde_json::to_vec(&json!({
        "version": 1,
        "claim": {"family": request.claim.family, "key": request.claim.production_key,
                  "revision": request.claim.revision_ref},
        "content_revision": request.content_revision,
        "ruleset_revision": request.ruleset_revision,
        "sim_revision": request.sim_revision,
        "outputs": outputs,
    }))
    .map_err(|_| RewardClaimInboxError::InvalidPlan)?;
    // Twenty bounded definitions with JSON escaping still fit this finite
    // reservation ceiling. The SQL boundary independently enforces it.
    if spec.len() > 65_536 {
        return Err(RewardClaimInboxError::CapacityExceeded);
    }
    Ok(spec)
}

fn bound_plan(plan: &RewardClaimInboxPlan, spec: &[u8]) -> RewardClaimInboxPlan {
    let mut bound = plan.clone();
    let mut digest = Sha256::new();
    digest.update(b"oteryn:reward_claim_mint:inbox-source:v1\0");
    digest.update(plan.source_binding);
    digest.update(Sha256::digest(spec));
    bound.source_binding = digest.finalize().into();
    bound
}

impl DurabilityRoot {
    /// Persist the complete mint spec, exact caller-frozen transaction/items and
    /// native-generated EventId/server time before the first value attempt. A
    /// changed source, output fact or plan conflicts with the first reservation.
    /// Fresh or uncommitted preparations require the actual live fence; complete
    /// immutable replay needs only this Root's current recovery proof.
    pub async fn prepare_reward_claim_inbox_mint(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        source_plan: &RewardClaimInboxPlan,
        request: RewardClaimInboxMintRequest,
    ) -> Result<RewardClaimInboxMintCandidate, RewardClaimInboxError> {
        self.prepare_inbox_mint(
            authority,
            node,
            InboxAuthority::Character(fence),
            source_plan,
            request,
        )
        .await
    }

    pub async fn prepare_hireling_inbox_mint(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        source_plan: &RewardClaimInboxPlan,
        request: RewardClaimInboxMintRequest,
    ) -> Result<RewardClaimInboxMintCandidate, RewardClaimInboxError> {
        self.prepare_inbox_mint(
            authority,
            node,
            InboxAuthority::Hireling(fence),
            source_plan,
            request,
        )
        .await
    }

    pub async fn prepare_hireling_recall_inbox_mint(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        recall: HirelingRecallRequest,
        source_plan: &RewardClaimInboxPlan,
        request: RewardClaimInboxMintRequest,
    ) -> Result<RewardClaimInboxMintCandidate, RewardClaimInboxError> {
        self.prepare_inbox_mint(
            authority,
            node,
            InboxAuthority::Recall(recall),
            source_plan,
            request,
        )
        .await
    }

    async fn prepare_inbox_mint(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        authority_kind: InboxAuthority,
        source_plan: &RewardClaimInboxPlan,
        request: RewardClaimInboxMintRequest,
    ) -> Result<RewardClaimInboxMintCandidate, RewardClaimInboxError> {
        source_plan.validate()?;
        let spec = mint_spec(&request)?;
        if source_plan.item_instance_ids.len() != request.outputs.len() {
            return Err(RewardClaimInboxError::InvalidPlan);
        }
        let source_binding = source_plan.source_binding;
        let plan = bound_plan(source_plan, &spec);
        let binding = plan.binding();
        let digest: [u8; 32] = Sha256::digest(&spec).into();
        let recovery = authority
            .record_for(self)
            .map_err(|_| RewardClaimInboxError::AuthorityRejected)?;
        let node = node.clone();
        let query_plan = plan.clone();
        let (event_id, occurred_at, used) = self
            .issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    lock_reward_claim_cause(&mut tx, query_plan.command).await?;
                    let replay = match lookup_plan(&mut tx, &query_plan, &binding).await? {
                        Ok(Some(_)) => true,
                        Ok(None) => false,
                        Err(error) => return Ok(Err(error)),
                    };
                    if !replay
                        && authority_kind
                            .assert_current(&mut tx, &node, &query_plan)
                            .await?
                            .is_none()
                    {
                        return Ok(Err(RewardClaimInboxError::AuthorityRejected));
                    }
                    let item_ids: Vec<String> = query_plan
                        .item_instance_ids
                        .iter()
                        .map(|bytes| bytes.iter().map(|b| format!("{b:02x}")).collect())
                        .collect();
                    let row = match sqlx::query(
                        "SELECT event_id::text AS event_id, occurred_at, work_units_used \
                     FROM game_reward_claim_inbox_mint_reserve(\
                       encode($1,'hex')::uuid,$2::text::numeric,encode($3,'hex')::uuid,\
                       encode($4,'hex')::uuid,encode($5,'hex')::uuid,encode($6,'hex')::uuid,\
                       $7,$8,$9::text[]::uuid[],$10)",
                    )
                    .bind(query_plan.command.game_session_id().as_bytes().as_slice())
                    .bind(query_plan.command.command_id().get().to_string())
                    .bind(query_plan.character_id.as_bytes().as_slice())
                    .bind(query_plan.world_id.as_bytes().as_slice())
                    .bind(query_plan.channel_id.as_bytes().as_slice())
                    .bind(query_plan.transaction_id.as_slice())
                    .bind(source_binding.as_slice())
                    .bind(binding.as_slice())
                    .bind(item_ids)
                    .bind(spec)
                    .fetch_one(&mut *tx)
                    .await
                    {
                        Ok(row) => row,
                        Err(error) => return Ok(Err(mint_sql_error(error))),
                    };
                    let event_id = uuid_text(row.try_get("event_id")?)?;
                    let occurred_at: i64 = row.try_get("occurred_at")?;
                    let used = u8::try_from(row.try_get::<i16, _>("work_units_used")?)
                        .map_err(|_| DurabilityError::InvalidStoredState)?;
                    if occurred_at <= 0
                        || occurred_at
                            .checked_add(common::AUDIT_RETENTION_P90D_MS)
                            .is_none()
                        || used > RL08_RETRY_WORK_UNITS_MAX
                    {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok((event_id, occurred_at, used)))
                })
            })
            .await??;
        Ok(RewardClaimInboxMintCandidate {
            frozen: FrozenInboxMint {
                plan,
                request,
                source_binding,
                mint_intent_sha256: digest,
                event_id,
                occurred_at,
            },
            work_units_used: used,
        })
    }

    /// Charge the existing persistent retry budget before an owner composes the
    /// frozen mint into its own already fenced value transaction.
    /// The holder stays checked out for the one pass the unit pays for, so a queued
    /// waiter cannot take it in between and leave the unit spent on nothing.
    pub(in crate::durability) async fn charge_reward_claim_inbox_mint(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        candidate: &mut RewardClaimInboxMintCandidate,
    ) -> Result<FinalSemanticPass, RewardClaimInboxError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| RewardClaimInboxError::AuthorityRejected)?;
        let charge = candidate.frozen.clone();
        let (used, pass) = self
            .issue_semantic_pass_in_turn()
            .await?
            .run_then_keep(&mut (), move |holder, deadline, _| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let row = match sqlx::query(
                        "SELECT work_units_used FROM game_reward_claim_inbox_mint_charge(\
                encode($1,'hex')::uuid,$2::text::numeric,encode($3,'hex')::uuid,$4)",
                    )
                    .bind(charge.plan.command.game_session_id().as_bytes().as_slice())
                    .bind(charge.plan.command.command_id().get().to_string())
                    .bind(charge.plan.transaction_id.as_slice())
                    .bind(charge.plan.binding().as_slice())
                    .fetch_optional(&mut *tx)
                    .await
                    {
                        Ok(row) => row,
                        Err(error) => return Ok(Err(mint_sql_error(error))),
                    };
                    let Some(row) = row else {
                        return Ok(Err(RewardClaimInboxError::CapacityExceeded));
                    };
                    let used = u8::try_from(row.try_get::<i16, _>("work_units_used")?)
                        .map_err(|_| DurabilityError::InvalidStoredState)?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(used))
                })
            })
            .await??;
        candidate.work_units_used = used;
        Ok(pass)
    }

    /// Perform the actual fresh mint, Inbox placement and registered audit, then
    /// let the source record its claim and item bindings in the same transaction.
    /// The MAIL runner commits all of them together or rolls all value back.
    pub async fn commit_reward_claim_inbox_mint<T, C, F>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        candidate: &mut RewardClaimInboxMintCandidate,
        owner: &mut C,
        operation: F,
    ) -> Result<RewardClaimInboxOutcome<T>, RewardClaimInboxError>
    where
        T: Send + 'static,
        C: Send,
        F: for<'a, 'connection> FnOnce(
                &'a mut RewardClaimInboxTransaction<'connection>,
                &'a mut C,
            ) -> Pin<
                Box<dyn Future<Output = Result<T, RewardClaimInboxError>> + Send + 'a>,
            > + Send
            + 'static,
    {
        self.commit_inbox_mint(
            authority,
            node,
            InboxAuthority::Character(fence),
            candidate,
            owner,
            operation,
        )
        .await
    }

    pub async fn commit_hireling_inbox_mint<T, C, F>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        candidate: &mut RewardClaimInboxMintCandidate,
        owner: &mut C,
        operation: F,
    ) -> Result<RewardClaimInboxOutcome<T>, RewardClaimInboxError>
    where
        T: Send + 'static,
        C: Send,
        F: for<'a, 'connection> FnOnce(
                &'a mut RewardClaimInboxTransaction<'connection>,
                &'a mut C,
            ) -> Pin<
                Box<dyn Future<Output = Result<T, RewardClaimInboxError>> + Send + 'a>,
            > + Send
            + 'static,
    {
        self.commit_inbox_mint(
            authority,
            node,
            InboxAuthority::Hireling(fence),
            candidate,
            owner,
            operation,
        )
        .await
    }

    pub async fn commit_hireling_recall_inbox_mint<T, C, F>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        recall: HirelingRecallRequest,
        candidate: &mut RewardClaimInboxMintCandidate,
        owner: &mut C,
        operation: F,
    ) -> Result<RewardClaimInboxOutcome<T>, RewardClaimInboxError>
    where
        T: Send + 'static,
        C: Send,
        F: for<'a, 'connection> FnOnce(
                &'a mut RewardClaimInboxTransaction<'connection>,
                &'a mut C,
            ) -> Pin<
                Box<dyn Future<Output = Result<T, RewardClaimInboxError>> + Send + 'a>,
            > + Send
            + 'static,
    {
        self.commit_inbox_mint(
            authority,
            node,
            InboxAuthority::Recall(recall),
            candidate,
            owner,
            operation,
        )
        .await
    }

    async fn commit_inbox_mint<T, C, F>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        authority_kind: InboxAuthority,
        candidate: &mut RewardClaimInboxMintCandidate,
        owner: &mut C,
        operation: F,
    ) -> Result<RewardClaimInboxOutcome<T>, RewardClaimInboxError>
    where
        T: Send + 'static,
        C: Send,
        F: for<'a, 'connection> FnOnce(
                &'a mut RewardClaimInboxTransaction<'connection>,
                &'a mut C,
            ) -> Pin<
                Box<dyn Future<Output = Result<T, RewardClaimInboxError>> + Send + 'a>,
            > + Send
            + 'static,
    {
        if let Some(positions) = self
            .reconcile_reward_claim_inbox(authority, candidate.plan())
            .await?
        {
            return Ok(RewardClaimInboxOutcome::AlreadyCommitted(positions));
        }
        let pass = self
            .charge_reward_claim_inbox_mint(authority, candidate)
            .await?;
        let frozen = candidate.frozen.clone();
        self.with_inbox_authority(
            authority,
            node,
            authority_kind,
            candidate.plan(),
            Some(pass),
            owner,
            move |context, owner| {
                Box::pin(async move {
                    mint_inbox(context, &frozen).await?;
                    operation(context, owner).await
                })
            },
        )
        .await
    }
}

async fn mint_inbox(
    context: &mut RewardClaimInboxTransaction<'_>,
    frozen: &FrozenInboxMint,
) -> Result<(), RewardClaimInboxError> {
    context.assert_same_transaction().await?;
    if context.plan != frozen.plan {
        return Err(RewardClaimInboxError::ConflictingDelivery);
    }
    let tuple = context.transaction.tuple();
    let positions = mint_frozen_in_transaction(
        &mut context.transaction,
        tuple,
        frozen,
        context.connection_generation,
        context.character_lease_generation,
        context.house_authority.as_ref(),
    )
    .await?;
    context.positions = positions.into_iter().map(Some).collect();
    Ok(())
}

impl RewardClaimInboxMintCandidate {
    /// Compose a fresh source claim with the native reservation, mint, Inbox and
    /// audit in one already fenced transaction. A definite rollback retains none
    /// of them; the source's immutable receipt resolves an unknown commit.
    pub(crate) async fn mint_atomic_in_transaction(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        tuple: SelectedType2Tuple,
        fence: CurrentCharacterItemFence,
        source_plan: RewardClaimInboxPlan,
        request: RewardClaimInboxMintRequest,
    ) -> Result<Vec<RewardClaimInboxPosition>, RewardClaimInboxError> {
        source_plan.validate()?;
        let crate::foundation::RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } = fence.runtime_scope
        else {
            return Err(RewardClaimInboxError::AuthorityRejected);
        };
        if source_plan.character_id != fence.character_id
            || source_plan.command.game_session_id() != fence.game_session_id
            || source_plan.world_id != world_id
            || source_plan.channel_id != channel_id
            || source_plan.item_instance_ids.len() != request.outputs.len()
        {
            return Err(RewardClaimInboxError::AuthorityRejected);
        }
        let spec = mint_spec(&request)?;
        let plan = bound_plan(&source_plan, &spec);
        let binding = plan.binding();
        let mint_intent_sha256 = Sha256::digest(&spec).into();
        let item_ids: Vec<String> = plan
            .item_instance_ids
            .iter()
            .map(|bytes| bytes.iter().map(|b| format!("{b:02x}")).collect())
            .collect();
        let row = sqlx::query(
            "SELECT event_id::text AS event_id, occurred_at FROM game_reward_claim_inbox_mint_reserve(\
             encode($1,'hex')::uuid,$2::text::numeric,encode($3,'hex')::uuid,\
             encode($4,'hex')::uuid,encode($5,'hex')::uuid,encode($6,'hex')::uuid,\
             $7,$8,$9::text[]::uuid[],$10)",
        )
        .bind(plan.command.game_session_id().as_bytes().as_slice())
        .bind(plan.command.command_id().get().to_string())
        .bind(plan.character_id.as_bytes().as_slice())
        .bind(plan.world_id.as_bytes().as_slice())
        .bind(plan.channel_id.as_bytes().as_slice())
        .bind(plan.transaction_id.as_slice())
        .bind(source_plan.source_binding.as_slice())
        .bind(binding.as_slice())
        .bind(item_ids)
        .bind(spec)
        .fetch_one(&mut **tx)
        .await
        .map_err(mint_sql_error)?;
        let event_id = uuid_text(row.try_get("event_id")?)?;
        let occurred_at: i64 = row.try_get("occurred_at")?;
        if occurred_at <= 0
            || occurred_at
                .checked_add(common::AUDIT_RETENTION_P90D_MS)
                .is_none()
        {
            return Err(RewardClaimInboxError::InvalidPlan);
        }
        let charged: Option<i16> = sqlx::query_scalar(
            "SELECT work_units_used FROM game_reward_claim_inbox_mint_charge(\
             encode($1,'hex')::uuid,$2::text::numeric,encode($3,'hex')::uuid,$4)",
        )
        .bind(plan.command.game_session_id().as_bytes().as_slice())
        .bind(plan.command.command_id().get().to_string())
        .bind(plan.transaction_id.as_slice())
        .bind(binding.as_slice())
        .fetch_optional(&mut **tx)
        .await
        .map_err(mint_sql_error)?;
        if !charged.is_some_and(|used| (1..=i16::from(RL08_RETRY_WORK_UNITS_MAX)).contains(&used)) {
            return Err(RewardClaimInboxError::CapacityExceeded);
        }
        mint_frozen_in_transaction(
            tx,
            tuple,
            &FrozenInboxMint {
                plan,
                request,
                source_binding: source_plan.source_binding,
                mint_intent_sha256,
                event_id,
                occurred_at,
            },
            fence.connection_generation.get(),
            fence.character_lease_generation,
            None,
        )
        .await
    }

    /// Existing mint/Inbox/audit owner participates in a composed, already fenced
    /// transaction. Preparation and retry-budget charging are separate durable passes.
    pub(crate) async fn mint_in_transaction(
        &self,
        tx: &mut Type2Transaction<'_>,
        fence: CurrentCharacterItemFence,
    ) -> Result<Vec<RewardClaimInboxPosition>, RewardClaimInboxError> {
        if self.work_units_used == 0
            || self.work_units_used > RL08_RETRY_WORK_UNITS_MAX
            || self.frozen.plan.character_id != fence.character_id
            || self.frozen.plan.command.game_session_id() != fence.game_session_id
            || self.frozen.plan.world_id != fence.runtime_scope.world_id()
        {
            return Err(RewardClaimInboxError::AuthorityRejected);
        }
        let tuple = tx.tuple();
        mint_frozen_in_transaction(
            tx,
            tuple,
            &self.frozen,
            fence.connection_generation.get(),
            fence.character_lease_generation,
            None,
        )
        .await
    }

    pub(crate) fn outputs(&self) -> &[RewardClaimInboxMintOutput] {
        &self.frozen.request.outputs
    }
}

async fn mint_frozen_in_transaction(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tuple: SelectedType2Tuple,
    frozen: &FrozenInboxMint,
    connection_generation: u64,
    character_lease_generation: u64,
    house_authority: Option<&authority::HouseAuditAuthority>,
) -> Result<Vec<RewardClaimInboxPosition>, RewardClaimInboxError> {
    let plan = &frozen.plan;
    let binding = plan.binding();
    // This narrow function reads the immutable reservation; it accepts no new
    // item definition, quantity or source facts from the commit caller.
    sqlx::query(
        "SELECT game_reward_claim_inbox_mint_begin(encode($1,'hex')::uuid,\
        $2::text::numeric,encode($3,'hex')::uuid,$4)",
    )
    .bind(plan.command.game_session_id().as_bytes().as_slice())
    .bind(plan.command.command_id().get().to_string())
    .bind(plan.transaction_id.as_slice())
    .bind(binding.as_slice())
    .execute(&mut **tx)
    .await
    .map_err(mint_sql_error)?;
    let mut outputs = Vec::with_capacity(plan.item_instance_ids.len());
    let mut positions = Vec::with_capacity(plan.item_instance_ids.len());
    for (item, source) in plan.item_instance_ids.iter().zip(&frozen.request.outputs) {
        let position = deliver_fresh_in_transaction(tx, plan, &binding, *item).await?;
        positions.push(position);
        outputs.push(RewardClaimInboxMintOutputV1 {
            after: Some(OneItemStateV1 {
                item_instance_id: item.to_vec(),
                world_id: plan.world_id.as_bytes().to_vec(),
                definition: Some(definition(&source.item.definition)),
                quantity: source.quantity,
                lifecycle: common::ITEM_LIFECYCLE_LIVE,
                key_number: source.key_number.map(u32::from).unwrap_or(0),
            }),
            ordinal: position.ordinal,
            source_line: source.source_line,
        });
    }
    let payload = OneItemRewardClaimMintV1 {
        after: None,
        destination: None,
        before_semantically_absent: true,
        source: Some(OneItemRewardClaimCauseV1 {
            boss_reward: None,
            typed_cause: REWARD_CLAIM_MINT_TYPED_CAUSE.into(),
            content_revision: frozen.request.content_revision.clone(),
            ruleset_revision: frozen.request.ruleset_revision.clone(),
            sim_revision: frozen.request.sim_revision.clone(),
            command_ref: Some(OneItemCommandRefV1 {
                game_session_id: plan.command.game_session_id().as_bytes().to_vec(),
                command_id: plan.command.command_id().get(),
            }),
            reward_claim: Some(definition(&frozen.request.claim)),
        }),
        belt: false,
        inbox: Some(RewardClaimInboxMintV1 {
            character_id: plan.character_id.as_bytes().to_vec(),
            world_id: plan.world_id.as_bytes().to_vec(),
            expected_session_generation: connection_generation,
            source_binding: frozen.source_binding.to_vec(),
            outputs,
            plan_binding: binding.to_vec(),
            mint_intent_sha256: frozen.mint_intent_sha256.to_vec(),
            expected_character_lease_generation: character_lease_generation,
            house_key: house_authority.map(|scope| scope.house.clone()),
            house_scope_ownership_generation: house_authority.map(|scope| scope.generation),
            house_authority_kind: house_authority.map(|scope| u32::from(scope.kind)),
        }),
    };
    let envelope = audit::encode_reward_claim_mint_event(
        RewardClaimMintEventIdentity {
            event_id: frozen.event_id,
            transaction_id: plan.transaction_id,
            occurred_at_unix_ms: frozen.occurred_at,
            channel_id: *plan.channel_id.as_bytes(),
            server_build_id: SERVER_BUILD_ID,
        },
        payload,
        tuple.tuple(),
    )
    .map_err(audit_error)?;
    let envelope_hash: [u8; 32] = Sha256::digest(&envelope).into();
    sqlx::query(
        "SELECT game_reward_claim_inbox_mint_finish(encode($1,'hex')::uuid,\
        $2::text::numeric,encode($3,'hex')::uuid,$4,$5::text::numeric,$6::text::numeric,$7)",
    )
    .bind(plan.command.game_session_id().as_bytes().as_slice())
    .bind(plan.command.command_id().get().to_string())
    .bind(plan.transaction_id.as_slice())
    .bind(binding.as_slice())
    .bind(connection_generation.to_string())
    .bind(character_lease_generation.to_string())
    .bind(envelope_hash.as_slice())
    .execute(&mut **tx)
    .await
    .map_err(mint_sql_error)?;
    if let Some(scope) = house_authority {
        sqlx::query(
            "INSERT INTO game_hireling_inbox_scope_receipts(transaction_id,world_id,house_key,scope_ownership_generation,authority_kind) \
             VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4::text::numeric,$5)",
        ).bind(plan.transaction_id.as_slice()).bind(plan.world_id.as_bytes().as_slice())
         .bind(&scope.house).bind(scope.generation.to_string()).bind(i16::from(scope.kind))
         .execute(&mut **tx).await.map_err(mint_sql_error)?;
    }
    sqlx::query(
        "INSERT INTO game_item_audit_outbox(event_id,transaction_id,transaction_ordinal,\
        transaction_count,event_type_id,schema_revision,retention_profile_id,item_instance_id,\
        occurred_at,expires_at,envelope,envelope_sha256,publication_state) VALUES(\
        encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,1,2,$3,$4,encode($5,'hex')::uuid,\
        $6,$6+$7,$8,sha256($8),1)",
    )
    .bind(frozen.event_id.as_slice())
    .bind(plan.transaction_id.as_slice())
    .bind(i64::from(tuple.schema_revision()))
    .bind(tuple.retention_profile_id())
    .bind(plan.item_instance_ids[0].as_slice())
    .bind(frozen.occurred_at)
    .bind(common::AUDIT_RETENTION_P90D_MS)
    .bind(envelope)
    .execute(&mut **tx)
    .await?;
    Ok(positions)
}

#[cfg(test)]
mod tests;
