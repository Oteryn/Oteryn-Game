//! The Tibia Global status bar over the game window (statusBarEnabled, large style): health and
//! mana side by side with "cur/max" centred, then the level, a red XP bar with tick marks and
//! the XP Boost button, then the centred row of condition icons.
use super::{HostOwner, ModalGuard, Skins, source};
use crate::bevy_shell::gameplay_dialogs::popup::context_caption as caption;
use crate::bevy_shell::ui::sheet;
use bevy::{prelude::*, ui_widgets::Activate};

#[path = "top_bar/menu.rs"]
mod menu;

/// The value text of the health (false) or mana (true) bar.
#[derive(Component)]
pub struct BarText(pub bool);
impl BarText {
    pub(super) fn is_mana(&self) -> bool {
        self.0
    }
}
#[derive(Component)]
pub struct BarRoot;
#[derive(Component)]
pub struct BarFill(pub bool);
#[derive(Component)]
pub struct LevelText;
#[derive(Component)]
pub struct WeaponText;
#[derive(Component)]
pub struct XpFill;
/// The chosen skills in rows of two under the experience.
#[derive(Component)]
pub struct SelectedSkills;
/// The place of one skill, by its family.
#[derive(Component)]
pub struct SkillCell(pub usize);
#[derive(Component)]
pub struct SkillText(pub usize);
#[derive(Component)]
pub struct SkillFill(pub usize);

/// The skill families in the order of OTClient's stats bar.
const SKILL_ORDER: [usize; 8] = [0, 4, 2, 5, 1, 6, 3, 7];
/// The height of a row of skills and of the bar in it.
const SKILL_ROW: f32 = 20.;
const SKILL_BAR: f32 = 5.;
#[derive(Component)]
pub(super) struct BarBody;
#[derive(Component)]
pub(super) enum BarLine {
    Vitals,
    Experience,
}

#[derive(Component)]
pub(super) struct VitalTrack;

/// Line heights of the large style (about 27 px for the two lines).
pub(super) const VITAL_HEIGHT: f32 = 14.;
const XP_LINE: f32 = 13.;
const XP_BAR: f32 = 5.;
const BOOST: Vec2 = Vec2::new(50., 13.);
/// The tick marks of the XP bar, one every tenth.
const TICKS: u8 = 9;

