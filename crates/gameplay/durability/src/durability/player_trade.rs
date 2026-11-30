//! Staged TRADE-PLAYER-1 durable owner (PLAYER-TRADE0 §§5-6).
//! SESSION-INGRESS-1 owns future issuance and physical exclusion. These storage
//! ports do not admit commands, install a Channel owner or activate a wire family.
//! Freeze the complete request before awaiting storage. On an unknown result retain
//! it and the TRANSFERRING actor indexes; reconcile under the occurrence lock first.

pub mod audit;
mod snapshot;
mod storage;

use super::character_authority::ReconciledCharacterAuthority;
use super::item_loop_move::ItemLoopContent;
use super::item_transfer::{CurrentCharacterItemFence, scope_of};
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use crate::foundation::CommandRef;
use oteryn_gameplay_economy::player_trade::{Refusal, TradeFlag};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Must resolve the actual tradeable flag and pickupability from admitted Content.
/// A Market flag is never a substitute. Unknown *tradeable* is allowed; unknown
/// pickupability is not. The owner re-resolves this at every accept and at commit.
pub trait PlayerTradeContent: ItemLoopContent {
    fn player_trade_flags(
        &self,
        definition: &super::item_mint::TypedDefinitionRef,
    ) -> Option<(TradeFlag, bool)>;
}

/// Immutable complete before-state captured by this owner under both Character locks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TradeLeaf {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    contents: Vec<TradeLeaf>,
    item: Value,
    entry: Value,
    key: Option<Value>,
    timed: Option<Value>,
    text: Option<Value>,
    text_revision: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    attributes: Option<Value>,
}

impl TradeLeaf {
    /// Frozen descendants in breadth-first display order; their parents precede them.
    pub fn contents(&self) -> &[TradeLeaf] {
        &self.contents
    }

    /// Project the frozen item onto the trade wire using its pinned definition reference.
    pub fn project_offer(
        &self,
        definition: u32,
    ) -> Result<oteryn_protocol_oteryn::player_trade::Offer, DurabilityError> {
        let fluid = self.attributes.as_ref().and_then(|attrs| attrs.get("fluid"));
        let sub_type = if let Some(fluid) = fluid {
            u32::try_from(snapshot::number(fluid, "fluid_subtype")?)
                .map_err(|_| DurabilityError::InvalidStoredState)?
        } else {
            0
        };
        Ok(oteryn_protocol_oteryn::player_trade::Offer {
            definition,
            appearance_id: None,
            count: self.definition_and_quantity()?.1,
            sub_type,
        })
    }

    /// Resolve only an identity when a writer checks whether this offer reserves it.
    pub fn instance_at(&self, index: u8) -> Result<Option<[u8; 16]>, DurabilityError> {
        let node = if index == 0 {
            Some(self)
        } else {
            self.contents.get(usize::from(index) - 1)
        };
        node.map(|leaf| snapshot::uuid(&leaf.item, "item_instance_id"))
            .transpose()
    }

    /// An inspection index is local to this frozen offer and never a transferable handle.
    pub fn indexed_item(
        &self,
        index: u8,
    ) -> Result<Option<([u8; 16], super::item_mint::TypedDefinitionRef, u32)>, DurabilityError>
    {
        let Some(identity) = self.instance_at(index)? else {
            return Ok(None);
        };
        let leaf = if index == 0 {
            self
        } else {
            self.contents
                .get(usize::from(index) - 1)
                .ok_or(DurabilityError::InvalidStoredState)?
        };
        let (definition, count) = leaf.definition_and_quantity()?;
        Ok(Some((identity, definition, count)))
    }

    /// Relative parent index in this frozen offer, with index zero naming its root.
    pub fn parent_index(&self, index: usize) -> Result<Option<u8>, DurabilityError> {
        let Some(child) = self.contents.get(index) else {
            return Ok(None);
        };
        let parent = snapshot::uuid(&child.entry, "parent_item_instance_id")?;
        for (position, item) in std::iter::once(self)
            .chain(self.contents.iter().take(index))
            .enumerate()
        {
            if snapshot::uuid(&item.item, "item_instance_id")? == parent {
                return Ok(u8::try_from(position).ok());
            }
        }
        Err(DurabilityError::InvalidStoredState)
    }

    /// Content identity and whole quantity for the session-local offer projection.
    pub fn definition_and_quantity(
        &self,
    ) -> Result<(super::item_mint::TypedDefinitionRef, u32), DurabilityError> {
        Ok((
            snapshot::definition(&self.item)?,
            u32::try_from(snapshot::number(&self.item, "quantity")?)
                .map_err(|_| DurabilityError::InvalidStoredState)?,
        ))
    }
}

