use super::*;
mod destinations;
mod pick;
mod search;
pub(in crate::bevy_shell) use pick::LootPick;
pub(super) use pick::watch as watch_pick;
pub(super) use search::project as filter_items;

fn pl() -> bool {
    use oteryn_client_ui::localization::{Language, current};
    current() == Language::Pl
}

fn label_for(label: &str) -> &str {
    if !pl() {
        return label;
    }
    match label {
        "Manage Loot Containers" => "Zarządzaj pojemnikami na łup",
        "Manage Containers" => "Zarządzaj pojemnikami",
        "QuickLoot filter" => "Filtr łupu",
        "Skip listed items" => "Pomiń z listy",
        "Only listed items" => "Tylko z listy",
        "Clear skipped" => "Wyczyść pomijane",
        "Clear accepted" => "Wyczyść zbierane",
        "Add to skipped" => "Dodaj do pomijanych",
        "Add to accepted" => "Dodaj do zbieranych",
        "Item Catalogue" => "Katalog przedmiotów",
        "Get Premium" => "Kup Premium",
        "Close" => "Zamknij",
        "Loot" => "Łup",
        "Obtain" => "Zdobyte",
        "Set" => "Ustaw",
        "Main" => "Plecak",
        "Bag" => "Torba",
        "Pouch" => "Sakwa",
        "Loot nearby" => "Zbierz w pobliżu",
        "Loot containers" => "Pojemniki na łup",
        "Obtained item containers" => "Pojemniki na zdobyte przedmioty",
        "Default" => "Domyślny",
        "Main backpack" => "Główny plecak",
        "Assigned container" => "Przypisany pojemnik",
        "Container" => "Pojemnik",
        "Gold pouch" => "Sakwa na złoto",
        "Unassigned" => "Nieprzypisany",
        "Open" => "Otwórz",
        "Use main" => "Główny",
        "Clear" => "Wyczyść",
        "Main + fallback" => "Główny i zapasowy",
        "Toggle confirmed fallback" => "Zmień zapasowy pojemnik",
        "Use Gold Pouch" => "Użyj sakwy",
        "Gold Pouch + fallback" => "Sakwa z zapasowym",
        "Gold Pouch, no fallback" => "Sakwa bez zapasowego",
        "Choose container" => "Wybierz pojemnik",
        "Distribute items" => "Rozdziel przedmioty",
        "Read saved destinations" => "Wczytaj przypisania",
        "Backpack fallback: on" | "Backpack fallback: off" => "Główny plecak jako zapasowy",
        "Confirmed: skip listed items" => "Pomijaj przedmioty z listy",
        "Confirmed: only listed items" => "Zbieraj tylko przedmioty z listy",
        "Saved filter mode not available" => "Brak danych o filtrze",
        "Saved destination not available" => "Brak danych o pojemniku",
        "No carried containers available" => "Nie masz dostępnych pojemników",
        "You can only select containers you carry in your inventory." => {
            "Możesz wybrać tylko pojemniki ze swojego ekwipunku."
        }
        "No carried items available" => "Nie masz dostępnych przedmiotów",
        "Last confirmed result:" => "Ostatni wynik",
        "No items reported" => "Brak przedmiotów",
        "Quick loot is unavailable in this session" => {
            "Szybkie zbieranie jest niedostępne w tej sesji."
        }
        _ => destinations::category_label(label),
    }
}

