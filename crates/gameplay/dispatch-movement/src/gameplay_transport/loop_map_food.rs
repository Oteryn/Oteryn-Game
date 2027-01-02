//! Materialize the exact base entry in place, never via the player's backpack.
//! The durable ground action owns the later consumption of a single unit.
use super::*;
use oteryn_protocol_oteryn::world_object::UseDisposition;

pub async fn materialize(
    owner: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    actor: ExactActorRef,
    command: UseCommand,
    item: ItemKey,
    permit: &SpellLanePermit,
) -> Result<[u8; 16], UseDisposition> {
    use crate::durability::CheckoutOutcome::Acquired;
    use UseDisposition::{Rejected, StaleState};
    let fence = command.item_fence.ok_or(Rejected)?;
    let (native, index, at) = {
        let (mut runtime, states) = ground_teleport::move_guards(owner).await;
        let native = native_for_move(
            &runtime,
            owner.active_generation,
            states.is_dead(actor),
            states.has_pending_spell_commit(actor, command.game_session_id),
        )
        .ok_or(Rejected)?;
        let index = pinned_index(&runtime, owner.active_generation).ok_or(Rejected)?;
        let at = oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position(
            &mut runtime, &owner.movement_cells, actor).ok_or(Rejected)?;
        (native, index, at)
    };
    let prepared = prepare_map_item_mint(
        at.map,
        native,
        index,
        LoopMove {
            item,
            count: None,
            target: LoopTarget::MainBackpack,
            slot: None,
        },
        CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).map_err(|_| Rejected)?,
        ),
        owner.reset_epoch,
        None,
        &LoopDestination::MainBackpack,
    )
    .map_err(|_| StaleState)?;
    let PreparedMapItemMint {
        placement_key,
        pos,
        ordinal,
        nested,
        historical_fixture,
        mint,
    } = prepared;
    if historical_fixture
        || nested.is_some()
        || mint.key_number.is_some()
        || at.map.facts.house_id(pos).is_some()
        || (oteryn_gameplay_items::novelty_items::ground_food(native, &mint.item.definition)
            .is_none()
            && !oteryn_gameplay_items::novelty_items::is_map_consumable(
                &mint.item.definition.production_key,
            ))
    {
        return Err(UseDisposition::NotPossible);
    }
    let player = TilePos {
        x: u16::try_from(at.at.x).map_err(|_| Rejected)?,
        y: u16::try_from(at.at.y).map_err(|_| Rejected)?,
        floor: i8::try_from(at.at.floor).map_err(|_| Rejected)?,
    };
    if !pickup::within_reach(player, pos) {
        return Err(UseDisposition::TooFar);
    }
    let Acquired(previous) = owner
        .root
        .checkout_bound_map_item_mint_receipt(owner.character, &fence, &mint)
        .await
        .checkout_outcome()
    else {
        return Err(Rejected);
    };
    if let Some(minted) = previous {
        return Ok(minted.item_instance_id);
    }
    let base = at.map.overlay.base();
    let ground = loop_ground_in_lane(owner, permit, base, index)
        .await
        .map_err(|_| Rejected)?;
    if ground.taken_sources.contains(&placement_key)
        || ground
            .overlay()
            .tile(pos)
            .is_some_and(|t| t.is_hidden(ordinal))
    {
        return Err(StaleState);
    }
    let mut overlay = ChannelOverlay::new(base.clone(), owner.world_id, owner.channel_id);
    let taken: Vec<_> = ground
        .overlay()
        .tiles()
        .flat_map(|(pos, tile)| {
            (0..64)
                .filter(move |ordinal| tile.is_hidden(*ordinal))
                .filter_map(move |ordinal| view::placement_key(pos, ordinal))
        })
        .collect();
    pickup::rehide_taken_origins(&mut overlay, &taken).map_err(|_| Rejected)?;
    pickup::hide_origin_at_freeze(&mut overlay, placement_key).map_err(|_| Rejected)?;
    let mut candidate = owner
        .root
        .freeze_map_item_mint(owner.character, owner.holder, fence, mint)
        .await
        .map_err(|_| Rejected)?;
    let cache = &owner.states.loop_ground;
    pending_origin(cache, placement_key, Some(candidate.request().command));
    let mut attempt = GroundMintAttempt {
        cache,
        origin: Some(Arc::new(UncertainOrigin {
            fence,
            mint: candidate.request().clone(),
        })),
    };
    let minted = match owner
        .root
        .commit_map_item_mint(permit, owner.character, owner.holder, fence, &mut candidate)
        .await
    {
        Ok(
            MapItemMintOutcome::Committed(minted) | MapItemMintOutcome::AlreadyCommitted(minted),
        ) => minted,
        Err(_) => match owner
            .root
            .checkout_bound_map_item_mint_receipt(owner.character, &fence, candidate.request())
            .await
            .checkout_outcome()
        {
            Acquired(Some(minted)) => minted,
            _ => return Err(StaleState),
        },
    };
    attempt.origin = None;
    pending_origin(cache, placement_key, None);
    Ok(minted.item_instance_id)
}
