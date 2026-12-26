//! A spell without items, or the charge of a carried rune, cast from the memory of the Channel
//! (channel memory save design 8.3).
//!
//! The caster is what its last stored cast or a read in the background found
//! ([`OwnerCopies::caster`]), brought to this command; the Ground, the parties and the taints are
//! the copy that monster turns decide from. Soul, mana, cooldowns, conditions and training change
//! in the memory that every other action of the Character already plays from, so the cast makes no
//! holder pass, takes no lane and writes no receipt. A repeated command finds the receipt of the runtime.
//!
//! The rune is the one item a cast may take here. Its charge is one entry of the list, recorded
//! under the same guards as the last step before the cast is installed ([`CarriedRune`]).
//!
//! Only a cast whose whole result is known here is answered. A cast that needs another item, harms a
//! player, starts a delayed strike or a field, summons, stores training, or asks for a fact that
//! no copy holds changes nothing here and is cast by its transaction, as every cast is while the
//! list of the Channel is off.
//!
//! [`OwnerCopies::caster`]: crate::gameplay_transport::owner_copy::OwnerCopies::caster

use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::DurabilityError;
use crate::durability::monster_turn_facts::MonsterTurnFacts;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::actor_spell::native_combat_cast::{
    monk_equipment, native_companion_item_cast, native_world_item_cast, ordinary_combat,
};
use crate::spell::{Execution, SpellDefinition};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::native_combat_cast::PreparedNativeCombatCast;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::memory_turn::reads_memory;
use oteryn_gameplay_dispatch_core::gameplay_transport::rune_use_bridge::LegacyRuneUse;
use oteryn_gameplay_spell_rules::dispatch_plans::ordinary_combat::is_source_self;
use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;
use oteryn_protocol_oteryn::actor_spell_item_v2::ItemSpellCastIntent;
use std::sync::Arc;

/// A cast is not decided from a copy of the Ground older than this. The copy is read again at
/// least once per second while players are here.
pub const GROUND_FOR: std::time::Duration = std::time::Duration::from_secs(3);

/// The copy of the Ground, the parties and the taints that a cast or a shot may decide from.
pub fn ground_in_memory(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
) -> Option<Arc<MonsterTurnFacts>> {
    if !reads_memory(states, room) {
        return None;
    }
    states
        .native_profile_pass
        .turn_facts()
        .filter(|facts| facts.matches(runtime) && !facts.database_required())
        .filter(|facts| facts.age() <= GROUND_FOR)
}

/// The guards of a cast, in lock order.
pub type CastGuards<'a> = (
    &'a mut ChannelRuntimeV1,
    &'a mut ChannelSpellStates,
    &'a mut ChannelAttackStates,
);

/// The rune that pays for a cast from memory, and the USE it answers.
pub struct CarriedRune<'a> {
    pub intent: ItemSpellCastIntent,
    pub legacy: LegacyRuneUse,
    /// Puts the used charge into the list. Called once at most, when nothing else can refuse the
    /// cast; `false` undoes the cast.
    pub pay: &'a mut (dyn FnMut() -> bool + Send),
}

/// A new cast in memory: installed, refused for a live reason, or absent when the stored route
/// decides.
pub type MemoryCast = Option<
    Result<
        (),
        (
            SpellCastDisposition,
            Option<oteryn_protocol_oteryn::actor_spell::SpellCastRefusalDetail>,
        ),
    >,
>;

pub fn native_key(spell: &SpellDefinition) -> Option<&str> {
    match &spell.execution {
        Execution::NativeProfile(profile) => {
            profile.spell()["execution"]["native_behavior"]["key"].as_str()
        }
        _ => None,
    }
}

/// Whether the native combat cast owns this spell, apart from the item and companion families.
pub fn is_combat_cast(spell: &SpellDefinition) -> bool {
    monk_equipment::applies(spell)
        || matches!(
            native_key(spell),
            Some(
                "wheel_combat"
                    | "avatar_state"
                    | "monster_ai_override"
                    | "mass_spirit_mend"
                    | "mana_shield_capacity"
                    | "delayed_strike"
                    | "owned_field_buff"
            )
        )
        || is_source_self(spell)
        || ordinary_combat::applicable(spell)
}

