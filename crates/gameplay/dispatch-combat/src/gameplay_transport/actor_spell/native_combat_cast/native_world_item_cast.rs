//! Current tile-item plans use the existing retained caster transaction. The
//! current Item owner supplies identity, revision, source tags and real custody;
//! removal and temporary item display never turn numeric IDs into authority.

use crate::content::{QualifiedNativeEntryRoom, ReferenceItemField as F, ReferenceItemType, SpellTileLookupError};
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::spell_item_transaction as item_tx;
use crate::durability::spell_item_transaction::SpellItemAuthority;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::actor_spell::native_combat_cast::{cell, reject};
use crate::map::boot::BundleCollisionIndexExt;
use crate::spell::{Execution, SpellDefinition};
use crate::spell::chain::TilePosition;
use crate::spell::spell_presentations::QualifiedCueTile;
use crate::world_runtime::LocalObjectRuntime;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::native_combat_cast::native_world_item_cast::CarriedTargetBinding;
use oteryn_gameplay_spell_rules::native_items::{NativeItemRef, WorldItemFacts};
use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;
use sqlx::{Postgres, Transaction};

pub fn applicable(spell: &SpellDefinition) -> bool {
    matches!(&spell.execution, Execution::NativeProfile(p) if p.spell()["execution"]["native_behavior"]["key"]=="tile_item_operation" || is_barrier(p))
}

pub fn is_barrier(profile: &crate::spell::native::CompiledNativeSpell) -> bool {
    profile.spell()["execution"]
        .get("native_behavior")
        .is_none()
        && profile.dependencies()["effects"]
            .as_array()
            .is_some_and(|effects| {
                effects.len() == 1
                    && effects[0]["operation"] == "create_item"
                    && effects[0]["duration_selection"] == "uniform_integer_seconds"
                    && effects[0].get("pvp_safe_item").is_some()
            })
}

pub fn item_fact(
    content: &NativeGameplayState,
    row: &crate::durability::spell_items_abi::DurableTileItem,
    tags: (bool, bool),
) -> Result<(WorldItemFacts, bool), SpellCastDisposition> {
    let policy = content
        .item_policy(&row.definition.production_key, &row.definition.revision_ref)
        .ok_or(SpellCastDisposition::NotAvailable)?;
    let record = policy.record();
    let id = record
        .production_binding
        .external_id
        .parse::<u32>()
        .map_err(|_| SpellCastDisposition::Rejected)?;
    if id == 0 {
        return reject();
    }
    let F::Known(physical) = &record.semantics.physical else {
        return Err(SpellCastDisposition::NotAvailable);
    };
    let F::Known(movable) = physical.movable else {
        return Err(SpellCastDisposition::NotAvailable);
    };
    let F::Known(class) = &record.semantics.classification else {
        return Err(SpellCastDisposition::NotAvailable);
    };
    let field = match class.item_type {
        F::Known(t) => t == ReferenceItemType::MagicField,
        F::NotApplicable => false,
        _ => return Err(SpellCastDisposition::NotAvailable),
    };
    Ok((
        WorldItemFacts {
            instance_key: row
                .item_instance_id
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
            item: NativeItemRef {
                key: record.authoring.item.key.clone(),
                revision: record.authoring.item.revision.clone(),
            },
            movable,
            script_tagged: tags.0,
            action_tagged: tags.1,
        },
        field,
    ))
}

pub async fn cue_tile(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    room: &QualifiedNativeEntryRoom,
    runtime: &ChannelRuntimeV1,
    objects: &LocalObjectRuntime,
    target: TilePosition,
) -> Result<QualifiedCueTile, SpellCastDisposition> {
    let cells = room.movement_cells();
    let logical = crate::content::LogicalCell {
        x: target.x,
        y: target.y,
        z: i32::from(target.floor),
    };
    if matches!(
        cells.spell_tiles().lookup(cells.scope(), logical),
        Err(SpellTileLookupError::Absent)
    ) {
        return QualifiedCueTile::from_known_absent_cell(room, runtime, cell(target))
            .map_err(|_| SpellCastDisposition::NotAvailable);
    }
    let fact = crate::spell::world_execution::qualified_combat_tile_in_transaction(
        tx,
        authority,
        room,
        runtime,
        objects,
        cell(target),
    )
    .await
    .map_err(|_| SpellCastDisposition::NotAvailable)?;
    QualifiedCueTile::from_current_tile(room, runtime, &fact)
        .map_err(|_| SpellCastDisposition::NotAvailable)
}

/// Whether the carried target is still the prepared Item. A failed read is an error, not a
/// refusal: the caller may write nothing more on that transaction.
pub async fn carried_target_is_current(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    content: &NativeGameplayState,
    target: Option<&CarriedTargetBinding>,
) -> Result<bool, crate::durability::DurabilityError> {
    let Some(target) = target else {
        return Ok(true);
    };
    let qualify = |r: &crate::durability::item_mint::TypedDefinitionRef| {
        content
            .item_policy(&r.production_key, &r.revision_ref)
            .and_then(|p| {
                oteryn_gameplay_durability::durability::native_world_items::QualifiedItemDefinition::from_native_policy(p)
                    .ok()
            })
    };
    match item_tx::read_carried_spell_target_in_transaction(
        tx,
        authority,
        target.instance,
        target.revision,
        &qualify,
    )
    .await
    {
        Ok(current) => Ok(CarriedTargetBinding::from_current(&current) == *target),
        Err(item_tx::SpellItemError::Durability(_) | item_tx::SpellItemError::Database(_)) => {
            Err(crate::durability::DurabilityError::Unavailable)
        }
        Err(_) => Ok(false),
    }
}
