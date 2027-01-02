//! E12: one durable Hireling owner, native lamp USE/Inbox custody, and scoped NPC projection.
use super::npc_command::host::{
    AdmittedSession, NpcCommands, NpcHost, NpcOwner, OfferedCapability, UseCommand,
};
use crate::durability::house_hireling::{
    HIRELING_LAMP_KEY, HirelingLampInput, HirelingLampPlacement, HirelingLampReturn,
    HirelingReturnInput, command_identity,
};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_use::{ItemUseFlaskPlan, ItemUseKind, ItemUseRequest};
use crate::foundation::{CommandId, CommandRef, ExactActorRef, MovementFacing, NpcPlacement};
use oteryn_protocol_oteryn::hireling::{
    self as wire,
    management::{Refusal, Reply},
};
use oteryn_protocol_oteryn::world_object::UseDisposition;
#[path = "hireling/pending.rs"]
mod pending;
pub use pending::{
    PendingLampUse, recover_ingress as recover_pending_lamp_ingress,
    resolve as resolve_pending_lamp,
};

pub fn offered(base: &[OfferedCapability], available: bool) -> Vec<OfferedCapability> {
    let mut offers: Vec<_> = base
        .iter()
        .copied()
        .filter(|c| c.id != wire::CAPABILITY_HIRELING_V1)
        .collect();
    if available && [3, 51].iter().all(|id| offers.iter().any(|c| c.id == *id)) {
        let at = offers.partition_point(|c| c.id < wire::CAPABILITY_HIRELING_V1);
        offers.insert(
            at,
            OfferedCapability {
                id: wire::CAPABILITY_HIRELING_V1,
                requires: &[3, 51],
            },
        );
    }
    offers
}
/// Preserve command220 while selecting a unique existing identity. It never creates a free hire.
pub async fn execute<H: NpcHost>(
    owner: &NpcOwner<'_, '_, '_, '_, H>,
    admitted: AdmittedSession,
    command: u64,
    request: wire::Request,
) -> Option<bool> {
    if !admitted
        .continuity
        .selected_capabilities
        .contains(wire::CAPABILITY_HIRELING_V1)
    {
        return Some(false);
    }
    let fence = admitted.item_fence?;
    let actor = admitted.runtime_actor?;
    if !resolve_pending_lamp(owner, actor, admitted.game_session_id).await {
        return None;
    }
    let house = owner
        .runtime
        .lock()
        .await
        .house_actor_state(actor, admitted.game_session_id)
        .ok()?
        .house;
    let use_command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: command,
        item_fence: Some(fence),
    };
    owner.host.mark_house_command(
        reference(use_command)?,
        fence,
        super::npc_command::host::HouseCommandReceipt::Hireling(request),
    );
    match request {
        wire::Request::Query => {
            let reply = owner
                .root
                .query_legacy_hireling(
                    owner.character,
                    owner.holder,
                    fence,
                    *owner.channel_id.as_bytes(),
                    command,
                )
                .await
                .ok()?;
            refresh(owner, actor, use_command).await?;
            Some(matches!(reply,Reply::State(entries) if !entries.is_empty()))
        }
        wire::Request::Summon { x, y, floor } => {
            let input = HirelingLampInput::LegacySummon {
                x,
                y,
                floor: -floor,
            };
            if let Some(reply) = owner
                .root
                .read_hireling_bound_receipt(owner.character, fence, command, input.binding())
                .await
                .ok()?
            {
                refresh(owner, actor, use_command).await?;
                return Some(reply == Reply::Committed);
            }
            let state = owner
                .runtime
                .lock()
                .await
                .house_actor_state(actor, admitted.game_session_id)
                .ok()?;
            if (state.position.x, state.position.y, state.position.floor)
                != (i32::from(x), i32::from(y), i16::from(floor))
            {
                record_refusal(owner, use_command, input.binding(), Refusal::Conflict).await?;
                return Some(false);
            }
            let mut owned = owner
                .root
                .read_owned_hirelings(
                    owner.character,
                    owner.holder,
                    fence,
                    *owner.channel_id.as_bytes(),
                )
                .await
                .ok()?
                .into_iter()
                .filter(|h| h.position.is_none() && h.lamp.is_some());
            let Some(h) = owned.next() else {
                record_refusal(owner, use_command, input.binding(), Refusal::NotActive).await?;
                return Some(false);
            };
            if owned.next().is_some() {
                record_refusal(owner, use_command, input.binding(), Refusal::Conflict).await?;
                return Some(false);
            }
            if use_lamp(owner, actor, use_command, h.lamp?, input).await?
                != UseDisposition::Committed
            {
                return Some(false);
            }
            refresh(owner, actor, use_command).await?;
            Some(true)
        }
        wire::Request::Dismiss => {
            let input = HirelingReturnInput::LegacyDismiss;
            if let Some(reply) = owner
                .root
                .read_hireling_bound_receipt(
                    owner.character,
                    fence,
                    command,
                    input.binding([0; 16]),
                )
                .await
                .ok()?
            {
                refresh(owner, actor, use_command).await?;
                return Some(!matches!(
                    reply,
                    Reply::Committed | Reply::Refused(Refusal::NotActive)
                ));
            }
            let mut owned = owner
                .root
                .read_owned_hirelings(
                    owner.character,
                    owner.holder,
                    fence,
                    *owner.channel_id.as_bytes(),
                )
                .await
                .ok()?
                .into_iter()
                .filter(|h| h.house.as_deref() == Some(house.as_str()) && h.position.is_some());
            let Some(h) = owned.next() else {
                record_refusal(
                    owner,
                    use_command,
                    input.binding([0; 16]),
                    Refusal::NotActive,
                )
                .await?;
                return Some(false);
            };
            if owned.next().is_some() {
                record_refusal(
                    owner,
                    use_command,
                    input.binding([0; 16]),
                    Refusal::Conflict,
                )
                .await?;
                return Some(true);
            }
            let reply = return_to_lamp_input(owner, actor, use_command, h.id, input).await?;
            Some(reply != Reply::Committed)
        }
    }
}

