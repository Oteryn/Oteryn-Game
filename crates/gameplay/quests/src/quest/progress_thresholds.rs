//! Bind a bounded collection counter to the existing conditional effect.
//! The writer reads the pre-increment value under the same lock as the
//! individual objective. A replay fails its individual stage comparison.
use super::native_facts::facts;
use super::{QuestEffect, QuestEffectKind};

facts! {
    "../../../../../content/quests/native-facts/progress-thresholds.json",
    COUNTER: text,
    STAGE: text,
    REQUIRED: i64,
    PROMOTE_TO: i64,
}

pub(super) fn bind(effects: &mut [QuestEffect]) {
    let Some(index) = effects
        .iter()
        .position(|e| e.track == COUNTER && e.effect == QuestEffectKind::Add(1))
    else {
        return;
    };
    if let Some(stage) = effects
        .iter_mut()
        .find(|e| e.track == STAGE && e.effect == QuestEffectKind::Add(0))
        && let Ok(other_effect) = u8::try_from(index)
    {
        stage.effect = QuestEffectKind::SetWhenAtLeast {
            other_effect,
            minimum: REQUIRED - 1,
            value: PROMOTE_TO,
        };
    }
}

#[cfg(test)]
mod tests;
