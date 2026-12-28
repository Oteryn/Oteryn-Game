//! Small navigation marks use fixed UI pixels even when the font lacks triangle glyphs.
use super::*;

fn mark(commands: &mut Commands, parent: Entity, node: Node, color: Color) {
    commands.spawn((
        node,
        BackgroundColor(color),
        Pickable::IGNORE,
        ChildOf(parent),
    ));
}
pub(super) fn arrow(commands: &mut Commands, parent: Entity, right: bool) {
    for i in 0..4 {
        let d = i as f32;
        let size = 7. - 2. * d;
        let (w, h, x, y) = if right {
            (1., size, 7. - d, 6. + d)
        } else {
            (size, 1., 4. + d, 8. + d)
        };
        mark(
            commands,
            parent,
            Node {
                position_type: PositionType::Absolute,
                right: px(x),
                top: px(y),
                width: px(w),
                height: px(h),
                ..default()
            },
            Color::srgb_u8(210, 205, 193),
        );
    }
}
pub(super) fn icon(commands: &mut Commands, parent: Entity, page: Page) {
    let (bits, color) = match page {
        Page::Controls | Page::Basic => ([28, 42, 42, 62, 34, 34, 28], 0xdec399),
        Page::Interface => ([127, 65, 65, 65, 127, 8, 62], 0xc6ceca),
        Page::Graphics => ([3, 7, 14, 28, 56, 112, 96], 0xeda782),
        Page::Sound => ([4, 12, 29, 61, 29, 12, 4], 0x89c9e6),
        Page::Misc => ([28, 20, 127, 65, 127, 65, 127], 0xc5ac84),
        Page::Help => ([62, 65, 1, 6, 8, 0, 8], 0x9bc7f4),
        Page::GeneralHotkeys => ([0, 127, 85, 127, 65, 127, 0], 0xd2cabb),
        Page::Shortcuts => ([8, 12, 126, 127, 126, 12, 8], 0xc6ceca),
        _ => return,
    };
    let ink = Color::srgb_u8((color >> 16) as u8, (color >> 8) as u8, color as u8);
    for (y, row) in bits.into_iter().enumerate() {
        for x in 0..7 {
            if row & (64 >> x) != 0 {
                mark(
                    commands,
                    parent,
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(5. + x as f32 * 1.5),
                        top: px(5. + y as f32 * 1.5),
                        width: px(1.5),
                        height: px(1.5),
                        ..default()
                    },
                    ink,
                );
            }
        }
    }
}
