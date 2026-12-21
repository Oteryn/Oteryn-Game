use super::*;
mod destinations;
use bevy::{
    input_focus::tab_navigation::TabGroup, ui::InteractionDisabled, ui_widgets::ScrollArea,
};
use oteryn_client_ui::quick_loot::{DestinationEdit, DestinationKind};
use oteryn_client_ui_bevy as source;
pub(super) struct Widgets {
    pub overlay: Entity,
    pub panel: Entity,
    pub content: Option<Entity>,
}
pub(super) fn build(commands: &mut Commands, skins: &Skins) -> Widgets {
    let overlay = commands
        .spawn((
            Overlay,
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("quick_loot"),
            GlobalZIndex(165),
            TabGroup {
                order: 2,
                modal: true,
            },
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id();
    let panel = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            source::frame(skins.frame.clone(), [4., 17., 4., 4.]),
            Node {
                width: px(700.),
                max_width: percent(95.),
                max_height: percent(95.),
                padding: UiRect {
                    left: px(12.),
                    right: px(12.),
                    top: px(24.),
                    bottom: px(10.),
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(8.),
                ..default()
            },
        ))
        .id();
    commands.entity(overlay).add_child(panel);
    source::dialog_caption(
        commands,
        panel,
        "Manage Loot Containers",
        skins.font.clone(),
    );
    Widgets {
        overlay,
        panel,
        content: None,
    }
}
pub(super) fn render(
    commands: &mut Commands,
    skins: &Skins,
    widgets: &mut Widgets,
    key: Key,
    panel: &Panel,
) {
    if let Some(content) = widgets.content.take() {
        commands.entity(content).despawn();
    }
    let content = column(commands, widgets.panel);
    widgets.content = Some(content);
    let body = commands
        .spawn(Node {
            width: percent(100.),
            height: px(400.),
            min_height: px(0.),
            column_gap: px(8.),
            ..default()
        })
        .id();
    commands.entity(content).add_child(body);
    let destinations = commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            ScrollArea,
            crate::bevy_shell::game_ui::install::RememberScroll("quick_loot", 0),
            Node {
                flex_grow: 1.,
                min_width: px(0.),
                padding: UiRect::all(px(5.)),
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                row_gap: px(5.),
                ..default()
            },
        ))
        .id();
    commands.entity(body).add_child(destinations);
    if panel.destinations_selected {
        destinations::render(commands, skins, destinations, key, panel);
    } else {
        legacy_destinations(commands, skins, destinations, key, panel);
    }
    let filters = commands
        .spawn((
            ScrollArea,
            crate::bevy_shell::game_ui::install::RememberScroll("quick_loot", 1),
            source::frame(skins.inset.clone(), [1.; 4]),
            Node {
                width: px(234.),
                overflow: Overflow::scroll_y(),
                max_width: percent(45.),
                padding: UiRect::all(px(6.)),
                flex_direction: FlexDirection::Column,
                row_gap: px(8.),
                ..default()
            },
        ))
        .id();
    commands.entity(body).add_child(filters);
    text(commands, skins, filters, "QuickLoot filter");
    for (kind, label) in [
        (Kind::Catalogue, "Item Catalogue"),
        (Kind::Store, "Get Premium"),
    ] {
        button(commands, skins, filters, key, kind, label, 210., panel);
    }
    text(
        commands,
        skins,
        filters,
        match panel.active_filter_mode {
            Some(Mode::Skip) => "Confirmed: skip listed items",
            Some(Mode::Accept) => "Confirmed: only listed items",
            None => "Saved filter mode not available",
        },
    );
    for (mode, label, clear) in [
        (
            Mode::Skip,
            "Skip listed items (blacklist)",
            "Clear blacklist",
        ),
        (
            Mode::Accept,
            "Only listed items (whitelist)",
            "Clear whitelist",
        ),
    ] {
        button(
            commands,
            skins,
            filters,
            key,
            Kind::Request(Action::Select(mode)),
            label,
            210.,
            panel,
        );
        button(
            commands,
            skins,
            filters,
            key,
            Kind::Request(Action::Clear(mode)),
            clear,
            130.,
            panel,
        );
    }
    let choices = column(commands, filters);
    for (mode, name, entries) in [
        (Mode::Skip, "skip", &panel.skipped),
        (Mode::Accept, "accept", &panel.accepted),
    ] {
        filter_button(
            commands,
            skins,
            filters,
            key,
            FilterAction::Choose(mode, choices),
            &format!("Add item to {name} list"),
            &format!("quick_loot.add.{name}"),
        );
        for definition in entries {
            filter_button(
                commands,
                skins,
                filters,
                key,
                FilterAction::Remove(mode, *definition),
                &format!("Remove #{definition} from {name}"),
                &format!("quick_loot.remove.{name}.{definition}"),
            );
        }
    }
    let known = panel.skipped.len() + panel.accepted.len();
    text(
        commands,
        skins,
        filters,
        format!("{known} filter entries confirmed this session"),
    );
    if let Some(result) = &panel.result {
        text(commands, skins, filters, "Last confirmed result:");
        text(
            commands,
            skins,
            filters,
            if result.items.is_empty() {
                "No items reported".to_owned()
            } else {
                format!(
                    "Looted {} of {} items",
                    result.items.iter().filter(|item| item.accepted).count(),
                    result.items.len()
                )
            },
        );
    }
    if !panel.selected {
        text(
            commands,
            skins,
            content,
            "Quick loot is unavailable in this session",
        );
    }
    if !panel.feedback.is_empty() {
        text(commands, skins, content, &panel.feedback);
    }
    let footer = row_node(commands, content);
    commands.entity(footer).try_insert(Node {
        justify_content: JustifyContent::End,
        column_gap: px(8.),
        ..default()
    });
    button(
        commands,
        skins,
        footer,
        key,
        Kind::Request(Action::LootAll),
        "Loot nearby",
        100.,
        panel,
    );
    button(
        commands,
        skins,
        footer,
        key,
        Kind::Close,
        "Close",
        70.,
        panel,
    );
}
fn legacy_destinations(
    commands: &mut Commands,
    skins: &Skins,
    destinations: Entity,
    key: Key,
    panel: &Panel,
) {
    text(commands, skins, destinations, "Loot containers");
    for (category, label) in [
        (None, "Default"),
        (Some(Category::Gold), "Gold"),
        (Some(Category::CreatureProduct), "Creature products"),
        (Some(Category::Equipment), "Equipment"),
        (Some(Category::Consumable), "Consumables"),
        (Some(Category::Other), "Other"),
    ] {
        let row = column(commands, destinations);
        text(commands, skins, row, label);
        let confirmed = panel
            .destinations
            .iter()
            .find(|action| matches!(action,Action::Destination {category:c,..} if *c==category));
        if let Some(Action::Destination {
            recipient,
            fallback,
            ..
        }) = confirmed
        {
            let recipient = match recipient {
                Recipient::MainContainer => "Main backpack",
                Recipient::Container => "Container",
                Recipient::GoldPouch => "Gold pouch",
            };
            text(
                commands,
                skins,
                row,
                format!(
                    "Confirmed: {recipient}; fallback {}",
                    if *fallback { "on" } else { "off" }
                ),
            );
        } else {
            text(commands, skins, row, "Saved destination not available");
        }
        let buttons = row_node(commands, row);
        if matches!(
            confirmed,
            Some(Action::Destination {
                recipient: Recipient::MainContainer,
                ..
            })
        ) {
            button(
                commands,
                skins,
                buttons,
                key,
                Kind::OpenDestination(category),
                "Open",
                60.,
                panel,
            );
        }
        for (fallback, label) in [(false, "Use main"), (true, "Main + fallback")] {
            button(
                commands,
                skins,
                buttons,
                key,
                Kind::Request(Action::Destination {
                    category,
                    recipient: Recipient::MainContainer,
                    id: None,
                    fallback,
                }),
                label,
                102.,
                panel,
            );
        }
        gold_pouch_button(commands, skins, buttons, key, panel, category);
        if let Some(Action::Destination {
            category,
            recipient,
            id,
            fallback,
        }) = confirmed
        {
            button(
                commands,
                skins,
                row,
                key,
                Kind::Request(Action::Destination {
                    category: *category,
                    recipient: *recipient,
                    id: *id,
                    fallback: !*fallback,
                }),
                "Toggle confirmed fallback",
                190.,
                panel,
            );
        }
    }
}
fn gold_pouch_button(
    commands: &mut Commands,
    skins: &Skins,
    row: Entity,
    key: Key,
    panel: &Panel,
    category: Option<Category>,
) {
    let fallback = panel
        .saved_destinations
        .as_ref()
        .map(|saved| saved.fallback_to_main)
        .or_else(|| match panel.destinations.last() {
            Some(Action::Destination { fallback, .. }) => Some(*fallback),
            _ => None,
        });
    if !(panel.v2_selected
        && panel.handles_selected
        && matches!(category, None | Some(Category::Gold)))
    {
        return;
    }
    // An unknown fallback (no saved snapshot and no confirmed destination yet, e.g. a
    // session without capability 607) is offered as an explicit choice instead of a guess.
    let choices: &[(bool, &str, f32)] = match fallback {
        Some(true) => &[(true, "Use Gold Pouch", 140.)],
        Some(false) => &[(false, "Use Gold Pouch", 140.)],
        None => &[
            (true, "Gold Pouch + fallback", 190.),
            (false, "Gold Pouch, no fallback", 190.),
        ],
    };
    for &(fallback, label, width) in choices {
        button(
            commands,
            skins,
            row,
            key,
            Kind::Request(Action::Destination {
                category,
                recipient: Recipient::GoldPouch,
                id: None,
                fallback,
            }),
            label,
            width,
            panel,
        );
    }
}

