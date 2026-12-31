//! Marked text over several lines of the log, as the `ConsoleLabel` handlers of OTClient's
//! `game_console/console.lua` do it: a press clears the old mark, a drag marks up to the pointer.
use super::*;
use bevy::{
    picking::{
        events::{PointerDrag, PointerPress},
        pointer::PointerButton,
    },
    text::TextEdit,
    ui::ComputedUiRenderTargetInfo,
};

type Row<'a> = (
    &'a mut EditableText,
    &'a ComputedNode,
    &'a ComputedUiRenderTargetInfo,
    &'a UiGlobalTransform,
);

fn marked(text: &EditableText) -> Option<&str> {
    text.editor()
        .selected_text()
        .filter(|text| !text.is_empty())
}

/// The marked text of all lines, or nothing.
pub(super) fn text<'a>(
    lines: &[Entity],
    line: impl Fn(Entity) -> Option<&'a EditableText>,
) -> Option<String> {
    let marks: Vec<_> = lines
        .iter()
        .filter_map(|entity| marked(line(*entity)?))
        .collect();
    (!marks.is_empty()).then(|| marks.join("\n"))
}

fn clear(text: &mut Mut<EditableText>) {
    if marked(text).is_some() || !text.pending_edits.is_empty() {
        text.queue_edit(TextEdit::CollapseSelection);
    }
}

pub(super) fn press(
    event: On<PointerPress>,
    state: Res<ChatState>,
    mut rows: Query<&mut EditableText>,
) {
    if event.button != PointerButton::Primary || !state.row_entities.contains(&event.entity) {
        return;
    }
    // Bevy puts the caret into the pressed line itself.
    for entity in state
        .row_entities
        .iter()
        .filter(|row| **row != event.entity)
    {
        if let Ok(mut row) = rows.get_mut(*entity) {
            clear(&mut row);
        }
    }
}

pub(super) fn drag(
    event: On<PointerDrag>,
    state: Res<ChatState>,
    scale: Res<UiScale>,
    log: Query<(&ComputedNode, &UiGlobalTransform), With<HistoryScroll>>,
    mut rows: Query<Row<'_>, Without<HistoryScroll>>,
) {
    let lines = &state.row_entities;
    let Some(own) = lines.iter().position(|row| *row == event.entity) else {
        return;
    };
    let Ok((_, _, target, _)) = rows.get(event.entity) else {
        return;
    };
    if event.button != PointerButton::Primary {
        return;
    }
    let mut pointer = event.pointer.position * target.scale_factor() / scale.0;
    if let Ok((node, at)) = log.single() {
        // The mark ends at a line that is on the screen.
        let half = (node.size().y / 2. - 1.).max(0.);
        pointer.y = pointer
            .y
            .clamp(at.translation.y - half, at.translation.y + half);
    }
    // The last line that begins above the pointer; above them all it is the first one.
    let end = lines
        .iter()
        .rposition(|row| {
            rows.get(*row)
                .is_ok_and(|(_, node, _, at)| at.translation.y - node.size().y / 2. <= pointer.y)
        })
        .unwrap_or(0);
    for (index, entity) in lines.iter().enumerate() {
        let Ok((mut text, node, _, at)) = rows.get_mut(*entity) else {
            continue;
        };
        if index == own {
            // Bevy follows the pointer in this line; past it the mark reaches the line's end.
            match end.cmp(&own) {
                std::cmp::Ordering::Greater => text.queue_edit(TextEdit::TextEnd(true)),
                std::cmp::Ordering::Less => text.queue_edit(TextEdit::TextStart(true)),
                std::cmp::Ordering::Equal => {}
            }
        } else if index == end {
            let Some(inverse) = at.try_inverse() else {
                continue;
            };
            let area = node.content_box();
            let point = area.clamp_point(inverse.transform_point2(pointer)) - area.min
                + text.viewport.offset;
            text.queue_edit(if end > own {
                TextEdit::TextStart(false)
            } else {
                TextEdit::TextEnd(false)
            });
            text.queue_edit(TextEdit::ExtendSelectionToPoint(point));
        } else if (own.min(end)..own.max(end)).contains(&index) {
            text.queue_edit(TextEdit::SelectAll);
        } else {
            clear(&mut text);
        }
    }
}
