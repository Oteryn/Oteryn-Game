//! SkillWidgetEntry.qml: right-aligned values and a five-pixel progress line.
use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::picking::hover::Hovered;
#[path = "skills_interaction.rs"]
mod interaction;
use crate::play::feature_0274_loyalty_skills::view::{SkillsBar, SkillsNumbers};

#[cfg(feature = "live-ui")]
use crate::bevy_shell::preview_mode::Preview;

// Project local example data through the same skill preferences as server snapshots.
// Never publish it to the play mailbox or alter an admitted character.
#[cfg(feature = "live-ui")]
pub fn preview_panel() -> oteryn_client_ui::skill_progress::SkillProgressPanel {
    use oteryn_session::{
        skill_display::SkillDisplay,
        skill_progress::{SkillProgress, SkillProgressSnapshot},
    };
    let levels: [u16; 8] = [0, 10, 10, 10, 10, 10, 10, 10];
    let trained = SkillProgressSnapshot {
        skills: std::array::from_fn(|i| {
            let progress: u16 = [25, 75, 33, 90, 10, 60, 45, 80][i];
            SkillProgress {
                level: levels[i],
                progress: u64::from(progress),
                required: 100,
                percent: progress * 100,
            }
        }),
    };
    oteryn_client_ui::skill_progress::SkillProgressPanel {
        selected: true,
        complete_selected: true,
        complete: Some(SkillDisplay {
            trained,
            level: 1,
            loyalty_levels: levels,
            current_levels: Some(levels.map(u32::from)),
            ..default()
        }),
        snapshot: Some(trained),
        ..default()
    }
}

#[cfg(feature = "live-ui")]
pub fn preview_resources() -> [Option<i64>; 9] {
    // XP rate (hundredths), boost, HP, MP, soul, capacity, speed, food (ms), stamina (min).
    [20_000, 0, 155, 60, 100, 400, 110, 0, 42 * 60].map(Some)
}

