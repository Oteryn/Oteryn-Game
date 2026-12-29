//! The same magic effect again on one tile (`Effect::waitFor`).
use super::*;
use std::time::Duration;

/// How long the effect of this event stays out of sight, `None` when it is not shown at all: it
/// came while the one before had barely started.
pub(super) fn hidden(
    scene: &crate::scene::Scene,
    cues: &[VisualCue],
    kind: PresentationEventKind,
    now: Instant,
) -> Option<Duration> {
    let PresentationEventKind::MagicEffect {
        position,
        effect_id,
        ..
    } = kind
    else {
        return Some(Duration::ZERO);
    };
    let Some([wait, length]) = scene.effect_timing(effect_id) else {
        return Some(Duration::ZERO);
    };
    let mut hidden = Duration::ZERO;
    for cue in cues {
        let elapsed = now.saturating_duration_since(cue.received);
        let same = matches!(cue.kind, PresentationEventKind::MagicEffect { position: at, effect_id: id, .. } if at == position && id == effect_id);
        if !same || elapsed >= length {
            continue;
        }
        if elapsed <= wait {
            return None;
        }
        hidden = (length / 3).saturating_sub(elapsed);
    }
    Some(hidden)
}
