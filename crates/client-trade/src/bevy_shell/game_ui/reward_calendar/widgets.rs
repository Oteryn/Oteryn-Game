//! Draws the reward calendar. Its sizes and colours are the rules `reward_calendar.*` of `ui.json`.
use super::{
    super::{
        dialog::{RememberScroll, dialog_frame},
        parts::{self, HoverText, LocalPicture, Picture, picture},
    },
    *,
};
use crate::bevy_shell::local_art::{Art, skin::Dress};
use bevy::{
    input_focus::tab_navigation::TabGroup, ui::InteractionDisabled, ui_widgets::ScrollArea,
};
use oteryn_client_ui::daily_reward::{CalendarDay, RewardKind};
use oteryn_client_ui_bevy as source;

const COLUMNS: usize = 3;
/// What fits into a card: lines, and the letters of a name in one of them.
const LINES: usize = 7;
const LETTERS: usize = 24;
/// The bar has a mark at every fifth reward of a goal of 30.
const STEPS: u32 = 6;

const YES: LocalPicture = LocalPicture::whole("images/icon-yes.png", 12, 9);
const NO: LocalPicture = LocalPicture::whole("images/icon-no.png", 12, 9);
const BAR: Art = Art::new("images/progressbar-grey-18px.png", 1, 18);
/// The round end of the bar, before and after the goal is reached.
const TIPS: [Art; 2] = [
    Art::new("images/skin/classic/progressbar-tip-grey.png", 43, 34),
    Art::new("images/skin/classic/progressbar-tip-green.png", 43, 34),
];
const XP: LocalPicture = LocalPicture::whole("images/rewardmonth/icon-reward-xp.png", 21, 17);

/// The overlay and the window with its caption, which stay while the content is drawn again.
pub(super) fn shell(commands: &mut Commands, skin: &Skins) -> (Entity, Entity) {
    let root = commands
        .spawn((
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("reward_calendar"),
            GlobalZIndex(167),
            TabGroup {
                order: 2,
                modal: true,
            },
            sheet::named("reward_calendar"),
        ))
        .id();
    let window = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            dialog_frame(skin.frame.clone()),
            sheet::styled(
                "reward_calendar.window",
                crate::bevy_shell::ui::window_layout::window("reward_calendar", Node::default()).1,
            ),
            ChildOf(root),
        ))
        .id();
    source::dialog_caption(commands, window, words::title(), skin.font.clone());
    (root, window)
}

pub(super) fn build(
    commands: &mut Commands,
    skin: &Skins,
    window: Entity,
    calendar: &Calendar,
    control: Control,
) {
    for line in words::intro(calendar.goal) {
        let line = text(commands, skin, window, line);
        commands
            .entity(line)
            .try_insert(sheet::named("reward_calendar.intro"));
    }
    head(commands, skin, window, calendar);
    let list = commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::named("reward_calendar.list"),
            ChildOf(window),
        ))
        .id();
    let area = commands
        .spawn((
            ScrollArea,
            RememberScroll("reward_calendar", 0),
            sheet::named("reward_calendar.scroll"),
            ChildOf(list),
        ))
        .id();
    parts::scrollbar(commands, list, area);
    for (line, days) in calendar.days.chunks(COLUMNS).enumerate() {
        let row = commands
            .spawn((sheet::named("reward_calendar.row"), ChildOf(area)))
            .id();
        for (column, day) in days.iter().enumerate() {
            let claim = Control {
                kind: Kind::Claim(line * COLUMNS + column),
                ..control
            };
            card(commands, skin, row, (day, calendar.received), claim);
        }
    }
    let footer = commands
        .spawn((
            sheet::named("reward_calendar.footer"),
            sheet::border_color("reward_calendar.footer"),
            ChildOf(window),
        ))
        .id();
    let notice = text(commands, skin, footer, "");
    commands.entity(notice).try_insert((
        Notice,
        TextLayout::default(),
        sheet::named("reward_calendar.notice"),
        sheet::text_color("reward_calendar.notice"),
    ));
    let close = button(commands, skin, footer, control, "reward_calendar.close");
    caption(commands, skin, close, words::close());
}

