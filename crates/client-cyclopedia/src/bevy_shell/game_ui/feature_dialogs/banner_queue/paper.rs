//! The paper of one banner: it rolls open, the words fade in and out, and it rolls up again.
use super::{Banner, Queue};
use crate::bevy_shell::game_ui::{
    GameRegions,
    art::{self, ArtSlot, LocalIcons, skill_icon},
};
use crate::bevy_shell::ui::sheet;
use bevy::{prelude::*, text::FontSize};
use oteryn_client_ui::localization::tr;
use oteryn_client_ui_bevy as source;
use std::time::Duration;

// OTClient infobanner.lua: MAX_WIDTH, BANNER_HEIGHT, FRAME_MS, TOTAL_FRAMES, FADE_IN_MS,
// DEFAULT_HOLD_MS and FADE_OUT_MS.
const WIDTH: f32 = 289.;
const HEIGHT: f32 = 88.;
const FRAME: Duration = Duration::from_millis(45);
const STEPS: u8 = 7;
/// The paper takes one frame more than its steps, both to roll open and to roll up.
const ROLL: Duration = Duration::from_millis(45 * 8);
const FADE_IN: Duration = Duration::from_millis(400);
const HOLD: Duration = Duration::from_millis(3000);
const FADE_OUT: Duration = Duration::from_millis(300);
pub const SHOWN: Duration = Duration::from_millis(45 * 16 + 3700);

/// One banner: its title, its words and the skill whose picture it shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub text: String,
    pub skill: Option<u8>,
    /// The picture of the window that the banner is about.
    pub mark: Option<&'static str>,
}
impl Notice {
    pub fn new(title: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            text: text.into(),
            skill: None,
            mark: None,
        }
    }
    /// The features send one line, with the title before the first colon.
    pub fn line(line: String) -> Self {
        match line.split_once(": ") {
            Some((title, text)) => Self {
                mark: line_mark(title),
                ..Self::new(title, text)
            },
            None => Self::new("", line),
        }
    }
}

/// The picture of a banner that comes as one line, by its title.
fn line_mark(title: &str) -> Option<&'static str> {
    if title == tr!("New Achievement") {
        return Some("control-achievements");
    }
    match title {
        "Quest completed" | "Quest started" => Some("control-quest-log"),
        "Weapon proficiency improved" => Some("control-weapon-proficiency"),
        _ => None,
    }
}

/// The levels that the server confirmed last.
#[derive(Clone, Copy, Default)]
pub(super) struct Progress {
    level: Option<u32>,
    skills: Option<[u16; 8]>,
}
impl Progress {
    /// The banners for each level that went up.
    pub fn observe(&mut self, level: Option<u32>, skills: Option<[u16; 8]>) -> Vec<Notice> {
        let mut notices = Vec::new();
        if let Some(level) = level {
            if self.level.is_some_and(|last| level > last) {
                notices.push(Notice {
                    mark: Some("control-skills"),
                    ..Notice::new(
                        lfmt!("Level {level}!", level = level),
                        tr("You gained hit points, mana, and capacity."),
                    )
                });
            }
            self.level = Some(level);
        }
        if let Some(skills) = skills {
            for (family, (_, level)) in self
                .skills
                .into_iter()
                .flatten()
                .zip(skills)
                .enumerate()
                .filter(|(_, (last, level))| level > last)
            {
                notices.push(Notice {
                    title: tr(NAMES[family]).into(),
                    text: lfmt!("Your skill has advanced to level {level}", level = level),
                    skill: u8::try_from(family).ok(),
                    mark: None,
                });
            }
            self.skills = Some(skills);
        }
        notices
    }
}
/// infobanner.lua, `skillNames`, in the order of the skill families.
const NAMES: [&str; 8] = [
    "Magic Level",
    "Fist Fighting",
    "Club Fighting",
    "Sword Fighting",
    "Axe Fighting",
    "Distance Fighting",
    "Shielding",
    "Fishing",
];

#[derive(Component)]
pub struct Paper;
#[derive(Component)]
pub struct Title;
#[derive(Component)]
pub struct Words;
#[derive(Component)]
pub struct Picture;
/// The picture of a banner that is not about a skill.
#[derive(Component)]
pub struct Mark;

