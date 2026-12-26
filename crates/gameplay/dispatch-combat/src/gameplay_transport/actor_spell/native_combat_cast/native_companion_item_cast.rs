//! Animate Dead is an ordinary acquired Skeleton with its real master/corpse
//! receipt. It never creates or changes the separate Familiar snapshot owner.
//! The root supplies independently current acquisition restrictions; absence
//! of the actual skull/group producer is a refusal before physical allocation.

use crate::content::QualifiedNativeEntryRoom;
use crate::durability::spell_familiar_group::FamiliarGroupSnapshot;
use crate::durability::spell_item_transaction::SpellItemAuthority;
use crate::durability::spell_items_abi::DurableCorpseReservation;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::gameplay_transport::actor_spell::native_combat_cast::reject;
use crate::spell::cast::PlayerSpellState;
use crate::spell::companion_lifecycle::{AcquisitionOwnerFacts, CompanionSpawnReservation};
use crate::spell::owned_cast_facts::OwnedCastFacts;
use crate::spell::{Execution, SpellDefinition};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;
use oteryn_simulation_determinism::SemanticTimeMicros;
use sqlx::{Postgres, Transaction};

pub const SUCCESS_EFFECT: &str = "appearance:effect/magic_blue";

pub const SUMMON_SPAWN_EFFECT: &str = "appearance:effect/teleport";

pub fn applicable(spell: &SpellDefinition) -> bool {
    matches!(&spell.execution,Execution::NativeProfile(profile) if profile.spell()["execution"]["native_behavior"]["key"]=="acquire_summon" && profile.spell()["execution"]["native_behavior"]["parameters"]["source"]=="corpse_tile")
}

pub fn direct_applicable(spell: &SpellDefinition) -> bool {
    matches!(&spell.execution,Execution::NativeProfile(profile) if profile.spell()["execution"]["native_behavior"]["key"]=="acquire_summon" && matches!(profile.spell()["execution"]["native_behavior"]["parameters"]["source"].as_str(),Some("named_creature"|"target_creature")))
}

/// Names the closed step that refused a Summon or Convince; the client only learns the
/// disposition. The cause is the step's own error, cut short and without a player identity.
pub fn note_refused(stage: &str, cause: &dyn std::fmt::Debug) {
    let cause: String = format!("{cause:?}")
        .chars()
        .map(|c| match c {
            '=' => '_',
            c if c.is_whitespace() => '_',
            c => c,
        })
        .take(120)
        .collect();
    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
        "event=companion_cast_refused stage={stage} cause={cause}"
    ));
}

pub fn refused(
    stage: &'static str,
    disposition: SpellCastDisposition,
) -> impl FnOnce(&dyn std::fmt::Debug) -> SpellCastDisposition {
    move |cause| {
        note_refused(stage, cause);
        disposition
    }
}

/// The cast wrapper checks the caster's skull before entering the callback.
/// Summon and Convince do not recheck it in the acquisition planner.
#[allow(
    clippy::too_many_arguments,
    reason = "the owner turn binds every independently resolved fact explicitly"
)]
pub async fn read_current_direct_restrictions(
    tx: &mut Transaction<'_, Postgres>,
    root: &crate::durability::DurabilityRoot,
    authority: &SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    owned: &OwnedCastFacts,
    _now: SemanticTimeMicros,
    spell: &SpellDefinition,
) -> Result<AcquisitionOwnerFacts, SpellCastDisposition> {
    let Execution::NativeProfile(profile) = &spell.execution else {
        return reject();
    };
    if !direct_applicable(spell)
        || profile.spell()["execution"]["native_behavior"]["parameters"]["refuse_black_skull"]
            != false
    {
        return reject();
    }
    let b = owned.binding();
    let before = states
        .get(runtime, b.actor, b.session)
        .ok_or(SpellCastDisposition::Rejected)?;
    let group = crate::durability::spell_familiar_group::read_current_group_in_transaction(
        tx,
        authority,
        &crate::durability::fresh_admission::FreshAdmissionStore::from_root(root.clone()),
        b.session,
    )
    .await
    .map_err(|_| SpellCastDisposition::NotAvailable)?;
    Ok(AcquisitionOwnerFacts {
        mana: u64::from(before.vitals().mana),
        has_infinite_mana: group
            .flag("HasInfiniteMana")
            .ok_or(SpellCastDisposition::NotAvailable)?,
        can_summon_all: group
            .flag("CanSummonAll")
            .ok_or(SpellCastDisposition::NotAvailable)?,
        can_convince_all: group
            .flag("CanConvinceAll")
            .ok_or(SpellCastDisposition::NotAvailable)?,
        // Planner's bit is unconsumed for these two qualified profiles. The
        // persisted source binding below explicitly records not_applicable.
        black_skull: false,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn prepare_corpse_spawn(
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    actor: ExactActorRef,
    session: GameSessionId,
    character: crate::domain::CharacterId,
    profile: &crate::spell::native::CompiledNativeSpell,
    corpse: &DurableCorpseReservation,
    current: &AcquisitionOwnerFacts,
) -> Result<CompanionSpawnReservation, SpellCastDisposition> {
    let caster = runtime
        .read_actor_position(actor)
        .map_err(|_| SpellCastDisposition::Rejected)?
        .position();
    let target = corpse
        .cell(&runtime.content_pin().map_revision_digest())
        .map_err(|_| SpellCastDisposition::TargetIllegal)?;
    if i32::from(caster.floor) != target.z
        || caster.x.abs_diff(target.x).max(caster.y.abs_diff(target.y)) != 1
    {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    let spawn = crate::spell::companion_lifecycle::prepare_animate_dead(
        runtime,
        room.movement_cells(),
        actor,
        session,
        character,
        profile,
        corpse,
        current,
    )
    .map_err(|_| SpellCastDisposition::TargetIllegal)?;
    if !spawn.consume_rune_charge() {
        return reject();
    }
    Ok(spawn)
}

pub fn current_restrictions(
    group: &FamiliarGroupSnapshot,
    black: Option<bool>,
    owned: &OwnedCastFacts,
    before: &PlayerSpellState,
    now: SemanticTimeMicros,
) -> Result<AcquisitionOwnerFacts, SpellCastDisposition> {
    let b = owned.binding();
    let black = match owned.current_black_skull(now.get()) {
        Some(projection) => qualify_current_black_skull(Some(projection), b, now.get())?,
        None => black.ok_or(SpellCastDisposition::NotAvailable)?,
    };
    Ok(AcquisitionOwnerFacts {
        mana: u64::from(before.vitals().mana),
        has_infinite_mana: group
            .flag("HasInfiniteMana")
            .ok_or(SpellCastDisposition::NotAvailable)?,
        can_summon_all: group
            .flag("CanSummonAll")
            .ok_or(SpellCastDisposition::NotAvailable)?,
        can_convince_all: group
            .flag("CanConvinceAll")
            .ok_or(SpellCastDisposition::NotAvailable)?,
        black_skull: black,
    })
}

pub fn qualify_current_black_skull(
    projection: Option<&crate::spell::owned_cast_facts::CurrentProjection<bool>>,
    binding: &crate::spell::owned_cast_facts::CastFactsBinding,
    now: u64,
) -> Result<bool, SpellCastDisposition> {
    projection
        .filter(|p| p.current(binding, now))
        .map(|p| p.value)
        .ok_or(SpellCastDisposition::NotAvailable)
}
