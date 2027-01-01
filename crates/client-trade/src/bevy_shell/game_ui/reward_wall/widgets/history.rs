//! The collected rewards as OTClient's table of `game_rewardwall`: the date, the streak and what
//! happened.
use super::*;
use crate::bevy_shell::ui::sheet;
use oteryn_client_ui::daily_reward::{daily_reward::details::Receipt, reset_date};

const HEAD: f32 = 16.;
const ROW: f32 = 30.;
const DATE: f32 = 100.;
const STREAK: f32 = 54.;

pub(super) fn history(
    commands: &mut Commands,
    skin: &Skins,
    body: Entity,
    panel: &DailyRewardPanel,
) {
    if let Some(wall) = panel.wall {
        label(commands, skin, body, &bonus(wall.streak));
    }
    let Some(details) = &panel.details else {
        let text = tr!("Refresh to load account/World history.");
        label(commands, skin, body, text);
        return;
    };
    let title = tr!("The last 30 rewards collected by this account on this world");
    label(commands, skin, body, title);
    let table = commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::styled(
                "reward_wall.history",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            ChildOf(body),
        ))
        .id();
    let captions = [tr!("Date"), tr!("Streak"), tr!("Event")];
    let head = Color::srgb_u8(54, 54, 54);
    line(commands, skin, table, (HEAD, head), captions);
    let mut rows = details.history.iter().flatten().enumerate().peekable();
    if rows.peek().is_none() {
        label(commands, skin, table, tr!("No rewards collected yet"));
    }
    for (index, receipt) in rows {
        let color = if index % 2 == 0 {
            Color::srgb_u8(72, 72, 72)
        } else {
            Color::srgb_u8(65, 65, 65)
        };
        let date = reset_date(receipt.reset_day);
        let streak = receipt.streak.to_string();
        let event = event(receipt);
        let texts = [date.as_str(), streak.as_str(), event.as_str()];
        line(commands, skin, table, (ROW, color), texts);
    }
}

fn event(receipt: &Receipt) -> String {
    let (day, jokers) = (cycle_day(receipt.lane_day), receipt.jokers_spent);
    if receipt.own_character {
        lfmt!("Day {}, jokers spent: {}, this character", day, jokers)
    } else {
        lfmt!(
            "Day {}, jokers spent: {}, another account character",
            day,
            jokers
        )
    }
}

/// One line of the table, as high as its texts need but at least as high as asked.
fn line(
    commands: &mut Commands,
    skin: &Skins,
    table: Entity,
    (height, color): (f32, Color),
    texts: [&str; 3],
) {
    let line = commands
        .spawn((
            BackgroundColor(color),
            sheet::styled(
                "reward_wall.history.line",
                Node {
                    width: percent(100.),
                    min_height: px(height),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(table),
        ))
        .id();
    for (index, text) in texts.into_iter().enumerate() {
        let (width, grow) = match index {
            0 => (px(DATE), 0.),
            1 => (px(STREAK), 0.),
            _ => (px(0.), 1.),
        };
        let field = commands
            .spawn((
                sheet::border_color("reward_wall.history.cell"),
                sheet::styled(
                    "reward_wall.history.cell",
                    Node {
                        flex_basis: width,
                        flex_grow: grow,
                        flex_shrink: 0.,
                        min_width: px(0.),
                        border: UiRect::left(px(if index > 0 { 1. } else { 0. })),
                        flex_direction: FlexDirection::Column,
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                ),
                ChildOf(line),
            ))
            .id();
        label(commands, skin, field, text);
    }
}
