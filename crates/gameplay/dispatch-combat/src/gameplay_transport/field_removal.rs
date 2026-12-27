//! Retain a completed physical entry while its Ground retirement is uncertain.

use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_item_transaction as storage;
use crate::durability::spell_items_abi::SpellGroundTarget;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use sha2::{Digest, Sha256};

#[derive(Debug)]
pub struct PendingFieldRemoval {
    pub actor: crate::foundation::ExactActorRef,
    pub fence: CurrentCharacterItemFence,
    pub content: [u8; 32],
    pub target: SpellGroundTarget,
    pub item: [u8; 16],
    pub tool: Option<[u8; 16]>,
    pub command: Option<u64>,
    pub binding: Option<[u8; 32]>,
}

/// Multi-tools retain machete use alongside their primary terrain action.
pub fn is_machete(key: &str) -> bool {
    // Crystal 201189f8 data/scripts/actions/tools/{squeezing_gear_of_girlpower,
    // whacking_driller_of_fate}.lua fall through scythe/crowbar to onUseMachete.
    matches!(
        oteryn_gameplay_world::terrain_tools::TerrainTool::from_production_key(key),
        Some(oteryn_gameplay_world::terrain_tools::TerrainTool::Machete)
    ) || is_agent_tool(key)
}

pub fn is_agent_tool(key: &str) -> bool {
    CLEARING.agent_tools.contains(&key)
}

pub enum FieldUse {
    Declined,
    OutOfReach,
    Refused,
    Removed,
    Jam,
}

pub fn park(removal: PendingFieldRemoval) -> Box<dyn std::any::Any + Send> {
    Box::new(
        crate::gameplay_transport::actor_spell::native_combat_cast::UnresolvedSpellCommit::FieldRemoval(Box::new(
            removal,
        )),
    )
}

#[cfg(any(test, feature = "test-support"))]
pub mod faults {
    use std::cell::RefCell;
    use tokio::sync::oneshot;
    pub const REMOVAL: u8 = 0;
    pub const PLAYER: u8 = 1;
    thread_local! {static ARMED:RefCell<Option<(u8,bool,oneshot::Sender<()>)>>=const{RefCell::new(None)};}
    pub fn arm(family: u8, after: bool) -> oneshot::Receiver<()> {
        let (sender, receiver) = oneshot::channel();
        ARMED.with_borrow_mut(|slot| {
            assert!(slot.is_none());
            *slot = Some((family, after, sender));
        });
        receiver
    }
    pub fn take(family: u8, after: bool) -> bool {
        ARMED.with_borrow_mut(|slot| {
            if let Some((_, _, sender)) =
                slot.take_if(|(kind, point, _)| *kind == family && *point == after)
            {
                let _ = sender.send(());
                true
            } else {
                false
            }
        })
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ClearingContent {
    #[serde(borrow)]
    agent_tools: Vec<&'static str>,
}

/// Fields that a clearing tool removes. The item-use reader checks the other fields of this file.
#[derive(serde::Deserialize)]
struct RemovableFields {
    #[serde(borrow)]
    tool: Vec<&'static str>,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static REMOVABLE: std::sync::LazyLock<RemovableFields> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/items/ground-fields.json"
    ))
    .expect("invalid items/ground-fields content")
});
#[test]
fn embedded_removable_loads() {
    std::sync::LazyLock::force(&REMOVABLE);
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static CLEARING: std::sync::LazyLock<ClearingContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/interactions/field-removal.json"
    ))
    .expect("invalid interactions/field-removal content")
});

