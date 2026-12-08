use super::Panel;
#[must_use]
pub fn display_kind_label(kind: &str) -> Option<&'static str> {
    match kind {
        "1" => Some(tr!("outfit")),
        "2" => Some(tr!("mount")),
        "3" => Some(tr!("creature")),
        _ => None,
    }
}

#[must_use]
pub fn direction_label(direction: &str) -> Option<&'static str> {
    match direction {
        "0" => Some(tr!("north")),
        "1" => Some(tr!("east")),
        "2" => Some(tr!("south")),
        "3" => Some(tr!("west")),
        _ => None,
    }
}

pub fn panel_text(panel: &Panel) -> String {
    let preview = match (
        display_kind_label(panel.fields[1].trim()),
        direction_label(panel.fields[2].trim()),
    ) {
        (Some(kind), Some(direction)) if !panel.fields[3].trim().is_empty() => {
            lfmt!(
                "Preview: {kind} {} facing {direction} (unsaved)",
                panel.fields[3].trim(),
                direction = direction,
                kind = kind
            )
        }
        _ => tr!("Preview: choose a display, direction and content key").into(),
    };
    let text = lfmt!(
        "House podium\r\n{preview}\r\n{}\r\n{}",
        panel.summary,
        if panel.pending {
            tr!("Waiting for the server")
        } else if !panel.selected && panel.feedback.is_empty() {
            tr!("Unavailable in this session")
        } else {
            &panel.feedback
        },
        preview = preview
    );
    match crate::house_podium_flags::flags_line(panel) {
        Some(line) => format!("{text}\r\n{line}"),
        None => text,
    }
}
