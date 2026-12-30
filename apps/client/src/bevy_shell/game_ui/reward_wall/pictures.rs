//! The parts of the reward wall that show the player's own pictures.
use super::{
    super::{
        otui,
        parts::{self, LocalPicture},
    },
    *,
};
use oteryn_client_ui::daily_reward::CYCLE_DAYS;
use oteryn_client_ui_bevy as source;

/// Where a day of the cycle stands for the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    Collected,
    Today,
    Locked,
}
impl Stage {
    pub(super) fn of(day: u8, today: u8, claimed: bool) -> Self {
        if day < today || (day == today && claimed) {
            Self::Collected
        } else if day == today {
            Self::Today
        } else {
            Self::Locked
        }
    }
}

/// The badge of the reward streak with its number, before the lines of the returned column.
pub(super) fn summary(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    streak: Option<u32>,
) -> Entity {
    let line = commands
        .spawn((
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    if let Some(streak) = streak {
        let file = match streak {
            100.. => "images/dailyreward/icon-rewardstreak-gold.png",
            50.. => "images/dailyreward/icon-rewardstreak-silver.png",
            25.. => "images/dailyreward/icon-rewardstreak-bronze.png",
            _ => "images/dailyreward/icon-rewardstreak-default.png",
        };
        let badge = parts::exact(commands, skin, line, LocalPicture::whole(file, 66, 44));
        // The number is hidden with the badge: the text beside it says it as well.
        commands
            .spawn((
                source::text(streak.to_string(), source::font(skin.font.clone(), false)),
                ZIndex(1),
                ChildOf(badge),
            ))
            .try_insert((
                TextLayout::justify(Justify::Center),
                Node {
                    position_type: PositionType::Absolute,
                    left: px(16.),
                    top: px(13.),
                    width: px(34.),
                    ..default()
                },
            ));
    }
    commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.,
                flex_basis: px(0.),
                min_width: px(0.),
                row_gap: px(3.),
                ..default()
            },
            ChildOf(line),
        ))
        .id()
}

/// The name of a day, after the mark of what became of it, and the arrow to the next day.
pub(super) fn day(
    commands: &mut Commands,
    skin: &Skins,
    column: Entity,
    (number, caption): (u8, &str),
    (stage, today): (Option<Stage>, bool),
) {
    let line = commands
        .spawn((
            Pickable::IGNORE,
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            ChildOf(column),
        ))
        .id();
    let mark = match stage {
        Some(Stage::Collected) => Some(LocalPicture::whole(
            "images/dailyreward/icon-checkmark.png",
            26,
            13,
        )),
        Some(Stage::Locked) => Some(LocalPicture::whole("images/icon-lock-red.png", 11, 12)),
        Some(Stage::Today) | None => None,
    };
    if let Some(mark) = mark {
        let mark = parts::exact(commands, skin, line, mark);
        commands
            .entity(mark)
            .entry::<Node>()
            .and_modify(|mut node| node.margin = UiRect::right(px(3.)));
    }
    let mut text = commands.spawn((
        source::text(caption, source::font(skin.font.clone(), false)),
        ChildOf(line),
    ));
    if today {
        text.try_insert(TextColor(Color::srgb_u8(242, 205, 127)));
    }
    if number < CYCLE_DAYS {
        let file = if stage == Some(Stage::Collected) {
            "images/dailyreward/icon-rewardarrow-active.png"
        } else {
            "images/dailyreward/icon-rewardarrow-inactive.png"
        };
        let arrow = parts::exact(commands, skin, column, LocalPicture::whole(file, 5, 7));
        commands
            .entity(arrow)
            .entry::<Node>()
            .and_modify(|mut node| {
                // Between the two rows of rewards, in the gap before the next day.
                node.position_type = PositionType::Absolute;
                node.left = px(otui::REWARD_CELL + (otui::REWARD_GAP - 5.) / 2.);
                node.top = px(16. + otui::REWARD_TIER - 3.5);
            });
    }
}

/// The way from the last day back to the first, lit when the player has just come that way.
pub(super) fn again(commands: &mut Commands, skin: &Skins, group: Entity, lit: bool) {
    let file = if lit {
        "images/dailyreward/icon-rewardarrow-loop-active.png"
    } else {
        "images/dailyreward/icon-rewardarrow-loop-inactive.png"
    };
    let way = parts::exact(commands, skin, group, LocalPicture::whole(file, 435, 13));
    commands
        .entity(way)
        .entry::<Node>()
        .and_modify(|mut node| node.align_self = AlignSelf::Center);
}
