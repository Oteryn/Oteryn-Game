//! The items that the Drop Tracker follows; the right button on one takes it, or all, out.
use super::*;
use crate::bevy_shell::ui::sheet;
use crate::bevy_shell::{
    game_ui::{
        hud_panes::context_menu,
        item_facts, portraits,
        shared::{grouped, title},
        species::SPECIES,
    },
    gameplay_dialogs::popup::{Item, context_caption as caption},
    hints::Hint,
    text_messages::loot,
    ui::window_layout::ContentMenu,
};
use bevy::picking::{events::PointerClick, pointer::PointerButton};
use oteryn_client_ui::analyser::tracking::{self, Followed};
use oteryn_client_ui_bevy as source;

#[derive(Component)]
pub(super) struct List {
    generation: u64,
    rows: Vec<Followed>,
}

/// One followed item, by its number.
#[derive(Component, Clone, Copy)]
pub struct Row(pub u32);

#[derive(Component, Clone, Copy)]
struct Choice {
    generation: u64,
    /// Without an item, every one.
    item: Option<u32>,
}

pub fn spawn(commands: &mut Commands, parent: Entity, generation: u64) {
    let list = commands
        .spawn((
            List {
                generation,
                rows: Vec::new(),
            },
            sheet::styled(
                "analyser.drops",
                Node {
                    width: percent(100.),
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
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
        let rows = tracking::followed(&panel, panel.clock.elapsed());
        if list.rows == rows {
            continue;
        }
        commands.entity(entity).despawn_children();
        for item in &rows {
            row(&mut commands, entity, &skins, item);
        }
        list.rows = rows;
    }
}

/// The picture of the item, its name in the colour of its value and how many dropped; below
/// them the creatures that left it a moment ago (`DropTrackerAnalyser:updateWindow`).
fn row(commands: &mut Commands, list: Entity, skins: &Skins, item: &Followed) {
    let column = Node {
        flex_direction: FlexDirection::Column,
        min_width: px(0.),
        ..default()
    };
    // The whole row takes the click: a text node takes it only on its letters.
    let row = commands
        .spawn((
            ChildOf(list),
            Row(item.item),
            Name::new(format!("Tracked item {}", item.item)),
            Hint(item.name.clone()),
            ContentMenu,
            sheet::styled_as(
                "analyser.drop",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    overflow: Overflow::clip(),
                    ..column.clone()
                },
            ),
        ))
        .observe(open)
        .id();
    let head = commands
        .spawn((
            ChildOf(row),
            Pickable::IGNORE,
            sheet::styled(
                "analyser.drop.head",
                Node {
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
        ))
        .id();
    if let Some(appearance) = crate::play::PlayLink::definition_appearance(item.item) {
        item_facts::picture(commands, head, appearance, 1, false);
    }
    let words = commands
        .spawn((ChildOf(head), Pickable::IGNORE, column))
        .id();
    let text = |commands: &mut Commands, parent: Entity, value: String, colour: Color| {
        commands
            .spawn(source::text(value, source::font(skins.font.clone(), false)))
            .try_insert((TextColor(colour), ChildOf(parent)));
    };
    text(
        commands,
        words,
        title(&item.name),
        loot::colour(item.value.unwrap_or_default()),
    );
    let plain = Color::srgb_u8(198, 198, 198);
    text(
        commands,
        words,
        lfmt!("Loot drops: {}", grouped(item.count)),
        plain,
    );
    for (name, count) in &item.monsters {
        let line = commands
            .spawn((
                ChildOf(row),
                Pickable::IGNORE,
                sheet::styled(
                    "analyser.drop.monster",
                    Node {
                        align_items: AlignItems::Center,
                        ..default()
                    },
                ),
            ))
            .id();
        text(
            commands,
            line,
            format!("{} ({})", title(name), grouped(*count)),
            plain,
        );
        if let Some(known) = SPECIES
            .iter()
            .find(|known| known.name.eq_ignore_ascii_case(name))
        {
            portraits::attach_sized(commands, line, known.key, 16.);
        }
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