/// The progress to the end reward and the bonus.
fn head(commands: &mut Commands, skin: &Skins, window: Entity, calendar: &Calendar) {
    let head = commands
        .spawn((sheet::named("reward_calendar.head"), ChildOf(window)))
        .id();
    let label = commands
        .spawn((sheet::named("reward_calendar.head.label"), ChildOf(head)))
        .id();
    text(commands, skin, label, words::progress());
    let place = commands
        .spawn((sheet::named("reward_calendar.bar.place"), ChildOf(head)))
        .id();
    let (claimed, goal) = (calendar.claimed(), calendar.goal);
    let green = sheet::background("reward_calendar.bar.fill").0;
    let share = (u64::from(claimed.min(goal)), u64::from(goal));
    let bar = parts::progress(commands, skin, place, share, "", green);
    commands.entity(bar).try_insert((
        sheet::named("reward_calendar.bar"),
        sheet::background("reward_calendar.bar"),
        Dress::Back(BAR),
    ));
    for step in 0..=STEPS {
        let left = percent(step as f32 / STEPS as f32 * 100.);
        if (1..STEPS).contains(&step) {
            commands.spawn((
                sheet::styled("reward_calendar.tick", Node { left, ..default() }),
                sheet::background("reward_calendar.tick"),
                Pickable::IGNORE,
                ChildOf(place),
            ));
        }
        let number = commands
            .spawn((
                sheet::styled("reward_calendar.tick.number", Node { left, ..default() }),
                Pickable::IGNORE,
                ChildOf(place),
            ))
            .id();
        let value = u64::from(goal) * u64::from(step) / u64::from(STEPS);
        commands.spawn((
            source::text(value.to_string(), source::font(skin.font.clone(), true)),
            ChildOf(number),
        ));
    }
    let badge = commands
        .spawn((
            sheet::styled(
                "reward_calendar.badge",
                Node {
                    border_radius: BorderRadius::MAX,
                    ..default()
                },
            ),
            sheet::background("reward_calendar.badge"),
            sheet::border_color("reward_calendar.badge"),
            Dress::Back(TIPS[usize::from(claimed >= goal)]),
            HoverText(words::claimed_of(claimed, goal)),
            ChildOf(head),
        ))
        .id();
    text(commands, skin, badge, claimed.to_string());
    commands.spawn((sheet::named("reward_calendar.head.gap"), ChildOf(head)));
    let bonus = commands
        .spawn((
            sheet::named("reward_calendar.bonus"),
            sheet::background("reward_calendar.bonus"),
            sheet::border_color("reward_calendar.bonus"),
            ChildOf(head),
        ))
        .id();
    text(
        commands,
        skin,
        bonus,
        format!("+{}%", calendar.bonus_percent),
    );
    let icon = commands
        .spawn((
            sheet::named("reward_calendar.bonus.icon"),
            HoverText(words::bonus().into()),
            ChildOf(head),
        ))
        .id();
    let ink = sheet::text_color("reward_calendar.bonus.letters").0;
    let letters = Picture::Letters("XP".into(), ink);
    let xp = Picture::Local(XP, Box::new(letters));
    picture(commands, skin, icon, &xp, 21.);
}

