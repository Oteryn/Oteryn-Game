//! Actual ordinary create_item effects share the original caster-cost SQL receipt.
//! Exact active Item source bindings select definitions, replaceable old fields,
//! and every duration/transform stage. No detached item map is introduced.

use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::spell_item_transaction as item_tx;
use crate::durability::spell_item_transaction::{SpellItemAuthority, SpellItemError};
use crate::durability::spell_items_abi::SpellItemOperation;
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId};
use crate::gameplay_transport::actor_spell::native_combat_cast::{MAX_WORLD_TILES, cell, nonce};
use crate::world_runtime::LocalObjectRuntime;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::native_combat_cast::PreparedNativeCombatCast;
use oteryn_gameplay_durability::durability::native_world_items::{
    QualifiedItemDefinition, SpellGroundTarget, qualify_source_field_chain as field_chain,
    source_magic_field as magic_field,
};
use oteryn_gameplay_spell_rules::dispatch_plans::ordinary_field_items as field_rules;
use sqlx::{Postgres, Transaction};
use std::collections::BTreeSet;

/// Equality of descriptions is not an authority issuer. The caller separately
/// checks the actual SQL transaction and the currently present runtime caster.
pub fn check_caster_binding(
    facts: &crate::spell::owned_cast_facts::CastFactsBinding,
    original_command: CommandRef,
    command: CommandRef,
    character: [u8; 16],
    lease_generation: u64,
    connection_generation: u64,
    content_digest: [u8; 32],
) -> Result<(), SpellItemError> {
    if original_command != command
        || facts.session != command.game_session_id()
        || facts.character != character
        || facts.lease_generation != lease_generation
        || lease_generation == 0
        || facts.connection_generation != connection_generation
        || connection_generation == 0
        || facts.content_digest != content_digest
    {
        return Err(SpellItemError::Rejected("field caster authority mismatch"));
    }
    Ok(())
}

pub fn check_present_caster(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
) -> Result<(), SpellItemError> {
    let facts = runtime
        .player_control_facts(actor, session)
        .map_err(|_| SpellItemError::Rejected("field caster is not current"))?;
    if facts.control_loss.is_some() {
        return Err(SpellItemError::Rejected("field caster has lost control"));
    }
    runtime
        .read_actor_position(actor)
        .map_err(|_| SpellItemError::Rejected("field caster position unavailable"))?;
    Ok(())
}

pub fn select_safe_field(
    source_id: u32,
    mode: crate::durability::spell_field_policy::FieldWorldType,
    target_no_pvp: Option<bool>,
) -> Result<u32, SpellItemError> {
    field_rules::select_safe_field(
        source_id,
        mode == crate::durability::spell_field_policy::FieldWorldType::NoPvp,
        target_no_pvp,
    )
    .map_err(SpellItemError::Rejected)
}