pub async fn refresh<H: NpcHost>(
    owner: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
) -> Option<bool> {
    use crate::durability::DurabilityError;
    let fence = command.item_fence?;
    let session = command.game_session_id;
    let expected = owner
        .runtime
        .lock()
        .await
        .read_house_movement(actor, session)
        .ok()?;
    let state = expected.state();
    if state.scope != fence.runtime_scope
        || state.generation != fence.scope_ownership_generation
        || state.lease.generation() != fence.character_lease_generation
        || state.lease.character_id().as_bytes() != fence.character_id.as_bytes()
    {
        return None;
    }
    let retry = super::npc_command::host::AdmissionRetryBudget::for_command(owner.root);
    retry
        .retry_durability("house_hirelings", async || {
            owner
                .root
                .with_house_hireling_read(
                    owner.character,
                    owner.holder,
                    fence,
                    *owner.channel_id.as_bytes(),
                    |snapshots| {
                        let mut runtime = owner
                            .runtime
                            .try_lock()
                            .map_err(|_| DurabilityError::RootNotReady)?;
                        let states = owner
                            .host
                            .spell_states()
                            .try_lock()
                            .map_err(|_| DurabilityError::RootNotReady)?;
                        if runtime.read_house_movement(actor, session).as_ref() != Ok(&expected)
                            || !states.current_cooldown_transport(
                                actor,
                                session,
                                fence.connection_generation.get(),
                            )
                        {
                            return Err(DurabilityError::CommitRejected);
                        }
                        let projections = snapshots
                            .into_iter()
                            .map(|h| {
                                let (x, y, floor) = h.position?;
                                Some(crate::foundation::HirelingProjection {
                                    key: h.npc_key(),
                                    name: h.name,
                                    placement: NpcPlacement {
                                        x,
                                        y,
                                        floor,
                                        direction: MovementFacing::South,
                                    },
                                    look_type: h.look_type,
                                    colors: h.colors,
                                })
                            })
                            .collect::<Option<Vec<_>>>()
                            .ok_or(DurabilityError::InvalidStoredState)?;
                        runtime
                            .reconcile_house_hirelings(actor, session, &projections)
                            .map_err(|_| DurabilityError::CommitRejected)?;
                        Ok(!projections.is_empty())
                    },
                )
                .await
        })
        .await
        .ok()
}

pub async fn refresh_if_house<H: NpcHost>(
    owner: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
) -> Option<bool> {
    match command.item_fence?.runtime_scope {
        crate::foundation::RuntimeScopeRefV1::Channel { .. } => Some(false),
        crate::foundation::RuntimeScopeRefV1::Instance { .. } => {
            refresh(owner, actor, command).await
        }
    }
}

