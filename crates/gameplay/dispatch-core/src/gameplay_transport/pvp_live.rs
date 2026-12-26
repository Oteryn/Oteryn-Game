//! Core part of `gameplay_transport::pvp_live`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod locks;

use super::actor_spell::ChannelSpellStates;
use super::equipment_move::equipment_effects_owner::combat_charges::CombatCharges;
use crate::durability::DurabilityError;
use crate::durability::character_equipment::EquipmentSnapshot;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
pub use locks::logout_blocked;
pub use locks::publish_imbuement_fight;
pub use locks::pz_blocked;
pub use locks::record_hit;
use sha2::Digest;
use std::collections::BTreeSet;

/// The damage over time that a hit of a player's creature leaves on another player.
pub const SUMMON_HIT_CONDITION: &str = "oteryn:creature.summon_hit";

/// The condition that a hit of a player's creature leaves on another player, as a condition of
/// that player: its ticks are dealt by the owner of the poison arrow's.
pub fn summon_hit_condition(
    definition: &crate::foundation::ConditionDefinition,
) -> Option<crate::foundation::ConditionDefinition> {
    use crate::foundation::{ConditionDefinition, ConditionValues};
    let revision = definition.revision();
    match definition.values() {
        // That owner deals no agony.
        ConditionValues::Agony { .. } | ConditionValues::AgonyRamp { .. } => None,
        ConditionValues::DamageSchedule { element } => ConditionDefinition::new_damage_schedule(
            SUMMON_HIT_CONDITION,
            revision,
            element,
            definition.source_damage_schedule()?.clone(),
        ),
        values @ (ConditionValues::DamageOverTime { .. }
        | ConditionValues::DamageSequence { .. }) => {
            ConditionDefinition::new(SUMMON_HIT_CONDITION, revision, values)
        }
        _ => Some(definition.clone()),
    }
}

#[derive(Debug)]
pub struct SpellTargetEquipment {
    pub actor: ExactActorRef,
    pub snapshot: EquipmentSnapshot,
    pub charges: CombatCharges,
}

#[derive(Debug, Default)]
pub struct SpellProtection {
    pub equipment: Vec<SpellTargetEquipment>,
    pub spends: Vec<(u16, BTreeSet<[u8; 16]>)>,
}

pub fn retryable_pvp(error: &DurabilityError) -> bool {
    matches!(
        error,
        DurabilityError::RootNotReady
            | DurabilityError::HolderBusy(_)
            | DurabilityError::RootPassDeadlineExceeded
            | DurabilityError::Database(crate::durability::SqlxFailureClass::RetryableStatement)
    )
}