#[allow(clippy::too_many_arguments)]
pub async fn append_creations(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    root: &crate::durability::DurabilityRoot,
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    content: &NativeGameplayState,
    prepared: &mut PreparedNativeCombatCast,
    request: &mut crate::durability::spell_items_abi::SpellItemTransactionRequest,
) -> Result<(), SpellItemError> {
    if prepared.item_creations.is_empty() {
        return Ok(());
    }
    if prepared.item_creations.len() > MAX_WORLD_TILES {
        return Err(SpellItemError::Rejected("field footprint bound"));
    }
    // All field operations join the same original primary-cost transaction.
    // A retained batch/source descriptor never substitutes for today's holder.
    item_tx::check_transaction(tx, authority).await?;
    check_caster_binding(
        &prepared.facts_binding,
        prepared.batch.command,
        authority.command(),
        authority.character_id_bytes(),
        authority.character_lease_generation(),
        authority.connection_generation().get(),
        authority.compatible_content_digest(),
    )?;
    let caster = &prepared.facts_binding;
    let binding = runtime.binding();
    if prepared.batch.caster != caster.actor
        || prepared.batch.command != authority.command()
        || request.command != authority.command()
        || prepared.batch.attacker.as_bytes() != &caster.character
        || prepared.batch.current_lease_generation != caster.lease_generation
        || request.catalog_digest != caster.content_digest
        || caster.content_digest != content.source_digest()
        || authority.runtime_scope() != binding.runtime_scope()
        || authority.scope_generation() != binding.scope_generation().get()
        || !request.caster_origin.as_ref().is_some_and(|origin| {
            origin.actor == caster.actor
                && origin.character_lease_generation == caster.lease_generation
        })
    {
        return Err(SpellItemError::Rejected("field primary owner mismatch"));
    }
    check_present_caster(runtime, caster.actor, caster.session)?;
    if !prepared
        .roster
        .iter()
        .any(|(actor, _, session)| *actor == caster.actor && *session == Some(caster.session))
    {
        return Err(SpellItemError::Rejected("field caster footprint missing"));
    }
    runtime
        .validate_positioned_actors_near(&prepared.roster)
        .map_err(|_| SpellItemError::Rejected("field actor footprint changed"))?;
    let world = crate::durability::spell_field_policy::read_world_field_policy_in_transaction(
        tx,
        root,
        authority.runtime_scope(),
        authority.scope_generation(),
    )
    .await
    .map_err(SpellItemError::Durability)?
    .ok_or(SpellItemError::Rejected("field World policy unknown"))?;
    let policy = world.bind(&*tx);
    prepared.field_policy_revision = Some(policy.revision().to_owned());
    let mode = policy.mode();
    let mut positions = BTreeSet::new();
    for (ordinal, creation) in prepared.item_creations.iter().enumerate() {
        if !positions.insert(creation.position) {
            return Err(SpellItemError::Rejected("duplicate source field creation"));
        }
        let source = content
            .item_policy(&creation.item.key, &creation.item.revision)
            .ok_or(SpellItemError::Rejected(
                "created Item active binding missing",
            ))?;
        if !magic_field(source)? {
            return Err(SpellItemError::Rejected(
                "ordinary create_item source family",
            ));
        }
        let source_id = source
            .record()
            .production_binding
            .external_id
            .parse::<u32>()
            .map_err(|_| SpellItemError::Rejected("created field source identity"))?;
        let tile = crate::spell::world_execution::qualified_combat_tile_in_transaction(
            tx,
            authority,
            room,
            runtime,
            objects,
            cell(creation.position),
        )
        .await
        .map_err(|_| SpellItemError::Rejected("field current tile unknown"))?;
        if !tile.ground_present()
            || tile.block_solid()
            || tile.floor_change()
            || tile.protection_zone()
        {
            return Err(SpellItemError::Rejected("field target tile changed"));
        }
        let output = select_safe_field(source_id, mode, tile.no_pvp_zone())?;
        let selected =
            content
                .item_policy_for_source_id(output)
                .ok_or(SpellItemError::Rejected(
                    "selected field source binding missing",
                ))?;
        let flags = selected.record().attributes.clone();
        let qualified = field_chain(
            content,
            QualifiedItemDefinition::from_native_policy(selected)
                .map_err(SpellItemError::Rejected)?,
        )?;
        let target =
            SpellGroundTarget::for_native_tile_read(room, runtime, cell(creation.position))
                .map_err(SpellItemError::Rejected)?;
        let items = item_tx::read_spell_tile_in_transaction(tx, authority, &target).await?;
        for existing in items.items {
            let policy = content
                .item_policy(
                    &existing.definition.production_key,
                    &existing.definition.revision_ref,
                )
                .ok_or(SpellItemError::Rejected(
                    "existing tile Item source unknown",
                ))?;
            if magic_field(policy)? {
                match policy.record().attributes.field_replaceable {
                    Some(true) => {
                        let removal = item_tx::prepare_ground_removal_in_transaction(
                            tx,
                            authority,
                            &target,
                            existing.item_instance_id,
                        )
                        .await?;
                        request
                            .operations
                            .push(SpellItemOperation::RemoveGround(removal));
                    }
                    Some(false) => {
                        return Err(SpellItemError::Rejected("source field is not replaceable"));
                    }
                    None => {
                        return Err(SpellItemError::Rejected(
                            "source field replacement policy unknown",
                        ));
                    }
                }
                break; // Source replaces first down-item MagicField only.
            }
        }
        let id = nonce(
            b"oteryn:ordinary-field-item:v1",
            prepared.batch.caster,
            request.command.game_session_id(),
            request.command.command_id().get(),
            &u64::try_from(ordinal)
                .map_err(|_| SpellItemError::Rejected("field ordinal"))?
                .to_be_bytes(),
        );
        request.operations.push(SpellItemOperation::MintGround {
            item_instance_id: id,
            definition: qualified,
            quantity: 1,
            placement: target.placement(
                format!(
                    "spell:{}:{}",
                    request
                        .command
                        .game_session_id()
                        .as_bytes()
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect::<String>(),
                    request.command.command_id().get()
                )
                .into_bytes(),
            ),
            lifetime_millis: None,
            description: None,
            blocks_movement: flags
                .blocks_movement
                .ok_or(SpellItemError::Rejected("field block source unknown"))?,
            blocks_projectile: flags
                .blocks_projectile
                .ok_or(SpellItemError::Rejected("field projectile source unknown"))?,
        });
    }
    Ok(())
}

/// Shared exact source Item identity normalization; current World/tile policy remains mandatory.
/// Pure helper grants no creature timer or durable Item authority.
pub fn select_source_field_id(
    source_id: u32,
    player_owned: bool,
    no_pvp: bool,
    mode: crate::durability::spell_field_policy::FieldWorldType,
) -> u32 {
    field_rules::select_source_field_id(
        source_id,
        player_owned,
        no_pvp,
        mode == crate::durability::spell_field_policy::FieldWorldType::NoPvp,
    )
}