async fn record_refusal<H: NpcHost>(
    owner: &NpcOwner<'_, '_, '_, '_, H>,
    command: UseCommand,
    binding: [u8; 32],
    reason: Refusal,
) -> Option<Reply> {
    let reply = owner
        .root
        .record_hireling_refusal(
            owner.character,
            owner.holder,
            command.item_fence?,
            *owner.channel_id.as_bytes(),
            command.command_id,
            crate::durability::house_hireling::HirelingRefusal { binding, reason },
        )
        .await
        .ok()?;
    // The refusal pass returned, so its receipt is durable (fresh or replayed). Settle the
    // House ordinal issuance it raised, as a found bound receipt does in return_to_lamp_input;
    // otherwise a definitive USE refusal is misread as an uncertain write and recovered.
    if super::npc_command::host::current_write().has_issued_write() {
        super::npc_command::host::record_committed();
    }
    Some(reply)
}

fn reference(command: UseCommand) -> Option<CommandRef> {
    Some(CommandRef::new(
        command.game_session_id,
        CommandId::new(command.command_id).ok()?,
    ))
}

async fn lamp_definition<H: NpcHost>(
    owner: &NpcOwner<'_, '_, '_, '_, H>,
) -> Option<TypedDefinitionRef> {
    let runtime = owner.runtime.lock().await;
    let index = super::npc_command::host::pinned_index(&runtime, owner.active_generation)?;
    Some(TypedDefinitionRef {
        family: "Item".into(),
        production_key: HIRELING_LAMP_KEY.into(),
        revision_ref: index.revision(HIRELING_LAMP_KEY)?.into(),
    })
}

/// USE resolves the physical Inbox item inside the native item owner, never a fabricated bag.
pub async fn use_lamp<H: NpcHost>(
    owner: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
    lamp: [u8; 16],
    input: HirelingLampInput,
) -> Option<UseDisposition> {
    if !resolve_pending_lamp(owner, actor, command.game_session_id).await {
        return None;
    }
    let fence = command.item_fence?;
    {
        let _lane = owner.host.optional_spell_lane_permit().await?;
        if let Some(reply) = pending::replay(owner, actor, command, input).await.ok()? {
            return Some(reply);
        }
    }
    if let Some(refused) = super::npc_command::host::hireling_refusal(
        &*owner.host.spell_states().lock().await,
        actor,
        command.game_session_id,
        command.command_id,
    ) {
        return Some(refused);
    }
    let Some(hireling) = owner
        .root
        .hireling_lamp_identity(owner.character, fence, lamp)
        .await
        .inspect_err(pending::log_unplaced)
        .ok()?
    else {
        record_refusal(owner, command, input.binding(), Refusal::NotOwner).await?;
        return Some(UseDisposition::Rejected);
    };
    if !owner
        .host
        .trade_physical(command.game_session_id, Some(lamp))
    {
        record_refusal(owner, command, input.binding(), Refusal::Conflict).await?;
        return Some(UseDisposition::Rejected);
    }
    let expected = owner
        .runtime
        .lock()
        .await
        .read_house_movement(actor, command.game_session_id)
        .ok();
    let Some(expected) = expected else {
        record_refusal(owner, command, input.binding(), Refusal::NotInHouse).await?;
        return Some(UseDisposition::Rejected);
    };
    let state = expected.state();
    let (x, y, z) = (
        u16::try_from(state.position.x).ok()?,
        u16::try_from(state.position.y).ok()?,
        i8::try_from(state.position.floor).ok()?,
    );
    let floor = z.checked_neg()?;
    // Crystal hireling_lamp.lua:7-24: the exact player's House tile, never a door tile.
    if let Some(map) = owner.host.bundle_map() {
        let tile = crate::map::overlay::TilePos { x, y, floor };
        let house_id = owner.host.source_house_id(&state.house)?;
        if map.facts.house_id(tile) != Some(house_id)
            || map.facts.house_door(tile, house_id).is_some()
        {
            record_refusal(owner, command, input.binding(), Refusal::Conflict).await?;
            return Some(UseDisposition::Rejected);
        }
    } else {
        let cell = crate::content::LogicalCell {
            x: state.position.x,
            y: state.position.y,
            z: i32::from(state.position.floor),
        };
        let placement = owner
            .host
            .movement_cells()
            .house_tiles()
            .house_at(owner.host.movement_cells().scope(), cell)
            .ok()??;
        if placement.house().key != state.house || placement.door_at(cell).is_some() {
            record_refusal(owner, command, input.binding(), Refusal::Conflict).await?;
            return Some(UseDisposition::Rejected);
        }
    }
    let definition = lamp_definition(owner).await?;
    let inventory = owner
        .root
        .read_hireling_use_inventory(
            owner.character,
            owner.holder,
            fence,
            *owner.channel_id.as_bytes(),
        )
        .await
        .inspect_err(pending::log_unplaced)
        .ok()?;
    let reference = reference(command)?;
    let occurred_at_unix_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis()
        .try_into()
        .ok()?;
    let request = ItemUseRequest {
        kind: ItemUseKind::HirelingLamp {
            origin_channel: *owner.channel_id.as_bytes(),
        },
        command_id: command.command_id,
        content_revision: inventory.content_revision,
        ruleset_revision: inventory.ruleset_revision,
        sim_revision: crate::interaction_chest_use::entry_chest::SIM_REVISION.into(),
        transaction_id: command_identity(reference, b"lamp-place"),
        event_id: command_identity(reference, b"lamp-place-event"),
        occurred_at_unix_ms,
        server_build_id: crate::durability::character_authority::SERVER_BUILD_ID.into(),
        source_item_instance_id: lamp,
        source_definition: definition,
        source_quantity_before: 1,
        flask: ItemUseFlaskPlan::None,
    };
    let plan = HirelingLampPlacement {
        hireling,
        input,
        house: state.house.clone(),
        origin_channel: *owner.channel_id.as_bytes(),
        position: (x, y, floor),
        item_use: request,
    };
    let pending = PendingLampUse::prepared(actor, command, plan)?;
    let _lane = owner.host.optional_spell_lane_permit().await?;
    {
        let (runtime, mut states) = owner.host.runtime_with_spell_states().await;
        let session = command.game_session_id;
        if runtime.read_house_movement(actor, session).as_ref() != Ok(&expected)
            || !states.current_cooldown_transport(actor, session, fence.connection_generation.get())
            || state.scope != fence.runtime_scope
            || state.generation != fence.scope_ownership_generation
            || state.lease.generation() != fence.character_lease_generation
            || state.lease.character_id().as_bytes() != fence.character_id.as_bytes()
            || runtime.house_player_writes_fenced(actor, session).ok()?
            || !pending.park(&mut states)
        {
            return None;
        }
    }
    pending::run_parked(owner, actor, command.game_session_id).await
}

