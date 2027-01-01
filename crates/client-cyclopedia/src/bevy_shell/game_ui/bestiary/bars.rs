//! The three kill bars of the Bestiary, the Bosstiary and their trackers
//! (`Cyclopedia.SetBestiaryProgress`).
use super::*;
use crate::bevy_shell::local_art::skin::Dress;
use crate::bevy_shell::ui::sheet;

const DONE: Color = Color::srgb_u8(0, 170, 32);
pub(in crate::bevy_shell::game_ui) const RUNNING: Color = Color::srgb_u8(163, 111, 0);

/// How far each bar reaches, from 0 to 1: a bar counts from the goal before it.
pub fn shares(kills: u32, goals: [u32; 3]) -> [f32; 3] {
    let mut from = 0;
    goals.map(|goal| {
        let span = goal.saturating_sub(from).max(1);
        let share = kills.saturating_sub(from).min(span) as f32 / span as f32;
        from = goal;
        share
    })
}

/// Three bars of this size side by side; `text` stands over the middle one.
pub(in crate::bevy_shell::game_ui) fn kill_bars(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    size: Vec2,
    (kills, goals): (u32, [u32; 3]),
    text: Option<&str>,
) -> Entity {
    let row = commands
        .spawn((
            sheet::styled(
                "bestiary.kills",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .id();
    let done = kills >= goals[2];
    for (goal, share) in goals.into_iter().zip(shares(kills, goals)) {
        let fully = if done { "(fully unlocked)" } else { "" };
        let bar = commands
            .spawn((
                KillBar,
                sheet::styled(
                    "bestiary.kills.bar",
                    Node {
                        width: px(size.x),
                        height: px(size.y),
                        flex_shrink: 0.,
                        ..default()
                    },
                ),
                sheet::background("bestiary.kills.bar"),
                HoverText(format!(" {kills} / {goal} {fully}")),
                ChildOf(row),
            ))
            .id();
        let width = (share * (size.x - 2.)).floor();
        if width > 0. {
            commands.spawn((
                sheet::styled(
                    "bestiary.bar.fill",
                    Node {
                        width: px(width),
                        height: percent(100.),
                        ..default()
                    },
                ),
                BackgroundColor(if done { DONE } else { RUNNING }),
                Dress::Progress,
                Pickable::IGNORE,
                ChildOf(bar),
            ));
        }
    }
    if let Some(text) = text {
        let over = commands
            .spawn((
                sheet::styled(
                    "bestiary.bar.text",
                    Node {
                        position_type: PositionType::Absolute,
                        width: percent(100.),
                        height: percent(100.),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        ..default()
                    },
                ),
                Pickable::IGNORE,
                ChildOf(row),
            ))
            .id();
        commands.spawn((
            source::text(text, source::font(skins.font.clone(), false)),
            ChildOf(over),
        ));
    }
    row
}

/// One of the three bars.
#[derive(Component)]
pub struct KillBar;

#[cfg(test)]
#[test]
fn each_bar_counts_from_the_goal_before_it() {
    assert_eq!(shares(0, [10, 20, 40]), [0., 0., 0.]);
    assert_eq!(shares(5, [10, 20, 40]), [0.5, 0., 0.]);
    assert_eq!(shares(15, [10, 20, 40]), [1., 0.5, 0.]);
    assert_eq!(shares(25, [10, 20, 40]), [1., 1., 0.25]);
    assert_eq!(shares(90, [10, 20, 40]), [1., 1., 1.]);
}
