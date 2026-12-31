//! Slot and boundary navigation from game_actionbar.moveActionButtons.
use super::ActionControl;
use crate::bevy_shell::game_ui::otui;
use bevy::prelude::Component;
use std::ops::Range;

#[derive(Component)]
pub struct Glyph;

#[derive(Component)]
pub(super) struct Arrow;

fn binding(control: ActionControl, side: bool) -> Option<&'static str> {
    let (id, fallback) = match control {
        ActionControl::Scroll(_, -1) => ("prev", "Prev"),
        ActionControl::Scroll(_, 1) => ("next", "Next"),
        ActionControl::Jump(_, -1) => ("first", "First"),
        ActionControl::Jump(_, 1) => ("last", "Last"),
        _ => return None,
    };
    let bindings = if side {
        otui::SIDE_CLICKS
    } else {
        otui::BAR_CLICKS
    };
    // Without an OTUI installation the built-in layout still navigates.
    match bindings {
        Some(entries) => entries
            .iter()
            .find_map(|&(key, verb)| (key == id).then_some(verb)),
        None => Some(fallback),
    }
}

/// Generated from OTClient 4.2 ActionBarOptions.lua by build_support/otclient/generate.py.
/// Rows are packed in (slot count, visible count, first visible slot, action) order.
fn transition(count: usize, visible: Range<usize>, action: usize) -> Option<usize> {
    const LIMIT: usize = super::ROW_SLOTS;
    static MOVES: &[u8; LIMIT * (LIMIT + 1) * (LIMIT + 2) / 6 * 4] =
        include_bytes!("../../../../../../apps/client/build_support/otclient/actionbar.table");
    if count > LIMIT || visible.is_empty() || visible.end > count || action >= 4 {
        return None;
    }
    let before_count = (count - 1) * count * (count + 1) / 6;
    let shorter = visible.len() - 1;
    let before_width = shorter * (2 * count + 1 - shorter) / 2;
    let index = 4 * (before_count + before_width + visible.start) + action;
    Some(usize::from(MOVES[index]))
}

pub(super) fn delta(
    control: ActionControl,
    side: bool,
    visible: Range<usize>,
    count: u8,
    saved: u8,
) -> Option<i8> {
    if visible.is_empty() {
        return None;
    }
    let action = match binding(control, side)? {
        "Prev" => 0,
        "First" => 1,
        "Next" => 2,
        "Last" => 3,
        _ => return None,
    };
    let next = transition(count as usize, visible.clone(), action)?;
    // Resizing can clamp the displayed range without rewriting the saved offset.
    // A disabled arrow must not silently overwrite that saved value.
    (next != visible.start).then_some(next as i8 - saved as i8)
}

pub(super) fn hint(control: ActionControl, side: bool, enabled: bool, pl: bool) -> &'static str {
    match (binding(control, side).filter(|_| enabled), pl) {
        (Some("Prev"), false) => "Move to the previous action button",
        (Some("Next"), false) => "Move to the next action button",
        (Some("First"), false) => "Move to the first action button",
        (Some("Last"), false) => "Move to the last action button",
        (_, false) => "No further action buttons in this direction",
        (Some("Prev"), true) => "Poprzedni przycisk akcji",
        (Some("Next"), true) => "Nast\u{119}pny przycisk akcji",
        (Some("First"), true) => "Pierwszy przycisk akcji",
        (Some("Last"), true) => "Ostatni przycisk akcji",
        (_, true) => "Brak kolejnych przycisk\u{f3}w akcji w tym kierunku",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ActionControl::{Jump, Scroll};

    #[test]
    fn every_lua_row_has_valid_inverse_and_endpoints() -> Result<(), Box<dyn std::error::Error>> {
        for count in 1..=super::super::ROW_SLOTS {
            for width in 1..=count {
                for start in 0..=count - width {
                    let range = start..start + width;
                    let previous = transition(count, range.clone(), 0).ok_or("previous")?;
                    let next = transition(count, range.clone(), 2).ok_or("next")?;
                    assert_eq!(transition(count, range.clone(), 1), Some(0));
                    assert_eq!(transition(count, range, 3), Some(count - width));
                    assert_eq!(previous, start.saturating_sub(1));
                    assert_eq!(next, (start + 1).min(count - width));
                }
            }
        }
        assert_eq!(transition(0, 0..0, 0), None);
        assert_eq!(transition(51, 0..1, 0), None);
        assert_eq!(transition(2, 1..3, 0), None);
        Ok(())
    }

    #[test]
    fn both_docks_move_one_slot_or_to_an_edge_without_paging() {
        for side in [false, true] {
            for (control, expected) in [
                (Scroll(0, -1), -1),
                (Jump(0, -1), -8),
                (Scroll(0, 1), 1),
                (Jump(0, 1), 30),
            ] {
                assert_eq!(delta(control, side, 8..20, 50, 8), Some(expected));
                assert_eq!(delta(control, side, 0..0, 50, 0), None);
                assert_eq!(delta(control, side, 0..10, 10, 0), None);
            }
            assert_eq!(delta(Scroll(0, -1), side, 0..12, 50, 0), None);
            assert_eq!(delta(Jump(0, 1), side, 38..50, 50, 44), None);
            assert_eq!(delta(Scroll(0, -1), side, 38..50, 50, 44), Some(-7));
            assert_eq!(
                hint(Scroll(0, -1), side, false, false),
                "No further action buttons in this direction"
            );
            assert_eq!(hint(Jump(0, 1), side, true, true), "Ostatni przycisk akcji");
        }
    }
}
