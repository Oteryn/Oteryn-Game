use super::*;
use crate::bevy_shell::ui::sheet;
use oteryn_session::ItemHandle;
use std::{collections::BTreeMap, num::NonZeroU32};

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

pub(super) fn category_label(label: &str) -> &str {
    const POLISH: [&str; Category::ALL.len()] = [
        "Złoto",
        "Produkty stworzeń",
        "Ekwipunek",
        "Przedmioty zużywalne",
        "Inne",
        "Pancerze",
        "Naszyjniki",
        "Buty",
        "Pojemniki",
        "Dekoracje",
        "Jedzenie",
        "Hełmy",
        "Nogawice",
        "Mikstury",
        "Pierścienie",
        "Runy",
        "Tarcze",
        "Narzędzia",
        "Kosztowności",
        "Amunicja",
        "Topory",
        "Broń obuchowa",
        "Broń dystansowa",
        "Miecze",
        "Różdżki",
        "Kołczany",
        "Broń naręczna",
    ];
    LABELS
        .iter()
        .position(|&key| key == label)
        .map_or(label, |index| POLISH[index])
}

pub(super) fn header(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    key: Key,
    panel: &Panel,
) {
    if let Some(saved) = &panel.saved_destinations
        && saved.loot.iter().any(|entry| entry.category.is_none())
    {
        button(
            commands,
            skins,
            parent,
            key,
            Kind::Request(Action::Managed(DestinationEdit::ToggleFallback)),
            FALLBACK,
            255.,
            panel,
        );
    }
    let heading = commands
        .spawn((ChildOf(parent), sheet::named("quick_loot.heading")))
        .id();
    for title in ["Loot", "Obtain"] {
        commands
            .spawn((
                ChildOf(heading),
                source::text(label_for(title), source::font(skins.font.clone(), false)),
                sheet::styled("quick_loot.heading.text", Node::default()),
            ))
            .try_insert(TextLayout::justify(Justify::Center));
    }
}