#[test]
fn polish_quick_loot_controls_leave_english_intact() {
    use oteryn_client_ui::localization::{Language, with_language};
    with_language(Language::Pl, || {
        assert_eq!(label_for("Manage Containers"), "Zarządzaj pojemnikami");
        assert_eq!(label_for("Choose container"), "Wybierz pojemnik");
        assert_eq!(label_for("Set"), "Ustaw");
        assert_eq!(label_for("Loot"), "Łup");
        assert_eq!(label_for("Obtain"), "Zdobyte");
        assert_eq!(label_for("Close"), "Zamknij");
    });
    with_language(Language::En, || {
        assert_eq!(label_for("Manage Containers"), "Manage Containers");
        assert_eq!(label_for("Loot"), "Loot");
        assert_eq!(label_for("Obtain"), "Obtain");
    });
}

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
            crate::bevy_shell::game_ui::install::dialog_frame(skins.frame.clone()),
            Node {
                width: px(super::super::otui::QUICKLOOT[0]),
                height: px(super::super::otui::QUICKLOOT[1]),
                max_width: percent(95.),
                max_height: percent(95.),
                padding: UiRect {
                    left: px(16.),
                    right: px(16.),
                    top: px(36.),
                    bottom: px(16.),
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
        label_for("Manage Containers"),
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
    names: &item_facts::Names,
) {
    if let Some(content) = widgets.content.take() {
        commands.entity(content).despawn();
    }
    let content = commands
        .spawn(Node {
            width: percent(100.),
            flex_grow: 1.,
            min_height: px(0.),
            flex_direction: FlexDirection::Column,
            row_gap: px(5.),
            ..default()
        })
        .id();
    commands.entity(widgets.panel).add_child(content);
    widgets.content = Some(content);
    let body = commands
        .spawn(Node {
            width: percent(100.),
            flex_grow: 1.,
            flex_basis: px(0.),
            min_height: px(0.),
            column_gap: px(4.),
            ..default()
        })
        .id();
    commands.entity(content).add_child(body);
    let left = pane(
        commands,
        body,
        "quick_loot.left",
        super::super::otui::LOOT_COLUMNS[0],
    );
    let middle = pane(
        commands,
        body,
        "quick_loot.middle",
        super::super::otui::LOOT_COLUMNS[1],
    );
    let right = pane(
        commands,
        body,
        "quick_loot.right",
        super::super::otui::LOOT_COLUMNS[2],
    );
    let footer = row_node(commands, content);
    commands
        .entity(footer)
        .try_insert(Node {
            width: percent(100.),
            flex_shrink: 0.,
            border: UiRect::top(px(1.)),
            padding: UiRect::top(px(6.)),
            align_items: AlignItems::Center,
            column_gap: px(4.),
            ..default()
        })
        .try_insert(BorderColor::all(Color::srgb_u8(28, 28, 28)));
    if panel.destinations_selected {
        destinations::header(commands, skins, left, key, panel);
    }
    let destinations = scrolling(commands, left, "quick_loot.destinations", 0);
    if panel.destinations_selected {
        destinations::render(commands, skins, destinations, footer, key, panel);
    } else {
        legacy_destinations(commands, skins, destinations, key, panel);
    }
    let filters = commands
        .spawn((
            ChildOf(middle),
            ScrollArea,
            crate::bevy_shell::game_ui::install::RememberScroll("quick_loot", 1),
            Node {
                width: percent(100.),
                min_height: px(0.),
                flex_grow: 1.,
                flex_basis: px(0.),
                overflow: Overflow::scroll_y(),
                padding: px(5.).all(),
                border: px(1.).all(),
                flex_direction: FlexDirection::Column,
                row_gap: px(4.),
                ..default()
            },
            BorderColor::all(Color::srgb_u8(27, 27, 27)),
        ))
        .id();
    search::spawn(commands, skins, right);
    let items = scrolling(commands, right, "quick_loot.items", 2);
    text(commands, skins, filters, "QuickLoot filter");
    button(
        commands,
        skins,
        footer,
        key,
        Kind::Catalogue,
        "Item Catalogue",
        128.,
        panel,
    );
    button(
        commands,
        skins,
        middle,
        key,
        Kind::Store,
        "Get Premium",
        140.,
        panel,
    );
    for (mode, label, clear) in [
        (Mode::Skip, "Skip listed items", "Clear skipped"),
        (Mode::Accept, "Only listed items", "Clear accepted"),
    ] {
        button(
            commands,
            skins,
            filters,
            key,
            Kind::Request(Action::Select(mode)),
            label,
            126.,
            panel,
        );
        button(
            commands,
            skins,
            filters,
            key,
            Kind::Request(Action::Clear(mode)),
            clear,
            126.,
            panel,
        );
    }
    let choices = column(commands, items);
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
            if mode == Mode::Skip {
                "Add to skipped"
            } else {
                "Add to accepted"
            },
            &format!("quick_loot.add.{name}"),
            names,
        );
        for definition in entries {
            let item = item_facts::label(names, *definition);
            filter_button(
                commands,
                skins,
                items,
                key,
                FilterAction::Remove(mode, *definition),
                &if pl() {
                    format!(
                        "Usuń {item} ({})",
                        if mode == Mode::Skip {
                            "pomijane"
                        } else {
                            "zbierane"
                        }
                    )
                } else {
                    format!("Remove {item} from {name}")
                },
                &format!("quick_loot.remove.{name}.{definition}"),
                names,
            );
        }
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
    let known = panel.skipped.len() + panel.accepted.len();
    text(
        commands,
        skins,
        filters,
        if pl() {
            format!("Wpisy filtra: {known}")
        } else {
            format!("{known} filter entries confirmed this session")
        },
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
                let accepted = result.items.iter().filter(|item| item.accepted).count();
                let total = result.items.len();
                if pl() {
                    format!("Zebrano {accepted} z {total}")
                } else {
                    format!("Looted {accepted} of {total} items")
                }
            },
        );
    }
    let status = commands
        .spawn((
            ChildOf(footer),
            Node {
                flex_basis: px(0.),
                flex_grow: 1.,
                min_width: px(0.),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    if !panel.selected {
        text(
            commands,
            skins,
            status,
            "Quick loot is unavailable in this session",
        );
    }
    if !panel.feedback.is_empty() {
        text(commands, skins, status, &panel.feedback);
    }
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
        if pl() { 55. } else { 43. },
        panel,
    );
}
fn pane(commands: &mut Commands, body: Entity, name: &'static str, width: f32) -> Entity {
    commands
        .spawn((
            ChildOf(body),
            Name::new(name),
            Node {
                width: px(width),
                min_width: px(0.),
                flex_direction: FlexDirection::Column,
                row_gap: px(4.),
                ..default()
            },
        ))
        .id()
}

fn scrolling(commands: &mut Commands, parent: Entity, name: &'static str, index: u32) -> Entity {
    let outer = commands
        .spawn((
            ChildOf(parent),
            Node {
                width: percent(100.),
                flex_basis: px(0.),
                min_height: px(0.),
                flex_grow: 1.,
                border: px(1.).all(),
                ..default()
            },
            BorderColor::all(Color::srgba_u8(0, 0, 0, 120)),
            BackgroundColor(if index == 0 {
                Color::srgba_u8(255, 255, 255, 17)
            } else {
                Color::srgb_u8(65, 65, 65)
            }),
        ))
        .id();
    let target = commands
        .spawn((
            ChildOf(outer),
            Name::new(name),
            ScrollArea,
            crate::bevy_shell::game_ui::install::RememberScroll("quick_loot", index),
            Node {
                width: percent(100.),
                padding: UiRect {
                    right: px(13.),
                    top: px(1.),
                    bottom: px(3.),
                    left: px(1.),
                },
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    super::super::hud_panes::scroll::spawn(commands, outer, None, target);
    target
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
                if pl() {
                    format!(
                        "{} · zapasowy: {}",
                        label_for(recipient),
                        if *fallback { "tak" } else { "nie" }
                    )
                } else {
                    format!(
                        "Confirmed: {recipient}; fallback {}",
                        if *fallback { "on" } else { "off" }
                    )
                },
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
        .spawn(source::text(
            label_for(&value.into()).to_owned(),
            source::font(skins.font.clone(), false),
        ))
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
    let selected_mode = matches!(&kind, Kind::Request(Action::Select(mode)) if Some(*mode) == panel.active_filter_mode);
    let mut entity = commands.spawn((
        source::button(skins.buttons.clone(), width),
        Control { key, kind },
    ));
    if selected_mode {
        entity.try_insert(bevy::ui::Checked);
    }
    if requires_premium {
        entity.try_insert(PremiumLootControl);
    }
    if !enabled {
        entity.try_insert(InteractionDisabled);
    }
    let entity = entity.observe(activate).id();
    if let Some(saved) = &panel.saved_destinations
        && matches!(label, "Backpack fallback: on" | "Backpack fallback: off")
    {
        commands.spawn((
            ChildOf(entity),
            Pickable::IGNORE,
            ImageNode::new(if saved.fallback_to_main {
                skins.checked.clone()
            } else {
                skins.unchecked.clone()
            }),
            Node {
                width: px(12.),
                height: px(12.),
                position_type: PositionType::Absolute,
                left: px(5.),
                top: px(3.),
                ..default()
            },
        ));
    }
    let text = commands
        .spawn(source::button_caption(label_for(label), skins.font.clone()))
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
    names: &item_facts::Names,
) {
    let entity = commands
        .spawn((
            source::button(
                skins.buttons.clone(),
                if matches!(action, FilterAction::Choose(..)) {
                    126.
                } else {
                    210.
                },
            ),
            FilterControl { key, action },
            Name::new(name.to_owned()),
        ))
        .observe(filter_activate)
        .id();
    let item = match action {
        FilterAction::Add(_, item) => Some((item.item_definition_ref.get(), item.appearance_id)),
        FilterAction::Remove(_, definition) => Some((definition, 0)),
        FilterAction::Choose(..) => None,
    };
    if let Some((definition, seen)) = item {
        commands.entity(entity).try_insert((
            search::Item {
                number: definition.to_string(),
                name: item_facts::label(names, definition).to_lowercase(),
            },
            Node {
                width: percent(100.),
                height: px(36.),
                margin: UiRect::bottom(px(2.)),
                flex_shrink: 0.,
                padding: px(4.).horizontal(),
                column_gap: px(6.),
                align_items: AlignItems::Center,
                ..default()
            },
        ));
        let appearance = Some(seen)
            .filter(|seen| *seen != 0)
            .or_else(|| crate::play::PlayLink::definition_appearance(definition));
        if let Some(appearance) = appearance {
            item_facts::picture(commands, entity, appearance, 1, false);
        }
    }
    let caption = commands
        .spawn(source::button_caption(label_for(label), skins.font.clone()))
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
            let names = item_facts::names(&play.link);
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
                    &format!(
                        "{} ×{}",
                        item_facts::label(&names, item.item_definition_ref.get()),
                        item.count
                    ),
                    &format!("quick_loot.pick.{}", item.handle),
                    &names,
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
