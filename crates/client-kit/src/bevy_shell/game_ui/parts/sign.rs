//! The round sign with an "i" that stands beside what it explains.
use super::*;
use crate::bevy_shell::ui::sheet;

/// A sign of 12 pixels, `gap` away from what stands on its left. The window adds the text that
/// shows while the pointer rests on it, or puts that text on the whole line.
pub fn help_sign(commands: &mut Commands, gap: Val) -> Entity {
    let ink = Color::srgb_u8(192, 192, 192);
    let sign = commands
        .spawn((
            sheet::styled_as(
                "part.help",
                Node {
                    border_radius: BorderRadius::MAX,
                    align_self: AlignSelf::Center,
                    margin: UiRect::left(gap),
                    ..default()
                },
            ),
            BorderColor::all(ink),
            sheet::background("part.help"),
        ))
        .id();
    for (top, height) in [(1., 1.), (3., 5.)] {
        let node = sheet::styled(
            "part.help.mark",
            Node {
                top: px(top),
                height: px(height),
                ..default()
            },
        );
        mark(commands, sign, node, ink);
    }
    sign
}
