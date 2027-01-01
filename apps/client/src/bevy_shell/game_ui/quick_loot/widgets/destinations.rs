use super::*;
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
            if saved.fallback_to_main {
                "Backpack fallback: on"
            } else {
                "Backpack fallback: off"
            },
            255.,
            panel,
        );
    }
    let heading = commands
        .spawn((
            ChildOf(parent),
            Node {
                width: percent(100.),
                height: px(16.),
                flex_shrink: 0.,
                padding: UiRect::left(px(75.)),
                ..default()
            },
        ))
        .id();
    for title in ["Loot", "Obtain"] {
        commands
            .spawn((
                ChildOf(heading),
                source::text(label_for(title), source::font(skins.font.clone(), false)),
                Node {
                    width: px(82.),
                    ..default()
                },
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
) {
    let choices = column(commands, parent);
    choice_button(
        commands,
        skins,
        footer,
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
    for (index, (category, label)) in std::iter::once((None, "Default"))
        .chain(Category::ALL.map(Some).into_iter().zip(LABELS))
        .enumerate()
    {
        let line = commands
            .spawn((
                ChildOf(parent),
                Node {
                    width: percent(100.),
                    min_height: px(36.),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    ..default()
                },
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
                Node {
                    width: px(75.),
                    min_width: px(0.),
                    padding: px(2.).horizontal(),
                    ..default()
                },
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
                .spawn((
                    ChildOf(line),
                    Node {
                        width: px(82.),
                        min_width: px(0.),
                        align_items: AlignItems::Center,
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ))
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
            let row = row_node(commands, slot);
            commands.entity(row).try_insert(Node {
                width: percent(100.),
                column_gap: px(1.),
                row_gap: px(1.),
                flex_wrap: FlexWrap::Wrap,
                justify_content: JustifyContent::Center,
                flex_shrink: 0.,
                ..default()
            });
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
                Choice::Open(Purpose::Destination(kind, category), choices),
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
            source::button(
                skins.buttons.clone(),
                match choice {
                    Choice::Open(Purpose::Destination(..), _) => 28.,
                    Choice::Open(Purpose::Distribute, _) => 120.,
                    Choice::Pick(..) => 221.,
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

fn carried_containers(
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

fn choose(
    event: On<Activate>,
    guard: ModalGuard,
    controls: Query<(&Picker, &ChildOf)>,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    mut commands: Commands,
    skins: Res<Skins>,
) {
    let (Ok((picker, picker_parent)), Some((key, panel)), Some(play)) =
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
            for (handle, definition) in containers {
                choice_button(
                    &mut commands,
                    &skins,
                    choices,
                    *key,
                    Choice::Pick(purpose, handle),
                    &definition.map_or_else(
                        || format!("{} ({handle})", label_for("Container")),
                        |definition| format!("{} #{definition} ({handle})", label_for("Container")),
                    ),
                );
            }
        }
        Choice::Pick(purpose, handle) => {
            if matches!(
                purpose,
                Purpose::Destination(DestinationKind::Obtain, _)
                    | Purpose::Destination(DestinationKind::Loot, Some(_))
            ) {
                let (selected, premium) = play.link.quick_loot_premium();
                if selected && premium != Some(true) {
                    let choices = picker_parent.parent();
                    commands.entity(choices).despawn_children();
                    text(
                        &mut commands,
                        &skins,
                        choices,
                        oteryn_client_ui::localization::tr(
                            "Premium access has expired or could not be confirmed.",
                        ),
                    );
                    return;
                }
            }
            if containers.contains_key(&handle) {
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
