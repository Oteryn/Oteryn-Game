//! Display metadata never substitutes for the Quick Loot definition reference.
use super::*;

fn loot_artwork(line: &str) -> (&str, Option<u16>) {
    if let Some((label, suffix)) = line.rsplit_once(" [appearance ")
        && let Some(number) = suffix.strip_suffix(']')
        && let Ok(id) = number.parse::<u16>()
        && id != 0
    {
        return (label, Some(id));
    }
    (line, None)
}

#[test]
fn loot_artwork_respects_legacy_and_invalid_lines() {
    let line = "gold coin: 1-3, 500 ppm [stackable]";
    assert_eq!(loot_artwork(line), (line, None));
    assert_eq!(
        loot_artwork(&format!("{line} [appearance 3031]")),
        (line, Some(3031))
    );
    for suffix in ["0", "65536", "1x"] {
        let invalid = format!("{line} [appearance {suffix}]");
        assert_eq!(loot_artwork(&invalid), (invalid.as_str(), None));
    }
}

pub(super) fn loot_label(commands: &mut Commands, skin: &Skins, parent: Entity, line: &str) {
    let (label, appearance) = loot_artwork(line);
    if let Some(id) = appearance {
        let row = commands
            .spawn((
                ChildOf(parent),
                Node {
                    align_items: AlignItems::Center,
                    column_gap: px(4.),
                    ..default()
                },
            ))
            .id();
        commands.spawn((
            ChildOf(row),
            Pickable::IGNORE,
            Node {
                width: px(32.),
                height: px(32.),
                flex_shrink: 0.,
                ..default()
            },
            super::super::super::projection::ItemArtwork {
                key: (id, 1, 0),
                show_count: false,
            },
            ImageNode {
                color: Color::NONE,
                ..default()
            },
        ));
        text(commands, skin, row, label);
    } else {
        text(commands, skin, parent, label);
    }
}
