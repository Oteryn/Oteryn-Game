//! Explicit generic Rotate, using the Channel item owner and the existing House permissions.
use super::connection::{AdmittedSession, UseCommand};
use super::item_ref_admission::pinned_index;
use super::item_view::ItemKey;
use super::session_ingress::{ItemMutationReceipt, RotationReply};
use super::{ComposedFreshAdmission, bundle_map_position, item_transform};
use crate::durability::DurabilityError;
use crate::durability::consume_transform::{ConsumeTransformRequest, HouseActionContext};
use crate::durability::item_rotate::ChannelRotateTarget;
use crate::durability::terrain_tool::MapMutation;
use crate::foundation::{CommandId, CommandRef};
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
use oteryn_protocol_oteryn::item_rotate::UseDisposition as Reply;
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

#[derive(Debug)]
pub enum Target {
    Map(WorldObjectTarget),
    Item(ItemKey),
    Stale,
}

macro_rules! authority_methods {
    () => {
        fn rotate_item(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _id: u64,
            _target: $crate::gameplay_transport::item_rotate::Target,
            _intent: &[u8],
        ) -> impl std::future::Future<Output = Option<oteryn_protocol_oteryn::item_rotate::UseDisposition>> {
            async { Some(oteryn_protocol_oteryn::item_rotate::UseDisposition::Rejected) }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn rotate_item(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            target: item_rotate::Target,
            intent: &[u8],
        ) -> Option<oteryn_protocol_oteryn::item_rotate::UseDisposition> {
            item_rotate::execute(self, admitted, id, target, intent).await
        }
    };
}
pub(super) use composed_methods;

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    id: u64,
    mut target: Target,
    intent: &[u8],
) -> Option<Reply> {
    let (Some(actor), Some(fence)) = (admitted.runtime_actor, admitted.item_fence) else {
        #[cfg(test)]
        eprintln!("[DBG-STGPG] rotate no_actor_or_fence");
        return Some(Reply::Rejected);
    };
    let command = CommandRef::new(admitted.game_session_id, CommandId::new(id).ok()?);
    {
        match owner
            .probe_owner_receipt(
                command,
                oteryn_protocol_oteryn::item_rotate::COMMAND_TYPE_ITEM_ROTATE,
                intent,
                fence,
            )
            .await
        {
            Ok(Some(crate::durability::command_replay::CommandReceipt::Committed)) => {
                return Some(Reply::Committed);
            }
            Ok(Some(crate::durability::command_replay::CommandReceipt::HouseItem(_))) => {
                return Some(Reply::Committed);
            }
            Ok(Some(_)) => return Some(Reply::StaleState),
            Ok(None) => {}
            Err(_error) => {
                #[cfg(test)]
                eprintln!("[DBG-STGPG] rotate probe_owner_receipt err={_error:?}");
                return Some(Reply::Rejected);
            }
        }
    }
    if fence.game_session_id != admitted.game_session_id
        || fence.connection_generation.get() != admitted.continuity.connection_generation
    {
        return Some(Reply::StaleState);
    }
    let map = owner.bundle_map()?;
    let native = owner.active_generation?.native_gameplay()?;
    if let Target::Item(ItemKey::MapBase {
        bundle_digest,
        placement_key,
        reset_epoch,
    }) = target
    {
        if reset_epoch != owner.reset_epoch || bundle_digest != map.overlay.base().digest() {
            return Some(Reply::StaleState);
        }
        target = Target::Map(WorldObjectTarget {
            placement: [&bundle_digest[..], &placement_key.to_be_bytes()].concat(),
            expected_revision: map.facts.object_revision(placement_key),
        });
    }
    let house = {
        let runtime = owner.runtime.lock().await;
        runtime
            .house_actor_state(actor, admitted.game_session_id)
            .is_ok()
    };
    if house {
        return match target {
            Target::Map(target) => Some(
                owner
                    .rotate_house_base_decoration(
                        actor,
                        UseCommand {
                            game_session_id: admitted.game_session_id,
                            command_id: id,
                            item_fence: Some(fence),
                        },
                        &target,
                        RotationReply::Generic,
                        Some(intent),
                    )
                    .await
                    .map_or(Reply::Locked, |result| result.disposition),
            ),
            Target::Item(ItemKey::Instance(item)) => {
                rotate_house_instance(owner, admitted, command, item, intent).await
            }
            Target::Item(_) => Some(Reply::NothingToUse),
            Target::Stale => Some(Reply::StaleState),
        };
    }

    let permit = owner.optional_spell_lane_permit().await?;
    let (target, origin, generation) = {
        let (mut runtime, states) =
            super::lock_runtime_and_spell_states(&owner.runtime, &owner.states.spell_states).await;
        if states.is_dead(actor)
            || states.has_pending_spell_commit(actor, admitted.game_session_id)
            || !runtime
                .player_control_facts(actor, admitted.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none())
        {
            #[cfg(test)]
            eprintln!("[DBG-STGPG] rotate channel_path dead_or_pending_or_control_loss");
            return Some(Reply::Rejected);
        }
        if pinned_index(&runtime, owner.active_generation).is_none() {
            return Some(Reply::StaleState);
        }
        if !owner.states.player_trades.physical(
            admitted.game_session_id,
            match target {
                Target::Item(ItemKey::Instance(item)) => Some(item),
                _ => None,
            },
        ) {
            return Some(Reply::Locked);
        }
        if !owner
            .states
            .world_gate
            .lock()
            .is_ok_and(|mut gate| gate.admit(actor, owner.clock_origin.elapsed()))
        {
            return Some(Reply::Exhausted);
        }
        let at = bundle_map_position(&mut runtime, owner.movement_cells(), actor)?;
        (target, at.at, at.content_generation)
    };
    let is_map = matches!(target, Target::Map(_));
    let prepared = match &target {
        Target::Map(target) => {
            let actor_tile = TilePos {
                x: u16::try_from(origin.x).ok()?,
                y: u16::try_from(origin.y).ok()?,
                floor: i8::try_from(origin.floor).ok()?,
            };
            match item_transform::explicit_rotation_plan(
                map,
                native,
                generation,
                owner.reset_epoch,
                actor_tile,
                target,
            ) {
                Ok(rotation) => map_mutation(target, &rotation)?,
                Err(refused) => ChannelRotateTarget::Refused(refused),
            }
        }
        Target::Item(ItemKey::Instance(item)) => ChannelRotateTarget::Instance {
            item: *item,
            origin: (origin.x, origin.y, origin.floor),
        },
        Target::Item(_) => return Some(Reply::NothingToUse),
        Target::Stale => ChannelRotateTarget::Refused(Reply::StaleState),
    };
    let _ground_change =
        super::loop_move::GroundChange((!is_map).then_some(&owner.states.loop_ground));
    let scope = owner.terrain_scope()?;
    owner.mark_item_mutation(
        command,
        ItemMutationReceipt::ChannelRotation {
            map: is_map,
            intent: intent.to_vec(),
            reply: RotationReply::Generic,
        },
    );
    let result = owner
        .root
        .rotate_channel_item(
            &permit,
            owner.character,
            owner.holder,
            fence,
            command,
            scope,
            oteryn_protocol_oteryn::item_rotate::COMMAND_TYPE_ITEM_ROTATE,
            intent.to_vec(),
            prepared,
            native,
        )
        .await;
    drop(permit);
    let result = match result {
        Ok(result) => result,
        Err(error)
            if error.is_holder_unavailable()
                || matches!(
                    error,
                    DurabilityError::Unavailable | DurabilityError::RootPassDeadlineExceeded
                ) =>
        {
            Reply::Exhausted
        }
        Err(_) => return None,
    };
    if is_map && result == Reply::Committed {
        owner.refresh_terrain_tools().await;
    }
    Some(result)
}

