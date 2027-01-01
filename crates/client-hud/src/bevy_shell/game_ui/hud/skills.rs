//! SkillWidgetEntry.qml: right-aligned values and a five-pixel progress line.
use super::*;
use crate::bevy_shell::ui::{sheet, window_tree};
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
        .add_systems(
            PreUpdate,
            follow_layout.run_if(resource_exists::<window_tree::Live>),
        )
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
/// The rows of `skill_resource_values` by the names that they have in the file.
const RESOURCES: [&str; 10] = [
    "xp_rate",
    "xp_boost",
    "hit_points",
    "mana",
    "soul",
    "capacity",
    "speed",
    "food",
    "stamina",
    "offline_training",
];
/// The content of the widget with the edit of the file that it shows.
#[derive(Component)]
struct Content(u64);
static LAYOUT: [&window_tree::Plan; 2] = [&window_tree::SKILLS, &window_tree::SKILLS_ROW];

fn setup(
    mut commands: Commands,
    regions: Res<super::super::GameRegions>,
    skins: Res<Skins>,
    live: Option<Res<window_tree::Live>>,
) {
    let root = content(&mut commands, &skins, live.as_deref());
    commands.entity(regions.skills).add_child(root);
}
/// Builds the content again after an edit of its layout. It runs before the systems that fill it.
fn follow_layout(
    mut commands: Commands,
    skins: Res<Skins>,
    live: Option<Res<window_tree::Live>>,
    shown: Query<(Entity, &Content, &ChildOf)>,
    children: Query<&Children>,
) {
    let edit = window_tree::edits(live.as_deref(), &LAYOUT);
    for (old, _, parent) in shown.iter().filter(|(_, content, _)| content.0 != edit) {
        let index = children
            .get(parent.parent())
            .ok()
            .and_then(|children| children.iter().position(|child| child == old))
            .unwrap_or_default();
        commands.entity(old).despawn();
        let root = content(&mut commands, &skins, live.as_deref());
        commands
            .entity(parent.parent())
            .insert_children(index, &[root]);
    }
}

fn content(commands: &mut Commands, skins: &Skins, live: Option<&window_tree::Live>) -> Entity {
    let (_, tree) = window_tree::SKILLS.tree(live);
    let built = window_tree::build(commands, skins, tree);
    commands
        .entity(built.root)
        .try_insert(Content(window_tree::edits(live, &LAYOUT)));
    for label in &built.labels {
        commands.entity(*label).try_insert(SkillColumn);
    }
    // The level and experience rows; hovering them shows the XP estimate tooltip.
    commands.entity(built.slot("header").entity).try_insert((
        Header,
        // The skills menu opens here; the window's own menu would cover it.
        crate::bevy_shell::ui::window_layout::ContentMenu,
        Hovered::default(),
        Pickable::default(),
    ));
    for (index, name) in ["level.value", "experience.value"].into_iter().enumerate() {
        commands
            .entity(built.slot(name).entity)
            .try_insert(Base(index));
    }
    let red = BackgroundColor(Color::srgb_u8(198, 40, 35));
    commands
        .entity(built.slot("level").entity)
        .try_insert(HeadRow(SkillsBar::Level));
    let (track, fill) = progress(commands);
    commands.entity(fill).try_insert((LevelFill, red));
    commands
        .entity(track)
        .try_insert(HeadTrack(SkillsBar::Level));
    built.put(commands, "level.bar", &[track]);
    for (index, name) in RESOURCES.into_iter().enumerate() {
        commands
            .entity(built.slot(&format!("{name}.value")).entity)
            .try_insert(ResourceValue(index));
        commands
            .entity(built.slot(name).entity)
            .try_insert(ResourceRow(index))
            .entry::<Node>()
            .and_modify(|mut node| node.display = Display::None);
    }
    for (name, bar) in [
        ("stamina", SkillsBar::Stamina),
        ("offline_training", SkillsBar::OfflineTraining),
    ] {
        let (track, fill) = progress(commands);
        if bar == SkillsBar::Stamina {
            commands
                .entity(fill)
                .try_insert((StaminaFill, BackgroundColor(stamina_colour(42 * 60, true))));
        } else {
            commands.entity(fill).try_insert((OfflineFill, red));
        }
        commands.entity(track).try_insert(HeadTrack(bar));
        built.put(commands, &format!("{name}.bar"), &[track]);
        // The pointer on the row reads its own tooltip.
        commands
            .entity(built.slot(name).entity)
            .try_insert((HeadRow(bar), Hovered::default()));
    }
    let (_, row) = window_tree::SKILLS_ROW.tree(live);
    let slots: [Entity; 8] = std::array::from_fn(|index| trained_row(commands, skins, row, index));
    built.put(commands, "skills", &slots);
    built.root
}
/// One of the eight rows of the trained skills.
fn trained_row(
    commands: &mut Commands,
    skins: &Skins,
    tree: &window_tree::Item,
    index: usize,
) -> Entity {
    let built = window_tree::build(commands, skins, tree);
    commands
        .entity(built.root)
        .try_insert((
            Slot(index),
            crate::bevy_shell::ui::window_layout::ContentMenu,
            Hovered::default(),
        ))
        .entry::<Node>()
        .and_modify(|mut node| node.display = Display::None);
    for label in &built.labels {
        commands.entity(*label).try_insert(SkillColumn);
    }
    commands
        .entity(built.slot("label").entity)
        .try_insert(Label(index));
    commands
        .entity(built.slot("value").entity)
        .try_insert(Value(index));
    let (track, fill) = progress(commands);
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
    built.put(commands, "bar", &[track]);
    built.root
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
    mut rows: Query<(Ref<ResourceRow>, &mut Node)>,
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
    // The rows of an edited layout are empty.
    if rows.iter().any(|(row, _)| row.is_added()) {
        *last = None;
    }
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