#[allow(clippy::result_unit_err)]
pub async fn replay_lamp<H: NpcHost>(
    owner: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
    input: HirelingLampInput,
) -> Result<Option<UseDisposition>, ()> {
    if !resolve_pending_lamp(owner, actor, command.game_session_id).await {
        return Err(());
    }
    let _lane = owner.host.optional_spell_lane_permit().await.ok_or(())?;
    pending::replay(owner, actor, command, input).await
}

pub async fn return_to_lamp<H: NpcHost>(
    owner: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
    hireling: [u8; 16],
) -> Option<Reply> {
    return_to_lamp_input(
        owner,
        actor,
        command,
        hireling,
        HirelingReturnInput::Management,
    )
    .await
}
async fn return_to_lamp_input<H: NpcHost>(
    owner: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
    hireling: [u8; 16],
    input: HirelingReturnInput,
) -> Option<Reply> {
    use crate::durability::character_inbox::{
        RewardClaimInboxMintOutput, RewardClaimInboxMintRequest, RewardClaimInboxPlan,
    };
    let fence = command.item_fence?;
    if let Some(reply) = owner
        .root
        .read_hireling_bound_receipt(
            owner.character,
            fence,
            command.command_id,
            input.binding(hireling),
        )
        .await
        .ok()?
    {
        super::npc_command::host::record_committed();
        refresh_if_house(owner, actor, command).await?;
        return Some(reply);
    }
    if owner
        .runtime
        .lock()
        .await
        .house_actor_state(actor, command.game_session_id)
        .is_err()
    {
        return record_refusal(owner, command, input.binding(hireling), Refusal::NotInHouse).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(1000)).await;
    super::npc_command::host::with_fresh_command_window(async {
        let definition = lamp_definition(owner).await?;
        let native = owner.active_generation?.native_gameplay()?;
        let item =
            super::npc_command::host::generation_inbox_item_facts(native, &definition).ok()?;
        let inventory = owner
            .root
            .read_hireling_use_inventory(
                owner.character,
                owner.holder,
                fence,
                *owner.channel_id.as_bytes(),
            )
            .await
            .ok()?;
        let reference = reference(command)?;
        let source = RewardClaimInboxPlan {
            command: reference,
            character_id: fence.character_id,
            world_id: owner.world_id,
            channel_id: owner.channel_id,
            transaction_id: command_identity(reference, b"lamp-return"),
            source_binding: input.binding(hireling),
            item_instance_ids: vec![command_identity(reference, b"lamp-return-item")],
        };
        let mint = RewardClaimInboxMintRequest {
            claim: definition,
            content_revision: inventory.content_revision,
            ruleset_revision: inventory.ruleset_revision,
            sim_revision: crate::interaction_chest_use::entry_chest::SIM_REVISION.into(),
            outputs: vec![RewardClaimInboxMintOutput {
                source_line: 0,
                item,
                quantity: 1,
                key_number: None,
            }],
        };
        {
            let _lane = owner.host.optional_spell_lane_permit().await?;
            let (runtime, states) = owner.host.runtime_with_spell_states().await;
            let session = command.game_session_id;
            let house = runtime.house_actor_state(actor, session).ok()?;
            if house.scope != fence.runtime_scope
                || house.generation != fence.scope_ownership_generation
                || house.lease.generation() != fence.character_lease_generation
                || house.lease.character_id().as_bytes() != fence.character_id.as_bytes()
                || !states.current_cooldown_transport(
                    actor,
                    session,
                    fence.connection_generation.get(),
                )
                || runtime.house_player_writes_fenced(actor, session).ok()?
            {
                return None;
            }
        }
        // The return removes an NPC under the durable House lock. Its item
        // transaction does not consume the player's position within that House.
        let reply = match owner
            .root
            .return_hireling_to_lamp(
                owner.character,
                owner.holder,
                fence,
                HirelingLampReturn {
                    hireling,
                    input,
                    source,
                    mint,
                },
                &super::npc_command::host::NativeInboxItemWeights::new(native, &owner.0),
            )
            .await
        {
            Ok(reply) => reply,
            Err(
                crate::durability::DurabilityError::CommitTransactionTimeout
                | crate::durability::DurabilityError::CommitRejected,
            ) => return Some(Reply::Refused(Refusal::Conflict)),
            Err(_) => return None,
        };
        refresh(owner, actor, command).await?;
        Some(reply)
    })
    .await
}