/// Spawns the status bar into `parent` and returns the entity the condition row goes into.
pub fn setup(commands: &mut Commands, skins: &Skins, parent: Entity) -> Entity {
    let font = source::font(skins.font.clone(), true);
    let bar = commands
        .spawn((
            BarRoot,
            BarBody,
            sheet::styled(
                "Status bar",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            sheet::background("Status bar"),
        ))
        .observe(menu::open)
        .id();
    let vitals = commands
        .spawn((
            BarLine::Vitals,
            sheet::styled(
                "Status bar vitals",
                Node {
                    width: percent(100.),
                    height: px(VITAL_HEIGHT),
                    ..default()
                },
            ),
        ))
        .id();
    for (mana, color) in [
        (false, Color::srgb_u8(0, 150, 0)),
        (true, Color::srgb_u8(0, 70, 180)),
    ] {
        let track = commands
            .spawn((
                VitalTrack,
                sheet::styled(
                    "status_bar.vital",
                    Node {
                        width: percent(50.),
                        height: percent(100.),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        overflow: Overflow::clip(),
                        ..default()
                    },
                ),
                sheet::border_color("status_bar.vital"),
                sheet::background("status_bar.vital"),
            ))
            .id();
        let fill = commands
            .spawn((
                BarFill(mana),
                sheet::styled(
                    "status_bar.vital.fill",
                    Node {
                        position_type: PositionType::Absolute,
                        width: percent(0.),
                        ..default()
                    },
                ),
                BackgroundColor(color),
                crate::bevy_shell::local_art::skin::Dress::Progress,
                Pickable::IGNORE,
            ))
            .id();
        let text = commands
            .spawn((BarText(mana), source::text("—", font.clone())))
            .try_insert(TextColor(Color::WHITE))
            .id();
        commands.entity(track).add_child(fill);
        if mana {
            let shield = super::shield_bar::spawn(commands, skins);
            commands.entity(track).add_child(shield);
        }
        commands.entity(track).add_child(text);
        commands.entity(vitals).add_child(track);
    }
    let experience = commands
        .spawn((
            BarLine::Experience,
            sheet::styled(
                "Status bar experience",
                Node {
                    width: percent(100.),
                    height: px(XP_LINE),
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
        ))
        .id();
    let level = commands
        .spawn((LevelText, source::text("—", font.clone())))
        .try_insert(TextColor(Color::WHITE))
        .id();
    let weapon = commands
        .spawn((WeaponText, source::text("", font.clone())))
        .id();
    let track = commands
        .spawn((
            sheet::styled(
                "status_bar.xp",
                Node {
                    flex_grow: 1.,
                    height: px(XP_BAR),
                    ..default()
                },
            ),
            sheet::border_color("status_bar.xp"),
            sheet::background("status_bar.xp"),
            Pickable::IGNORE,
        ))
        .id();
    let fill = commands
        .spawn((
            XpFill,
            sheet::styled(
                "Status bar XP fill",
                Node {
                    width: percent(0.),
                    height: percent(100.),
                    ..default()
                },
            ),
            sheet::background("Status bar XP fill"),
            crate::bevy_shell::local_art::skin::Dress::Progress,
            Pickable::IGNORE,
        ))
        .id();
    commands.entity(track).add_child(fill);
    for tick in 1..=TICKS {
        let mark = commands
            .spawn((
                sheet::styled(
                    "XP tick",
                    Node {
                        position_type: PositionType::Absolute,
                        left: percent(f32::from(tick) * 10.),
                        ..default()
                    },
                ),
                sheet::background("XP tick"),
                Pickable::IGNORE,
            ))
            .id();
        commands.entity(track).add_child(mark);
    }
    let boost =
        super::super::art::spawn(commands, &skins.font, "status-xp-boost", "XP Boost", BOOST);
    commands
        .entity(boost)
        .try_insert(bevy::ui_widgets::Button)
        .observe(xp_boost);
    commands
        .entity(experience)
        .add_children(&[level, track, weapon, boost]);
    let conditions = commands
        .spawn(sheet::styled(
            "status_bar.conditions",
            Node {
                width: percent(100.),
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .id();
    let skills = commands
        .spawn((
            SelectedSkills,
            sheet::styled(
                "status_bar.skills",
                Node {
                    display: Display::None,
                    width: percent(100.),
                    flex_wrap: FlexWrap::Wrap,
                    ..default()
                },
            ),
        ))
        .id();
    for family in SKILL_ORDER {
        let cell = skill_cell(commands, &font, family);
        commands.entity(skills).add_child(cell);
    }
    commands
        .entity(bar)
        .add_children(&[vitals, experience, skills, conditions]);
    commands.entity(parent).add_child(bar);
    conditions
}

/// A skill with its level and the bar of its progress.
fn skill_cell(commands: &mut Commands, font: &TextFont, family: usize) -> Entity {
    commands
        .spawn((
            SkillCell(family),
            sheet::styled(
                "status_bar.skill",
                Node {
                    display: Display::None,
                    width: percent(50.),
                    height: px(SKILL_ROW),
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
        ))
        .with_children(|cell| {
            cell.spawn((SkillText(family), source::text("", font.clone())));
            cell.spawn((
                sheet::styled(
                    "status_bar.skill.bar",
                    Node {
                        flex_grow: 1.,
                        height: px(SKILL_BAR),
                        ..default()
                    },
                ),
                sheet::border_color("status_bar.skill.bar"),
                sheet::background("status_bar.skill.bar"),
                Pickable::IGNORE,
                children![(
                    SkillFill(family),
                    sheet::styled(
                        "Status bar skill fill",
                        Node {
                            width: percent(0.),
                            height: percent(100.),
                            ..default()
                        }
                    ),
                    sheet::background("Status bar skill fill"),
                    crate::bevy_shell::local_art::skin::Dress::Progress,
                    Pickable::IGNORE,
                )],
            ));
        })
        .id()
}

/// XP Boost opens the store, where Tibia sells the boost.
fn xp_boost(event: On<Activate>, owner: NonSend<HostOwner>, modal: ModalGuard) {
    if modal.allows(event.entity)
        && !owner.modal_active()
        && let Some(play) = &owner.play
    {
        play.link.store_open_xp_boost();
    }
}

// The three node roles and two text roles are disjoint by their marker components.
#[allow(clippy::type_complexity)]
pub fn project(
    owner: NonSend<HostOwner>,
    shield: Res<super::shield_bar::ManaShield>,
    mut texts: Query<(&mut Text, Option<&BarText>), Or<(With<BarText>, With<LevelText>)>>,
    mut roots: Query<&mut Node, (With<BarRoot>, Without<BarFill>, Without<XpFill>)>,
    mut fills: Query<(&mut Node, Option<&BarFill>), Or<(With<BarFill>, With<XpFill>)>>,
) {
    for mut node in &mut roots {
        let display = if owner.settings.preferences.status_bar_visible {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    let Some(play) = &owner.play else { return };
    let vitals = play.link.actor_vitals();
    let value = |mana: bool| {
        vitals.map(|v| {
            if mana {
                (v.mana, v.max_mana)
            } else {
                (v.health, v.max_health)
            }
        })
    };
    let level = play
        .link
        .skill_progress_panel()
        .complete
        .map(|full| full.level);
    let progress = play.link.skills_widget().level_progress;
    for (mut text, bar) in &mut texts {
        let next = match bar {
            Some(bar) => value(bar.0).map_or_else(
                || "—".into(),
                |(current, maximum)| {
                    let number = format!("{current}/{maximum}");
                    if bar.0 && !super::shield_bar::large(&owner) {
                        shield.after_mana(number)
                    } else {
                        number
                    }
                },
            ),
            None => level.map_or_else(|| "—".into(), |level| level.to_string()),
        };
        if text.0 != next {
            text.0 = next;
        }
    }
    for (mut node, bar) in &mut fills {
        let width = percent(match bar {
            Some(bar) => value(bar.0)
                .filter(|(_, maximum)| *maximum > 0)
                .map_or(0., |(current, maximum)| {
                    current.min(maximum) as f32 / maximum as f32 * 100.
                }),
            None => progress.map_or(0., |value| f32::from(value.min(10000)) / 100.),
        });
        if node.width != width {
            node.width = width;
        }
    }
}

pub(super) fn equipped_weapon(
    owner: NonSend<HostOwner>,
    mut labels: Query<&mut Text, With<WeaponText>>,
    mut observed: Local<(u64, Option<u32>)>,
) {
    if observed.0 != owner.generation() {
        *observed = (owner.generation(), None);
    }
    let progress = owner
        .play
        .as_ref()
        .and_then(|play| play.link.equipped_weapon_progress(&mut observed.1));
    for mut label in &mut labels {
        let next = progress.map_or_else(String::new, |value| {
            format!("{} {value}%", caption("Proficiency", "Biegłość"))
        });
        if label.0 != next {
            label.0 = next;
        }
    }
}

// The markers keep the mutable Node queries disjoint.
#[allow(clippy::type_complexity)]
pub(super) fn project_skills(
    owner: NonSend<HostOwner>,
    region: Option<Res<super::super::StatusBar>>,
    mut nodes: Query<
        &mut Node,
        (
            Without<SelectedSkills>,
            Without<SkillCell>,
            Without<SkillFill>,
        ),
    >,
    mut skills: Query<&mut Node, (With<SelectedSkills>, Without<SkillCell>, Without<SkillFill>)>,
    mut cells: Query<(&SkillCell, &mut Node), Without<SkillFill>>,
    mut texts: Query<(&SkillText, &mut Text)>,
    mut fills: Query<(&SkillFill, &mut Node)>,
) {
    let prefs = &owner.settings.preferences;
    if let Some(region) = region
        && let Ok(mut node) = nodes.get_mut(region.0)
    {
        let display = shown(prefs.status_bar_visible);
        if node.display != display {
            node.display = display;
        }
    }
    let Some(play) = &owner.play else { return };
    let panel = play.link.skill_progress_panel();
    let snapshot = panel
        .complete
        .map(|complete| complete.trained)
        .or(panel.snapshot);
    let chosen: Vec<usize> = SKILL_ORDER
        .into_iter()
        .filter(|family| snapshot.is_some() && prefs.status_bar_skills[*family])
        .collect();
    for mut node in &mut skills {
        let display = shown(!chosen.is_empty());
        if node.display != display {
            node.display = display;
        }
    }
    for (cell, mut node) in &mut cells {
        let display = shown(chosen.contains(&cell.0));
        // The last skill of an odd number has its row for itself.
        let alone = chosen.len() % 2 == 1 && chosen.last() == Some(&cell.0);
        let width = percent(if alone { 100. } else { 50. });
        if node.display != display || node.width != width {
            node.display = display;
            node.width = width;
        }
    }
    for (label, mut text) in &mut texts {
        let next = snapshot
            .as_ref()
            .filter(|_| chosen.contains(&label.0))
            .map_or_else(String::new, |snapshot| {
                let level = match panel.complete {
                    Some(full) => full
                        .current_levels
                        .map_or_else(|| "—".to_owned(), |levels| levels[label.0].to_string()),
                    None => snapshot.skills[label.0].level.to_string(),
                };
                let name = super::skills::skill_caption(
                    oteryn_client_ui::skill_progress::SKILL_LABELS[label.0],
                );
                format!("{name} {level}")
            });
        if text.0 != next {
            text.0 = next;
        }
    }
    for (fill, mut node) in &mut fills {
        let share = snapshot
            .as_ref()
            .map_or(0, |snapshot| snapshot.skills[fill.0].percent.min(10_000));
        let width = percent(f32::from(share) / 100.);
        if node.width != width {
            node.width = width;
        }
    }
}

fn shown(visible: bool) -> Display {
    if visible {
        Display::Flex
    } else {
        Display::None
    }
}

// Track, body and line filters keep their mutable Node queries disjoint.
#[allow(clippy::type_complexity)]
pub(super) fn project_style(
    owner: NonSend<HostOwner>,
    mut bodies: Query<&mut Node, (With<BarBody>, Without<BarLine>, Without<VitalTrack>)>,
    mut lines: Query<(&BarLine, &mut Node), Without<VitalTrack>>,
    mut tracks: Query<&mut Node, With<VitalTrack>>,
) {
    let prefs = &owner.settings.preferences;
    let parallel = matches!(prefs.status_bar_style, 1 | 3);
    let large = matches!(prefs.status_bar_style, 2 | 3);
    let stacked_vitals = prefs.status_bar_style == 3;
    for mut track in &mut tracks {
        let width = percent(if stacked_vitals { 100. } else { 50. });
        let height = percent(if stacked_vitals { 50. } else { 100. });
        if track.width != width || track.height != height {
            track.width = width;
            track.height = height;
        }
    }
    for mut body in &mut bodies {
        let direction = if parallel {
            FlexDirection::Row
        } else {
            FlexDirection::Column
        };
        if body.flex_direction != direction {
            body.flex_direction = direction;
        }
        let wrap = if parallel {
            FlexWrap::Wrap
        } else {
            FlexWrap::NoWrap
        };
        if body.flex_wrap != wrap {
            body.flex_wrap = wrap;
        }
    }
    for (line, mut node) in &mut lines {
        if matches!(line, BarLine::Vitals) {
            let flex_direction = if stacked_vitals {
                FlexDirection::Column
            } else {
                FlexDirection::Row
            };
            if node.flex_direction != flex_direction {
                node.flex_direction = flex_direction;
            }
        }
        let width = if parallel && prefs.status_bar_experience {
            percent(50.)
        } else {
            percent(100.)
        };
        let height = px(match line {
            BarLine::Vitals => {
                if large {
                    27.
                } else {
                    VITAL_HEIGHT
                }
            }
            BarLine::Experience => {
                if large {
                    24.
                } else {
                    XP_LINE
                }
            }
        });
        let display = if matches!(line, BarLine::Experience) && !prefs.status_bar_experience {
            Display::None
        } else {
            Display::Flex
        };
        if node.width != width {
            node.width = width;
        }
        if node.height != height {
            node.height = height;
        }
        if node.display != display {
            node.display = display;
        }
    }
}
