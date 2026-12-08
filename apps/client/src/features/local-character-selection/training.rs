//! A training batch retains selections, never credentials or game authority.
use super::{CharacterRow, TopologySelection};
use std::{
    collections::{HashSet, VecDeque},
    sync::{Arc, Mutex, PoisonError},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrainingSelection {
    pub character_id: String,
    pub channel_id: Option<String>,
}
#[derive(Debug, Default)]
struct State {
    remaining: VecDeque<TrainingSelection>,
    ready: bool,
    target: Option<TopologySelection>,
}
#[derive(Debug, Clone, Default)]
pub struct TrainingQueue(Arc<Mutex<State>>);
impl TrainingQueue {
    pub(crate) fn start(
        &self,
        rows: &[CharacterRow],
        selections: Vec<TrainingSelection>,
        target: TopologySelection,
    ) -> Option<TrainingSelection> {
        let mut state = self.replace(rows, selections, target)?;
        state.remaining.pop_front()
    }

    #[cfg(bevy_shell)]
    pub(crate) fn enqueue(
        &self,
        rows: &[CharacterRow],
        selections: Vec<TrainingSelection>,
        target: TopologySelection,
    ) -> bool {
        self.replace(rows, selections, target)
            .is_some_and(|mut state| {
                state.ready = true;
                true
            })
    }

    pub(crate) fn valid_batch(
        rows: &[CharacterRow],
        selections: &[TrainingSelection],
        target: &TopologySelection,
    ) -> bool {
        let mut seen = HashSet::new();
        !selections.is_empty()
            && selections.len() <= rows.len()
            && selections.iter().all(|selection| {
                seen.insert(selection.character_id.as_str())
                    && rows.iter().any(|row| {
                        row.available
                            && row.character.world_id == target.world_id
                            && row.character.character_id == selection.character_id
                            && selection
                                .channel_id
                                .as_ref()
                                .is_none_or(|id| id == &target.channel_id)
                    })
            })
    }

    fn replace(
        &self,
        rows: &[CharacterRow],
        selections: Vec<TrainingSelection>,
        target: TopologySelection,
    ) -> Option<std::sync::MutexGuard<'_, State>> {
        if !Self::valid_batch(rows, &selections, &target) {
            return None;
        }
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        state.remaining = selections.into();
        state.target = Some(target);
        state.ready = false;
        Some(state)
    }
    pub(crate) fn pending_target(&self) -> Option<TopologySelection> {
        let state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        state.ready.then(|| state.target.clone()).flatten()
    }

    pub(crate) fn next(&self) -> Option<(TrainingSelection, TopologySelection)> {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if !state.ready {
            return None;
        }
        state.ready = false;
        let target = state.target.clone()?;
        Some((state.remaining.pop_front()?, target))
    }
    pub fn remaining(&self) -> usize {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remaining
            .len()
    }
    pub(crate) fn finish_current(&self, confirmed: bool) -> bool {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if !confirmed {
            state.remaining.clear();
            state.target = None;
        }
        state.ready = confirmed && !state.remaining.is_empty();
        state.ready
    }
    pub(crate) fn clear(&self) {
        self.finish_current(false);
    }
}
