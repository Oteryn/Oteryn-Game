use super::*;
use crate::quest::{QuestComparison, admission_binding, reward_callbacks::StateCondition};

#[test]
fn elapsed_clock_binding_cannot_be_stripped_or_retargeted() -> Result<(), String> {
    let mut callback = crate::quest::rotten_blood::altar_callback();
    callback.key = "oteryn:quest-callback/clock-unit".into();
    callback.storage.clear();
    callback.native_rule = None;
    callback.requires_world_admission = true;
    callback.state_operations = vec![StateOperation {
        track: "oteryn:quest-progress/clock-unit/at".into(),
        from: StateCondition::ElapsedAtLeast { seconds: 1_800_000 },
        effect: StateMutation::SetNow,
    }];
    let transition = super::super::primary_transition(&callback)?;
    assert_eq!(
        transition.effects[0].from,
        QuestComparison::ElapsedAtLeast(1_800_000)
    );
    assert!(matches!(
        transition.effects[0].effect,
        QuestEffectKind::SetNowWithBinding { .. }
    ));
    assert!(
        admission_binding::validate(&transition, true).is_err(),
        "an unregistered physical operation must not become a generic write"
    );
    let mut encoded = Vec::new();
    transition.effects[0].effect.encode(&mut encoded);
    assert_eq!(encoded[0], 12);
    let mut conditional = Vec::new();
    QuestEffectKind::SetWhenAtLeast {
        other_effect: 1,
        minimum: 1,
        value: 1,
    }
    .encode(&mut conditional);
    assert_eq!(conditional[0], 11);
    let mut moved = callback.clone();
    moved.selector.position = Some(super::super::Position {
        x: 1,
        y: 2,
        floor: 0,
    });
    assert_ne!(transition, super::super::primary_transition(&moved)?);
    callback.state_operations[0].from = StateCondition::ElapsedAtLeast { seconds: 0 };
    assert!(
        !refreshes_clock(&callback),
        "zero-time predicates must not authorize repeatable MINT"
    );
    callback.state_operations[0].from = StateCondition::Any;
    assert!(!refreshes_clock(&callback));
    Ok(())
}
