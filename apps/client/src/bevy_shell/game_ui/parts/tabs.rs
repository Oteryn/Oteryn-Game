//! A row of tabs, each with a picture, a caption or both.
use super::*;
use bevy::{ui::Checked, ui_widgets::Activate};

#[derive(Clone, Copy, Debug)]
pub(in crate::bevy_shell::game_ui) struct TabsSpec {
    pub selected: usize,
    pub width: f32,
    pub height: f32,
    /// The size of the pictures.
    pub icon: f32,
}

#[derive(Component)]
struct Bar {
    selected: usize,
    tabs: Vec<Entity>,
}
/// One tab of the bar that is its parent.
#[derive(Component, Clone, Copy, Debug)]
pub(in crate::bevy_shell::game_ui) struct Tab(pub usize);

/// A tab bar; the tab the player opens arrives as `ValueChange<usize>`.
pub(in crate::bevy_shell::game_ui) fn tabs(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    entries: &[(Picture, &str)],
    spec: TabsSpec,
) -> Entity {
    let bar = commands
        .spawn((
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                flex_wrap: FlexWrap::Wrap,
                column_gap: px(5.),
                row_gap: px(2.),
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    let mut tabs = Vec::with_capacity(entries.len());
    for (index, (icon, label)) in entries.iter().enumerate() {
        let tab = commands
            .spawn((
                source::button(skins.buttons.clone(), spec.width),
                Tab(index),
                ChildOf(bar),
            ))
            .observe(opened)
            .id();
        commands
            .entity(tab)
            .entry::<Node>()
            .and_modify(move |mut node| {
                node.height = px(spec.height);
                node.column_gap = px(4.);
            });
        if index == spec.selected {
            commands.entity(tab).try_insert(Checked);
        }
        if *icon != Picture::None {
            picture(commands, skins, tab, icon, spec.icon);
        }
        if !label.is_empty() {
            commands.spawn((
                source::button_caption(*label, skins.font.clone()),
                ChildOf(tab),
            ));
        }
        tabs.push(tab);
    }
    commands.entity(bar).try_insert(Bar {
        selected: spec.selected,
        tabs,
    });
    bar
}

fn opened(
    event: On<Activate>,
    tabs: Query<(&Tab, &ChildOf)>,
    mut bars: Query<&mut Bar>,
    guard: ModalGuard,
    mut commands: Commands,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok((Tab(index), bar)) = tabs.get(event.entity) else {
        return;
    };
    let entity = bar.parent();
    if let Ok(mut bar) = bars.get_mut(entity)
        && bar.selected != *index
    {
        if let Some(last) = bar.tabs.get(bar.selected) {
            commands.entity(*last).try_remove::<Checked>();
        }
        bar.selected = *index;
        commands.entity(event.entity).try_insert(Checked);
        commands.trigger(chosen(entity, *index));
    }
}
