//! Select the physical recipient and publish only to that exact player after commit.
use super::*;
use crate::durability::{
    DurabilityError,
    item_loop_move::{GroundAddReceipt, GroundAddTarget, LoopMoveReceipt},
};
use crate::foundation::{MovementLocalPosition, MovementPositionSnapshot};
use oteryn_gameplay_quests::quest::world_callbacks::{Position, ground_add};

struct Recipient {
    actor: ExactActorRef,
    session: crate::foundation::GameSessionId,
    at: MovementPositionSnapshot,
}

fn local(position: Position) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(position.x),
        y: i32::from(position.y),
        floor: -i16::from(position.floor),
    }
}

fn tile(position: Position) -> TilePos {
    TilePos {
        x: position.x,
        y: position.y,
        floor: position.floor,
    }
}

pub(super) fn rule_at(to: WorldTilePosition) -> Option<&'static ground_add::GroundAdd> {
    ground_add::at(Position {
        x: to.x.try_into().ok()?,
        y: to.y.try_into().ok()?,
        floor: to.floor.try_into().ok()?,
    })
}

pub(super) async fn commit(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    command: CommandRef,
    weights: &impl crate::durability::item_loop_move::ItemLoopContent,
    request: &LoopMoveRequest,
    to: WorldTilePosition,
) -> Option<Result<Result<LoopMoveReceipt, LoopMoveRefusal>, DurabilityError>> {
    let rule = rule_at(to)?;
    let map = admission.bundle_map()?;
    let key = view::placement_key(tile(rule.anchor), rule.ordinal)?;
    let base = map
        .overlay
        .base()
        .tile(rule.anchor.x, rule.anchor.y, rule.anchor.floor)?;
    let id = base
        .ids()
        .iter()
        .zip(base.depths())
        .filter(|(_, depth)| **depth == 0)
        .nth(usize::from(rule.ordinal))
        .map(|(id, _)| *id)?;
    if !map
        .facts
        .quest_callback_native_object(key, id, rule.appearance)
    {
        return None;
    }

    let occupant = {
        let runtime = admission.runtime.lock().await;
        runtime
            .current_top_actor_on_cell(local(rule.recipient))
            .ok()
            .flatten()
            .and_then(|actor| {
                let (session, lease) = runtime.present_player_lease(actor).ok()?;
                let at = runtime.read_actor_position(actor).ok()?;
                Some((Recipient { actor, session, at }, lease))
            })
    };
    let mut recipient = None;
    let mut slot = None;
    let mut recipient_unavailable = false;
    if let Some((occupant, lease)) = occupant {
        let durable = match admission
            .current_quest_fence_durable(occupant.session)
            .await
        {
            Ok(durable) => durable,
            Err(_) => {
                recipient_unavailable = true;
                None
            }
        };
        if let (Some(durable), Some(catalogue)) = (durable, admission.quest_catalogue.as_deref())
            && durable.character_id.as_bytes() == lease.character_id().as_bytes()
            && durable.character_lease_generation == lease.generation()
        {
            slot = admission
                .revision_sequencer
                .try_acquire(durable.character_id);
            if slot.is_none() {
                recipient_unavailable = true;
            } else {
                let runtime = admission.runtime.lock().await;
                if runtime.current_top_actor_on_cell(local(rule.recipient))
                    == Ok(Some(occupant.actor))
                    && runtime.read_actor_position(occupant.actor) == Ok(occupant.at)
                    && runtime.bound_attacker_lease(occupant.actor, occupant.session) == Ok(lease)
                {
                    recipient = Some((occupant, durable, catalogue));
                }
            }
        }
    }

    let mut runtime = admission.runtime.lock().await;
    let mut states = admission.states.spell_states.lock().await;
    let closed = crate::map::floor::BundleDoors(&map.facts);
    let prepared = recipient.as_ref().and_then(|(occupant, _, _)| {
        let Recipient { actor, session, at } = *occupant;
        if runtime.current_top_actor_on_cell(local(rule.recipient)) != Ok(Some(actor))
            || states.is_dead(actor)
            || !states.spell_idle(&runtime, actor, session)
            || !admission.states.player_trades.physical(session, None)
        {
            return None;
        }
        let blocked =
            super::super::pvp_live::pz_blocked(&states, actor, session, admission.owner_now());
        let Ok(proof) = crate::map::floor::prepare_quest_callback_teleport(
            &runtime,
            &admission.movement_cells,
            actor,
            session,
            at,
            local(rule.destination),
            blocked,
            &closed,
        ) else {
            return None;
        };
        let mut saved = admission.placed_record(&runtime, local(rule.destination));
        if let Some(player) = states.get(&runtime, actor, session) {
            saved.record.vitals = player.saved_vitals().and_then(|(health, mana)| {
                crate::durability::character_last_position::LastVitals::new(health, mana)
            });
            saved.record.rest = Some(player.bed_rest_snapshot(admission.owner_now().get()));
        }
        Some((proof, saved))
    });
    let staged = prepared.and_then(|(proof, saved)| {
        runtime
            .stage_source_step(proof)
            .ok()
            .map(|step| (step, saved))
    });
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let result = admission
        .root
        .commit_item_loop_ground_add(
            permit,
            admission.character,
            admission.holder,
            fence,
            command,
            weights,
            request.clone(),
            GroundAddTarget {
                anchor: rule.anchor,
                placement,
                reset_epoch: admission.reset_epoch.try_into().ok()?,
                arrival: staged.as_ref().map(|(_, saved)| *saved),
                recipient_unavailable,
                recipient: recipient
                    .as_ref()
                    .map(|(_, fence, catalogue)| (*fence, *catalogue)),
            },
        )
        .await;
    if let Some(slot) = &mut slot
        && (result.is_err() || matches!(result, Ok(Ok(GroundAddReceipt { deliver: true, .. }))))
    {
        slot.observe_ground_add();
    }
    let arrival = staged.and_then(|(step, _)| {
        matches!(&result, Ok(Ok(receipt)) if receipt.deliver).then(|| step.publish())
    });
    match result {
        Ok(Ok(receipt)) => {
            if let Some(arrival) = arrival
                && let Some((Recipient { actor, session, at }, _, _)) = recipient
            {
                map.facts
                    .emit_movement_effect(tile(rule.destination), rule.arrival_effect);
                states.stage_special_movement_step(
                    &runtime,
                    map,
                    actor,
                    session,
                    admission.owner_now().get(),
                    Some(at.position()),
                    arrival.position(),
                    None,
                );
            }
            Some(Ok(Ok(receipt.moved)))
        }
        Ok(Err(refusal)) => Some(Ok(Err(refusal))),
        Err(error) => Some(Err(error)),
    }
}