pub(super) fn render(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    footer: Entity,
    key: Key,
    panel: &Panel,
    bags: &Bags,
) {
    let choices = column(commands, parent);
    choice_button(
        commands,
        skins,
        footer,
        key,
        Choice::Distribute(choices),
        "Distribute items",
    );
    let Some(saved) = &panel.saved_destinations else {
        // The list comes by itself; the button is for an answer that did not come.
        if panel.pending.is_some() || panel.destinations_refresh {
            return;
        }
        button(
            commands,
            skins,
            parent,
            key,
            Kind::Request(Action::Managed(DestinationEdit::Review)),
            "Refresh",
            165.,
            panel,
        );
        return;
    };
    for (index, (category, label)) in std::iter::once((None, "Default"))
        .chain(Category::ALL.map(Some).into_iter().zip(LABELS))
        .enumerate()
    {
        let line = commands
            .spawn((
                ChildOf(parent),
                sheet::named("quick_loot.target"),
                BackgroundColor(if index % 2 == 0 {
                    Color::srgb_u8(72, 72, 72)
                } else {
                    Color::srgb_u8(60, 60, 60)
                }),
            ))
            .id();
        let name = commands
            .spawn((
                ChildOf(line),
                sheet::styled("quick_loot.target.name", Node::default()),
            ))
            .id();
        text(commands, skins, name, label);
        for (kind, entries) in [
            (DestinationKind::Loot, &saved.loot),
            (DestinationKind::Obtain, &saved.obtain),
        ] {
            let target = entries.iter().find(|entry| entry.category == category);
            let recipient = target.map(|entry| entry.recipient);
            let slot = commands
                .spawn((ChildOf(line), sheet::named("quick_loot.target.place")))
                .id();
            text(
                commands,
                skins,
                slot,
                match recipient {
                    Some(Recipient::MainContainer) => "Main",
                    Some(Recipient::Container) => "Bag",
                    Some(Recipient::GoldPouch) => "Pouch",
                    None => "—",
                },
            );
            let picture = match target.map(|entry| (entry.recipient, entry.recipient_id)) {
                Some((Recipient::MainContainer, _)) => bags.main,
                Some((Recipient::Container, Some(id))) => panel
                    .bags
                    .get(&id)
                    .and_then(|bag| bags.pictures.get(bag))
                    .copied(),
                _ => None,
            };
            if let Some(appearance) = picture {
                let picture = item_facts::picture(commands, slot, appearance, 1, false);
                commands
                    .entity(picture)
                    .try_insert(sheet::named("quick_loot.target.picture"));
            }
            let row = row_node(commands, slot);
            commands
                .entity(row)
                .try_insert(sheet::named("quick_loot.target.buttons"));
            if recipient == Some(Recipient::Container) {
                button(
                    commands,
                    skins,
                    row,
                    key,
                    Kind::OpenBag(kind, category),
                    "Open",
                    36.,
                    panel,
                );
            }
            if recipient == Some(Recipient::MainContainer) {
                button(
                    commands,
                    skins,
                    row,
                    key,
                    Kind::OpenDestination(category),
                    "Open",
                    36.,
                    panel,
                );
            } else {
                button(
                    commands,
                    skins,
                    row,
                    key,
                    Kind::Request(Action::Managed(DestinationEdit::Set(kind, category, None))),
                    "Main",
                    36.,
                    panel,
                );
            }
            button(
                commands,
                skins,
                row,
                key,
                Kind::Request(Action::Managed(DestinationEdit::Clear(kind, category))),
                "×",
                15.,
                panel,
            );
            let choices = column(commands, parent);
            choice_button(
                commands,
                skins,
                row,
                key,
                Choice::Set(kind, category, choices),
                "Set",
            );
            if kind == DestinationKind::Loot
                && panel.v2_selected
                && panel.handles_selected
                && matches!(category, None | Some(Category::Gold))
            {
                button(
                    commands,
                    skins,
                    row,
                    key,
                    Kind::Request(Action::Destination {
                        category,
                        recipient: Recipient::GoldPouch,
                        id: None,
                        fallback: saved.fallback_to_main,
                    }),
                    "Use Gold Pouch",
                    80.,
                    panel,
                );
            }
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
    /// The container of a category; the entity takes the answer to the player.
    Set(DestinationKind, Option<Category>, Entity),
    /// Lists the containers to empty below this entity.
    Distribute(Entity),
    From(ItemHandle),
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
            source::button(
                skins.buttons.clone(),
                match choice {
                    Choice::Set(..) => 28.,
                    Choice::Distribute(_) => 120.,
                    Choice::From(_) => 221.,
                },
            ),
            Picker { key, choice },
        ))
        .observe(choose)
        .id();
    let caption = commands
        .spawn(source::button_caption(label_for(label), skins.font.clone()))
        .id();
    commands.entity(entity).add_child(caption);
    commands.entity(parent).add_child(entity);
}

/// The pictures of what the player carries, for the containers in the list.
#[derive(Default)]
pub(in crate::bevy_shell::game_ui::quick_loot) struct Bags {
    main: Option<u16>,
    pictures: BTreeMap<ItemHandle, u16>,
}
impl Bags {
    pub(in crate::bevy_shell::game_ui::quick_loot) fn carried(
        play: &crate::bevy_shell::owner::ActivePlay,
    ) -> Self {
        let seen = |appearance: u16| (appearance != 0).then_some(appearance);
        let inventory = play.link.inventory_panel().inventory;
        let main = inventory
            .as_ref()
            .and_then(|inventory| inventory.main_backpack)
            .and_then(|main| seen(main.appearance_id));
        let views = play.link.container_panel().views.unwrap_or_default();
        let pictures = inventory
            .iter()
            .flat_map(|inventory| {
                inventory
                    .entries
                    .iter()
                    .chain(inventory.equipment.iter().map(|worn| &worn.item))
            })
            .chain(views.views.iter().flat_map(|view| &view.entries))
            .filter_map(|item| Some((item.handle, seen(item.appearance_id)?)))
            .collect();
        Self { main, pictures }
    }
}

