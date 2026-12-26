//! Actual current Character/Item reads for a cast, inside its owner's physical SQL transaction.
//! Premium/learning/Wheel producers are explicit ports. Unavailable authority never becomes a grant.

use crate::content::ActiveGeneration;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::character_equipment::{EquipmentError, read_cast_equipment_in_transaction};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::runtime_scope_assignment::NodeIncarnationProof;
use crate::durability::{DurabilityError, DurabilityRoot};
use crate::foundation::ExactActorRef;
use crate::foundation::{ChannelRuntimeV1, CommandRef};
use crate::spell::cast::PlayerSpellState;
use crate::spell::owned_cast_facts::{AccessProjections, OwnedCastFacts};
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

/// A producer implementation is an explicit, reviewed in-crate owner registration. The wire/client
/// cannot implement this sealed port. It must read authenticated Premium evidence with its durable
/// revision/conflict fence, or Character learning/Wheel receipts under the same exact binding.
pub mod owner_registration {
    pub trait Registered {}
}

pub trait CurrentSpellAccessOwner: owner_registration::Registered {
    fn account_id(&self) -> Option<[u8; 16]> {
        None
    }
    fn read_current(
        &self,
        binding: &CastFactsBinding,
        now_micros: u64,
    ) -> Result<AccessProjections, AccessFactsError>;

    /// Restore-only evidence of an explicit current denial. Ordinary cast projections
    /// keep their existing authority semantics.
    fn read_familiar_restore_denial(
        &self,
        _binding: &CastFactsBinding,
        _now_micros: u64,
    ) -> Option<CurrentProjection<()>> {
        None
    }
}

/// Explicit missing external producer. This supplies no known-negative or zero-stage projection.
pub struct UnavailableAccessOwner;

impl owner_registration::Registered for UnavailableAccessOwner {}

impl CurrentSpellAccessOwner for UnavailableAccessOwner {
    fn read_current(
        &self,
        _: &CastFactsBinding,
        _: u64,
    ) -> Result<AccessProjections, AccessFactsError> {
        Ok(AccessProjections::default())
    }
}

/// This adapter is constructed only by the physical-transaction loader below. The ordinary
/// external access owner cannot replace the Wheel allocation with an admission-cache snapshot.
pub struct WheelCastAccess<'a, A> {
    pub other: &'a A,
    pub read: &'a crate::durability::character_wheel::CurrentWheelCastRead,
    pub raw: &'a crate::durability::character_equipment::RawCastDurableFacts,
    pub ruleset: &'a crate::durability::character_wheel::WheelRuleset,
}

impl<A> owner_registration::Registered for WheelCastAccess<'_, A> {}

impl<A: CurrentSpellAccessOwner> CurrentSpellAccessOwner for WheelCastAccess<'_, A> {
    fn account_id(&self) -> Option<[u8; 16]> {
        self.other.account_id()
    }
    fn read_current(
        &self,
        binding: &CastFactsBinding,
        now: u64,
    ) -> Result<AccessProjections, AccessFactsError> {
        let mut projections = self.other.read_current(binding, now)?;
        projections.learned = None;
        projections.wheel = None;
        projections.wheel_effects = None;
        projections.wheel_promoted = false;
        let read = self.read.raw();
        if read.command != self.raw.command
            || read.fence != self.raw.fence
            || read.account != self.raw.account
            || read.equipment != self.raw.equipment
            || read.build != self.raw.build
            || read.level != self.raw.level
            || self.read.ruleset_revision() != self.ruleset.revision()
        {
            return Err(AccessFactsError::Unavailable(
                "Wheel cast transaction binding changed",
            ));
        }
        if wheel_raw_matches_binding(read, binding) {
            projections.learned = Some(CurrentProjection {
                binding: binding.clone(),
                authority_revision: binding.character_revision,
                valid_until_micros: u64::MAX,
                value: read.learned.clone(),
            });
            projections.wheel = project_wheel_stages(
                self.ruleset,
                self.read.allocation(),
                read.build.vocation(),
                read.level,
                binding,
                projections.premium.as_ref(),
                now,
                self.read.promoted(),
            );
            projections.wheel_promoted = self.read.promoted();
            if let Some(wheel) = &mut projections.wheel {
                let Some(effects) = project_wheel_effects(
                    self.read.allocation(),
                    self.read.atelier(),
                    read.build.vocation(),
                    read.level,
                    self.read.promoted(),
                ) else {
                    projections.wheel = None;
                    return Ok(projections);
                };
                // Gem mastery and every Grade IV modifier affect revelation gates too.
                for (key, stage) in &effects.revelation_stages {
                    wheel.value.insert(key.clone(), *stage);
                }
                oteryn_gameplay_progression::spell_wheel::refresh_wheel_aliases(&mut wheel.value);
                projections.wheel_effects = Some(CurrentProjection {
                    binding: wheel.binding.clone(),
                    authority_revision: wheel.authority_revision,
                    valid_until_micros: wheel.valid_until_micros,
                    value: effects,
                });
            }
        }
        Ok(projections)
    }
}

