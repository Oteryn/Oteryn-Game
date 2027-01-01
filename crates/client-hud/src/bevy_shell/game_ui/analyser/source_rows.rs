//! Who did the damage of the Input Analyser; a click on a row lists the kinds of damage of that
//! source (`InputAnalyser.lua`).
use super::*;
use crate::bevy_shell::hints::Hint;
use crate::bevy_shell::ui::sheet;
use oteryn_client_ui::analyser::{DamageSource, damage_sources};
use oteryn_client_ui_bevy as source;
use std::collections::{BTreeMap, BTreeSet};

type Key = (u8, u32);

struct Nodes {
    row: Entity,
    share: Entity,
    types: Entity,
}

#[derive(Component)]
pub(super) struct List {
    generation: u64,
    shown: Vec<DamageSource>,
    nodes: BTreeMap<Key, Nodes>,
    opened: BTreeSet<Key>,
}

/// The line of one source, by its kind and creature race.
#[derive(Component, Clone, Copy)]
pub struct Row(pub Key);

/// The kinds of damage below an opened source.
#[derive(Component)]
pub struct Types(pub Key);

pub(super) fn spawn(commands: &mut Commands, parent: Entity, generation: u64) {
    commands.spawn((
        ChildOf(parent),
        List {
            generation,
            shown: Vec::new(),
            nodes: BTreeMap::new(),
            opened: BTreeSet::new(),
        },
        sheet::styled(
            "analyser.sources",
            Node {
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.,
                ..default()
            },
        ),
    ));
}

pub(super) fn project(
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut lists: Query<(Entity, &mut List)>,
    mut commands: Commands,
) {
    let Some(play) = &owner.play else { return };
    for (entity, mut list) in &mut lists {
        if list.generation != owner.generation() {
            continue;
        }
        let sources = damage_sources(&play.link.analyser_panel());
        if list.shown == sources {
            continue;
        }
        list.nodes.retain(|key, nodes| {
            let stays = sources.iter().any(|source| source.key == *key);
            if !stays {
                commands.entity(nodes.row).despawn();
            }
            stays
        });
        // The rows stay the same entities, so a click is not lost while damage comes in.
        let mut order = Vec::with_capacity(sources.len());
        for line in &sources {
            let old = list.shown.iter().find(|old| old.key == line.key);
            if let Some(nodes) = list
                .nodes
                .get(&line.key)
                .filter(|_| old.is_some_and(|old| old.name == line.name))
            {
                commands
                    .entity(nodes.share)
                    .try_insert(Text::new(&line.share));
                commands
                    .entity(nodes.types)
                    .try_insert(Text::new(line.types.join("\n")));
                order.push(nodes.row);
                continue;
            }
            let opened = list.opened.contains(&line.key);
            let nodes = row(&mut commands, &skins, line, opened);
            order.push(nodes.row);
            if let Some(renamed) = list.nodes.insert(line.key, nodes) {
                commands.entity(renamed.row).despawn();
            }
        }
        commands.entity(entity).replace_children(&order);
        list.shown = sources;
    }
}

fn row(commands: &mut Commands, skins: &Skins, line: &DamageSource, opened: bool) -> Nodes {
    let font = || source::font(skins.font.clone(), false);
    let root = commands
        .spawn(sheet::styled(
            "analyser.source.group",
            Node {
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    let button = commands
        .spawn((
            ChildOf(root),
            Row(line.key),
            bevy::ui_widgets::Button,
            bevy::input_focus::tab_navigation::TabIndex(0),
            Hint(format!(
                "{}\n{}",
                line.name,
                tr!("Click for the damage types")
            )),
            sheet::styled(
                "analyser.source",
                Node {
                    width: percent(100.),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::SpaceBetween,
                    ..default()
                },
            ),
        ))
        .observe(toggle)
        .id();
    let clip = commands
        .spawn((
            ChildOf(button),
            Pickable::IGNORE,
            sheet::styled(
                "analyser.source.clip",
                Node {
                    flex_shrink: 1.,
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
        ))
        .id();
    commands
        .spawn(source::text(&line.name, font()))
        .try_insert(ChildOf(clip));
    let share = commands
        .spawn(source::text(&line.share, font()))
        .try_insert(ChildOf(button))
        .id();
    let types = commands
        .spawn(source::text(line.types.join("\n"), font()))
        .try_insert((
            ChildOf(root),
            Types(line.key),
            sheet::text_color("analyser.source.types"),
            sheet::styled(
                "analyser.source.types",
                Node {
                    display: shown(opened),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .id();
    Nodes {
        row: root,
        share,
        types,
    }
}

fn shown(opened: bool) -> Display {
    if opened { Display::Flex } else { Display::None }
}

fn toggle(
    event: On<Activate>,
    rows: Query<&Row>,
    mut nodes: ParamSet<(ModalGuard, Query<(&Types, &mut Node)>)>,
    owner: NonSend<HostOwner>,
    mut lists: Query<&mut List>,
) {
    let Ok(Row(key)) = rows.get(event.entity) else {
        return;
    };
    if !nodes.p0().allows(event.entity) || owner.input_locked() {
        return;
    }
    for mut list in &mut lists {
        if list.generation != owner.generation() {
            continue;
        }
        let opened = list.opened.insert(*key);
        if !opened {
            list.opened.remove(key);
        }
        for (types, mut node) in &mut nodes.p1() {
            if types.0 == *key {
                node.display = shown(opened);
            }
        }
    }
}