pub fn spawn(commands: &mut Commands, font: Handle<Font>, regions: Option<&GameRegions>) {
    let banner = commands
        .spawn((
            Banner,
            bevy::ui_widgets::Button,
            Pickable::default(),
            sheet::styled(
                "banner.place",
                Node {
                    position_type: PositionType::Absolute,
                    left: percent(50.),
                    margin: UiRect::left(px(-WIDTH / 2.)),
                    width: px(WIDTH),
                    height: px(HEIGHT),
                    display: Display::None,
                    ..default()
                },
            ),
            GlobalZIndex(31),
        ))
        .observe(super::click)
        .id();
    if let Some(regions) = regions {
        commands.entity(regions.world).add_child(banner);
    }
    let paper = commands
        .spawn((
            Paper,
            Pickable::IGNORE,
            sheet::styled(
                "banner.paper",
                Node {
                    position_type: PositionType::Absolute,
                    height: percent(100.),
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
            sheet::background("banner.paper"),
            sheet::border_color("banner.paper"),
        ))
        .id();
    commands.entity(banner).add_child(paper);
    let place = |left, top, width, height| Node {
        position_type: PositionType::Absolute,
        left: px(left),
        top: px(top),
        width: px(width),
        height: px(height),
        ..default()
    };
    let picture = commands
        .spawn((
            Picture,
            Pickable::IGNORE,
            ImageNode::default(),
            place(10., 10., 24., 24.),
        ))
        .id();
    let mark = art::spawn(commands, &font, "control-skills", "", Vec2::splat(24.));
    commands
        .entity(mark)
        .try_insert((Mark, Pickable::IGNORE, Visibility::Hidden))
        .entry::<Node>()
        .and_modify(|mut node| {
            node.position_type = PositionType::Absolute;
            node.left = px(10.);
            node.top = px(10.);
        });
    let mut font = source::font(font, false);
    font.font_size = FontSize::Px(14.);
    let title = commands
        .spawn((
            Title,
            source::text("", font.clone()),
            place(40., 14., 205., 18.),
        ))
        .try_insert((
            TextColor(Color::srgb_u8(255, 225, 181)),
            TextLayout::justify(Justify::Center),
        ))
        .id();
    font.font_size = FontSize::Px(11.);
    let words = commands
        .spawn((Words, source::text("", font), place(40., 37., 205., 44.)))
        .try_insert((
            TextColor(Color::srgb_u8(192, 192, 192)),
            TextLayout::justify(Justify::Center),
        ))
        .id();
    commands
        .entity(paper)
        .add_children(&[picture, mark, title, words]);
}

/// How many of the seven steps the paper is open, and how visible its words are.
fn look(elapsed: Duration) -> (u8, f32) {
    let steps = |time: Duration| {
        u8::try_from(time.as_millis() / FRAME.as_millis()).map_or(STEPS, |step| step.min(STEPS))
    };
    let Some(open) = elapsed.checked_sub(ROLL) else {
        return (steps(elapsed), 0.);
    };
    if open < FADE_IN {
        return (STEPS, open.as_secs_f32() / FADE_IN.as_secs_f32());
    }
    let Some(leaving) = open.checked_sub(FADE_IN + HOLD) else {
        return (STEPS, 1.);
    };
    match leaving.checked_sub(FADE_OUT) {
        None => (STEPS, 1. - leaving.as_secs_f32() / FADE_OUT.as_secs_f32()),
        Some(closing) => (STEPS - steps(closing), 0.),
    }
}

// Bevy injects the banner, its paper, its two texts and its picture separately.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn project(
    time: Res<Time>,
    mut queue: ResMut<Queue>,
    icons: Option<Res<LocalIcons>>,
    mut banners: Query<&mut Node, With<Banner>>,
    mut papers: Query<&mut Node, (With<Paper>, Without<Banner>)>,
    mut texts: Query<(&mut Text, &mut TextColor, Has<Title>), Or<(With<Title>, With<Words>)>>,
    mut pictures: Query<(&mut ImageNode, &mut Visibility), With<Picture>>,
    mut marks: Query<(&mut ArtSlot, &mut Visibility), (With<Mark>, Without<Picture>)>,
) {
    if queue
        .current
        .as_ref()
        .is_some_and(|(_, start)| time.elapsed().saturating_sub(*start) >= SHOWN)
    {
        queue.next(time.elapsed());
    }
    let none = Notice::default();
    let (notice, (steps, alpha)) = queue
        .current
        .as_ref()
        .map_or((&none, (0, 0.)), |(notice, start)| {
            (notice, look(time.elapsed().saturating_sub(*start)))
        });
    let display = if queue.current.is_some() {
        Display::Flex
    } else {
        Display::None
    };
    for mut node in &mut banners {
        if node.display != display {
            node.display = display;
        }
    }
    let width = px(WIDTH * f32::from(steps) / f32::from(STEPS));
    for mut node in &mut papers {
        if node.width != width {
            node.width = width;
        }
    }
    for (mut text, mut color, title) in &mut texts {
        let value = if title { &notice.title } else { &notice.text };
        if text.0 != *value {
            text.0.clone_from(value);
        }
        if color.0.alpha() != alpha {
            color.0.set_alpha(alpha);
        }
    }
    for (mut slot, mut visibility) in &mut marks {
        if let Some(mark) = notice.mark
            && slot.key != mark
        {
            slot.show(mark);
        }
        let shown = if notice.mark.is_some() && steps > 1 {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *visibility != shown {
            *visibility = shown;
        }
    }
    let picture = icons
        .as_deref()
        .zip(notice.skill)
        .and_then(|(icons, family)| skill_icon(icons, family));
    for (mut image, mut visibility) in &mut pictures {
        if let Some(picture) = picture
            && image.image != *picture
        {
            image.image = picture.clone();
        }
        // ICON_SHOW_PROGRESS and ICON_HIDE_PROGRESS: a quarter of the way.
        let shown = if picture.is_some() && steps > 1 {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *visibility != shown {
            *visibility = shown;
        }
    }
}
