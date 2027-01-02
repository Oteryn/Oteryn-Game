//! Publish quest condition changes through the existing Player condition owner.

use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::quest_state::QuestCause;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_domain::domain::condition::{
    ConditionGate, ConditionType, ConditionValues, ExactSpeedRatio, RationalSpeedRange, StatusKind,
};
use oteryn_gameplay_foundation::foundation::condition::{
    ApplicationFacts, ConditionDefinition, ConditionSourceKind,
};
use oteryn_gameplay_quests::quest::world_callbacks;
use oteryn_gameplay_quests::quest::world_callbacks::{
    ConditionEffect, QuestCondition, QuestConditionKind,
};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, SemanticTimeMicros,
};
use sha2::{Digest, Sha256};

pub enum PreparedCondition {
    Apply(Box<ConditionDefinition>),
    Remove(ConditionType),
    RemoveSource(String),
    Together(Vec<PreparedCondition>),
}

pub fn prepare(
    key: &str,
    effect: &ConditionEffect,
    native: Option<&NativeGameplayState>,
    pin: [u8; 32],
) -> Option<PreparedCondition> {
    match effect {
        ConditionEffect::Apply(condition) => apply(key, condition, native, pin),
        ConditionEffect::Remove(kind) => Some(remove(*kind)),
        ConditionEffect::RemoveSource(source) => {
            Some(PreparedCondition::RemoveSource(source.clone()))
        }
        ConditionEffect::ApplyTogether(conditions) => conditions
            .iter()
            .map(|condition| apply(key, condition, native, pin))
            .collect::<Option<Vec<_>>>()
            .map(PreparedCondition::Together),
    }
}

pub fn remove(kind: QuestConditionKind) -> PreparedCondition {
    PreparedCondition::Remove(match kind {
        QuestConditionKind::Outfit => ConditionType::Outfit,
        QuestConditionKind::Haste => ConditionType::Haste,
        QuestConditionKind::Paralysis => ConditionType::Paralysis,
        QuestConditionKind::Drunk => ConditionType::Status(StatusKind::Drunk),
        QuestConditionKind::Invisible => ConditionType::Invisible,
        QuestConditionKind::Powerless => ConditionType::Gate(ConditionGate::Powerless),
    })
}

pub fn apply(
    key: &str,
    condition: &QuestCondition,
    native: Option<&NativeGameplayState>,
    pin: [u8; 32],
) -> Option<PreparedCondition> {
    let definition = match condition {
        QuestCondition::Outfit {
            look_type,
            duration_ms,
            creature,
        } => {
            let appearances = native
                .filter(|native| native.source_digest() == pin)?
                .spell_appearances()?;
            let member = match creature {
                Some(creature) => appearances.for_creature(creature, "definition-r1"),
                None => appearances.for_look_type(*look_type),
            }?;
            if member.look_type() != *look_type || member.source_digest() != pin {
                return None;
            }
            match duration_ms {
                Some(duration_ms) => ConditionDefinition::new(
                    key,
                    1,
                    ConditionValues::Outfit {
                        duration_ms: *duration_ms,
                        look_type: *look_type,
                    },
                ),
                None => ConditionDefinition::new_permanent_outfit(key, 1, *look_type),
            }?
            .with_appearance(member.selection())?
        }
        QuestCondition::ItemOutfit { item, duration_ms } => {
            let native = native.filter(|native| native.source_digest() == pin)?;
            let revision = "definition-r1";
            native.spell_appearances()?.for_item(item, revision)?;
            native
                .item_index()?
                .definition_ref("Item", item, revision)?;
            match duration_ms {
                Some(duration_ms) => ConditionDefinition::new(
                    key,
                    1,
                    ConditionValues::ItemOutfit {
                        duration_ms: *duration_ms,
                    },
                ),
                None => ConditionDefinition::new_permanent_item_outfit(key, 1),
            }?
            .with_item_appearance(item, revision, pin)?
        }
        QuestCondition::Speed {
            paralysis,
            duration_ms,
            minimum,
            maximum,
        } => {
            let ratio = |formula: &world_callbacks::SpeedFormula| ExactSpeedRatio {
                numerator: i64::from(formula.numerator),
                denominator: u64::from(formula.denominator),
            };
            ConditionDefinition::new(
                key,
                1,
                ConditionValues::RationalSpeed {
                    paralysis: *paralysis,
                    duration_ms: *duration_ms,
                    range: RationalSpeedRange {
                        a_min: ratio(minimum),
                        b_min: minimum.offset,
                        a_max: ratio(maximum),
                        b_max: maximum.offset,
                    },
                },
            )?
        }
        QuestCondition::Powerless { duration_ms } => ConditionDefinition::new(
            key,
            1,
            ConditionValues::Gate {
                gate: ConditionGate::Powerless,
                duration_ms: *duration_ms,
            },
        )?,
        QuestCondition::Drunk { duration_ms } => ConditionDefinition::new(
            key,
            1,
            ConditionValues::TimedStatus {
                kind: StatusKind::Drunk,
                duration_ms: *duration_ms,
            },
        )?,
        QuestCondition::Invisible { duration_ms } => ConditionDefinition::new(
            key,
            1,
            ConditionValues::Invisible {
                duration_ms: *duration_ms,
            },
        )?,
    };
    Some(PreparedCondition::Apply(Box::new(definition)))
}