#[test]
fn load_clearing_content() {
    assert!(!CLEARING.agent_tools.is_empty());
}
impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    /// `None` means a different tool owner; `Some(None)` retains an uncertain
    /// outcome without sequencing a rejection over a possible committed removal.
    pub async fn use_machete_impl(
        &self,
        actor: crate::foundation::ExactActorRef,
        command: oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand,
        intent: &oteryn_protocol_oteryn::world_object::UseIntent,
        source: Option<oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey>,
        target: Option<oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey>,
    ) -> Option<Option<oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseOutcome>>
    {
        // Each attempt owns its lane permit: a busy holder releases it before
        // queueing FIFO, and past the window the use is rejected (nothing committed).
        let budget =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
                self.root,
            );
        loop {
            let mut busy = None;
            let result = self
                .use_machete_once(actor, command, intent, source, target, &mut busy)
                .await;
            if busy.is_none() {
                return result;
            }
            if !budget
                .retries_unavailable(oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal::Unavailable)
                .await
            {
                // `busy` is a typed witness that this attempt issued no write.  Keep it
                // retryable at command scope rather than manufacturing a USE rejection.
                if let Some(busy) = busy {
                    oteryn_gameplay_dispatch_core::gameplay_transport::park_command(busy);
                }
                return None;
            }
        }
    }

    /// One machete attempt; `busy` is set when a holder checkout was refused.
    pub async fn use_machete_once(
        &self,
        actor: crate::foundation::ExactActorRef,
        command: oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand,
        intent: &oteryn_protocol_oteryn::world_object::UseIntent,
        source: Option<oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey>,
        target: Option<oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey>,
        busy: &mut Option<crate::durability::HolderBusy>,
    ) -> Option<Option<oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseOutcome>>
    {
        use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
        use oteryn_protocol_oteryn::world_object::UseDisposition;
        use oteryn_protocol_oteryn::world_object::UseTarget;
        if intent.use_with_position.is_some()
            || intent.use_with.is_some()
            || intent.use_with_map_item.is_none()
        {
            return None;
        }
        let hotkey = match (&intent.target, source) {
            (UseTarget::ItemByDefinition(definition), _) => Some(*definition),
            (UseTarget::Item(_), Some(ItemKey::Instance(_))) => None,
            _ => return None,
        };
        let fence = command.item_fence?;
        // Tool classification reads the durable inventory too. Serialize it with
        // the pick owner so a competing probe cannot consume its semantic pass.
        let mut permit = match self.host.try_spell_lane_permit().await.checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(permit) => permit,
            crate::durability::CheckoutOutcome::Busy(holder) => {
                *busy = Some(holder);
                return Some(None);
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(&error);
                return Some(Some(oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseOutcome::rejected()));
            }
        };
        let inventory = match self
            .root
            .checkout_item_use_inventory(self.character, self.holder, fence)
            .await
            .checkout_outcome()
        {
            crate::durability::CheckoutOutcome::Acquired(inventory) => inventory,
            crate::durability::CheckoutOutcome::Busy(holder) => {
                *busy = Some(holder);
                return Some(None);
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                    "event=holder_checkout_failed error={error:?}"
                ));
                return Some(Some(oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseOutcome::rejected()));
            }
        };
        let tool = if let Some(definition) = hotkey {
            use crate::durability::item_mint::TypedDefinitionRef;
            let runtime = self.runtime.lock().await;
            let index = oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(&runtime, self.active_generation)?;
            let (key, revision) = index.definition_at(definition)?;
            if !is_agent_tool(key) {
                return None;
            }
            inventory
                .first_unreserved(
                    &TypedDefinitionRef {
                        family: "Item".into(),
                        production_key: key.into(),
                        revision_ref: revision.into(),
                    },
                    &[],
                )
                .ok()?
        } else {
            let Some(ItemKey::Instance(tool)) = source else {
                return None;
            };
            tool
        };
        let bag = inventory.backpack.as_ref()?;
        let carried = bag
            .entries
            .iter()
            .chain(inventory.nested.iter().map(|(_, entry)| entry));
        let tool_item = carried
            .into_iter()
            .find(|entry| entry.item.item_instance_id == tool)?;
        if !is_machete(&tool_item.item.definition.production_key) {
            return None;
        }
        let encoded = oteryn_protocol_oteryn::world_object::encode_item_use_intent(intent).ok()?;
        let binding: [u8; 32] = Sha256::digest(&encoded).into();
        let refused = || {
            Some(Some(oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseOutcome {
                disposition: UseDisposition::TargetIllegal,
                ..oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseOutcome::rejected()
            }))
        };
        let Some(native) = self
            .active_generation
            .and_then(|generation| generation.native_gameplay())
        else {
            return refused();
        };
        // The pinned Item index owns the admitted tool identity. A machete
        // has no spell field recipe; the target still needs that qualified
        // recipe and the writer independently proves current tool custody.
        if native
            .item_index()
            .and_then(|index| {
                index.definition_ref(
                    &tool_item.item.definition.family,
                    &tool_item.item.definition.production_key,
                    &tool_item.item.definition.revision_ref,
                )
            })
            .is_none()
        {
            return refused();
        }
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        let field_ready = !states.is_dead(actor)
            && states.spell_idle(&runtime, actor, command.game_session_id)
            && runtime
                .player_control_facts(actor, command.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none());
        let room = self.host.rooms().gate_field_step_ingress();
        let Ok(position) = runtime.read_actor_position(actor) else {
            return refused();
        };
        let pass = match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => pass,
            crate::durability::CheckoutOutcome::Busy(holder_busy) => {
                *busy = Some(holder_busy);
                return Some(None);
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(&error);
                return Some(Some(oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseOutcome::rejected()));
            }
        };
        let mut context = (
            self,
            &runtime,
            &mut permit,
            false,
            tool_item.item.definition.production_key.as_str(),
        );
        let result = pass.run_with_context(&mut context,|holder,deadline,context|Box::pin(async move {
            let (owner,runtime,permit,committing,key)=context;
            let mut tx=storage::begin_spell_owner_transaction(holder,deadline).await?;
            let replay:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_field_removals WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric AND character_id=encode($3,'hex')::uuid AND tool_item_instance_id=encode($4,'hex')::uuid AND intent_binding=$5)").bind(command.game_session_id.as_bytes().as_slice()).bind(command.command_id.to_string()).bind(fence.character_id.as_bytes().as_slice()).bind(tool.as_slice()).bind(binding.as_slice()).fetch_one(&mut *tx).await?;
            if replay {tx.rollback().await?;return Ok(FieldUse::Removed)}
            let field_definition = |key: &str, revision: &str| {
                REMOVABLE.tool.contains(&key)
                    && native.item_policy(key, revision).is_some()
            };
            let (wanted, field) = if let Some(ItemKey::Instance(item))=target {
                let ground:Option<(Vec<u8>, String, String)>=sqlx::query_as("SELECT g.spatial_position,i.definition_production_key,i.definition_revision_ref FROM game_item_ground_locations g JOIN game_item_instances i USING (item_instance_id,world_id) WHERE g.item_instance_id=encode($1,'hex')::uuid AND g.world_id=encode($2,'hex')::uuid AND g.channel_id=encode($3,'hex')::uuid")
                    .bind(item.as_slice()).bind(runtime.binding().world_id().as_bytes().as_slice()).bind(runtime.binding().channel_id().ok_or(crate::durability::DurabilityError::Unavailable)?.as_bytes().as_slice()).fetch_optional(&mut *tx).await?;
                let (bytes, key, revision) = ground.ok_or(crate::durability::DurabilityError::Unavailable)?;
                let decoded=crate::durability::spell_items_abi::decode_ground_cell(&bytes)
                    .map_err(|_|crate::durability::DurabilityError::Unavailable)?;
                (crate::foundation::MovementLocalPosition{x:decoded.x,y:decoded.y,floor:i16::try_from(decoded.z).map_err(|_|crate::durability::DurabilityError::Unavailable)?}, field_definition(&key, &revision))
            } else { return Ok(FieldUse::Declined) };
            let from=position.position();
            if !field {
                return Ok(FieldUse::Declined);
            }
            // Room readiness belongs to field removal. A landed corpse or
            // another Ground item must still reach its own interaction owner.
            let room = room.filter(|_| field_ready).ok_or(crate::durability::DurabilityError::Unavailable)?;
            if from.floor != wanted.floor || from.x.abs_diff(wanted.x)>1 || from.y.abs_diff(wanted.y)>1 {
                return Ok(FieldUse::OutOfReach);
            }
            let address=SpellGroundTarget::for_native_tile_read(room,runtime,wanted).map_err(|_|crate::durability::DurabilityError::Unavailable)?;
            let read=storage::read_standing_player_tile_in_transaction(&mut tx,permit,owner.root,owner.character,owner.holder,&fence,native.source_digest(),&address).await.map_err(|_|crate::durability::DurabilityError::Unavailable)?;
            let item=if let Some(ItemKey::Instance(item))=target {
                read.items().iter().find(|row|row.item_instance_id==item)
            } else { read.items().first() };
            let Some(item)=item.filter(|row| field_definition(&row.definition.production_key, &row.definition.revision_ref)) else { return Ok(FieldUse::Declined) };
            if !owner.host.bind_use_receipt_owner(command, Some(oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt::FieldRemoval { tool, binding })) {
                tx.rollback().await?;
                return Ok(FieldUse::Refused);
            }
            if oteryn_gameplay_dispatch_core::gameplay_transport::item_craft::rope::agent_tool_jams(command, key, tool) {
                tx.rollback().await?;
                return Ok(FieldUse::Jam);
            }
            let item=item.item_instance_id;
            let write = read.authorize_write(&mut tx, permit, owner.root).await.map_err(|_| crate::durability::DurabilityError::Unavailable)?;
            crate::durability::field_removal::remove_field_in_transaction(&mut tx,owner.root,&write,item,Some(tool),Some(command.command_id),Some(binding)).await.map_err(|_|crate::durability::DurabilityError::Unavailable)?;
            let pending=PendingFieldRemoval{actor,fence,content:native.source_digest(),target:address,item,tool:Some(tool),command:Some(command.command_id),binding:Some(binding)};
            let mut window=permit.open_commit_window(pending,park);
            *committing=true;
            crate::durability::pvp_live::commit_live_pvp_transaction(tx,deadline,&mut window).await?;
            window.install();
            owner.states.loop_ground.invalidate();
            Ok(FieldUse::Removed)
        })).await;
        match result {
            Ok(FieldUse::Jam) => {
                drop((states, runtime));
                match self.host.commit_agent_jam(&permit, command, tool, encoded).await {
                    Ok(outcome) => Some(Some(outcome)),
                    Err(checkout) => {
                        *busy = checkout;
                        Some(None)
                    }
                }
            }
            Ok(FieldUse::Removed) => Some(Some(oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseOutcome {
                disposition: UseDisposition::Committed,
                ..oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseOutcome::rejected()
            })),
            // Non-field targets retain their skinning, harvest or cask owner.
            Ok(FieldUse::Declined) if is_agent_tool(&tool_item.item.definition.production_key) => {
                None
            }
            Ok(FieldUse::Declined | FieldUse::OutOfReach | FieldUse::Refused) => refused(),
            Err(_) => {
                if context.3 {
                    Some(None)
                } else {
                    refused()
                }
            }
        }
    }

    pub async fn read_field_removal_receipt(
        &self,
        fence: CurrentCharacterItemFence,
        command: u64,
        tool: [u8; 16],
        binding: [u8; 32],
    ) -> Option<bool> {
        let pass = match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => pass,
            crate::durability::CheckoutOutcome::Busy(busy) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                return None;
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(&error);
                return None;
            }
        };
        let mut context = (fence, command, tool, binding);
        let done = pass.run_with_context(&mut context, |holder, deadline, context| {
            Box::pin(async move {
                let mut tx = storage::begin_spell_owner_transaction(holder, deadline).await?;
                let (fence, command, tool, binding) = context;
                storage::lock_session_writers(&mut tx, fence.game_session_id).await?;
                let done: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM game_field_removals WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric AND character_id=encode($3,'hex')::uuid AND tool_item_instance_id=encode($4,'hex')::uuid AND intent_binding=$5)",
                )
                .bind(fence.game_session_id.as_bytes().as_slice())
                .bind(command.to_string())
                .bind(fence.character_id.as_bytes().as_slice())
                .bind(tool.as_slice())
                .bind(binding.as_slice())
                .fetch_one(&mut *tx)
                .await?;
                tx.rollback().await?;
                Ok(done)
            })
        })
        .await;
        match done {
            Ok(done) => Some(done),
            Err(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_checkout_ref(&error);
                None
            }
        }
    }

    pub async fn resolve_field_removal(
        &self,
        permit: &mut SpellLanePermit,
        pending: PendingFieldRemoval,
    ) -> crate::durability::CheckoutResult<()> {
        let mut window = permit.open_commit_window(pending, park);
        window.mark_already_committed();
        let pass = match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => pass,
            crate::durability::CheckoutOutcome::Busy(busy) => {
                return crate::durability::CheckoutResult::from_outcome(
                    crate::durability::CheckoutOutcome::Busy(busy),
                );
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                return crate::durability::CheckoutResult::from_outcome(
                    crate::durability::CheckoutOutcome::Failed(error),
                );
            }
        };
        let mut context = (self, &mut window);
        let result = pass.run_with_context(&mut context, |holder, deadline, context| Box::pin(async move {
            let (owner, window) = context;
            let mut tx = storage::begin_spell_owner_transaction(holder, deadline).await?;
            let pending = window.attempt();
            let _retired_attempt = (pending.content, &pending.target);
            let done: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_field_removals WHERE item_instance_id=encode($1,'hex')::uuid AND game_session_id=encode($2,'hex')::uuid AND tool_item_instance_id IS NOT DISTINCT FROM CASE WHEN $3::bytea IS NULL THEN NULL ELSE encode($3,'hex')::uuid END AND command_id IS NOT DISTINCT FROM $4::text::numeric AND intent_binding IS NOT DISTINCT FROM $5)")
                .bind(pending.item.as_slice()).bind(pending.fence.game_session_id.as_bytes().as_slice()).bind(pending.tool.as_ref().map(|id|id.as_slice())).bind(pending.command.map(|id|id.to_string())).bind(pending.binding.as_ref().map(|value|value.as_slice())).fetch_one(&mut *tx).await?;
            if !done && pending.command.is_none() {
                // A step has no independent USE receipt owner. Its runtime movement was
                // retained before COMMIT, so retry the retirement under the step's fence
                // rather than publishing a moved actor over a durable barrier.
                let read = storage::read_standing_player_tile_in_transaction(
                    &mut tx,
                    window.permit(),
                    owner.root,
                    owner.character,
                    owner.holder,
                    &pending.fence,
                    pending.content,
                    &pending.target,
                )
                .await
                .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                {
                    let runtime = owner.runtime.try_lock().map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                    if !runtime.bound_attacker_lease(pending.actor, pending.fence.game_session_id)
                        .is_ok_and(|lease| {
                            lease.generation() == pending.fence.character_lease_generation
                                && lease.character_id().as_bytes() == pending.fence.character_id.as_bytes()
                        })
                    {
                        return Err(crate::durability::DurabilityError::Unavailable);
                    }
                }
                let write = read.authorize_write(&mut tx, window.permit(), owner.root)
                    .await.map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                crate::durability::field_removal::remove_field_in_transaction(
                    &mut tx,
                    owner.root,
                    &write,
                    pending.item,
                    pending.tool,
                    pending.command,
                    pending.binding,
                )
                .await
                .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
            }
            // A USE attempt retains a separate receipt owner which publishes Rejected
            // when its removal receipt is absent; do not recreate that rejected write.
            crate::durability::pvp_live::commit_live_pvp_transaction(tx, deadline, window).await
        })).await;
        if let Err(error) = result {
            return crate::durability::CheckoutResult::classify(Err(error));
        }
        window.install();
        self.states.loop_ground.invalidate();
        crate::durability::CheckoutResult::from_outcome(
            crate::durability::CheckoutOutcome::Acquired(()),
        )
    }
}