/// Runs on the existing House disposition/recovery pass, including while the former owner is offline. `budget` decides whether a busy holder is waited for.
pub async fn recall_lost_houses<H: NpcHost>(
    owner: &NpcOwner<'_, '_, '_, '_, H>,
    budget: &super::npc_command::host::AdmissionRetryBudget<'_>,
) -> Option<()> {
    use crate::durability::character_inbox::{
        RewardClaimInboxMintOutput, RewardClaimInboxMintRequest,
    };
    let pending = budget
        .retry_command_guard(async || {
            owner
                .root
                .pending_hireling_recalls(owner.character, owner.holder, owner.world_id)
                .await
        })
        .await
        .ok()?;
    if pending.is_empty() {
        return Some(());
    }
    let start = owner
        .host
        .background_start("hireling-recall", pending.len());
    let pending = pending.into_iter().nth(start)?;
    let definition = lamp_definition(owner).await?;
    let native = owner.active_generation?.native_gameplay()?;
    let item = super::npc_command::host::generation_inbox_item_facts(native, &definition).ok()?;
    let mint = RewardClaimInboxMintRequest {
        claim: definition,
        content_revision: pending.content_revision,
        ruleset_revision: pending.ruleset_revision,
        sim_revision: crate::interaction_chest_use::entry_chest::SIM_REVISION.into(),
        outputs: vec![RewardClaimInboxMintOutput {
            source_line: 0,
            item,
            quantity: 1,
            key_number: None,
        }],
    };
    // The recall is idempotent by its source command, so a refused pass repeats the same request.
    let request = HirelingLampReturn {
        hireling: pending.hireling.id,
        input: HirelingReturnInput::Management,
        source: pending.source,
        mint,
    };
    budget
        .retry_command_guard(async || {
            owner
                .root
                .recall_hireling_to_lamp(
                    owner.character,
                    owner.holder,
                    pending.authority.clone(),
                    request.clone(),
                )
                .await
        })
        .await
        .ok()?;
    if let Ok(mut cursors) = owner.host.background_cursors().lock() {
        cursors.insert("hireling-recall", start + 1);
    }
    Some(())
}