/// The caller holds the actual Channel owner turn and SQL transaction until the whole cast stages
/// and commits. This helper never issues session, lease, scope or Content authority; each is checked
/// independently from the live owner or actual durable fence. No fixture map substitutes for Item.
#[allow(clippy::too_many_arguments)]
pub async fn load_owned_cast_facts_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    recovery: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    state: &PlayerSpellState,
    active: &ActiveGeneration,
    access_owner: &impl CurrentSpellAccessOwner,
    now_micros: u64,
) -> Result<OwnedCastFacts, AccessFactsError> {
    runtime
        .player_control_facts(actor, fence.game_session_id)
        .map_err(|_| AccessFactsError::Unavailable("current player owner"))?;
    check_content_pin(runtime, active)?;
    let read =
        read_owned_cast_facts_in_transaction(tx, root, recovery, node, fence, command, active)
            .await?;
    qualify_owned_cast_read(
        &read,
        command,
        fence,
        runtime,
        actor,
        state,
        active,
        access_owner,
        now_micros,
    )
}

/// The guarded part of [`load_owned_cast_facts_in_transaction`]: no await, so the caller holds
/// the Channel guards across it and the facts it reads.
#[allow(clippy::too_many_arguments)]
pub fn qualify_owned_cast_read(
    read: &OwnedCastRead,
    command: CommandRef,
    fence: &CurrentCharacterItemFence,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    state: &PlayerSpellState,
    active: &ActiveGeneration,
    access_owner: &impl CurrentSpellAccessOwner,
    now_micros: u64,
) -> Result<OwnedCastFacts, AccessFactsError> {
    runtime
        .player_control_facts(actor, fence.game_session_id)
        .map_err(|_| AccessFactsError::Unavailable("current player owner"))?;
    check_content_pin(runtime, active)?;
    let facts = if let Some((wheel, ruleset)) = read.wheel.as_ref() {
        qualify_current_cast_facts(
            &read.raw,
            command,
            fence,
            runtime,
            actor,
            state,
            active,
            &WheelCastAccess {
                other: access_owner,
                read: wheel,
                raw: &read.raw,
                ruleset,
            },
            now_micros,
            true,
        )
    } else {
        qualify_raw_owned_cast_facts(
            &read.raw,
            command,
            fence,
            runtime,
            actor,
            state,
            active,
            access_owner,
            now_micros,
        )
    }?;
    Ok(facts.with_quiver_ammunition(read.quiver_ammunition.clone()))
}