#[derive(Component)]
pub struct Header;
/// The value of the level (0) or experience (1) row.
#[derive(Component)]
pub struct Base(pub usize);
/// The level or stamina row: a click hides or shows its bar.
#[derive(Component, Clone, Copy)]
pub struct HeadRow(pub SkillsBar);
/// The bar under the level or stamina row.
#[derive(Component, Clone, Copy)]
pub struct HeadTrack(pub SkillsBar);
#[derive(Component)]
pub struct LevelFill;
#[derive(Component)]
pub struct Label(pub usize);
#[derive(Component)]
pub struct Value(pub usize);
#[derive(Component)]
pub struct Slot(pub usize);
#[derive(Component)]
pub struct Track(pub usize);
#[derive(Component)]
pub struct Fill(pub usize);
#[derive(Component)]
struct SkillIcon(usize);
use crate::bevy_shell::game_ui::{
    art::{LocalIcons, skill_icon},
    shared::grouped,
};
pub fn skill_color(family: u8) -> Color {
    if family == 0 {
        Color::srgb_u8(255, 0, 0)
    } else {
        Color::srgb_u8(0, 255, 0)
    }
}
pub fn install(app: &mut App) {
    interaction::install(app);
    app.add_systems(Update, (resources.after(project), fit_columns))
        .add_systems(Startup, setup.after(super::setup))
        .add_systems(Update, project.after(super::project));
}
pub(super) fn skill_caption(label: &'static str) -> &'static str {
    use oteryn_client_ui::localization::{Language, current, tr};
    if current() != Language::Pl {
        return tr(label);
    }
    match label {
        "Level" => "Poziom",
        "Experience" => "Doświadczenie",
        "XP Gain Rate" => "Tempo PD",
        "XP Boost" => "Premia PD",
        "Hit Points" => "Punkty uderzeń",
        "Mana" => "Mana",
        "Soul Points" => "Punkty duszy",
        "Capacity" => "Udźwig",
        "Speed" => "Prędkość",
        "Food" => "Jedzenie",
        "Stamina" => "Wytrzymałość",
        "Offline Training" => "Trening offline",
        "Unlimited" => "Bez limitu",
        "Magic" => "Poziom magiczny",
        "Fist" => "Walka wręcz",
        "Club" => "Walka obuchem",
        "Sword" => "Atak mieczem",
        "Axe" => "Topór",
        "Distance" => "Dystans",
        "Shielding" => "Tarcza",
        "Fishing" => "Wędkarstwo",
        "Attack Value" => "Wartość ataku",
        "Converted Damage" => "Zamienione obrażenia",
        "Converted Element" => "Żywioł zamiany",
        "Defence Value" => "Wartość obrony",
        "Armor Value" => "Wartość pancerza",
        "Mitigation" => "Redukcja obrażeń",
        "Critical Chance" => "Szansa na cios krytyczny",
        "Critical Damage" => "Obrażenia krytyczne",
        "Life Leech" => "Kradzież życia",
        "Mana Leech" => "Kradzież many",
        _ => tr(label),
    }
}
fn setup(mut commands: Commands, regions: Res<super::super::GameRegions>, skins: Res<Skins>) {
    let mut font = source::font(skins.font.clone(), false);
    font.font_size = bevy::text::FontSize::Px(11.);
    font.font_smoothing = bevy::text::FontSmoothing::AntiAliased;
    // The title bar already supplies the upper inset.
    let root = commands
        .spawn(sheet::styled(
            "skills.content",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    // The level and experience rows; hovering them shows the XP estimate tooltip.
    let header = commands
        .spawn((
            Header,
            // The skills menu opens here; the window's own menu would cover it.
            crate::bevy_shell::ui::window_layout::ContentMenu,
            Hovered::default(),
            Pickable::default(),
            sheet::styled(
                "Skills base",
                Node {
                    width: percent(100.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    for (index, caption) in ["Level", "Experience"].into_iter().enumerate() {
        let line = row_line(&mut commands);
        let label = commands
            .spawn(source::text(skill_caption(caption), font.clone()))
            .id();
        let value = commands
            .spawn((Base(index), source::text("", font.clone())))
            .id();
        populate_line(&mut commands, line, label, value);
        if index == 0 {
            let (track, fill) = progress(&mut commands);
            commands
                .entity(fill)
                .try_insert((LevelFill, BackgroundColor(Color::srgb_u8(198, 40, 35))));
            commands
                .entity(track)
                .try_insert(HeadTrack(SkillsBar::Level));
            let row = commands
                .spawn((
                    HeadRow(SkillsBar::Level),
                    sheet::styled(
                        "skills.head",
                        Node {
                            width: percent(100.),
                            flex_direction: FlexDirection::Column,
                            ..default()
                        },
                    ),
                ))
                .add_children(&[line, track])
                .id();
            commands.entity(header).add_child(row);
        } else {
            commands.entity(header).add_child(line);
        }
    }
    for (index, caption) in [
        "XP Gain Rate",
        "XP Boost",
        "Hit Points",
        "Mana",
        "Soul Points",
        "Capacity",
        "Speed",
        "Food",
        "Stamina",
        "Offline Training",
    ]
    .into_iter()
    .enumerate()
    {
        let line = row_line(&mut commands);
        let label = commands
            .spawn(source::text(skill_caption(caption), font.clone()))
            .id();
        let value = commands
            .spawn((ResourceValue(index), source::text("", font.clone())))
            .id();
        let container = commands
            .spawn((
                ResourceRow(index),
                sheet::styled(
                    "skills.resource",
                    Node {
                        display: Display::None,
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ),
            ))
            .id();
        populate_line(&mut commands, line, label, value);
        commands.entity(container).add_child(line);
        let bar = match index {
            8 => Some(SkillsBar::Stamina),
            OFFLINE => Some(SkillsBar::OfflineTraining),
            _ => None,
        };
        if let Some(bar) = bar {
            let (track, fill) = progress(&mut commands);
            if bar == SkillsBar::Stamina {
                commands
                    .entity(fill)
                    .try_insert((StaminaFill, BackgroundColor(stamina_colour(42 * 60, true))));
            } else {
                commands
                    .entity(fill)
                    .try_insert((OfflineFill, BackgroundColor(Color::srgb_u8(198, 40, 35))));
            }
            commands.entity(track).try_insert(HeadTrack(bar));
            // The pointer on the row reads its own tooltip.
            commands
                .entity(container)
                .try_insert((HeadRow(bar), Hovered::default()))
                .add_child(track);
        }
        commands.entity(header).add_child(container);
    }
    commands.entity(root).add_child(header);
    for index in 0..8 {
        let slot = commands
            .spawn((
                Slot(index),
                crate::bevy_shell::ui::window_layout::ContentMenu,
                Hovered::default(),
                sheet::styled(
                    "skills.slot",
                    Node {
                        width: percent(100.),
                        flex_direction: FlexDirection::Column,
                        display: Display::None,
                        ..default()
                    },
                ),
            ))
            .id();
        let line = row_line(&mut commands);
        let label = commands
            .spawn((Label(index), source::text("", font.clone())))
            .id();
        let value = commands
            .spawn((Value(index), source::text("", font.clone())))
            .id();
        let (track, fill) = progress(&mut commands);
        let icon = commands
            .spawn((
                SkillIcon(index),
                ImageNode::default(),
                sheet::styled(
                    "skills.icon",
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(-15.),
                        top: px(-3.),
                        ..default()
                    },
                ),
                Pickable::IGNORE,
            ))
            .id();
        commands
            .entity(track)
            .try_insert(Track(index))
            .add_child(icon);
        commands.entity(fill).try_insert(Fill(index));
        populate_line(&mut commands, line, label, value);
        commands.entity(slot).add_children(&[line, track]);
        commands.entity(root).add_child(slot);
    }
    commands.entity(regions.skills).add_child(root);
}
#[derive(Component)]
struct SkillColumn;

fn populate_line(commands: &mut Commands, line: Entity, label: Entity, value: Entity) {
    commands
        .entity(label)
        .try_insert((SkillColumn, sheet::styled("skills.label", Node::default())));
    commands.entity(value).try_insert((
        SkillColumn,
        sheet::styled(
            "skills.value",
            Node {
                max_width: percent(65.),
                flex_shrink: 0.,
                ..default()
            },
        ),
    ));
    commands.entity(line).add_children(&[label, value]);
}

// Both widths are physical pixels. Preserve natural glyph size whenever it fits.
// Pin the left edge so scaling cannot shift labels into the adjacent value.
pub fn fit_width(width: f32, text: f32) -> UiTransform {
    if !width.is_finite() || !text.is_finite() || width <= 0. || text <= width {
        return UiTransform::IDENTITY;
    }
    let factor = width / text;
    let mut transform = UiTransform::from_scale(Vec2::new(factor, 1.));
    transform.translation.x = percent((factor - 1.) * 50.);
    transform
}

#[allow(clippy::type_complexity)]
fn fit_columns(
    mut columns: Query<
        (&ComputedNode, &bevy::text::TextLayoutInfo, &mut UiTransform),
        (
            With<SkillColumn>,
            Or<(Changed<ComputedNode>, Changed<bevy::text::TextLayoutInfo>)>,
        ),
    >,
) {
    for (node, layout, mut transform) in &mut columns {
        let next = fit_width(node.size().x, layout.size.x);
        if *transform != next {
            *transform = next;
        }
    }
}

/// SkillWidgetEntry.qml: one 15 px label/value line.
fn row_line(commands: &mut Commands) -> Entity {
    commands
        .spawn(sheet::styled(
            "skills.row",
            Node {
                width: percent(100.),
                height: px(ROW_HEIGHT),
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::Center,
                overflow: Overflow::clip(),
                ..default()
            },
        ))
        .id()
}
/// The five-pixel progress line under a row and its fill.
pub fn progress(commands: &mut Commands) -> (Entity, Entity) {
    let track = commands
        .spawn((
            sheet::styled(
                "skills.progress",
                Node {
                    width: percent(100.),
                    margin: UiRect::bottom(px(1.)),
                    ..default()
                },
            ),
            sheet::border_color("skills.progress"),
            Pickable::IGNORE,
        ))
        .id();
    let fill = commands
        .spawn((
            sheet::styled(
                "skills.progress.fill",
                Node {
                    width: percent(0.),
                    height: percent(100.),
                    ..default()
                },
            ),
            BackgroundColor(Color::WHITE),
            crate::bevy_shell::local_art::skin::Dress::Progress,
            Pickable::IGNORE,
        ))
        .id();
    commands.entity(track).add_child(fill);
    (track, fill)
}
/// Tibia Global skill row height.
const ROW_HEIGHT: f32 = 15.;
// Queries combine the three node roles and three text roles without aliasing mutable access.
#[allow(clippy::type_complexity)]
fn project(
    owner: NonSend<HostOwner>,
    #[cfg(feature = "live-ui")] preview: Option<Res<Preview>>,
    mut text: Query<
        (
            &mut Text,
            &mut TextColor,
            Option<&Base>,
            Option<&Label>,
            Option<&Value>,
        ),
        Or<(With<Base>, With<Label>, With<Value>)>,
    >,
    icons: Option<Res<LocalIcons>>,
    mut pictures: Query<(&SkillIcon, &mut ImageNode)>,
    mut nodes: Query<
        (
            &mut Node,
            Option<&Slot>,
            Option<&Track>,
            Option<&Fill>,
            Has<LevelFill>,
            Option<&HeadTrack>,
            Option<&mut BackgroundColor>,
        ),
        Or<(
            With<Slot>,
            With<Track>,
            With<Fill>,
            With<LevelFill>,
            With<HeadTrack>,
        )>,
    >,
) {
    let Some(play) = &owner.play else { return };
    let layout = &owner.settings.preferences.skills_layout;
    let live = || {
        (
            play.link.skills_widget(),
            play.link.skill_progress_panel().complete,
        )
    };
    #[cfg(feature = "live-ui")]
    let (widget, complete) = if preview.is_some() {
        let panel = preview_panel();
        (layout.project(&panel, &default()), panel.complete)
    } else {
        live()
    };
    #[cfg(not(feature = "live-ui"))]
    let (widget, complete) = live();
    for (mut text, mut tint, base, label, value) in &mut text {
        if let Some(slot) = value {
            let color = widget.rows.get(slot.0).map_or(source::TEXT_COLOR, |row| {
                let trained = u32::from(row.trained);
                let loyalty = row.loyalty.map(u32::from);
                match layout.numbers {
                    SkillsNumbers::Trained => source::TEXT_COLOR,
                    SkillsNumbers::Loyalty => modifier_tint(trained, loyalty),
                    SkillsNumbers::Current | SkillsNumbers::All => {
                        modifier_tint(loyalty.unwrap_or(trained), row.current)
                    }
                }
            });
            if tint.0 != color {
                tint.0 = color;
            }
        }
        let next = if let Some(base) = base {
            complete.as_ref().map_or_else(
                || "—".to_owned(),
                |full| {
                    if base.0 == 0 {
                        full.level.to_string()
                    } else {
                        grouped(full.experience)
                    }
                },
            )
        } else if let Some(label) = label {
            widget
                .rows
                .get(label.0)
                .and_then(|row| {
                    oteryn_client_ui::skill_progress::SKILL_LABELS.get(usize::from(row.family))
                })
                .copied()
                .map(skill_caption)
                .unwrap_or("")
                .into()
        } else if let Some(value) = value {
            widget
                .rows
                .get(value.0)
                .map(|row| {
                    let loyalty = row
                        .loyalty
                        .map_or_else(|| "—".into(), |value| value.to_string());
                    let current = row
                        .current
                        .map_or_else(|| "—".into(), |value| value.to_string());
                    match layout.numbers {
                        SkillsNumbers::All
                            if row.loyalty == Some(row.trained)
                                && row.current == Some(u32::from(row.trained)) =>
                        {
                            row.trained.to_string()
                        }
                        SkillsNumbers::All => format!("{} / {loyalty} / {current}", row.trained),
                        SkillsNumbers::Trained => row.trained.to_string(),
                        SkillsNumbers::Loyalty => loyalty,
                        SkillsNumbers::Current => current,
                    }
                })
                .unwrap_or_default()
        } else {
            String::new()
        };
        if text.0 != next {
            text.0 = next;
        }
    }
    let picture = |index: usize| {
        let row = widget.rows.get(index)?;
        skill_icon(icons.as_deref()?, row.family)
    };
    for (index, mut image) in &mut pictures {
        let handle = picture(index.0).cloned().unwrap_or_default();
        let tint = if picture(index.0).is_some() {
            Color::WHITE
        } else {
            Color::NONE
        };
        if image.image != handle || image.color != tint {
            image.image = handle;
            image.color = tint;
        }
    }
    for (mut node, slot, track, fill, level, head, background) in &mut nodes {
        if let Some(head) = head {
            let display = if layout.bar_shown(head.0) {
                Display::Flex
            } else {
                Display::None
            };
            if node.display != display {
                node.display = display;
            }
        } else if level {
            let width = percent(
                widget
                    .level_progress
                    .map_or(0., |value| f32::from(value.min(10000)) / 100.),
            );
            if node.width != width {
                node.width = width;
            }
        } else if let Some(slot) = slot {
            let display = if widget.rows.get(slot.0).is_some() {
                Display::Flex
            } else {
                Display::None
            };
            if node.display != display {
                node.display = display;
            }
        } else if let Some(track) = track {
            let (margin, width) = if picture(track.0).is_some() {
                (px(15.), Val::Auto)
            } else {
                (px(0.), percent(100.))
            };
            if node.margin.left != margin || node.width != width {
                node.margin.left = margin;
                node.width = width;
            }
            let display = if widget.rows.get(track.0).is_some_and(|row| {
                row.progress.is_some() && layout.bar_shown(SkillsBar::Skill(row.family))
            }) {
                Display::Flex
            } else {
                Display::None
            };
            if node.display != display {
                node.display = display;
            }
        } else if let Some(fill) = fill {
            if let (Some(mut color), Some(row)) = (background, widget.rows.get(fill.0)) {
                color.set_if_neq(BackgroundColor(skill_color(row.family)));
            }
            let width = percent(
                widget
                    .rows
                    .get(fill.0)
                    .and_then(|row| row.progress)
                    .map_or(0., |value| f32::from(value.min(10000)) / 100.),
            );
            if node.width != width {
                node.width = width;
            }
        }
    }
}

#[derive(Component)]
pub struct ResourceRow(pub usize);
#[derive(Component)]
pub struct ResourceValue(pub usize);
#[derive(Component)]
pub struct StaminaFill;
#[derive(Component)]
struct OfflineFill;

/// The offline training row follows the nine of `skill_resource_values`.
const OFFLINE: usize = 9;
/// `onOfflineTrainingChange` of skills.lua: a full bar is twelve hours.
const OFFLINE_FULL: i64 = 12 * 60;

pub fn resource_text(index: usize, value: i64) -> String {
    match index {
        0 => format!("{}.{:02}%", value / 100, value % 100),
        1 => format!("{value}%"),
        7 if value == -1 => skill_caption("Unlimited").into(),
        7 => {
            let seconds = (value.max(0) + 999) / 1000;
            if seconds >= 3600 {
                format!(
                    "{}:{:02}:{:02}",
                    seconds / 3600,
                    seconds % 3600 / 60,
                    seconds % 60
                )
            } else {
                format!("{}:{:02}", seconds / 60, seconds % 60)
            }
        }
        8 | OFFLINE => format!("{}:{:02}", value / 60, value % 60),
        _ => value.to_string(),
    }
}

/// The red of `checkAlert` in modules/game_skills/skills.lua.
const ALERT: Color = Color::srgb_u8(178, 34, 34);

/// The colours of updateExperienceRate in modules/game_skills/skills.lua, for a rate in
/// hundredths of a percent.
fn rate_colour(rate: i64) -> Color {
    match rate {
        ..=0 => Color::srgb_u8(0xff, 0x4a, 0x4a),
        1..10_000 => Color::srgb_u8(0xff, 0x94, 0x29),
        10_000 => Color::WHITE,
        _ => Color::srgb_u8(0, 0xcc, 0),
    }
}

/// The bands of onStaminaChange in modules/game_skills/skills.lua of the reference client. Here
/// the bonus of a Premium account starts above 39 hours, and only that account has the full green.
fn stamina_colour(minutes: i64, premium: bool) -> Color {
    match minutes {
        2341.. if premium => Color::srgb_u8(48, 170, 54),
        2341.. => Color::srgb_u8(0x89, 0xf0, 0x13),
        841..=2340 => Color::srgb_u8(255, 140, 0),
        1..=840 => Color::srgb_u8(255, 0, 0),
        _ => Color::BLACK,
    }
}

/// The values shown last, their alerts and whether the stamina gives the Premium bonus.
type ShownResources = ([Option<i64>; 10], [bool; 9], bool);

type IsFill = (
    Or<(With<StaminaFill>, With<OfflineFill>)>,
    Without<ResourceRow>,
);
fn resources(
    owner: NonSend<HostOwner>,
    #[cfg(feature = "live-ui")] preview: Option<Res<Preview>>,
    mut last: Local<Option<ShownResources>>,
    mut rows: Query<(&ResourceRow, &mut Node)>,
    mut values: Query<(&ResourceValue, &mut Text, &mut TextColor)>,
    mut fills: Query<(&mut Node, Has<StaminaFill>), IsFill>,
    mut stamina_tint: Query<&mut BackgroundColor, With<StaminaFill>>,
) {
    let Some(play) = &owner.play else {
        *last = None;
        return;
    };
    let live = || {
        (
            play.link.skill_resource_values(),
            play.link.offline_training_minutes().map(i64::from),
        )
    };
    #[cfg(feature = "live-ui")]
    let (known, offline) = if preview.is_some() {
        (preview_resources(), Some(OFFLINE_FULL))
    } else {
        live()
    };
    #[cfg(not(feature = "live-ui"))]
    let (known, offline) = live();
    let next: [Option<i64>; 10] =
        std::array::from_fn(|index| known.get(index).copied().unwrap_or(offline));
    let alerts = play.link.skill_resource_alerts();
    let premium = play.link.own_stamina_rate() == Some(150);
    if *last == Some((next, alerts, premium)) {
        return;
    }
    for (row, mut node) in &mut rows {
        let display = if next[row.0].is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    for (row, mut text, mut tint) in &mut values {
        if last.is_none_or(|(old, ..)| old[row.0] != next[row.0]) {
            text.0 = next[row.0]
                .map(|value| resource_text(row.0, value))
                .unwrap_or_default();
        }
        tint.set_if_neq(TextColor(match (row.0, next[0]) {
            (0, Some(rate)) => rate_colour(rate),
            _ if alerts.get(row.0) == Some(&true) => ALERT,
            _ => source::TEXT_COLOR,
        }));
    }
    for (mut node, stamina) in &mut fills {
        let (minutes, full) = if stamina {
            (next[8], 42 * 60)
        } else {
            (next[OFFLINE], OFFLINE_FULL)
        };
        let width = percent(100. * minutes.unwrap_or(0).clamp(0, full) as f32 / full as f32);
        if node.width != width {
            node.width = width;
        }
    }
    if let Some(minutes) = next[8] {
        for mut tint in &mut stamina_tint {
            tint.set_if_neq(BackgroundColor(stamina_colour(minutes, premium)));
        }
    }
    *last = Some((next, alerts, premium));
}

fn modifier_tint(base: u32, current: Option<u32>) -> Color {
    match current {
        Some(0) if base > 0 => Color::srgb_u8(211, 60, 60),
        Some(n) if n > base => Color::srgb_u8(68, 173, 37),
        Some(n) if n < base => Color::srgb_u8(255, 152, 84),
        _ => source::TEXT_COLOR,
    }
}

#[test]
fn skill_modifier_tint_distinguishes_zero_from_missing() {
    assert_eq!(modifier_tint(10, None), source::TEXT_COLOR);
    assert_eq!(modifier_tint(10, Some(10)), source::TEXT_COLOR);
    assert_ne!(modifier_tint(10, Some(0)), modifier_tint(10, Some(8)));
    assert_ne!(modifier_tint(10, Some(11)), modifier_tint(10, Some(8)));
}

#[test]
fn a_reduced_experience_rate_is_not_green() {
    assert_eq!(rate_colour(0), Color::srgb_u8(0xff, 0x4a, 0x4a));
    assert_eq!(rate_colour(5_000), Color::srgb_u8(0xff, 0x94, 0x29));
    assert_eq!(rate_colour(10_000), Color::WHITE);
    assert_eq!(rate_colour(10_001), Color::srgb_u8(0, 0xcc, 0));
}

#[test]
fn only_a_premium_stamina_bonus_has_the_full_green() {
    assert_ne!(stamina_colour(2341, true), stamina_colour(2341, false));
    assert_eq!(stamina_colour(2340, true), stamina_colour(841, false));
}