fn map_mutation(
    target: &WorldObjectTarget,
    rotation: &item_transform::BaseRotation,
) -> Option<ChannelRotateTarget> {
    Some(ChannelRotateTarget::Map(MapMutation {
        placement: target.placement.clone(),
        expected_revision: i64::try_from(target.expected_revision).ok()?,
        before: u32::from(rotation.before.appearance_id),
        after: u32::from(rotation.after.appearance_id),
        decay: Vec::new(),
    }))
}

/// Existing USE has already passed the world-action gate. Reprove the actor,
/// reach and placement under the same lane used for the explicit command.
pub(super) async fn legacy_map_use(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    command: UseCommand,
    target: &WorldObjectTarget,
) -> Option<Reply> {
    let fence = command.item_fence?;
    let permit = owner.optional_spell_lane_permit().await?;
    let native = owner.active_generation?.native_gameplay()?;
    let prepared = {
        let (mut runtime, states) =
            super::lock_runtime_and_spell_states(&owner.runtime, &owner.states.spell_states).await;
        if states.is_dead(actor)
            || pinned_index(&runtime, owner.active_generation).is_none()
            || !runtime
                .player_control_facts(actor, command.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none())
        {
            return Some(Reply::StaleState);
        }
        let at = bundle_map_position(&mut runtime, owner.movement_cells(), actor)?;
        let tile = TilePos {
            x: u16::try_from(at.at.x).ok()?,
            y: u16::try_from(at.at.y).ok()?,
            floor: i8::try_from(at.at.floor).ok()?,
        };
        match item_transform::plan_rotation(
            at.map,
            native,
            at.content_generation,
            owner.reset_epoch,
            tile,
            target,
            false,
        )? {
            Ok(rotation) => map_mutation(target, &rotation)?,
            Err(refused) => ChannelRotateTarget::Refused(refused),
        }
    };
    let command = CommandRef::new(
        command.game_session_id,
        CommandId::new(command.command_id).ok()?,
    );
    let command_type = oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT;
    let intent = super::connection::original_wire(command, command_type)
        .or_else(|| oteryn_protocol_oteryn::world_object::encode_use_intent(target).ok())?;
    let scope = owner.terrain_scope()?;
    owner.mark_item_mutation(
        command,
        ItemMutationReceipt::ChannelRotation {
            map: true,
            intent: intent.clone(),
            reply: RotationReply::WorldUse,
        },
    );
    let result = owner
        .root
        .rotate_channel_item(
            &permit,
            owner.character,
            owner.holder,
            fence,
            command,
            scope,
            command_type,
            intent,
            prepared,
            native,
        )
        .await;
    drop(permit);
    let result = match result {
        Ok(result) => result,
        Err(DurabilityError::CommitOutcomeUnknown) => {
            owner.states.command_ingress.wait_for_use_receipt(command);
            return None;
        }
        Err(error)
            if error.is_holder_unavailable()
                || matches!(
                    error,
                    DurabilityError::Unavailable | DurabilityError::RootPassDeadlineExceeded
                ) =>
        {
            Reply::Exhausted
        }
        Err(DurabilityError::CommitTransactionTimeout | DurabilityError::CommitRejected) => {
            owner.states.command_ingress.complete_item_use(
                command,
                oteryn_protocol_oteryn::world_object::UseDisposition::Rejected,
            );
            Reply::Rejected
        }
        Err(_) => return None,
    };
    if result == Reply::Committed {
        owner.refresh_terrain_tools().await;
    }
    Some(result)
}

