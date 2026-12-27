//! Q4/Q6 condition potions, composed with the existing item-use gate, physical actor
//! reservation, player condition owner, fenced burn and unresolved spell lane.
//! Crystal 201189f `potions.lua:1-31,52-54,63,78-80,125-129,141-147`.

use crate::content::ReferenceBaseVocation;
use crate::foundation::{
    ApplicationFacts, ConditionDefinition, ConditionSourceKind, ConditionStore,
};
use crate::spell::Vocation;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::base_vocation;
use oteryn_gameplay_progression::condition_potions::{DEFINITION_REVISION, PotionCondition};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

pub fn vocation_name(vocation: Vocation) -> &'static str {
    match base_vocation(vocation) {
        ReferenceBaseVocation::None => "none",
        ReferenceBaseVocation::Sorcerer => "sorcerer",
        ReferenceBaseVocation::Druid => "druid",
        ReferenceBaseVocation::Paladin => "paladin",
        ReferenceBaseVocation::Knight => "knight",
        ReferenceBaseVocation::Monk => "monk",
    }
}

/// Typed source values enter the one existing condition store; its expiry, conflict slot,
/// suppression and KeptCurrent rules remain authoritative.
#[cfg(any(test, feature = "test-support"))]
pub fn prepared_conditions(
    before: &ConditionStore<String>,
    potion: oteryn_gameplay_progression::condition_potions::ConditionPotion,
    now_us: u64,
    digest: [u8; 32],
    event: [u8; 16],
) -> Result<ConditionStore<String>, UseDisposition> {
    prepared_potion_conditions(before, potion.into(), now_us, digest, event, 0)
}

pub fn prepared_potion_conditions(
    before: &ConditionStore<String>,
    potion: PotionCondition,
    now_us: u64,
    digest: [u8; 32],
    event: [u8; 16],
    mana_shield_capacity: u32,
) -> Result<ConditionStore<String>, UseDisposition> {
    let mut next = before.clone();
    // Crystal potions.lua:21-26: dispel only poison; drinking without poison is legal.
    if potion == PotionCondition::Antidote {
        next.dispel_key(crate::domain::condition::ConflictKey::Element(
            crate::domain::condition::DotElement::Poison,
        ));
        return Ok(next);
    }
    let definition = ConditionDefinition::new(
        potion.key(),
        DEFINITION_REVISION,
        potion.values().ok_or(UseDisposition::Rejected)?,
    )
    .ok_or(UseDisposition::Rejected)?;
    let decision = GameplayDecisionRoot::from_bytes(digest);
    next.apply(
        &definition,
        None,
        ConditionSourceKind::SelfUse,
        &[],
        &ApplicationFacts {
            now: now_us,
            base_speed: 0,
            mana_shield_capacity,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: true,
            decision_root: &decision,
            occurrence: DecisionOccurrenceId::from_bytes(event),
        },
    )
    .map_err(|_| UseDisposition::Rejected)?;
    Ok(next)
}

pub fn utterance(potion: PotionCondition) -> oteryn_protocol_oteryn::world_object::PotionUtterance {
    use oteryn_gameplay_progression::condition_potions::ConditionPotion;
    use oteryn_protocol_oteryn::world_object::PotionUtterance;
    match potion {
        PotionCondition::Antidote | PotionCondition::MagicShield => PotionUtterance::Restore,
        PotionCondition::Skill(ConditionPotion::Berserk) => PotionUtterance::Berserk,
        PotionCondition::Skill(ConditionPotion::Mastermind) => PotionUtterance::Mastermind,
        PotionCondition::Skill(ConditionPotion::Bullseye) => PotionUtterance::Bullseye,
        PotionCondition::Skill(ConditionPotion::Transcendence) => PotionUtterance::Transcendence,
    }
}

#[cfg(any(test, feature = "test-support"))]
pub static FAULT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

#[cfg(any(test, feature = "test-support"))]
pub fn inject_fault(point: u8) {
    FAULT.store(point, std::sync::atomic::Ordering::SeqCst);
}

#[cfg(any(test, feature = "test-support"))]
pub fn take_fault(point: u8) -> bool {
    FAULT
        .compare_exchange(
            point,
            0,
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
        )
        .is_ok()
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PotionsContent {
    pub flask: &'static str,
    pub shield_level: u32,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static POTIONS: std::sync::LazyLock<PotionsContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/items/condition-potion-use.json"
    ))
    .expect("invalid items/condition-potion-use content")
});

#[test]
pub fn load_potions_content() {
    assert!(!POTIONS.flask.is_empty());
}