pub(super) fn carried_containers(
    play: &crate::bevy_shell::owner::ActivePlay,
) -> BTreeMap<ItemHandle, Option<NonZeroU32>> {
    let inventory = play.link.inventory_panel();
    let Some(inventory) = inventory.inventory else {
        return BTreeMap::new();
    };
    let views = play.link.container_panel().views.unwrap_or_default();
    let mut carried: BTreeMap<_, _> = inventory
        .main_backpack
        .iter()
        .chain(&inventory.entries)
        .chain(inventory.equipment.iter().map(|equipment| &equipment.item))
        .map(|item| (item.handle, Some(*item)))
        .collect();
    let mut proven_views = std::collections::BTreeSet::new();
    let mut unresolved: Vec<_> = views
        .views
        .iter()
        .filter(|view| view.browse.is_none())
        .collect();
    loop {
        let before = unresolved.len();
        unresolved.retain(|view| {
            if !carried.contains_key(&view.container_handle)
                && !view
                    .parent_handle
                    .is_some_and(|parent| carried.contains_key(&parent))
            {
                return true;
            }
            proven_views.insert(view.container_handle);
            carried.entry(view.container_handle).or_insert(None);
            carried.extend(view.entries.iter().map(|item| (item.handle, Some(*item))));
            false
        });
        if unresolved.len() == before {
            break;
        }
    }
    carried
        .into_iter()
        .filter_map(|(handle, item)| {
            (proven_views.contains(&handle)
                || inventory
                    .main_backpack
                    .is_some_and(|main| main.handle == handle)
                || item.is_some_and(|item| {
                    play.view.scene().container_flag(item.appearance_id) == Some(true)
                }))
            .then_some((handle, item.map(|item| item.item_definition_ref)))
        })
        .collect()
}

#[allow(
    clippy::too_many_arguments,
    reason = "the press reads the session and starts the choice on the screen"
)]
fn choose(
    event: On<Activate>,
    guard: ModalGuard,
    controls: Query<&Picker>,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    mut pick: ResMut<LootPick>,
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
        || owner.input_locked()
        || play.view.gameplay_input_blocked(&play.link)
        || play.link.quick_loot_panel() != *panel
        || panel.pending.is_some()
        || !panel.destinations_selected
    {
        return;
    }
    match picker.choice {
        Choice::Set(kind, category, notes) => pick::begin(
            &mut commands,
            &skins,
            play,
            state.widgets.as_ref().map(|widgets| widgets.overlay),
            &mut pick,
            super::super::super::loot_pick::Target {
                key: *key,
                kind,
                category,
                notes,
            },
        ),
        Choice::Distribute(choices) => {
            commands.entity(choices).despawn_children();
            if let Some(reason) = pick::needs_premium(play) {
                text(&mut commands, &skins, choices, reason);
                return;
            }
            let containers = carried_containers(play);
            let bags: Vec<_> = containers.values().flatten().map(|bag| bag.get()).collect();
            let names = play.link.item_names(&bags);
            if containers.is_empty() {
                text(
                    &mut commands,
                    &skins,
                    choices,
                    "No carried containers available",
                );
            }
            for (handle, definition) in containers {
                choice_button(
                    &mut commands,
                    &skins,
                    choices,
                    *key,
                    Choice::From(handle),
                    definition
                        .and_then(|definition| names.get(&definition.get()))
                        .map_or("Container", String::as_str),
                );
            }
        }
        Choice::From(handle) => {
            if pick::needs_premium(play).is_none() && carried_containers(play).contains_key(&handle)
            {
                play.link.quick_loot_dispatch_bound(
                    panel,
                    Kind::Request(Action::Managed(DestinationEdit::Distribute(handle))),
                );
            }
        }
    }
}