async fn rotate_house_instance(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command: CommandRef,
    item: [u8; 16],
    wire: &[u8],
) -> Option<Reply> {
    let _permit = owner.optional_spell_lane_permit().await?;
    let context = {
        let runtime = owner.runtime.lock().await;
        match HouseActionContext::from_native_owner(
            &runtime,
            admitted.runtime_actor?,
            admitted.game_session_id,
            admitted.item_fence?,
        ) {
            Ok(context) => context,
            Err(_) => return Some(Reply::Locked),
        }
    };
    let snapshot = match owner
        .root
        .read_house_action_items(owner.holder, context.clone())
        .await
    {
        Ok(Some(snapshot)) => snapshot,
        Ok(None) => return Some(Reply::Locked),
        Err(_) => return None,
    };
    let Some(found) = snapshot
        .items
        .iter()
        .find(|entry| entry.item_instance_id == item)
    else {
        return Some(Reply::StaleState);
    };
    let expected_revision = found.state_revision;
    let command_type = oteryn_protocol_oteryn::item_rotate::COMMAND_TYPE_ITEM_ROTATE;
    let intent = [command_type.to_be_bytes().as_slice(), wire].concat();
    let request = ConsumeTransformRequest {
        command,
        source: item,
        target: None,
        intent,
    };
    owner.mark_item_mutation(
        command,
        ItemMutationReceipt::HouseItemRotation {
            house: context.house().clone(),
            request: request.clone(),
            reply: RotationReply::Generic,
        },
    );
    match owner
        .root
        .consume_transform_in_house(
            owner.holder,
            context.with_rotation(expected_revision),
            request,
            owner.active_generation?.native_gameplay()?,
        )
        .await
    {
        Ok(result) => {
            #[cfg(test)]
            eprintln!(
                "[DBG-STGPG] rotate house_instance ok={:?}",
                result.disposition
            );
            Some(result.disposition)
        }
        Err(DurabilityError::CommitOutcomeUnknown) => {
            #[cfg(test)]
            eprintln!("[DBG-STGPG] rotate house_instance commit_outcome_unknown");
            owner.states.command_ingress.wait_for_use_receipt(command);
            Some(Reply::Rejected)
        }
        Err(
            error @ (DurabilityError::CommitTransactionTimeout | DurabilityError::CommitRejected),
        ) => {
            #[cfg(test)]
            eprintln!("[DBG-STGPG] rotate house_instance err={error:?}");
            let _ = &error;
            owner.states.command_ingress.complete_item_use(
                command,
                oteryn_protocol_oteryn::world_object::UseDisposition::Rejected,
            );
            Some(Reply::Rejected)
        }
        Err(_error) => {
            #[cfg(test)]
            eprintln!("[DBG-STGPG] rotate house_instance other_err={_error:?}");
            None
        }
    }
}