/// First terminal accept and second pending accept, with captured session/lease/scope fences.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TradeParticipant {
    pub accepted: CurrentCharacterItemFence,
    pub command: CommandRef,
    pub leaf: TradeLeaf,
}

/// Frozen native request, not a proof of legitimate FND issuance. Participants are
/// always [first accepter, triggering accepter]. Only the first connection may advance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerTradeRequest {
    /// Native counter-offer CommandRef identifying the immutable READY pair.
    pub pair: CommandRef,
    pub occurrence_id: [u8; 16],
    pub transaction_id: [u8; 16],
    pub event_id: [u8; 16],
    pub occurred_at_unix_ms: i64,
    pub participants: [TradeParticipant; 2],
    pub content_digest: [u8; 32],
    pub weight_digest: [u8; 32],
    pub node_id: [u8; 16],
    pub node_registration_revision: u64,
    pub content_revision: String,
    pub ruleset_revision: String,
    pub sim_revision: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TradeReceipt {
    Committed,
    AlreadyCommitted,
    Absent,
    Busy,
}

type Pass<T> = Result<Result<T, Refusal>, DurabilityError>;

fn fence_binding(fence: &CurrentCharacterItemFence) -> Result<Value, DurabilityError> {
    let (world, channel) = scope_of(fence).map_err(|_| DurabilityError::InvalidStoredState)?;
    Ok(json!({
        "character": fence.character_id.as_bytes(), "session": fence.game_session_id.as_bytes(),
        "connection": fence.connection_generation.get(), "lease": fence.character_lease_generation,
        "world": world.as_bytes(), "channel": channel.as_bytes(),
        "scope_generation": fence.scope_ownership_generation.get(),
    }))
}

impl PlayerTradeRequest {
    fn binding(&self) -> Result<Vec<u8>, DurabilityError> {
        let parties = self
            .participants
            .iter()
            .map(|p| {
                use sha2::{Digest, Sha256};
                let mut leaf = serde_json::to_value(&p.leaf).map_err(|_| DurabilityError::InvalidStoredState)?;
                leaf.as_object_mut().ok_or(DurabilityError::InvalidStoredState)?.remove("contents");
                let mut party = json!({ "fence": fence_binding(&p.accepted)?, "command": p.command.command_id().get(), "leaf": leaf });
                if !p.leaf.contents.is_empty() {
                    let mut nodes = std::iter::once(&p.leaf).chain(&p.leaf.contents).map(|leaf| {
                        let id = snapshot::uuid(&leaf.item, "item_instance_id")?;
                        let mut value = serde_json::to_value(leaf).map_err(|_| DurabilityError::InvalidStoredState)?;
                        value.as_object_mut().ok_or(DurabilityError::InvalidStoredState)?.remove("contents");
                        Ok((id,value))
                    }).collect::<Result<Vec<_>,DurabilityError>>()?;
                    nodes.sort_unstable_by_key(|(id,_)| *id);
                    let snapshots: Vec<_> = nodes.iter().map(|(_,value)| value).collect();
                    let contents = serde_json::to_vec(&snapshots).map_err(|_| DurabilityError::InvalidStoredState)?;
                    party["contents_count"] = json!(nodes.len());
                    party["contents_sha256"] = json!(Sha256::digest(&contents).to_vec());
                }
                Ok(party)
            })
            .collect::<Result<Vec<_>, DurabilityError>>()?;
        serde_json::to_vec(&json!({
            "version": 1, "pair": {"session": self.pair.game_session_id().as_bytes(), "command": self.pair.command_id().get()}, "occurrence": self.occurrence_id, "transaction": self.transaction_id,
            "event": self.event_id, "time": self.occurred_at_unix_ms, "parties": parties,
            "content": self.content_digest, "weights": self.weight_digest,
            "node": self.node_id, "node_revision": self.node_registration_revision,
            "content_revision": self.content_revision, "ruleset_revision": self.ruleset_revision,
            "sim_revision": self.sim_revision,
        }))
        .map_err(|_| DurabilityError::InvalidStoredState)
    }

