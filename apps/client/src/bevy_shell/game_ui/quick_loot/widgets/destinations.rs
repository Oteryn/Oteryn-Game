use super::*;
use oteryn_session::{ItemEntry, ItemHandle};

const LABELS: [&str; Category::ALL.len()] = [
    "Gold",
    "Creature products",
    "Equipment",
    "Consumables",
    "Other",
    "Armor",
    "Necklaces",
    "Boots",
    "Containers",
    "Decoration",
    "Food",
    "Helmets",
    "Legs",
    "Potions",
    "Rings",
    "Runes",
    "Shields",
    "Tools",
    "Valuables",
    "Ammunition",
    "Axes",
    "Clubs",
    "Distance weapons",
    "Swords",
    "Wands",
    "Quivers",
    "Fist weapons",
];

pub(super) fn render(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    key: Key,
    panel: &Panel,
) {
    let sources = column(commands, parent);
    let choices = column(commands, parent);
    choice_button(
        commands,
        skins,
        sources,
        key,
        Choice::Open(Purpose::Distribute, choices),
        "Distribute items",
    );
    let Some(saved) = &panel.saved_destinations else {
        button(
            commands,
            skins,
            parent,
            key,
            Kind::Request(Action::Managed(DestinationEdit::Review)),
            "Read saved destinations",
            165.,
            panel,
        );
        return;
    };
    for (kind, title, entries) in [
        (DestinationKind::Loot, "Loot containers", &saved.loot),
        (
            DestinationKind::Obtain,
            "Obtained item containers",
            &saved.obtain,
        ),
    ] {
        text(commands, skins, parent, title);
        for (category, label) in std::iter::once((None, "Default"))
            .chain(Category::ALL.map(Some).into_iter().zip(LABELS))
        {
            let target = entries.iter().find(|entry| entry.category == category);
            let recipient = match target.map(|entry| entry.recipient) {
                Some(Recipient::MainContainer) => "Main backpack",
                Some(Recipient::Container) => "Assigned container",
                Some(Recipient::GoldPouch) => "Gold pouch",
                None => "Unassigned",
            };
            text(commands, skins, parent, format!("{label}: {recipient}"));
            let row = row_node(commands, parent);
            button(
                commands,
                skins,
                row,
                key,
                Kind::Request(Action::Managed(DestinationEdit::Set(kind, category, None))),
                "Use main",
                85.,
                panel,
            );
            button(
                commands,
                skins,
                row,
                key,
                Kind::Request(Action::Managed(DestinationEdit::Clear(kind, category))),
                "Clear",
                60.,
                panel,
            );
            let choices = column(commands, parent);
            choice_button(
                commands,
                skins,
                row,
                key,
                Choice::Open(Purpose::Destination(kind, category), choices),
                "Choose container",
            );
        }
    }
}

#[derive(Component, Clone, Copy)]
struct Picker {
    key: Key,
    choice: Choice,
}

#[derive(Clone, Copy)]
enum Choice {
    Open(Purpose, Entity),
    Pick(Purpose, ItemHandle),
}

#[derive(Clone, Copy)]
enum Purpose {
    Destination(DestinationKind, Option<Category>),
    Distribute,
}

fn choice_button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    key: Key,
    choice: Choice,
    label: &str,
) {
    let entity = commands
        .spawn((
            source::button(skins.buttons.clone(), 145.),
            Picker { key, choice },
        ))
        .observe(choose)
        .id();
    let caption = commands
        .spawn(source::button_caption(label, skins.font.clone()))
        .id();
    commands.entity(entity).add_child(caption);
    commands.entity(parent).add_child(entity);
}

fn carried_containers(play: &crate::bevy_shell::owner::ActivePlay) -> Vec<ItemEntry> {
    let inventory = play.link.inventory_panel();
    let main = inventory
        .inventory
        .as_ref()
        .and_then(|inventory| inventory.main_backpack);
    let views = play.link.container_panel().views.unwrap_or_default();
    let mut items = inventory.rows();
    items.extend(main);
    let mut visited = std::collections::BTreeSet::new();
    let mut containers = Vec::new();
    while let Some(item) = items.pop() {
        if !visited.insert(item.handle) {
            continue;
        }
        let view = views
            .views
            .iter()
            .find(|view| view.browse.is_none() && view.container_handle == item.handle);
        if let Some(view) = view {
            items.extend(&view.entries);
        }
        if view.is_some()
            || main == Some(item)
            || play.view.scene().container_flag(item.appearance_id) == Some(true)
        {
            containers.push(item);
        }
    }
    containers.sort_by_key(|item| item.handle);
    containers
}

fn choose(
    event: On<Activate>,
    guard: ModalGuard,
    controls: Query<&Picker>,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    mut commands: Commands,
    skins: Res<Skins>,
) {
    let (Ok(picker), Some((key, panel)), Some(play)) =
        (controls.get(event.entity), &state.snapshot, &owner.play)
    else {
        return;
    };
    if !guard.allows(event.entity)
        || *key != picker.key
        || key.generation != owner.generation()
        || owner.modal_active()
        || play.view.gameplay_input_blocked(&play.link)
        || play.link.quick_loot_panel() != *panel
        || panel.pending.is_some()
        || !panel.destinations_selected
    {
        return;
    }
    let containers = carried_containers(play);
    match picker.choice {
        Choice::Open(purpose, choices) => {
            commands.entity(choices).despawn_children();
            if containers.is_empty() {
                text(
                    &mut commands,
                    &skins,
                    choices,
                    "No carried containers available",
                );
            }
            for item in containers {
                choice_button(
                    &mut commands,
                    &skins,
                    choices,
                    *key,
                    Choice::Pick(purpose, item.handle),
                    &format!("Container #{} ({})", item.item_definition_ref, item.handle),
                );
            }
        }
        Choice::Pick(purpose, handle) => {
            if containers.iter().any(|item| item.handle == handle) {
                let edit = match purpose {
                    Purpose::Destination(kind, category) => {
                        DestinationEdit::Set(kind, category, Some(handle))
                    }
                    Purpose::Distribute => DestinationEdit::Distribute(handle),
                };
                play.link
                    .quick_loot_dispatch_bound(panel, Kind::Request(Action::Managed(edit)));
            }
        }
    }
}
