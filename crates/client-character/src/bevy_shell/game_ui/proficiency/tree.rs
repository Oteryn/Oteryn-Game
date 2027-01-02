//! The right column: the levels as stars, the progress to mastery, the perks of each level and
//! what the chosen ones do.
use super::{
    art,
    shell::{DARK, boxed, group, hover, label, metal, star},
    weapons::mastered,
    wording::{grouped, perk},
    *,
};
use crate::bevy_shell::{game_ui::spell_art, ui::sheet};
use bevy::{picking::hover::Hovered, ui::Checked};
use oteryn_client_ui::weapon_proficiency::mastery_target;

/// OTClient's tree has seven columns.
const LEVELS: usize = 7;
/// The highest rank of a shaped perk.
const RANKS: usize = 10;
const EDGE: Color = Color::srgb_u8(96, 96, 96);
const BAR: Color = Color::srgb_u8(54, 112, 60);
const LOCK: Color = Color::srgb_u8(128, 128, 128);
/// Over the picture of a perk that is not picked.
const DIM: Color = Color::srgb_u8(110, 110, 110);

#[derive(PartialEq)]
struct Progress {
    experience: u32,
    /// The experience that ends each level.
    goals: Vec<u32>,
    mastery: u32,
    mastered: bool,
}
#[derive(PartialEq)]
struct Level {
    unlocked: bool,
    selected: Option<usize>,
    perks: Vec<String>,
    /// The rank of the slot that shapes the picked perk.
    rank: Option<u8>,
}
pub(super) struct Tree {
    stars: Region<Option<Progress>>,
    /// How far each column is filled, in percent.
    fills: Region<Vec<u32>>,
    perks: Region<Vec<Level>>,
    warning: Region<bool>,
    details: Region<Vec<Level>>,
}

pub(super) fn build(commands: &mut Commands, skins: &Skins, parent: Entity) -> Tree {
    let stars = group(commands, parent, sheet::named("proficiency.levels"));
    let area = boxed(commands, skins, parent, sheet::named("proficiency.perks"));
    let layer = |commands: &mut Commands, height: Val| {
        group(
            commands,
            area,
            sheet::styled(
                "proficiency.perks.layer",
                Node {
                    height,
                    ..default()
                },
            ),
        )
    };
    let fills = layer(commands, percent(100.));
    let perks = layer(commands, percent(100.));
    let warning = layer(commands, px(19.));
    commands
        .entity(area)
        .try_insert(Name::new("proficiency.perks"));
    let details = group(commands, parent, sheet::named("proficiency.details"));
    commands
        .entity(details)
        .try_insert(Name::new("proficiency.details"));
    commands
        .entity(stars)
        .try_insert(Name::new("proficiency.levels"));
    Tree {
        stars: Region::new(stars),
        fills: Region::new(fills),
        perks: Region::new(perks),
        warning: Region::new(warning),
        details: Region::new(details),
    }
}

/// How much of the level that ends at `goals[index]` is done, in percent.
fn filled(experience: u32, goals: &[u32], index: usize) -> u32 {
    let from = index
        .checked_sub(1)
        .and_then(|last| goals.get(last))
        .copied()
        .unwrap_or_default();
    let Some(goal) = goals.get(index).copied().filter(|goal| *goal > from) else {
        return 0;
    };
    let done = u64::from(experience.clamp(from, goal) - from);
    (done * 100 / u64::from(goal - from)) as u32
}
/// The levels of the chosen weapon; a shaped perk does what its slot made of it.
fn levels(panel: &WeaponProficiencyPanel) -> Vec<Level> {
    let Some(entry) = panel.weapon_entry() else {
        return Vec::new();
    };
    let mut levels: Vec<_> = entry
        .levels
        .iter()
        .zip(entry.thresholds)
        .take(LEVELS)
        .map(|(level, threshold)| Level {
            unlocked: entry.experience >= threshold,
            selected: level.selected.map(usize::from),
            perks: level.perks.clone(),
            rank: None,
        })
        .collect();
    for slot in shaping::shaped(panel)
        .into_iter()
        .flat_map(|s| s.slots.iter().flatten())
    {
        if let Some(level) = levels.get_mut(usize::from(slot.level))
            && let Some(perk) = level.selected.and_then(|index| level.perks.get_mut(index))
        {
            perk.clone_from(&slot.current);
            level.rank = Some(slot.rank);
        }
    }
    levels
}

