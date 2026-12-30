//! The items that the Drop Tracker follows; the right button on one takes it, or all, out.
use super::*;
use crate::bevy_shell::{
    game_ui::hud_panes::context_menu,
    gameplay_dialogs::popup::{Item, context_caption as caption},
    ui::window_layout::ContentMenu,
};
use bevy::picking::{events::PointerClick, pointer::PointerButton};
use oteryn_client_ui_bevy as source;

#[derive(Component)]
pub(super) struct List {
    generation: u64,
    rows: Vec<(u32, String)>,
}

/// One followed item, by its number.
#[derive(Component, Clone, Copy)]
pub(super) struct Row(pub(super) u32);

#[derive(Component, Clone, Copy)]
struct Choice {
    generation: u64,
    /// Without an item, every one.
    item: Option<u32>,
}

pub(super) fn spawn(commands: &mut Commands, parent: Entity, generation: u64) {
    let list = commands
        .spawn((
            List {
                generation,
                rows: Vec::new(),
            },
            Node {
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(list);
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
        let panel = play.link.analyser_panel();
        let loot = panel
            .reports
            .get(Tool::LootTracker.key())
            .map_or(&panel.loot, |report| &report.loot);
        let rows: Vec<_> = panel
            .loot_tracked
            .iter()
            .map(|item| {
                let name = panel
                    .item_info
                    .get(item)
                    .map_or_else(|| format!("#{item}"), |info| info.name.clone());
                let count = loot.get(item).map_or(0, |row| row.count);
                (*item, format!("{name}: {count}"))
            })
            .collect();
        if list.rows == rows {
            continue;
        }
        commands.entity(entity).despawn_children();
        for (item, label) in &rows {
            // The whole row takes the click: a text node takes it only on its letters.
            let row = commands
                .spawn((
                    Row(*item),
                    Name::new(format!("Tracked item {item}")),
                    ContentMenu,
                    Node {
                        width: percent(100.),
                        flex_shrink: 0.,
                        ..default()
                    },
                    children![source::text(label, source::font(skins.font.clone(), false))],
                ))
                .observe(open)
                .id();
            commands.entity(entity).add_child(row);
        }
        list.rows = rows;
    }
}

fn open(
    mut event: On<PointerClick>,
    clicked: Query<&Row>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    (skins, scale): (Res<Skins>, Option<Res<UiScale>>),
    mut commands: Commands,
) {
    if event.button != PointerButton::Secondary
        || !guard.allows(event.entity)
        || owner.input_locked()
    {
        return;
    }
    let Ok(row) = clicked.get(event.entity) else {
        return;
    };
    event.propagate(false);
    let choice = |item| Choice {
        generation: owner.generation(),
        item,
    };
    let rows = vec![
        (
            Item::entry(caption("Remove", "Usuń")),
            Some(choice(Some(row.0))),
        ),
        (
            Item::entry(caption("Remove All", "Usuń wszystkie")),
            Some(choice(None)),
        ),
    ];
    let place = (event.pointer.location().position, scale.as_deref());
    context_menu::open_with(&mut commands, &skins, place, rows, choose);
}

fn choose(event: On<Activate>, choices: Query<&Choice>, owner: NonSend<HostOwner>) {
    let Ok(choice) = choices.get(event.entity) else {
        return;
    };
    let Some(play) = &owner.play else { return };
    if choice.generation != owner.generation() || play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    play.link.analyser_select(Tool::LootTracker.key());
    match choice.item {
        Some(item) => play.link.analyser_track_item(&item.to_string(), false),
        None => play.link.analyser_clear_tracked(),
    }
}