fn card(
    commands: &mut Commands,
    skin: &Skins,
    row: Entity,
    (day, received): (&CalendarDay, Instant),
    control: Control,
) {
    let border = match day.state {
        DayState::Claimed => sheet::border_color("reward_calendar.border.claimed"),
        DayState::Missed => sheet::border_color("reward_calendar.border.missed"),
        _ if day.today => sheet::border_color("reward_calendar.border.today"),
        _ => sheet::border_color("reward_calendar.border.normal"),
    };
    let card = commands
        .spawn((
            Name::new(format!("reward_calendar.day.{}.{}", day.month, day.day)),
            sheet::styled_as("reward_calendar.card", Node::default()),
            border,
            ChildOf(row),
        ))
        .id();
    let frame = commands
        .spawn((
            dialog_frame(skin.frame.clone()),
            sheet::named("reward_calendar.card.frame"),
            ChildOf(card),
        ))
        .id();
    let date = commands
        .spawn((
            sheet::named("reward_calendar.date"),
            Pickable::IGNORE,
            ChildOf(frame),
        ))
        .id();
    let date = text(commands, skin, date, words::date(day));
    commands
        .entity(date)
        .try_insert(sheet::text_color("reward_calendar.date.text"));
    let shortened = content(commands, skin, frame, day);
    if shortened {
        more(commands, skin, frame, day);
    }
    let footer = commands
        .spawn((sheet::named("reward_calendar.card.footer"), ChildOf(frame)))
        .id();
    let time = match day.state {
        DayState::Open { seconds } => Some((words::available(), seconds, true)),
        DayState::Next { seconds } => Some((words::unlocks(), seconds, false)),
        _ => None,
    };
    if let Some((label, seconds, open)) = time {
        text(commands, skin, footer, label);
        let field = commands
            .spawn((
                sheet::named("reward_calendar.time"),
                sheet::background("reward_calendar.time"),
                sheet::border_color("reward_calendar.time"),
                ChildOf(footer),
            ))
            .id();
        let clock = text(commands, skin, field, "");
        commands.entity(clock).try_insert(Countdown {
            seconds,
            received,
            open,
        });
    }
    let claim = button(commands, skin, footer, control, "reward_calendar.claim");
    let words = match day.state {
        DayState::Claimed => {
            parts::exact(commands, skin, claim, YES);
            words::claimed()
        }
        DayState::Missed => {
            parts::exact(commands, skin, claim, NO);
            words::missed()
        }
        _ => words::claim(),
    };
    caption(commands, skin, claim, words);
    if !matches!(day.state, DayState::Open { .. }) {
        commands.entity(claim).try_insert(InteractionDisabled);
    }
    if matches!(day.state, DayState::Next { .. } | DayState::Later) {
        commands
            .entity(claim)
            .try_insert(HoverText(words::later().into()));
    }
}

/// The picture and the rewards of a day. Returns whether some of them did not fit.
fn content(commands: &mut Commands, skin: &Skins, frame: Entity, day: &CalendarDay) -> bool {
    let content = commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::named("reward_calendar.card.content"),
            ChildOf(frame),
        ))
        .id();
    let icon = commands
        .spawn((sheet::named("reward_calendar.icon"), ChildOf(content)))
        .id();
    if let Some((cell, letters)) = symbol(day) {
        let ink = sheet::text_color("reward_calendar.icon.letters").0;
        let wanted = LocalPicture {
            art: Art::new("images/rewardmonth/icons-reward-month.png", 608, 32),
            cell: Some([cell * 32, 0, 32, 32]),
        };
        let letters = Picture::Letters(letters.into(), ink);
        let drawn = Picture::Local(wanted, Box::new(letters));
        picture(commands, skin, icon, &drawn, 32.);
    }
    let lines = commands
        .spawn((sheet::named("reward_calendar.lines"), ChildOf(content)))
        .id();
    let missed = day.state == DayState::Missed;
    let names: Vec<String> = day
        .rewards
        .iter()
        .map(|reward| words::name(*reward))
        .collect();
    let fitting = fitting(&names);
    let shortened = fitting < names.len();
    let mut shown: Vec<(String, String)> = day
        .rewards
        .iter()
        .zip(names)
        .take(fitting)
        .map(|(reward, name)| (words::amount(reward.amount), name))
        .collect();
    if shortened {
        shown.push((String::new(), "...".into()));
    }
    for (amount, name) in shown {
        let line = commands
            .spawn((sheet::named("reward_calendar.line"), ChildOf(lines)))
            .id();
        let cell = commands
            .spawn((sheet::named("reward_calendar.amount"), ChildOf(line)))
            .id();
        let amount = text(commands, skin, cell, amount);
        let name = text(commands, skin, line, name);
        commands
            .entity(name)
            .try_insert((TextLayout::default(), sheet::named("reward_calendar.name")));
        if missed {
            for part in [amount, name] {
                commands
                    .entity(part)
                    .try_insert(sheet::text_color("reward_calendar.muted"));
            }
        }
    }
    if missed {
        commands.spawn((
            sheet::named("reward_calendar.hatch"),
            sheet::background("reward_calendar.hatch"),
            Pickable::IGNORE,
            ChildOf(content),
        ));
        dots(commands, content);
    }
    shortened
}

