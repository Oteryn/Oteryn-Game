//! W18: current named-House containers use the existing nested item graph.
//! Crystal data/items/items.xml:65374-65384 gives cupboard capacity8; ordinary
//! Container::queryAdd/queryRemove retains container contents and item lineage.
use super::*;
use crate::durability::command_replay::{ReceiptKey, finish_receipt_read};
use crate::durability::consume_transform::{HouseActionContext, HouseReceiptContext};
use oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT;

mod floor;
pub use floor::{HouseFloorMove, HouseFloorOutcome, HouseFloorTarget};

/// Command 9's retained payload and the parent in the source's open container view.
#[derive(Clone, Copy, Debug)]
pub struct HouseMoveBinding<'a> {
    pub wire: &'a [u8],
    pub source_parent: Option<[u8; 16]>,
}

/// Native supplementary capability446 is authenticated by the command owner.
#[derive(Clone)]
pub(super) struct HouseLoopContext {
    context: HouseActionContext,
    house_capacity_v2: bool,
    pub(super) wire: Option<Vec<u8>>,
    pub(super) source_parent: Option<[u8; 16]>,
}
impl HouseLoopContext {
    fn new(
        context: HouseActionContext,
        house_capacity_v2: bool,
        binding: Option<HouseMoveBinding<'_>>,
    ) -> Self {
        Self {
            context,
            house_capacity_v2,
            wire: binding.map(|binding| binding.wire.to_vec()),
            source_parent: binding.and_then(|binding| binding.source_parent),
        }
    }
    pub(super) fn capacity_limit(&self) -> u32 {
        if self.house_capacity_v2 { 25 } else { 20 }
    }
}
impl std::ops::Deref for HouseLoopContext {
    type Target = HouseActionContext;
    fn deref(&self) -> &HouseActionContext {
        &self.context
    }
}
#[derive(Clone)]
pub(super) struct HousePath {
    pub root: [u8; 16],
    pub depth: i32,
}