    fn valid(&self) -> bool {
        let [a, b] = &self.participants;
        self.participants.iter().any(|p| {
            p.accepted.game_session_id == self.pair.game_session_id()
                && self.pair.command_id() < p.command.command_id()
        }) && self.content_digest != [0; 32]
            && self.weight_digest != [0; 32]
            && self.node_registration_revision > 0
            && self.occurred_at_unix_ms > 0
            && a.accepted.character_id != b.accepted.character_id
            && a.accepted.game_session_id != b.accepted.game_session_id
            && a.command.game_session_id() == a.accepted.game_session_id
            && b.command.game_session_id() == b.accepted.game_session_id
            && scope_of(&a.accepted)
                .ok()
                .is_some_and(|s| Some(s) == scope_of(&b.accepted).ok())
            && self
                .participants
                .iter()
                .all(|p| p.accepted.character_lease_generation > 0)
            && [&self.occurrence_id, &self.transaction_id, &self.event_id]
                .iter()
                .all(|id| super::item_mint_audit::check_uuid_v7(*id).is_ok())
            && [
                &self.content_revision,
                &self.ruleset_revision,
                &self.sim_revision,
            ]
            .iter()
            .all(|s| super::item_mint_audit::check_technical_text(s).is_ok())
    }
}

type TradeSight<'a> = (
    &'a crate::content::QualifiedNativeEntryRoom,
    &'a [(super::native_world_read::PreparedProjectileTileRead, bool)],
);