impl Tree {
    pub fn show(&mut self, commands: &mut Commands, draw: &Draw) {
        let skins = draw.skins;
        let entry = draw.panel.weapon_entry();
        let progress = entry.map(|entry| Progress {
            experience: entry.experience,
            goals: entry
                .thresholds
                .iter()
                .copied()
                .take(entry.levels.len().min(LEVELS))
                .collect(),
            mastery: mastery_target(entry),
            mastered: mastered(entry),
        });
        let fills = progress.as_ref().map_or_else(Vec::new, |progress| {
            (0..progress.goals.len())
                .map(|index| filled(progress.experience, &progress.goals, index))
                .collect()
        });
        let place = self.stars.entity;
        self.stars.show(commands, progress, |commands, progress| {
            if let Some(progress) = progress {
                bars(commands, skins, place, progress);
            }
        });
        let place = self.fills.entity;
        self.fills.show(commands, fills, |commands, fills| {
            for share in fills {
                let column = commands
                    .spawn((
                        sheet::named("proficiency.level"),
                        sheet::background("proficiency.level"),
                        sheet::border_color("proficiency.level"),
                        ChildOf(place),
                    ))
                    .id();
                commands.spawn((
                    sheet::styled(
                        "proficiency.level.reached",
                        Node {
                            width: percent(*share as f32),
                            ..default()
                        },
                    ),
                    sheet::background("proficiency.level.reached"),
                    ChildOf(column),
                ));
            }
            rest(commands, place, UiRect::ZERO);
        });
        let place = self.perks.entity;
        let next = levels(draw.panel);
        self.perks.show(commands, next, |commands, levels| {
            for (level, data) in levels.iter().enumerate() {
                column(commands, skins, place, level, data);
            }
        });
        let place = self.details.entity;
        let next = levels(draw.panel);
        self.details.show(commands, next, |commands, levels| {
            for (index, level) in levels.iter().enumerate() {
                detail(commands, skins, place, index, level);
            }
            if levels.len() < LEVELS {
                let mut border = px(1.).all();
                if !levels.is_empty() {
                    border.left = px(0.);
                }
                rest(commands, place, border);
            }
        });
        let place = self.warning.entity;
        let warned = entry.is_some() && draw.state.filters.usable == Some(false);
        self.warning.show(commands, warned, |commands, warned| {
            if *warned {
                warning(commands, skins, place);
            }
        });
    }
}

/// The undivided field right of the last level of a weapon with fewer levels than columns.
fn rest(commands: &mut Commands, parent: Entity, border: UiRect) {
    commands.spawn((
        sheet::styled(
            "proficiency.rest",
            Node {
                border,
                ..default()
            },
        ),
        sheet::background("proficiency.rest"),
        sheet::border_color("proficiency.rest"),
        ChildOf(parent),
    ));
}

fn bars(commands: &mut Commands, skins: &Skins, parent: Entity, progress: &Progress) {
    let row = group(commands, parent, sheet::named("proficiency.bars"));
    for (index, goal) in progress.goals.iter().enumerate() {
        let cell = group(commands, row, sheet::named("proficiency.bar"));
        let color = if progress.experience >= *goal {
            metal(progress.mastered)
        } else {
            DARK
        };
        let share = filled(progress.experience, &progress.goals, index);
        let bar = parts::progress(commands, skins, cell, (share.into(), 100), "", BAR);
        parts::progress_art(commands, bar, art::LEVEL_BAR);
        tall(commands, bar, 20.);
        // The star of the level lies in the middle of its bar.
        let over = group(commands, cell, sheet::named("proficiency.bar.star"));
        commands
            .entity(over)
            .try_insert(bevy::picking::Pickable::IGNORE);
        star(commands, over, 12., color);
        hover(
            commands,
            bar,
            format!("{} / {}", grouped(progress.experience), grouped(*goal)),
        );
    }
    if progress.goals.len() < LEVELS {
        rest(commands, row, px(1.).all());
    }
    let total = (progress.experience.into(), progress.mastery.into());
    let bar = parts::progress(commands, skins, parent, total, "", BAR);
    parts::progress_art(commands, bar, art::MASTERY_BAR);
    tall(commands, bar, 14.);
    hover(
        commands,
        bar,
        format!(
            "{} / {}",
            grouped(progress.experience),
            grouped(progress.mastery)
        ),
    );
}