async fn origin_channel(
    tx: &mut Transaction<'_, Postgres>,
    fence: &CurrentCharacterItemFence,
) -> LoopResult<Option<[u8; 16]>> {
    let origin: Option<Vec<u8>> = sqlx::query_scalar("SELECT uuid_send(origin_channel_id) FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid")
        .bind(fence.game_session_id.as_bytes().as_slice()).bind(fence.character_id.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
    Ok(origin
        .map(|origin| {
            origin
                .try_into()
                .map_err(|_| DurabilityError::InvalidStoredState)
        })
        .transpose()?)
}

pub(super) async fn custody_current(
    tx: &mut Transaction<'_, Postgres>,
    node: &NodeIncarnationProof,
    context: &HouseActionContext,
) -> LoopResult<bool> {
    super::super::db::lock_admission_relations(tx).await?;
    let fence = context.fence();
    let Some(origin) = origin_channel(tx, &fence).await? else {
        return Ok(false);
    };
    let current =
        super::super::house_hireling::fence::assert_house_custody_fence(tx, node, &fence, origin)
            .await?;
    Ok(current.as_ref() == Some(context.house()))
}

pub(super) async fn current(
    tx: &mut Transaction<'_, Postgres>,
    node: &NodeIncarnationProof,
    context: &HouseActionContext,
) -> LoopResult<bool> {
    if !custody_current(tx, node, context).await? {
        return Ok(false);
    }
    let fence = context.fence();
    let valid: bool = sqlx::query_scalar("SELECT game_item_action_house_current(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,$4::text::numeric,$5::text::numeric,encode($6,'hex')::uuid,$7::text::numeric,encode($8,'hex')::uuid,$9)")
        .bind(fence.game_session_id.as_bytes().as_slice()).bind(fence.character_id.as_bytes().as_slice())
        .bind(fence.connection_generation.get().to_string()).bind(fence.character_lease_generation.to_string())
        .bind(fence.scope_ownership_generation.get().to_string()).bind(node.fact().node_id().as_bytes().as_slice())
        .bind(node.fact().registration_revision().to_string()).bind(context.house().world_id().as_bytes().as_slice())
        .bind(context.house().house_key()).fetch_one(&mut **tx).await?;
    if !valid {
        return Ok(false);
    }
    use super::super::house_hireling::fence::lock_house_inventory_access;
    if !lock_house_inventory_access(tx, node, &fence, context.house()).await? {
        return refuse(LoopMoveRefusal::HouseAccess);
    }
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:house-items:'||encode($1,'hex')::uuid::text||':'||$2,0))")
        .bind(context.house().world_id().as_bytes().as_slice())
        .bind(context.house().house_key()).execute(&mut **tx).await?;
    Ok(true)
}

/// [`current`] for a look: the session's custody of this House and its access, without a lock.
async fn observed_current(
    tx: &mut Transaction<'_, Postgres>,
    node: &NodeIncarnationProof,
    context: &HouseActionContext,
) -> LoopResult<bool> {
    use super::super::house_hireling::fence::{observe_house_access, observe_house_custody_fence};
    let fence = context.fence();
    let Some(origin) = origin_channel(tx, &fence).await? else {
        return Ok(false);
    };
    let house = observe_house_custody_fence(tx, node, &fence, origin).await?;
    Ok(house.as_ref() == Some(context.house())
        && observe_house_access(tx, context.house(), fence.character_id)
            .await?
            .is_some())
}

pub(super) fn receipt_matches(
    row: &sqlx::postgres::PgRow,
    context: &HouseActionContext,
    wire: Option<&[u8]>,
) -> LoopResult<bool> {
    let fence = context.fence();
    let Some(instance) = optional_uuid(row.try_get("instance_id")?)? else {
        return Ok(false);
    };
    if uuid_text(row.try_get("character_id")?)? != *fence.character_id.as_bytes()
        || uuid_text(row.try_get("world_id")?)? != *context.house().world_id().as_bytes()
        || instance != context.house().instance_id()
        || row.try_get::<i16, _>("scope_kind")? != 2
        || row.try_get::<String, _>("connection_generation")?
            != fence.connection_generation.get().to_string()
        || row.try_get::<String, _>("lease_generation")?
            != fence.character_lease_generation.to_string()
        || row.try_get::<String, _>("scope_generation")?
            != fence.scope_ownership_generation.get().to_string()
    {
        return Ok(false);
    }
    let intent: Vec<u8> = row.try_get("intent")?;
    let intent: serde_json::Value =
        serde_json::from_slice(&intent).map_err(|_| DurabilityError::InvalidStoredState)?;
    Ok(
        intent["house"].as_str() == Some(context.house().house_key())
            && match wire {
                Some(wire) => {
                    intent["command_type"] == json!(COMMAND_TYPE_ITEM_MOVE_INTENT)
                        && intent["wire"] == json!(wire)
                }
                None => intent.get("wire").is_none(),
            },
    )
}

pub(super) async fn path(
    tx: &mut Transaction<'_, Postgres>,
    context: &HouseActionContext,
    item: [u8; 16],
) -> LoopResult<Option<HousePath>> {
    let row = sqlx::query("SELECT root::text,world::text,house,depth,position FROM game_house_container_root(encode($1,'hex')::uuid)")
        .bind(item.as_slice()).fetch_optional(&mut **tx).await?;
    let Some(row) = row else { return Ok(None) };
    if uuid_text(row.try_get("world")?)? != *context.house().world_id().as_bytes()
        || row.try_get::<String, _>("house")? != context.house().house_key()
    {
        return Ok(None);
    }
    let at = HouseActionContext::decode_spatial_position(&row.try_get::<Vec<u8>, _>("position")?)
        .ok_or(DurabilityError::InvalidStoredState)?;
    if !HouseActionContext::within_reach(context.position(), at) {
        return Ok(None);
    }
    Ok(Some(HousePath {
        root: uuid_text(row.try_get("root")?)?,
        depth: row.try_get("depth")?,
    }))
}

pub(super) async fn prepare<C: ItemLoopContent>(
    tx: &mut Transaction<'_, Postgres>,
    node: &NodeIncarnationProof,
    context: &HouseLoopContext,
    transaction: [u8; 16],
    content: &C,
    request: &LoopMoveRequest,
) -> LoopResult<()> {
    let source = path(tx, context, request.item).await?;
    let destination = match &request.destination {
        LoopDestination::Container(parent) => path(tx, context, *parent).await?,
        LoopDestination::MainBackpack => None,
        LoopDestination::Ground(_) => return refuse(LoopMoveRefusal::NotSupported),
    };
    let mut capacities = serde_json::Map::new();
    capacities.insert(
        "house_capacity_limit".into(),
        json!(context.capacity_limit()),
    );
    let roots: std::collections::BTreeSet<_> = source
        .iter()
        .chain(destination.iter())
        .map(|path| path.root)
        .collect();
    for root in roots {
        let Some((definition, quantity, _)) =
            lock_live_item(tx, root, *context.house().world_id().as_bytes()).await?
        else {
            return refuse(LoopMoveRefusal::Stale);
        };
        if quantity != 1 {
            return refuse(LoopMoveRefusal::Stale);
        }
        let Some(capacity) = content
            .loop_facts(&definition)
            .and_then(|facts| facts.container_capacity)
        else {
            return refuse(LoopMoveRefusal::NotSupported);
        };
        let capacity = rotated_drawer_capacity(tx, root, &definition)
            .await?
            .map_or(capacity, u32::from);
        if capacity > context.capacity_limit() {
            return refuse(LoopMoveRefusal::NotSupported);
        }
        let key: String = root.iter().map(|byte| format!("{byte:02x}")).collect();
        capacities.insert(key, json!(capacity));
    }
    let fence = context.fence();
    let position: Vec<u8> = context
        .position()
        .iter()
        .flat_map(|number| number.to_be_bytes())
        .collect();
    sqlx::query("SELECT game_house_container_loop_prepare(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4::text::numeric,$5::text::numeric,$6::text::numeric,encode($7,'hex')::uuid,$8::text::numeric,encode($9,'hex')::uuid,$10,$11,encode($12,'hex')::uuid,encode($13,'hex')::uuid,$14,$15)")
        .bind(transaction.as_slice()).bind(fence.game_session_id.as_bytes().as_slice()).bind(fence.character_id.as_bytes().as_slice())
        .bind(fence.connection_generation.get().to_string()).bind(fence.character_lease_generation.to_string())
        .bind(fence.scope_ownership_generation.get().to_string()).bind(node.fact().node_id().as_bytes().as_slice())
        .bind(node.fact().registration_revision().to_string()).bind(context.house().world_id().as_bytes().as_slice())
        .bind(context.house().house_key()).bind(position).bind(source.map(|path|path.root.to_vec()))
        .bind(destination.map(|path|path.root.to_vec())).bind(serde_json::Value::Object(capacities))
        .bind(node.sql_possession_secret()).execute(&mut **tx).await?;
    Ok(())
}

impl DurabilityRoot {
    #[allow(clippy::too_many_arguments)] // Existing loop owner plus exact named-House proof.
    pub async fn commit_house_item_loop_move<C: ItemLoopContent>(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        context: &HouseActionContext,
        command: CommandRef,
        content: &C,
        request: LoopMoveRequest,
    ) -> Result<Result<LoopMoveReceipt, LoopMoveRefusal>, DurabilityError> {
        self.commit_house_item_loop_move_with_capacity(
            permit, recovery, node, context, command, content, request, false,
        )
        .await
    }
    #[allow(clippy::too_many_arguments)]
    pub async fn commit_house_item_loop_move_with_capacity<C: ItemLoopContent>(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        context: &HouseActionContext,
        command: CommandRef,
        content: &C,
        request: LoopMoveRequest,
        house_capacity_v2: bool,
    ) -> Result<Result<LoopMoveReceipt, LoopMoveRefusal>, DurabilityError> {
        match self
            .commit_house_item_loop_move_at(
                permit,
                recovery,
                node,
                context,
                command,
                content,
                request,
                house_capacity_v2,
                None,
                None,
            )
            .await
            .checkout_outcome()
        {
            crate::durability::CheckoutOutcome::Acquired(result) => Ok(result),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                Err(DurabilityError::HolderBusy(busy))
            }
            crate::durability::CheckoutOutcome::Failed(error) => Err(error),
        }
    }
    /// CONTAINER-MANUAL-SORT-1 (capability 510): with a `slot`, the entry the move placed takes
    /// that slot of its destination's view order in the same transaction, as for a carried
    /// container (`container_sort::place_at_slot`); the slot is part of the receipt intent.
    #[allow(clippy::too_many_arguments)]
    pub async fn commit_house_item_loop_move_at<C: ItemLoopContent>(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        context: &HouseActionContext,
        command: CommandRef,
        content: &C,
        request: LoopMoveRequest,
        house_capacity_v2: bool,
        slot: Option<u32>,
        binding: Option<HouseMoveBinding<'_>>,
    ) -> crate::durability::CheckoutResult<Result<LoopMoveReceipt, LoopMoveRefusal>> {
        self.commit_house_item_loop_drag_at(
            permit,
            recovery,
            node,
            context,
            command,
            content,
            request,
            house_capacity_v2,
            slot,
            binding,
            None,
        )
        .await
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "binds the named-House destination and exact equipped source"
    )]
    pub async fn commit_house_item_loop_drag_at<C: ItemLoopContent>(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        context: &HouseActionContext,
        command: CommandRef,
        content: &C,
        request: LoopMoveRequest,
        house_capacity_v2: bool,
        slot: Option<u32>,
        binding: Option<HouseMoveBinding<'_>>,
        equipped_slot: Option<u8>,
    ) -> crate::durability::CheckoutResult<Result<LoopMoveReceipt, LoopMoveRefusal>> {
        crate::durability::CheckoutResult::classify(
            self.commit_loop_with_source(
                Some(permit),
                recovery,
                node,
                &context.fence(),
                command,
                content,
                request,
                None,
                Some(HouseLoopContext::new(
                    context.clone(),
                    house_capacity_v2,
                    binding,
                )),
                slot,
                &[],
                None,
                None,
                equipped_slot,
                None,
                None,
            )
            .await,
        )
    }
    /// A receipt is historical. The original named-House fence authenticates the
    /// read independently of current permission to mutate the inventory.
    pub async fn read_house_item_loop_move_receipt(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        receipt: &HouseReceiptContext,
        key: ReceiptKey<'_>,
    ) -> Result<LoopMoveReplay, DurabilityError> {
        let context = receipt.context();
        let fence = context.fence();
        let command = key.command;
        if key.command_type != COMMAND_TYPE_ITEM_MOVE_INTENT
            || command.game_session_id() != fence.game_session_id
        {
            return Err(DurabilityError::CommitRejected);
        }
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let context = context.clone();
        let wire = key.payload.to_vec();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx =
                        super::super::db::begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &record).await?;
                    let replay = async {
                        if !custody_current(&mut tx, &node, &context).await? {
                            return Err(LoopError::Durability(DurabilityError::CommitRejected));
                        }
                        lock_loop_command(&mut tx, command).await?;
                        let row = loop_receipt_row(&mut tx, command).await?;
                        let Some(row) = row else {
                            // The floor of a House has its own writer with its own receipts.
                            return floor::replay(&mut tx, &context, command, |stored| {
                                stored.wire.as_deref()
                                    == Some(crate::durability::house_interior::hex(&wire).as_str())
                            })
                            .await;
                        };
                        Ok(if receipt_matches(&row, &context, Some(&wire))? {
                            LoopMoveReplay::Moved
                        } else {
                            LoopMoveReplay::Conflicting
                        })
                    }
                    .await;
                    let replay = match replay {
                        Ok(replay) => replay,
                        Err(LoopError::Database(error)) => return Err(error.into()),
                        Err(LoopError::Durability(error)) => return Err(error),
                        Err(LoopError::Refused(_)) => return Err(DurabilityError::CommitRejected),
                    };
                    finish_receipt_read(tx, deadline).await?;
                    Ok(replay)
                })
            })
            .await
    }

    /// Same-current-House read; the carried-container API never supplies House custody.
    pub async fn read_house_item_loop_container(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        context: &HouseActionContext,
        container: [u8; 16],
    ) -> Result<Option<LoopContainer>, DurabilityError> {
        self.read_house_item_loop_container_with_capacity(recovery, node, context, container, false)
            .await
    }
    pub async fn read_house_item_loop_container_with_capacity(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        context: &HouseActionContext,
        container: [u8; 16],
        house_capacity_v2: bool,
    ) -> Result<Option<LoopContainer>, DurabilityError> {
        let capacity_limit = if house_capacity_v2 {
            25
        } else {
            GAMEITEM01_CONTAINER_ENTRIES_MAX
        };
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let context = context.clone();
        self.run_look_in_turn(record, move |tx| Box::pin(async move {
            let read: LoopResult<Option<LoopContainer>> = async {
                if !observed_current(tx,&node,&context).await? { return Ok(None); }
                let Some(path) = path(tx,&context,container).await? else { return Ok(None) };
                if !(0..=ITEM_LOOP_DEPTH_MAX).contains(&path.depth)
                    || live_item(tx,path.root,*context.house().world_id().as_bytes(),false).await?.is_none() { return Ok(None); }
                let Some((definition,quantity,_)) = live_item(tx,container,*context.house().world_id().as_bytes(),false).await?
                else { return Ok(None) };
                if quantity != 1 { return Ok(None); }
                let parent: Option<String> = sqlx::query_scalar("SELECT parent_item_instance_id::text FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid")
                    .bind(container.as_slice()).fetch_optional(&mut **tx).await?;
                let entries = load_nested_entries_with_limit(tx,container,capacity_limit).await?;
                let fluids = super::super::item_transfer::load_fluids(tx,&entries).await?;
                let capacity_override = rotated_drawer_capacity(tx,container,&definition).await?;
                Ok(Some(LoopContainer { container: InventoryItem {item_instance_id:container,definition,quantity},
                    parent: parent.as_deref().map(uuid_text).transpose()?,entries,fluids,capacity_override }))
            }.await;
            match read {
                Ok(value) => Ok(value),
                Err(LoopError::Durability(error)) => Err(error),
                Err(LoopError::Database(error)) => Err(error.into()),
                Err(LoopError::Refused(_)) => Ok(None),
            }
        })).await
    }
}
