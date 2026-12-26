//! Actual current Character/Item reads for a cast, inside its owner's physical SQL transaction.
//! Premium/learning/Wheel producers are explicit ports. Unavailable authority never becomes a grant.

use crate::content::ActiveGeneration;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::character_equipment::{EquipmentError, read_cast_equipment_in_transaction};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::runtime_scope_assignment::NodeIncarnationProof;
use crate::durability::{DurabilityError, DurabilityRoot};
use crate::foundation::{ChannelRuntimeV1, CommandRef};
use crate::spell::owned_cast_facts::{CastFactsBinding, CurrentProjection, OwnedFactsError};
use oteryn_gameplay_dispatch_core::gameplay_transport::spell_access_facts::{
    OwnedCastRead, draws_from_a_quiver,
};
use sqlx::{Postgres, Transaction};
use std::collections::BTreeMap;

#[derive(Debug)]
pub enum AccessFactsError {
    Equipment(EquipmentError),
    Database(sqlx::Error),
    Durability(DurabilityError),
    Facts(OwnedFactsError),
    Unavailable(&'static str),
}

impl From<EquipmentError> for AccessFactsError {
    fn from(e: EquipmentError) -> Self {
        Self::Equipment(e)
    }
}

impl From<sqlx::Error> for AccessFactsError {
    fn from(e: sqlx::Error) -> Self {
        Self::Database(e)
    }
}

impl From<OwnedFactsError> for AccessFactsError {
    fn from(e: OwnedFactsError) -> Self {
        Self::Facts(e)
    }
}

pub fn project_wheel_effects(
    allocation: &crate::durability::character_wheel::WheelAllocation,
    atelier: Option<&oteryn_gameplay_progression::atelier::AtelierState>,
    vocation: &str,
    level: u32,
    promoted: bool,
) -> Option<oteryn_gameplay_progression::wheel_effects::WheelRuntimeEffects> {
    let data = crate::wheel_gem_data::WheelGemData::embedded().ok()?;
    let mut effects = oteryn_gameplay_progression::wheel_effects::derive_runtime_effects(
        data.wheel(),
        allocation,
        vocation,
        level,
        promoted,
        true,
    )?;
    if allocation.current
        && level > oteryn_gameplay_progression::wheel::WHEEL_LEVEL_OFFSET
        && promoted
        && let Some(atelier) = atelier
    {
        effects.contribute_gems(atelier, &data, allocation)?;
    }
    Some(effects)
}

pub fn wheel_raw_matches_binding(
    raw: &crate::durability::character_equipment::RawCastDurableFacts,
    binding: &CastFactsBinding,
) -> bool {
    binding.character == *raw.fence.character_id.as_bytes()
        && binding.character == raw.equipment.character
        && binding.session == raw.fence.game_session_id
        && binding.character_revision == raw.equipment.character_revision
        && binding.lease_generation == raw.fence.character_lease_generation
        && binding.connection_generation == raw.fence.connection_generation.get()
        && binding.content_digest == raw.equipment.content_digest
        && binding.equipment_revision == raw.equipment.revision
}

#[allow(
    clippy::too_many_arguments,
    reason = "current cast projection inputs plus the durable promotion read"
)]
pub fn project_wheel_stages(
    ruleset: &crate::durability::character_wheel::WheelRuleset,
    allocation: &crate::durability::character_wheel::WheelAllocation,
    vocation: &str,
    level: u32,
    binding: &CastFactsBinding,
    premium: Option<&CurrentProjection<bool>>,
    now: u64,
    promoted: bool,
) -> Option<CurrentProjection<BTreeMap<String, u8>>> {
    let premium = premium.filter(|p| p.current(binding, now) && p.value)?;
    if !allocation.current || binding.character_revision == 0 {
        return None;
    }
    let value = oteryn_gameplay_progression::spell_wheel::project_wheel_stages(
        ruleset, allocation, vocation, level, promoted,
    )?;
    // CharacterRevision is independently read under the Character lock. Every Wheel write
    // advances it, including reset; no-row allocation does not need a fictional Wheel revision.
    Some(CurrentProjection {
        binding: binding.clone(),
        authority_revision: binding.character_revision,
        valid_until_micros: premium.valid_until_micros,
        value,
    })
}

pub fn retain_wheel_read(
    read: Result<crate::durability::character_wheel::CurrentWheelCastRead, DurabilityError>,
) -> Result<Option<crate::durability::character_wheel::CurrentWheelCastRead>, AccessFactsError> {
    match read {
        Ok(read) => Ok(Some(read)),
        // Corrupt Wheel data withholds Wheel authority; it does not invalidate the separately
        // checked Character/Item authority of a base spell. A failed SQL transaction or owner
        // fence still rejects the cast and can never be silently converted into absence.
        Err(DurabilityError::InvalidStoredState) => Ok(None),
        Err(error) => Err(AccessFactsError::Durability(error)),
    }
}

/// The embedded Wheel ruleset, parsed once. Absent when it cannot be read.
pub fn cast_wheel_ruleset()
-> Option<std::sync::Arc<crate::durability::character_wheel::WheelRuleset>> {
    static RULESET: std::sync::OnceLock<
        Option<std::sync::Arc<crate::durability::character_wheel::WheelRuleset>>,
    > = std::sync::OnceLock::new();
    RULESET
        .get_or_init(|| {
            crate::wheel_gem_data::WheelGemData::embedded()
                .ok()
                .and_then(|data| data.wheel_ruleset().ok())
                .map(std::sync::Arc::new)
        })
        .clone()
}

pub fn check_content_pin(
    runtime: &ChannelRuntimeV1,
    active: &ActiveGeneration,
) -> Result<(), AccessFactsError> {
    let native = active
        .native_gameplay()
        .ok_or(AccessFactsError::Unavailable("active gameplay artifact"))?;
    if active.identity().server_artifact_digest() != native.source_digest()
        || runtime.content_pin().server_artifact_digest() != native.source_digest()
    {
        return Err(AccessFactsError::Unavailable("current native Content pin"));
    }
    Ok(())
}

pub async fn read_owned_cast_facts_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    recovery: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
    active: &ActiveGeneration,
) -> Result<OwnedCastRead, AccessFactsError> {
    let native = active
        .native_gameplay()
        .ok_or(AccessFactsError::Unavailable("active gameplay artifact"))?;
    let reader = read_cast_equipment_in_transaction(
        tx,
        root,
        recovery,
        node,
        fence,
        command,
        native.source_digest(),
    )
    .await?;
    // An uninitialized equipment owner is unavailable. Initialization belongs to its independent
    // admission/Item command, never to a rejected cast's hidden side effects.
    let (raw, quiver_ammunition) = reader
        .read_facts_with_quiver(
            tx,
            &oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            |equipment| draws_from_a_quiver(native, equipment),
        )
        .await?;
    let wheel = match cast_wheel_ruleset() {
        Some(ruleset) => {
            retain_wheel_read(reader.read_wheel(tx, &ruleset).await)?.map(|read| (read, ruleset))
        }
        None => None,
    };
    Ok(OwnedCastRead {
        raw,
        wheel,
        quiver_ammunition,
    })
}