fn tall(commands: &mut Commands, bar: Entity, height: f32) {
    commands
        .entity(bar)
        .entry::<Node>()
        .and_modify(move |mut node| node.height = px(height));
}

fn column(commands: &mut Commands, skins: &Skins, parent: Entity, level: usize, data: &Level) {
    let (edge, spread) = match data.perks.len() {
        1 => (0., JustifyContent::Center),
        2 => (51., JustifyContent::SpaceBetween),
        3 => (20., JustifyContent::SpaceBetween),
        _ => (4., JustifyContent::SpaceEvenly),
    };
    let column = group(
        commands,
        parent,
        sheet::styled(
            "proficiency.perks.column",
            Node {
                padding: px(edge).vertical(),
                justify_content: spread,
                ..default()
            },
        ),
    );
    for (index, description) in data.perks.iter().enumerate() {
        let perk = perk(description);
        let chosen = data.selected == Some(index);
        let lit = chosen && data.unlocked;
        let edge = if lit { 3. } else { 1. };
        let icon = commands
            .spawn((
                bevy::ui_widgets::Button,
                Hovered::default(),
                Control {
                    kind: Kind::Perk(level, index),
                },
                sheet::styled(
                    "proficiency.perk",
                    Node {
                        border: px(edge).all(),
                        ..default()
                    },
                ),
                BackgroundColor(if lit { perk.ground } else { DARK }),
                BorderColor::all(if lit { metal(true) } else { EDGE }),
                ChildOf(column),
            ))
            .observe(activate)
            .id();
        if chosen {
            commands.entity(icon).try_insert(Checked);
        }
        let rank = data.rank.filter(|_| chosen);
        let mut hint = perk.hint();
        if let Some(rank) = rank {
            hint.push('\n');
            hint.push_str(&lfmt!("Rank {} of {}", rank, RANKS));
        }
        hover(commands, icon, hint);
        let ink = if lit { Color::WHITE } else { LOCK };
        let letters = label(commands, skins, icon, perk.letters, Some(ink));
        commands
            .entity(letters)
            .try_insert(bevy::picking::Pickable::IGNORE);
        let tint = if lit { Color::WHITE } else { DIM };
        if let Some(picture) = perk.icon {
            parts::local_over(commands, icon, letters, picture, 64., tint);
        }
        if let Some(cell) = perk.spell {
            spell(commands, icon, cell, tint);
        }
        // The picture of the edge covers the drawn one, so it starts outside of it.
        let none = group(commands, icon, Node::default());
        let picture = art::EDGES[usize::from(lit)];
        let ring = parts::local_over(commands, icon, none, picture, 76., Color::WHITE);
        place(commands, ring, move |node| {
            node.left = px(-edge);
            node.top = px(-edge);
        });
        if let Some(picture) = perk.corner {
            let corner = mark(commands, icon, "proficiency.perk.corner");
            let none = group(commands, corner, Node::default());
            parts::local_over(commands, corner, none, picture, 32., tint);
        }
        if let Some(rank) = rank {
            let corner = mark(commands, icon, "proficiency.perk.rank");
            let ground = commands
                .spawn((
                    sheet::named("proficiency.perk.rank.ground"),
                    sheet::background("proficiency.perk.rank.ground"),
                    bevy::picking::Pickable::IGNORE,
                    ChildOf(corner),
                ))
                .id();
            let drawn = parts::local_over(commands, corner, ground, art::RANK, 16., Color::WHITE);
            place(commands, drawn, |node| {
                node.left = px(0.);
                node.top = px(0.);
            });
            let number = label(
                commands,
                skins,
                corner,
                rank.to_string(),
                Some(Color::WHITE),
            );
            commands
                .entity(number)
                .try_insert((bevy::picking::Pickable::IGNORE, ZIndex(1)));
        }
    }
}
/// A small field over the picture of a perk.
fn mark(commands: &mut Commands, perk: Entity, rule: &'static str) -> Entity {
    let field = group(commands, perk, sheet::named(rule));
    commands.entity(field).try_insert((
        Name::new(rule),
        bevy::picking::Pickable::IGNORE,
        ZIndex(2),
    ));
    field
}
/// The picture of the spell that a perk augments, over its letters.
fn spell(commands: &mut Commands, perk: Entity, cell: u8, tint: Color) {
    let field = group(commands, perk, sheet::named("proficiency.perk.spell"));
    commands.entity(field).try_insert((
        Name::new("proficiency.perk.spell"),
        bevy::picking::Pickable::IGNORE,
    ));
    commands.queue(move |world: &mut World| {
        let Some(assets) = world.get_resource::<AssetServer>() else {
            return;
        };
        let mut picture = spell_art::image(assets, cell);
        picture.color = tint;
        if let Ok(mut field) = world.get_entity_mut(field) {
            field.insert(picture);
        }
    });
}

