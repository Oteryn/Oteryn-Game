//! Numbers merge only within the initial 40% of the original cue's lifetime.
use super::*;
use std::time::Duration;

pub(super) const LIFETIME: Duration = Duration::from_secs(1);
const RISE: f32 = 48.;

/// Combat numbers expire independently of spell and missile animation lengths.
pub(super) fn alive(cue: &VisualCue, now: Instant) -> bool {
    let lifetime = match cue.kind {
        PresentationEventKind::ValueText { .. } => LIFETIME,
        _ => VISUAL_LIFETIME,
    };
    now.saturating_duration_since(cue.received) < lifetime
}

/// The 1x text origin is 24 px across and 8 px down from the projected tile.
/// Keep glyphs on whole pixels. Only the final sixth of the flight fades.
pub(super) fn frame(age: Duration) -> ([f32; 2], u8) {
    let phase = (age.as_secs_f32() / LIFETIME.as_secs_f32()).min(1.0);
    let remaining = (1.0 - phase) * 6.0;
    let opacity = (100.0 * remaining.min(1.0)).round() as u8;
    ([24.0, 8.0 - (phase * RISE).round()], opacity)
}


/// `Map::addAnimatedText`: a number over one that has not yet risen by a line starts below it, at
/// most one line down.
pub(super) fn drop(cues: &[VisualCue], kind: PresentationEventKind, now: Instant) -> f32 {
    let PresentationEventKind::ValueText { position, .. } = kind else { return 0.; };
    let before = cues.iter().rev().find(|cue| {
        alive(cue, now) && matches!(cue.kind, PresentationEventKind::ValueText { position: at, .. } if at == position)
    });
    before.map_or(0., |cue| {
        let risen = now.saturating_duration_since(cue.received).as_secs_f32() / LIFETIME.as_secs_f32() * RISE;
        (cue.drop + (12. - risen).max(0.)).min(12.)
    })
}

pub(super) fn merge(cues: &mut [VisualCue], kind: PresentationEventKind, now: Instant, strike: Option<[f32; 2]>) -> bool {
    let PresentationEventKind::ValueText { position, primary, secondary, perfect_shot, .. } = kind else { return false; };
    for cue in cues.iter_mut().rev() {
        if now.saturating_duration_since(cue.received) > LIFETIME * 2 / 5 { continue; }
        let PresentationEventKind::ValueText { position: at, primary: old, secondary: extra, perfect_shot: marked, .. } = &mut cue.kind else { continue; };
        if *at != position || old.color != primary.color { continue; }
        let Some(sum) = old.value.checked_add(primary.value) else { continue; };
        let merged_extra = match (*extra, secondary) {
            (None, None) => None,
            (Some(a), Some(b)) if a.color == b.color => {
                let Some(value) = a.value.checked_add(b.value) else { continue; };
                Some(PresentationValue { value, color: a.color })
            }
            _ => continue,
        };
        if let Some(axis) = strike {
            cue.strike = Some((now, axis));
        }
        old.value = sum;
        *extra = merged_extra;
        // A sum that contains a Perfect Shot keeps its marker.
        *marked |= perfect_shot;
        return true;
    }
    false
}