/// How many of the rewards a card shows; the last line stays free when some are left out.
fn fitting(names: &[String]) -> usize {
    let lines = |name: &String| name.chars().count().div_ceil(LETTERS).max(1);
    let fits = |room: usize| {
        names
            .iter()
            .scan(0, |used, name| {
                *used += lines(name);
                Some(*used)
            })
            .take_while(|used| *used <= room)
            .count()
    };
    if fits(LINES) == names.len() {
        names.len()
    } else {
        fits(LINES - 1)
    }
}

/// Every second pixel over the content of a missed day.
fn dots(commands: &mut Commands, content: Entity) {
    let layer = commands
        .spawn((
            sheet::named("reward_calendar.hatch.dots"),
            Pickable::IGNORE,
            ChildOf(content),
        ))
        .id();
    let color = sheet::background("reward_calendar.hatch.dots").0;
    let dot = color.to_srgba().to_u8_array();
    commands.queue(move |world: &mut World| {
        let Some(mut images) = world.get_resource_mut::<Assets<Image>>() else {
            return;
        };
        let clear = [0; 4];
        let mut tile = Image::new(
            bevy::render::render_resource::Extent3d {
                width: 2,
                height: 2,
                depth_or_array_layers: 1,
            },
            bevy::render::render_resource::TextureDimension::D2,
            [dot, clear, clear, dot].concat(),
            bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
            bevy::asset::RenderAssetUsages::RENDER_WORLD,
        );
        tile.sampler = bevy::image::ImageSampler::nearest();
        let image = images.add(tile);
        if let Ok(mut layer) = world.get_entity_mut(layer) {
            layer.insert(ImageNode {
                image,
                image_mode: bevy::ui::widget::NodeImageMode::Tiled {
                    tile_x: true,
                    tile_y: true,
                    stretch_value: 1.,
                },
                ..default()
            });
        }
    });
}

/// The round sign in the header that tells the whole list under the pointer.
fn more(commands: &mut Commands, skin: &Skins, frame: Entity, day: &CalendarDay) {
    let sign = commands
        .spawn((
            sheet::styled(
                "reward_calendar.more",
                Node {
                    border_radius: BorderRadius::MAX,
                    ..default()
                },
            ),
            sheet::background("reward_calendar.more"),
            sheet::border_color("reward_calendar.more"),
            HoverText(words::whole_day(day)),
            ChildOf(frame),
        ))
        .id();
    commands.spawn((
        source::text("i", source::font(skin.font.clone(), true)),
        ChildOf(sign),
    ));
}

/// The cell of the picture strip and the letters that stand for it; several rewards share one.
fn symbol(day: &CalendarDay) -> Option<(u32, &'static str)> {
    if day.rewards.len() > 1 {
        return Some((2, "+"));
    }
    Some(match day.rewards.first()?.kind {
        RewardKind::PreyWildcards => (0, "PW"),
        RewardKind::CosmeticTokens => (1, "CT"),
        RewardKind::HuntingTaskPoints => (3, "HP"),
        RewardKind::Presents => (4, "PR"),
        RewardKind::Onslaught => (5, "ON"),
        RewardKind::BountyPoints => (6, "BP"),
        RewardKind::Transcendence => (7, "TR"),
        RewardKind::Loot => (8, "LO"),
        RewardKind::WeaponProficiencyXp => (9, "WP"),
        RewardKind::Momentum => (10, "MO"),
        RewardKind::Ruse => (11, "RU"),
        RewardKind::BestiaryProgress => (12, "BE"),
        RewardKind::Amplification => (13, "AM"),
        RewardKind::BountyTaskXp => (14, "BX"),
    })
}

fn text(commands: &mut Commands, skin: &Skins, parent: Entity, value: impl Into<String>) -> Entity {
    commands
        .spawn((
            source::text(value.into(), source::font(skin.font.clone(), false)),
            ChildOf(parent),
        ))
        .id()
}

/// A button in the size of its rule, still without a caption.
fn button(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    control: Control,
    rule: &'static str,
) -> Entity {
    let button = commands
        .spawn((
            source::button_width(skin.buttons.clone(), Val::Auto),
            control,
            ChildOf(parent),
        ))
        .observe(activate)
        .id();
    commands
        .entity(button)
        .try_insert(sheet::styled_as(rule, Node::default()));
    button
}

fn caption(commands: &mut Commands, skin: &Skins, button: Entity, words: &'static str) {
    commands.spawn((
        source::button_caption(words, skin.font.clone()),
        ChildOf(button),
    ));
}