/// Takes a part out of the row and moves it.
fn place(
    commands: &mut Commands,
    part: Entity,
    to: impl FnOnce(&mut Node) + Send + Sync + 'static,
) {
    commands
        .entity(part)
        .entry::<Node>()
        .and_modify(move |mut node| {
            node.position_type = PositionType::Absolute;
            to(&mut node);
        });
}

/// The lock of a level the weapon has not reached.
fn lock(commands: &mut Commands, parent: Entity) -> Entity {
    let lock = commands
        .spawn((
            sheet::named("proficiency.lock"),
            bevy::picking::Pickable::IGNORE,
            ChildOf(parent),
        ))
        .id();
    let part = |left: f32, top: f32, width: f32, height: f32| Node {
        position_type: PositionType::Absolute,
        left: px(left),
        top: px(top),
        width: px(width),
        height: px(height),
        ..default()
    };
    for node in [
        part(3., 0., 8., 2.),
        part(3., 2., 2., 6.),
        part(9., 2., 2., 6.),
        part(0., 8., 14., 10.),
    ] {
        parts::mark(commands, lock, node, LOCK);
    }
    lock
}

fn detail(commands: &mut Commands, skins: &Skins, parent: Entity, index: usize, level: &Level) {
    // One line parts two columns.
    let mut border = px(1.).all();
    if index > 0 {
        border.left = px(0.);
    }
    let panel = commands
        .spawn((
            sheet::styled(
                "proficiency.detail",
                Node {
                    border,
                    ..default()
                },
            ),
            sheet::background("proficiency.detail"),
            sheet::border_color("proficiency.detail"),
            ChildOf(parent),
        ))
        .id();
    if !level.unlocked {
        let built_in = lock(commands, panel);
        parts::local_over(commands, panel, built_in, art::LOCK, 14., Color::WHITE);
    } else if let Some(description) = level.selected.and_then(|index| level.perks.get(index)) {
        let text = label(commands, skins, panel, perk(description).text, None);
        commands
            .entity(text)
            .try_insert(TextLayout::justify(Justify::Center));
    }
}

fn warning(commands: &mut Commands, skins: &Skins, parent: Entity) {
    let strip = commands
        .spawn((
            sheet::named("proficiency.warning"),
            sheet::background("proficiency.warning"),
            bevy::picking::Pickable::IGNORE,
            ChildOf(parent),
        ))
        .id();
    let text = label(
        commands,
        skins,
        strip,
        tr!("Perks are inactive because you don't meet the requirements to use this weapon."),
        Some(Color::WHITE),
    );
    commands
        .entity(text)
        .try_insert(bevy::ui::widget::TextShadow {
            offset: Vec2::splat(1.),
            color: Color::BLACK,
        });
}