/// Whether a cast of this spell can be decided without items. The spells that another owner
/// claims first stay with it.
pub fn needs_no_item(spell: &SpellDefinition) -> bool {
    matches!(spell.carrier, crate::spell::Carrier::Instant { .. }) && changes_no_item(spell)
}

/// Whether a cast of this rune can be decided from the carried copy: its charge is the only item
/// it changes. A rune that makes a field, takes a corpse or a creature, or works on an object
/// belongs to its transaction.
pub fn casts_from_the_bag(spell: &SpellDefinition) -> bool {
    matches!(spell.carrier, crate::spell::Carrier::Rune { .. })
        && changes_no_item(spell)
        && !matches!(&spell.execution, Execution::Effects(effects)
            if effects.iter().any(|effect| matches!(effect,
                crate::spell::SpellEffect::ResolvedOther { profile, .. }
                    if profile.operation == "create_item")))
}

pub fn changes_no_item(spell: &SpellDefinition) -> bool {
    !matches!(spell.execution, Execution::Conjure { .. })
        && !matches!(
            native_key(spell),
            Some(
                "familiar_summon"
                    | "random_item_grant"
                    | "tile_item_operation"
                    | "delayed_strike"
                    | "owned_field_buff"
            )
        )
        && !native_world_item_cast::applicable(spell)
        && !native_companion_item_cast::applicable(spell)
        && !native_companion_item_cast::direct_applicable(spell)
        && is_combat_cast(spell)
}

/// A refusal that the actor's own live state decides. The stored rows cannot answer otherwise.
pub const fn is_own_refusal(disposition: SpellCastDisposition) -> bool {
    matches!(
        disposition,
        SpellCastDisposition::CoolingDown
            | SpellCastDisposition::NotEnoughMana
            | SpellCastDisposition::NotEnoughSoul
    )
}

/// Whether the hit of a rune advances a quest of its caster. Such a hit is captured with the
/// commit of a stored cast. Absent when that cannot be told.
pub fn counts_for_a_quest(
    (runtime, attack): (&ChannelRuntimeV1, &ChannelAttackStates),
    content: &NativeGameplayState,
    spell: &SpellDefinition,
    prepared: &PreparedNativeCombatCast,
) -> Option<bool> {
    use oteryn_gameplay_dispatch_core::gameplay_transport::quest_hits::queue::DamageTarget;
    use oteryn_gameplay_dispatch_core::gameplay_transport::quest_hits::queue::direct_damage_target;
    let crate::spell::Carrier::Rune { item, .. } = spell.carrier else {
        return Some(false);
    };
    let batch = prepared.batch();
    let Some((target, ordinal)) = direct_damage_target(&batch.effects) else {
        return Some(false);
    };
    let Ok(snapshot) = runtime.companion_snapshot(target) else {
        return Some(false);
    };
    let rune = content.item_policy_for_source_id(item)?;
    let mut cache = attack.kills().1.lock().ok()?;
    let hits = cache
        .hits
        .prepare(
            runtime,
            batch.caster,
            batch.command,
            &[DamageTarget {
                actor: target,
                ordinal,
                creature: &snapshot.state.policy.definition_key,
                item: rune.record().production_definition.production_key.as_str(),
                spell: Some(spell.key.as_str()),
            }],
        )
        .ok()?;
    let counts = hits.is_armed();
    drop(hits);
    Some(counts)
}

/// Undo a staged cast. Nothing of it was shown or stored.
pub fn release(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    prepared: &PreparedNativeCombatCast,
) {
    if let Some(installation) = &prepared.installation {
        // The guards were not given up since the batch was staged, so the release finds its own
        // reservation.
        let _released = runtime.release_definitely_uncommitted_spell_batch(&installation.physical);
    }
    if let (Some(proof), Some(presentations)) =
        (&prepared.presentation, states.presentations.as_mut())
    {
        presentations.release_definitely_uncommitted(proof);
    }
}

/// The revisions that name the draws of a native cast.
pub fn cast_revisions(
    content: &NativeGameplayState,
) -> Result<crate::ability::RevisionSet, DurabilityError> {
    let digest: String = content
        .source_digest()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    crate::ability::RevisionSet::new(
        "ruleset:spell-native-r20",
        &format!("content:{digest}"),
        "world:spell-pve-candidate-r21",
        "formula:spell-p2-r20",
        "simulation:v1",
    )
    .map_err(|_| DurabilityError::Unavailable)
}