impl DurabilityRoot {
    /// Capture the first offer under its actual session, Content and Character root fence.
    pub async fn observe_player_trade_offer(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        item: [u8; 16],
        digest: [u8; 32],
    ) -> Pass<TradeLeaf> {
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = super::db::begin_semantic_transaction(holder, deadline).await?;
                    match super::character_equipment::assert_current_equipment_in_transaction(
                        &mut tx,
                        &record,
                        &node,
                        &fence,
                        Some(command),
                        digest,
                    )
                    .await
                    {
                        Ok(_) => {}
                        Err(super::character_equipment::EquipmentError::Rejected(_)) => {
                            return Ok(Err(Refusal::Rejected));
                        }
                        Err(super::character_equipment::EquipmentError::Database(e)) => {
                            return Err(e.into());
                        }
                        Err(super::character_equipment::EquipmentError::Durability(e)) => {
                            return Err(e);
                        }
                    }
                    let result = snapshot::read_leaves(&mut tx, &[fence], [item])
                        .await?
                        .map(|[leaf]| leaf);
                    super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(result)
                })
            })
            .await
    }

    /// Recheck room and incoming weight before either acceptance, without removing a source.
    #[allow(clippy::too_many_arguments)]
    pub async fn preflight_player_trade<C: PlayerTradeContent>(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fences: [CurrentCharacterItemFence; 2],
        commands: [CommandRef; 2],
        items: [[u8; 16]; 2],
        digest: [u8; 32],
        content: &C,
    ) -> Pass<[TradeLeaf; 2]> {
        // This reader remains the single capture path, also used by writer qualification.
        let leaves = match self
            .observe_player_trade(recovery, node, fences, commands, items, digest)
            .await?
        {
            Ok(leaves) => leaves,
            Err(reason) => return Ok(Err(reason)),
        };
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let mut context = content;
        self.try_issue_semantic_pass()?
            .run_with_context(&mut context, move |holder, deadline, content| {
                Box::pin(async move {
                    let mut tx = super::db::begin_semantic_transaction(holder, deadline).await?;
                    if !snapshot::fence_pair(&mut tx, &record, &node, &fences, &commands, digest)
                        .await?
                    {
                        return Ok(Err(Refusal::Rejected));
                    }
                    let current = match snapshot::read_pair(&mut tx, &fences, items).await? {
                        Ok(v) => v,
                        Err(e) => return Ok(Err(e)),
                    };
                    if current != leaves {
                        return Ok(Err(Refusal::Stale));
                    }
                    let result = snapshot::destinations(&mut tx, &fences, *content, &leaves)
                        .await?
                        .map(|_| leaves);
                    super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(result)
                })
            })
            .await
    }

    /// Observe whole direct-backpack leaves under both current fences. Does not
    /// reserve items or authorize a trade; the runtime still owns every L3 check.
    pub async fn observe_player_trade(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fences: [CurrentCharacterItemFence; 2],
        commands: [CommandRef; 2],
        items: [[u8; 16]; 2],
        content_digest: [u8; 32],
    ) -> Pass<[TradeLeaf; 2]> {
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = super::db::begin_semantic_transaction(holder, deadline).await?;
                    if !snapshot::fence_pair(
                        &mut tx,
                        &record,
                        &node,
                        &fences,
                        &commands,
                        content_digest,
                    )
                    .await?
                    {
                        return Ok(Err(Refusal::Rejected));
                    }
                    let leaves = snapshot::read_pair(&mut tx, &fences, items).await?;
                    super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(leaves)
                })
            })
            .await
    }

    /// One type-2 transaction, replay before live fences, no persistent reservation.
    /// Unknown storage/COMMIT results must keep TRANSFERRING until reconciliation.
    pub async fn exchange_player_trade_checked<C: PlayerTradeContent, F>(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        current: [CurrentCharacterItemFence; 2],
        content: &C,
        request: PlayerTradeRequest,
        (sight, reprove): (TradeSight<'_>, F),
    ) -> Pass<TradeReceipt>
    where
        F: FnOnce() -> Pass<()> + Send,
    {
        self.exchange_player_trade_inner(recovery, node, current, content, request,
            (Some(sight), reprove)).await
    }

    /// Database-only fixtures exercise custody and receipt replay without a runtime.
    #[cfg(feature = "test-support")]
    pub async fn exchange_player_trade<C: PlayerTradeContent>(
        &self,
        permit: &super::spell_owner_commit::SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        current: [CurrentCharacterItemFence; 2],
        content: &C,
        request: PlayerTradeRequest,
    ) -> Pass<TradeReceipt> {
        permit.check_scope(request.participants[0].accepted.runtime_scope)?;
        self.exchange_player_trade_inner(recovery, node, current, content, request,
            (None, || Ok(Ok(())))).await
    }

    async fn exchange_player_trade_inner<C: PlayerTradeContent, F>(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        current: [CurrentCharacterItemFence; 2],
        content: &C,
        request: PlayerTradeRequest,
        (sight, reprove): (Option<TradeSight<'_>>, F),
    ) -> Pass<TradeReceipt>
    where
        F: FnOnce() -> Pass<()> + Send,
    {
        if !request.valid() {
            return Ok(Err(Refusal::Rejected));
        }
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let mut context = (content, sight, Some(reprove), false);
        let pass = match self.try_issue_semantic_pass() {
            Ok(pass) => pass,
            Err(DurabilityError::RootUnavailable) => return Ok(Ok(TradeReceipt::Busy)),
            Err(error) => return Err(error),
        };
        let result = pass
            .run_with_context(&mut context, move |holder, deadline, context| {
                Box::pin(async move {
                    let mut tx = super::db::begin_type2_transaction(holder, deadline).await?;
                    super::character_authority::assert_recovery_fence(&mut tx, &record).await?;
                    super::db::lock_admission_relations(&mut tx).await?;
                    storage::lock_occurrence(&mut tx, request.occurrence_id).await?;
                    let intent = request.binding()?;
                    if intent.len() > 32768 {
                        return Ok(Err(Refusal::Rejected));
                    }
                    match storage::lookup(&mut tx, &request, &intent).await? {
                        Ok(TradeReceipt::Absent) => {}
                        result => return Ok(result),
                    }
                    let result = storage::apply(
                        &mut tx, &record, &node, &current, context.0, &request, &intent, context.1,
                    )
                    .await?;
                    if result.is_ok() {
                        let reprove = context.2.take().ok_or(DurabilityError::Unavailable)?;
                        if let Err(refusal) = reprove()? {
                            return Ok(Err(refusal));
                        }
                        context.3 = true;
                        tx.commit(deadline).await?;
                    }
                    Ok(result)
                })
            })
            .await;
        match result {
            Err(DurabilityError::RootUnavailable | DurabilityError::RootPassDeadlineExceeded
                | DurabilityError::Database(super::SqlxFailureClass::RetryableStatement))
                if !context.3 => Ok(Ok(TradeReceipt::Busy)),
            result => result,
        }
    }

    /// A matching receipt is historical evidence: no current session/content fence
    /// is required. Absent is proven only after the in-flight occurrence lock.
    pub async fn reconcile_player_trade(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        request: PlayerTradeRequest,
    ) -> Pass<TradeReceipt> {
        if !request.valid() {
            return Ok(Err(Refusal::Rejected));
        }
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = super::db::begin_semantic_transaction(holder, deadline).await?;
                    super::character_authority::assert_recovery_fence(&mut tx, &record).await?;
                    storage::lock_occurrence(&mut tx, request.occurrence_id).await?;
                    let result = storage::lookup(&mut tx, &request, &request.binding()?).await?;
                    super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(result)
                })
            })
            .await
    }
}
