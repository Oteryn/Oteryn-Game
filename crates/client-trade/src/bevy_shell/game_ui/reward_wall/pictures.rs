//! The parts of the reward wall that show the player's own pictures.
use super::{
    super::{
        otui,
        parts::{self, LocalPicture},
    },
    widgets::local,
    *,
};
use crate::bevy_shell::ui::sheet;
use oteryn_client_ui::daily_reward::daily_reward::details::Tier;
use oteryn_client_ui_bevy as source;

/// Where a day of the cycle stands for the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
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
        .spawn((sheet::named("reward_wall.streak.line"), ChildOf(parent)))
        .id();
    if let Some(streak) = streak {
        let file = match streak {
            100.. => "images/dailyreward/icon-rewardstreak-gold.png",
            50.. => "images/dailyreward/icon-rewardstreak-silver.png",
            25.. => "images/dailyreward/icon-rewardstreak-bronze.png",
            _ => "images/dailyreward/icon-rewardstreak-default.png",
        };
        commands
            .entity(line)
            .try_insert(parts::HoverText(super::widgets::words::streak()));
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
                sheet::named("reward_wall.badge.number"),
            ));
    }
    commands
        .spawn((sheet::named("reward_wall.summary"), ChildOf(line)))
        .id()
}

/// A number the player has, with its picture before it.
pub(super) fn resource(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    (file, text): (&'static str, &str),
    explained: String,
) {
    let line = commands
        .spawn((
            parts::HoverText(explained),
            sheet::named("reward_wall.resource"),
            ChildOf(parent),
        ))
        .id();
    parts::icon(commands, skin, line, LocalPicture::whole(file, 11, 11), 11.);
    commands.spawn((
        source::text(text, source::font(skin.font.clone(), false)),
        ChildOf(line),
    ));
}

/// The time to the next daily reward; `update_clock` fills it.
pub(super) fn reset_bar(commands: &mut Commands, skin: &Skins, parent: Entity) {
    let orange = Color::srgb_u8(255, 128, 26);
    let bar = parts::progress(commands, skin, parent, (0, CYCLE), "", orange);
    commands
        .entity(bar)
        .try_insert((
            ResetBar,
            parts::HoverText(super::widgets::words::time_left()),
        ))
        .entry::<Node>()
        .and_modify(|mut node| {
            node.margin.top = px(2.);
            node.display = Display::None;
        });
}

/// The field below a reward with the name of its day; a mark says what became of the day.
pub fn day(
    commands: &mut Commands,
    skin: &Skins,
    column: Entity,
    caption: &str,
    (stage, today): (Option<Stage>, bool),
) -> Entity {
    let field = commands
        .spawn((
            Pickable::IGNORE,
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::named("reward_wall.day_field"),
            ChildOf(column),
        ))
        .id();
    if stage == Some(Stage::Locked) {
        let lock = LocalPicture::whole("images/icon-lock-red.png", 11, 12);
        let lock = parts::exact(commands, skin, field, lock);
        commands
            .entity(lock)
            .entry::<Node>()
            .and_modify(|mut node| node.margin = UiRect::right(px(3.)));
    }
    let mut text = commands.spawn((
        source::text(caption, source::font(skin.font.clone(), false)),
        ChildOf(field),
    ));
    if today {
        text.try_insert(sheet::text_color("reward_wall.gold"));
    }
    let text = text.id();
    if stage == Some(Stage::Collected) {
        let check = LocalPicture::whole("images/dailyreward/icon-checkmark.png", 26, 13);
        parts::over(commands, field, check, text, 26.);
    }
    field
}

/// The arrow from a day to the next one, in the gap between their rewards.
pub(super) fn next(commands: &mut Commands, skin: &Skins, column: Entity, passed: bool) {
    let file = if passed {
        "images/dailyreward/icon-rewardarrow-active.png"
    } else {
        "images/dailyreward/icon-rewardarrow-inactive.png"
    };
    let arrow = parts::exact(commands, skin, column, LocalPicture::whole(file, 5, 7));
    commands
        .entity(arrow)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.position_type = PositionType::Absolute;
            node.left = px(otui::REWARD_CELL + (otui::REWARD_GAP - 5.) / 2.);
            node.top = px(otui::REWARD_TIER - 3.5);
        });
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

/// One kind of reward: its short name and its picture.
#[derive(Clone, Copy)]
pub(super) struct Reward {
    name: [&'static str; 2],
    percent: bool,
    pub(super) picture: Option<LocalPicture>,
}

/// The kinds of reward with their amounts in `tier`, the most important one first.
pub(super) fn kinds(tier: Tier) -> [(u32, Reward); 5] {
    let item = |name, picture| Reward {
        name,
        percent: false,
        picture,
    };
    let whole = |file, side| Some(LocalPicture::whole(file, side, side));
    [
        (
            u32::from(tier.cosmetic_tokens),
            item(
                ["Tokens", "Żetony"],
                whole("images/dailyreward/icon-reward-cosmetic.png", 32),
            ),
        ),
        (
            u32::from(tier.prey_wildcards),
            item(
                ["Prey", "Prey"],
                whole("images/dailyreward/icon-reward-wildcard.png", 30),
            ),
        ),
        (
            u32::from(tier.temple_scrolls),
            item(
                ["Scroll", "Zwój"],
                whole("images/dailyreward/icon-reward-temple-teleport.png", 30),
            ),
        ),
        (
            u32::from(tier.bounty_tokens),
            item(["Bounty", "Zlecenie"], None),
        ),
        (
            u32::from(tier.xp_percent),
            Reward {
                percent: true,
                ..item(
                    ["XP", "XP"],
                    whole("images/dailyreward/icon-reward-xp-boost.png", 30),
                )
            },
        ),
    ]
}

/// The reward of a day on its scroll: the picture, or the name while the folder has none, over
/// the amounts for a Free and a Premium account. All of it stands in the detail text.
pub(super) fn reward(
    commands: &mut Commands,
    skin: &Skins,
    tile: Entity,
    free: Tier,
    premium: Tier,
) {
    let backdrop = LocalPicture::whole("images/dailyreward/reward-scroll-backdrop.png", 64, 64);
    let backdrop = parts::exact(commands, skin, tile, backdrop);
    commands
        .entity(backdrop)
        .entry::<Node>()
        .and_modify(|mut node| node.position_type = PositionType::Absolute);
    let shown = kinds(free)
        .into_iter()
        .zip(kinds(premium))
        .find(|((free, _), (premium, _))| free.max(premium) > &0);
    let (name, amount, picture) = match shown {
        Some(((free, kind), (premium, _))) => {
            let sign = if kind.percent { "%" } else { "" };
            let amount = if free == premium {
                format!("{free}{sign}")
            } else {
                format!("{free} / {premium}{sign}")
            };
            (kind.name, amount, kind.picture)
        }
        None => (["None", "Brak"], String::from("-"), None),
    };
    let title = commands
        .spawn((
            source::text(
                local(name[0], name[1]),
                source::font(skin.font.clone(), false),
            ),
            ChildOf(tile),
        ))
        .id();
    if let Some(picture) = picture {
        parts::over(commands, tile, picture, title, 32.);
    }
    // The scroll is as light as the amount: a dark strip keeps the amount readable.
    let strip = commands
        .spawn((
            sheet::background("reward_wall.tile.amount"),
            sheet::named("reward_wall.tile.amount"),
            ZIndex(1),
            Pickable::IGNORE,
            ChildOf(tile),
        ))
        .id();
    commands.spawn((
        source::text(amount, source::font(skin.font.clone(), false)),
        ChildOf(strip),
    ));
}