/// Qualifies a real SQL snapshot only after the caller rechecks the current actual owner turn.
/// This data producer grants no authority; final transaction staging still compares every revision.
#[allow(clippy::too_many_arguments)]
pub fn qualify_raw_owned_cast_facts(
    raw: &crate::durability::character_equipment::RawCastDurableFacts,
    command: CommandRef,
    fence: &CurrentCharacterItemFence,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    state: &PlayerSpellState,
    active: &ActiveGeneration,
    access_owner: &impl CurrentSpellAccessOwner,
    now_micros: u64,
) -> Result<OwnedCastFacts, AccessFactsError> {
    qualify_current_cast_facts(
        raw,
        command,
        fence,
        runtime,
        actor,
        state,
        active,
        access_owner,
        now_micros,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn qualify_current_cast_facts(
    raw: &crate::durability::character_equipment::RawCastDurableFacts,
    command: CommandRef,
    fence: &CurrentCharacterItemFence,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    state: &PlayerSpellState,
    active: &ActiveGeneration,
    access_owner: &impl CurrentSpellAccessOwner,
    now_micros: u64,
    current_wheel_transaction: bool,
) -> Result<OwnedCastFacts, AccessFactsError> {
    if raw.command != command
        || &raw.fence != fence
        || access_owner
            .account_id()
            .is_some_and(|account| account != raw.account)
    {
        return Err(AccessFactsError::Unavailable(
            "raw cast owner binding changed",
        ));
    }
    runtime
        .player_control_facts(actor, fence.game_session_id)
        .map_err(|_| AccessFactsError::Unavailable("current raw cast actor"))?;
    let native = active
        .native_gameplay()
        .ok_or(AccessFactsError::Unavailable("active gameplay artifact"))?;
    if active.identity().server_artifact_digest() != raw.equipment.content_digest
        || runtime.content_pin().server_artifact_digest() != raw.equipment.content_digest
        || native.source_digest() != raw.equipment.content_digest
    {
        return Err(AccessFactsError::Unavailable(
            "raw cast Content binding changed",
        ));
    }
    let equipment = raw.equipment.clone();
    // Training that waits in the list of the Channel is not stored yet.
    let build = state.played_build(&raw.build).clone();
    let level = raw.level;
    let binding = CastFactsBinding {
        actor,
        session: fence.game_session_id,
        character: *fence.character_id.as_bytes(),
        character_revision: equipment.character_revision,
        lease_generation: fence.character_lease_generation,
        connection_generation: fence.connection_generation.get(),
        player_revision: state.revision(),
        content_digest: native.source_digest(),
        equipment_revision: equipment.revision,
    };
    let mut projections = access_owner.read_current(&binding, now_micros)?;
    projections.loyalty_points = raw.loyalty_points;
    // Only an exact current projection survives. The transaction loader supplies the Wheel
    // owner read; missing/stale allocation or expired Premium never becomes a zero-stage grant.
    projections.wheel = projections.wheel.filter(|wheel| {
        current_wheel_transaction
            && wheel.current(&binding, now_micros)
            && projections
                .premium
                .as_ref()
                .is_some_and(|premium| premium.current(&binding, now_micros) && premium.value)
    });
    projections.wheel_effects = projections.wheel_effects.filter(|effects| {
        projections.wheel.as_ref().is_some_and(|wheel| {
            effects.current(&binding, now_micros)
                && effects.authority_revision == wheel.authority_revision
                && effects.valid_until_micros == wheel.valid_until_micros
        })
    });
    projections.magnitude = crate::gameplay_transport::spell_magnitude_facts::project(
        raw,
        &binding,
        native,
        projections.wheel.as_ref(),
        projections.premium.as_ref(),
        projections.wheel_promoted,
        now_micros,
    )?;
    if let (Some(magnitude), Some(effects)) =
        (&mut projections.magnitude, &projections.wheel_effects)
    {
        magnitude.wheel_flat_damage = effects
            .value
            .flat_damage_bonus()
            .and_then(|value| i32::try_from(value).ok());
        magnitude.wheel_flat_healing = effects
            .value
            .flat_healing_bonus()
            .and_then(|value| i32::try_from(value).ok());
        magnitude.wheel_effects = Some(effects.value.clone());
    }
    let facts = OwnedCastFacts::from_owner_reads(binding, build, level, equipment, projections)?;
    // No await follows this final independent owner recheck; the caller keeps the same lock/tx.
    runtime
        .player_control_facts(actor, fence.game_session_id)
        .map_err(|_| AccessFactsError::Unavailable("player owner changed"))?;
    Ok(facts)
}