pub fn publish(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    cause: QuestCause,
    condition: &PreparedCondition,
    now: SemanticTimeMicros,
) -> Option<()> {
    let (command, step) = match cause {
        QuestCause::Use(command) => (command, false),
        QuestCause::Step(command) => (command, true),
        _ => return None,
    };
    let session = command.game_session_id();
    if states.is_dead(actor) || !states.spell_idle(runtime, actor, session) {
        return None;
    }
    let protected = runtime
        .current_player_reentry_protection(actor, session, now.get())
        .ok()?;
    let current = states.get(runtime, actor, session)?;
    let expected = current.owned_conditions();
    if current.vitals().health == 0 || !expected.accepts_time(now.get()) {
        return None;
    }
    let mut conditions = expected.clone();
    let updates = match condition {
        PreparedCondition::Together(updates) => updates.as_slice(),
        single => std::slice::from_ref(single),
    };
    let mut changed = false;
    for update in updates {
        match update {
            PreparedCondition::Apply(definition) => {
                let root = GameplayDecisionRoot::from_bytes(
                    runtime.content_pin().server_artifact_digest(),
                );
                let hash = Sha256::new()
                    .chain_update(b"oteryn:quest-condition:v1")
                    .chain_update(actor.placement_identity())
                    .chain_update(session.as_bytes())
                    .chain_update(command.command_id().get().to_be_bytes())
                    .chain_update([u8::from(step)])
                    .chain_update(definition.key().as_bytes())
                    .finalize();
                let mut occurrence = [0; 16];
                occurrence.copy_from_slice(&hash[..16]);
                conditions
                    .apply(
                        definition,
                        None,
                        ConditionSourceKind::SelfUse,
                        &[],
                        &ApplicationFacts {
                            now: now.get(),
                            base_speed: u16::try_from(current.owned_base_speed()).ok()?,
                            mana_shield_capacity: 0,
                            target_reentry_protected: protected,
                            source_reentry_protected: protected,
                            target_is_player: true,
                            decision_root: &root,
                            occurrence: DecisionOccurrenceId::from_bytes(occurrence),
                        },
                    )
                    .ok()?;
                changed = true;
            }
            PreparedCondition::Together(_) => return None,
            PreparedCondition::RemoveSource(source) => {
                changed |= conditions.remove_definition(source);
            }
            PreparedCondition::Remove(kind) => {
                changed |= conditions.remove_type(*kind);
            }
        }
    }
    if !changed {
        return Some(());
    }
    let mut next = current.clone();
    next.apply_batch_conditions(expected, &conditions).ok()?;
    next.advance_batch_revision().ok()?;
    states.commit(runtime, actor, session, next).then(|| {
        states.owner_wake.notify_one();
    })
}
