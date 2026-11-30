use super::{QuestPanel, TrackedMission};
use oteryn_input_actions::{ButtonState, Modifier, NormalizedInputEvent};
/// Ctrl+J opens the quest log, ignoring key repeats and releases.
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    events.iter().any(|event| matches!(event, NormalizedInputEvent::Key { code, state: ButtonState::Pressed, modifiers, repeat: false } if code.get() == 13 && modifiers.contains(Modifier::Control) && !modifiers.contains(Modifier::Alt) && !modifiers.contains(Modifier::Shift) && !modifiers.contains(Modifier::Super)))
}

/// Replaces the complete tracked set; the server confirms the change in domain 16.
pub fn tracking_query(panel: &super::QuestPanel) -> Option<super::QuestLogQuery> {
    if panel.state.mission_tracking {
        return None;
    }
    let line = panel.journal_line()?;
    let mut indexes: Vec<_> = panel
        .state
        .log
        .tracked
        .iter()
        .map(|q| q.quest_index)
        .collect();
    if indexes.contains(&line.quest_index) {
        indexes.retain(|q| *q != line.quest_index);
    } else {
        indexes.push(line.quest_index);
    }
    Some(super::QuestLogQuery::Track {
        quest_indexes: indexes,
    })
}

/// Ctrl+Alt+Shift+Q opens the independent quest tracker.
pub fn tracker_key(events: &[NormalizedInputEvent]) -> bool {
    events.iter().any(|event| matches!(event, NormalizedInputEvent::Key { code, state: ButtonState::Pressed, modifiers, repeat: false }
        if code.get() == 20 && modifiers.contains(Modifier::Control) && modifiers.contains(Modifier::Alt)
            && modifiers.contains(Modifier::Shift) && !modifiers.contains(Modifier::Super)))
}

/// Toggle the selected mission while preserving the rest of the confirmed selection.
pub fn mission_tracking_replacement(panel: &QuestPanel) -> Option<Vec<TrackedMission>> {
    let line = panel.journal_line()?;
    let mission_index = panel
        .mission
        .or_else(|| line.missions.first().map(|m| m.mission_index))?;
    if !line
        .missions
        .iter()
        .any(|mission| mission.mission_index == mission_index)
    {
        return None;
    }
    let pair = TrackedMission {
        quest_index: line.quest_index,
        mission_index,
    };
    let mut tracked: Vec<_> = super::tracked_missions(&panel.state.log.tracked, false).collect();
    if let Some(index) = tracked.iter().position(|item| *item == pair) {
        tracked.remove(index);
    } else {
        tracked.push(pair);
    }
    Some(tracked)
}
