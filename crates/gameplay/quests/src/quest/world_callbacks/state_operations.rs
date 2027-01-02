//! World callbacks share the existing transaction-clock state language.
use super::{Callback, QuestEffect, QuestEffectKind, QuestTrack};
use crate::quest::reward_callbacks::{StateMutation, StateOperation};

pub(super) fn mutates(operation: &StateOperation) -> bool {
    !matches!(operation.effect, StateMutation::Add { value: 0 })
}
pub(super) fn refreshes_clock(callback: &Callback) -> bool {
    callback
        .operations()
        .any(StateOperation::advances_reward_clock)
}
pub(super) fn valid(callback: &Callback) -> bool {
    callback.operations().all(StateOperation::valid)
        // The main spelling keeps its original Add/SetNow binding vocabulary.
        // QMECH's floor operation remains admitted through state_ops.
        && callback.state_operations.iter().all(|operation| {
            !matches!(operation.effect, StateMutation::AddAtLeast { .. })
        })
        && (callback.operation_count() == 0 || callback.native_rule.is_none())
}
pub(super) fn extend_tracks(
    callback: &Callback,
    tracks: &mut Vec<QuestTrack>,
) -> Result<(), String> {
    for operation in callback.operations() {
        if let Some(track) = tracks.iter().find(|track| track.key == operation.track) {
            if track.quest != callback.quest {
                return Err("world clock track owner mismatch".into());
            }
        } else {
            tracks.push(QuestTrack {
                key: operation.track.clone(),
                quest: callback.quest.clone(),
                initial: -1,
                min: -1,
                max: i64::MAX,
            });
        }
    }
    Ok(())
}
pub(super) fn append_effects(
    callback: &Callback,
    mut binding: Option<[u8; 32]>,
    effects: &mut Vec<QuestEffect>,
) {
    effects.extend(callback.state_ops.iter().map(StateOperation::quest_effect));
    for operation in &callback.state_operations {
        let mut effect = operation.quest_effect();
        if mutates(operation)
            && let Some(value) = binding.take()
        {
            effect.effect = match operation.effect {
                StateMutation::SetNow if callback.effects.item_reward_cooldown.is_some() => {
                    QuestEffectKind::AdvanceRewardClock { binding: value }
                }
                StateMutation::SetNow => QuestEffectKind::SetNowWithBinding { binding: value },
                StateMutation::Add { value: delta } => QuestEffectKind::AddWithBinding {
                    delta,
                    binding: value,
                },
                // Rejected for this spelling by valid(); state_ops above owns
                // the floor operation and keeps its original unbound lowering.
                StateMutation::AddAtLeast { .. } => effect.effect,
            };
        }
        effects.push(effect);
    }
}

#[cfg(test)]
#[path = "state_operations_tests.rs"]
mod tests;
