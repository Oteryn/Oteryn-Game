//! Q4/Q6 condition potions, composed with the existing item-use gate, physical actor
//! reservation, player condition owner, fenced burn and unresolved spell lane.
//! Crystal 201189f `potions.lua:1-31,52-54,63,78-80,125-129,141-147`.

use crate::content::ReferenceBaseVocation;
use crate::durability::item_use::ItemUseError;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{
    ApplicationFacts, ConditionDefinition, ConditionSourceKind, ConditionStore,
};
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use crate::gameplay_transport::item_use::cues;
use crate::spell::Vocation;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::owner_commit::{
    check_committed_owner_batch, install_owner_batch,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_fence_of;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::base_vocation;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::condition_potions::PendingConditionPotion;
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

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    pub async fn resolve_condition_potion_attempt(
        &self,
        permit: &mut SpellLanePermit,
        attempt: PendingConditionPotion,
    ) -> Result<(), crate::durability::DurabilityError> {
        use crate::durability::DurabilityError;
        let mut window = permit.open_commit_window(attempt, H::park_condition_potion);
        window.mark_already_committed();
        let original = window.attempt().fence;
        let command = window.attempt().physical.batch().command;
        let attempt = window.attempt();
        let probe = self
            .root
            .resolve_condition_potion(
                self.character,
                self.holder,
                original,
                attempt.request.clone(),
                attempt.application.clone(),
                None,
            )
            .await;
        let result = match probe {
            // An exact receipt succeeded without checking the current session.
            // An absent command may need the successor's writer fence to prove
            // that the original transaction rolled back.
            Err(ItemUseError::AuthorityRejected) => {
                let (current, _) =
                    crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                        self.root.clone(),
                    )
                    .current_session_at(original.game_session_id)
                    .await?;
                let fresh = item_fence_of(current).ok_or(DurabilityError::Unavailable)?;
                let mut expected = original;
                expected.connection_generation = fresh.connection_generation;
                if fresh != expected || fresh == original {
                    return Err(DurabilityError::InvalidStoredState);
                }
                self.root
                    .resolve_condition_potion(
                        self.character,
                        self.holder,
                        fresh,
                        attempt.request.clone(),
                        attempt.application.clone(),
                        Some(original.connection_generation),
                    )
                    .await
            }
            terminal => terminal,
        };
        let committed = match result {
            Ok(committed) => committed,
            Err(ItemUseError::Unavailable(error)) => return Err(error),
            Err(_) => return Err(DurabilityError::InvalidStoredState),
        };
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let actor = window.attempt().physical.batch().caster;
        let potion =
            PotionCondition::from_key(&window.attempt().request.source_definition.production_key);
        let disposition = if committed {
            let Ok(checked) = check_committed_owner_batch(
                &runtime,
                &states,
                &window.attempt().physical,
                Some(&window.attempt().player),
            ) else {
                return Err(DurabilityError::InvalidStoredState);
            };
            let attempt = window.install();
            let receipt = install_owner_batch(
                &mut runtime,
                &mut states,
                attempt.physical,
                Some(attempt.player),
                checked,
            );
            if receipt.applied {
                states.analyser.supply(
                    actor,
                    receipt.command.game_session_id(),
                    &attempt.request.source_definition,
                    1,
                );
                if let Some(potion) = potion {
                    cues::publish(
                        &self.states.chat,
                        &runtime,
                        &mut states,
                        actor,
                        receipt.command.game_session_id(),
                        cues::of_condition(potion),
                    );
                }
            }
            UseDisposition::Committed
        } else {
            if runtime
                .release_definitely_uncommitted_spell_batch(&window.attempt().physical)
                .is_err()
            {
                return Err(DurabilityError::InvalidStoredState);
            }
            window.release();
            UseDisposition::Rejected
        };
        if let Some(gate) = states
            .item_uses
            .gate(&runtime, actor, original.game_session_id)
        {
            gate.settle(command.command_id().get(), disposition, &[]);
            if disposition == UseDisposition::Committed {
                gate.last_utterance = potion.map(utterance);
            }
        }
        Ok(())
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