fn column(commands: &mut Commands, parent: Entity) -> Entity {
    let entity = commands
        .spawn(Node {
            width: percent(100.),
            min_height: px(0.),
            flex_direction: FlexDirection::Column,
            row_gap: px(4.),
            flex_shrink: 0.,
            ..default()
        })
        .id();
    commands.entity(parent).add_child(entity);
    entity
}
fn row_node(commands: &mut Commands, parent: Entity) -> Entity {
    let entity = commands
        .spawn(Node {
            column_gap: px(4.),
            flex_wrap: FlexWrap::Wrap,
            row_gap: px(3.),
            flex_shrink: 0.,
            ..default()
        })
        .id();
    commands.entity(parent).add_child(entity);
    entity
}
fn text(commands: &mut Commands, skins: &Skins, parent: Entity, value: impl Into<String>) {
    let entity = commands
        .spawn(source::text(value, source::font(skins.font.clone(), false)))
        .try_insert((
            TextLayout::default(),
            Node {
                max_width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(entity);
}
// The button receives the canonical snapshot key and the source control's size/caption.
#[allow(clippy::too_many_arguments)]
fn button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    key: Key,
    kind: Kind,
    label: &str,
    width: f32,
    panel: &Panel,
) {
    let enabled = kind == Kind::Close || panel.selected && panel.pending.is_none();
    use crate::bevy_shell::gameplay_dialogs::PremiumLootControl;
    let requires_premium = matches!(
        &kind,
        Kind::Request(Action::Destination {
            category: Some(_),
            ..
        })
    );
    if matches!(
        &kind,
        Kind::Request(Action::Managed(
            DestinationEdit::Clear(DestinationKind::Obtain, _)
                | DestinationEdit::Clear(DestinationKind::Loot, Some(_))
        ))
    ) {
        // The managed row also contains its container picker.
        commands.entity(parent).try_insert(PremiumLootControl);
    }
    let mut entity = commands.spawn((
        source::button(skins.buttons.clone(), width),
        Control { key, kind },
    ));
    if requires_premium {
        entity.try_insert(PremiumLootControl);
    }
    if !enabled {
        entity.try_insert(InteractionDisabled);
    }
    let entity = entity.observe(activate).id();
    let text = commands
        .spawn(source::button_caption(label, skins.font.clone()))
        .id();
    commands.entity(entity).add_child(text);
    commands.entity(parent).add_child(entity);
}

#[derive(Component, Clone, Copy)]
struct FilterControl {
    key: Key,
    action: FilterAction,
}
#[derive(Clone, Copy)]
enum FilterAction {
    Choose(Mode, Entity),
    Add(Mode, oteryn_session::ItemEntry),
    Remove(Mode, u32),
}
fn carried(owner: &HostOwner) -> Vec<oteryn_session::ItemEntry> {
    let Some(play) = &owner.play else {
        return Vec::new();
    };
    let mut items = play.link.inventory_panel().rows();
    if let Some(views) = play.link.container_panel().views {
        for view in views.views.iter().filter(|view| view.browse.is_none()) {
            items.extend(&view.entries);
        }
    }
    items.sort_by_key(|item| item.handle);
    items.dedup_by_key(|item| item.handle);
    items
}
// Each item choice carries the exact snapshot key and authoritative carried handle.
#[allow(clippy::too_many_arguments)]
fn filter_button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    key: Key,
    action: FilterAction,
    label: &str,
    name: &str,
) {
    let entity = commands
        .spawn((
            source::button(skins.buttons.clone(), 210.),
            FilterControl { key, action },
            Name::new(name.to_owned()),
        ))
        .observe(filter_activate)
        .id();
    let caption = commands
        .spawn(source::button_caption(label, skins.font.clone()))
        .id();
    commands.entity(entity).add_child(caption);
    commands.entity(parent).add_child(entity);
}
fn filter_activate(
    event: On<Activate>,
    guard: ModalGuard,
    controls: Query<&FilterControl>,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    mut commands: Commands,
    skins: Res<Skins>,
) {
    if !guard.allows(event.entity) || owner.modal_active() {
        return;
    }
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    let Some((key, expected)) = &state.snapshot else {
        return;
    };
    let Some(play) = &owner.play else {
        return;
    };
    if *key != control.key
        || key.generation != owner.generation()
        || play.link.quick_loot_panel() != *expected
        || !expected.open
        || !expected.selected
        || expected.pending.is_some()
        || expected.managed
        || play.view.gameplay_input_blocked(&play.link)
    {
        return;
    }
    match control.action {
        FilterAction::Choose(mode, choices) => {
            commands.entity(choices).despawn_children();
            let items = carried(&owner);
            if items.is_empty() {
                text(&mut commands, &skins, choices, "No carried items available");
            }
            for item in items {
                filter_button(
                    &mut commands,
                    &skins,
                    choices,
                    *key,
                    FilterAction::Add(mode, item),
                    &format!("Item #{} ×{}", item.item_definition_ref, item.count),
                    &format!("quick_loot.pick.{}", item.handle),
                );
            }
        }
        FilterAction::Add(mode, item) => {
            if carried(&owner).contains(&item) {
                play.link.quick_loot_control(
                    2,
                    &[
                        item.item_definition_ref.to_string(),
                        if mode == Mode::Skip { "1" } else { "2" }.into(),
                    ],
                    0,
                );
            }
        }
        FilterAction::Remove(mode, definition) => {
            let entries = if mode == Mode::Skip {
                &expected.skipped
            } else {
                &expected.accepted
            };
            if entries.contains(&definition) {
                play.link.quick_loot_control(
                    3,
                    &[
                        definition.to_string(),
                        if mode == Mode::Skip { "1" } else { "2" }.into(),
                    ],
                    0,
                );
            }
        }
    }
}
