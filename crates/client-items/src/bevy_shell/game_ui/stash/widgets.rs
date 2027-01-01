use super::*;
use crate::bevy_shell::game_ui::parts::{self, HoverText, Picture, Tile, clear_button};
use crate::bevy_shell::ui::sheet;
use bevy::{
    input_focus::tab_navigation::{TabGroup, TabIndex},
    text::TextCursorStyle,
    ui::{Checked, InteractionDisabled},
    ui_widgets::{ScrollArea, TextInput},
};
fn recessed() -> BorderColor {
    BorderColor {
        left: Color::BLACK,
        top: Color::BLACK,
        right: Color::srgb_u8(116, 116, 116),
        bottom: Color::srgb_u8(116, 116, 116),
    }
}
fn polish() -> bool {
    use oteryn_client_ui::localization::{Language, current};
    current() == Language::Pl
}
/// The overlay and the frame of the window, which stay until it closes.
pub fn shell(commands: &mut Commands, skins: &Skins) -> (Entity, Entity) {
    let overlay = commands
        .spawn((
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("stash"),
            GlobalZIndex(166),
            TabGroup {
                order: 3,
                modal: true,
            },
            sheet::styled(
                "stash.overlay",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ),
        ))
        .id();
    let root = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            crate::bevy_shell::game_ui::dialog::dialog_frame(skins.frame.clone()),
            sheet::styled(
                "stash.panel",
                crate::bevy_shell::ui::window_layout::window(
                    "stash",
                    Node {
                        max_width: percent(95.),
                        max_height: percent(95.),
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                )
                .1,
            ),
        ))
        .id();
    commands.entity(overlay).add_child(root);
    source::dialog_caption(commands, root, tr("Stash"), skins.font.clone());
    (overlay, root)
}
/// Takes the content away. The overlay, the frame and its caption stay, so the window keeps its
/// place, its size and its depth.
pub fn clear(commands: &mut Commands, (overlay, frame): (Entity, Entity)) {
    crate::bevy_shell::game_ui::dialog::clear_frame(commands, frame);
    commands.queue(move |world: &mut World| {
        let others: Vec<Entity> = world
            .get::<Children>(overlay)
            .map(|children| children.iter().filter(|child| *child != frame).collect())
            .unwrap_or_default();
        for other in others {
            if let Ok(other) = world.get_entity_mut(other) {
                other.despawn();
            }
        }
    });
}
/// What the next content takes over from the last one.
#[derive(Default)]
pub struct Kept {
    /// The search field with the text and the cursor in it.
    pub search: Option<Entity>,
    /// The pictures of unchanged rows, by their handle.
    pub tiles: std::collections::HashMap<[u8; 16], Entity>,
}
/// Fills the empty window.
pub fn build(
    commands: &mut Commands,
    skins: &Skins,
    (overlay, root): (Entity, Entity),
    (state, panel): (&State, &StashPanel),
    focus: &mut InputFocus,
    kept: &mut Kept,
) {
    let mut status_parent = root;
    let question = match panel.container_stow {
        ContainerStow::Quoted { quantity, .. } => {
            Some(lfmt!("Stow {} objects from this container?", quantity))
        }
        _ => state
            .contents
            .map(|_| tr!("Stow everything in this container?").to_owned()),
    };
    if let Some(question) = question {
        label(commands, skins, root, question);
        let actions = line(commands, root);
        button(
            commands,
            skins,
            actions,
            state,
            Kind::ConfirmContainer,
            "Confirm stow",
            true,
        );
        button(
            commands,
            skins,
            actions,
            state,
            Kind::CancelContainer,
            "Cancel (Esc)",
            true,
        );
    } else if let Some(amount) = &state.amount {
        let caption = match amount.target {
            AmountTarget::Withdraw(row) => {
                if let Some(index) = visible_rows(panel).get(row) {
                    label(
                        commands,
                        skins,
                        root,
                        format!(
                            "{} {}",
                            tr("Withdraw"),
                            item_facts::key_name(&state.names, &panel.rows[*index].definition_key)
                        ),
                    );
                }
                "Withdraw (Enter)"
            }
            AmountTarget::Stow(handle) => {
                if let Some(item) = panel.carried.iter().find(|item| item.handle == handle) {
                    let name = item_facts::label(&state.names, item.item_definition_ref.get());
                    label(commands, skins, root, format!("{} {name}", tr("Stow")));
                }
                "Stow (Enter)"
            }
        };
        label(
            commands,
            skins,
            root,
            format!("{} (1–{})", tr("Amount"), amount.max),
        );
        let mut text = EditableText::new(amount.value.to_string());
        text.max_characters = Some(10);
        let field = commands
            .spawn((
                Quantity,
                TextInput,
                text,
                source::font(skins.font.clone(), false),
                TextColor(source::TEXT_COLOR),
                TextLayout::no_wrap(),
                TextCursorStyle::default(),
                TabIndex(0),
                bevy::text::EditableTextFilter::new(|letter| letter.is_ascii_digit()),
                source::frame(skins.inset.clone(), [1.; 4]),
                sheet::styled("stash.quantity", Node::default()),
            ))
            .id();
        commands.entity(root).add_child(field);
        super::amount::build(commands, skins, root, amount);
        focus.set(field, bevy::input_focus::FocusCause::Navigated);
        label(
            commands,
            skins,
            root,
            "Up/Down: ±10 · PageUp: maximum · PageDown: minimum",
        );
        button(commands, skins, root, state, Kind::Confirm, caption, true);
        button(
            commands,
            skins,
            root,
            state,
            Kind::Cancel,
            "Cancel (Esc)",
            true,
        );
    } else {
        // Two lines: search, order and a check box, then category, trader and the other box.
        let top = commands
            .spawn((
                ChildOf(root),
                sheet::styled(
                    "stash.top",
                    Node {
                        align_items: AlignItems::Center,
                        flex_wrap: FlexWrap::Wrap,
                        flex_shrink: 0.,
                        ..default()
                    },
                ),
            ))
            .id();
        let slot = commands
            .spawn((
                ChildOf(top),
                sheet::background("stash.search_box"),
                recessed(),
                sheet::styled(
                    "stash.search_box",
                    Node {
                        align_items: AlignItems::Center,
                        ..default()
                    },
                ),
            ))
            .id();
        label(commands, skins, slot, "Search");
        let search = kept
            .search
            .unwrap_or_else(|| search_field(commands, skins, &panel.query));
        commands
            .entity(search)
            .try_insert(HoverText(tr!("Type to search").into()));
        commands.entity(slot).add_child(search);
        clear_button(commands, skins, slot, search);
        let enabled = panel.selected && !panel.pending;
        let supply = SupplyFilter::parse(&panel.category);
        for combo in [Combo::Order, Combo::Category, Combo::Trader] {
            let anchor = commands
                .spawn((
                    ChildOf(top),
                    sheet::styled(
                        "stash.combo",
                        Node {
                            width: px(combo.width()),
                            ..default()
                        },
                    ),
                ))
                .id();
            let trigger = button(
                commands,
                skins,
                anchor,
                state,
                Kind::Menu(combo),
                &combo.caption(panel),
                enabled,
            );
            arrow(commands, trigger);
            if state.selector == Some(combo) && enabled {
                filters::open(commands, skins, anchor, state, combo, panel);
            }
            match combo {
                Combo::Order => supply_box(
                    commands,
                    skins,
                    top,
                    state,
                    SupplySelection::ExcludeDelivery,
                    (supply.exclude_delivery, enabled),
                ),
                Combo::Trader => supply_box(
                    commands,
                    skins,
                    top,
                    state,
                    SupplySelection::ExcludeImbuement,
                    (supply.exclude_imbuement, enabled),
                ),
                Combo::Category => {}
            }
        }
        let content = commands
            .spawn((
                ChildOf(root),
                sheet::styled(
                    "stash.content",
                    Node {
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.,
                        flex_basis: px(0.),
                        ..default()
                    },
                ),
            ))
            .id();
        let frame = commands
            .spawn((
                ChildOf(content),
                recessed(),
                sheet::styled(
                    "stash.list_frame",
                    Node {
                        flex_grow: 1.,
                        flex_basis: px(0.),
                        ..default()
                    },
                ),
                sheet::background("stash.list_frame"),
            ))
            .id();
        // Twenty pictures of 34 pixels stand in a line, three pixels apart.
        let list = commands
            .spawn((
                ChildOf(frame),
                ScrollArea,
                super::read_on::List,
                crate::bevy_shell::game_ui::dialog::RememberScroll("stash", 0),
                sheet::styled(
                    "stash.list",
                    Node {
                        flex_grow: 1.,
                        flex_basis: px(0.),
                        overflow: Overflow::scroll_y(),
                        flex_wrap: FlexWrap::Wrap,
                        align_content: AlignContent::FlexStart,
                        ..default()
                    },
                ),
            ))
            .id();
        parts::scrollbar(commands, frame, list);
        let rows = visible_rows(panel);
        if rows.is_empty() {
            label(commands, skins, list, "No matching items");
        }
        for (visible, index) in rows.into_iter().enumerate() {
            if let Some(tile) = kept.tiles.remove(&panel.rows[index].handle) {
                commands.entity(list).add_child(tile);
                commands.entity(tile).try_insert(Control {
                    generation: state.generation,
                    revision: state.revision,
                    kind: Kind::Row(visible),
                });
                continue;
            }
            item(
                commands,
                skins,
                list,
                state,
                &panel.rows[index],
                (visible, enabled),
            );
        }
        if !panel.carried.is_empty() {
            label(commands, skins, content, "Carried items");
            let carried = commands
                .spawn((
                    ScrollArea,
                    crate::bevy_shell::game_ui::dialog::RememberScroll("stash", 1),
                    sheet::styled(
                        "stash.footer_list",
                        Node {
                            overflow: Overflow::scroll_y(),
                            flex_wrap: FlexWrap::Wrap,
                            ..default()
                        },
                    ),
                ))
                .id();
            commands.entity(content).add_child(carried);
            for (row, item) in panel.carried.iter().enumerate() {
                let entity = button(
                    commands,
                    skins,
                    carried,
                    state,
                    Kind::Stow(row),
                    &format!(
                        "{} {} × {}",
                        tr("Stow"),
                        item_facts::label(&state.names, item.item_definition_ref.get()),
                        item.count
                    ),
                    enabled,
                );
                let appearance = Some(item.appearance_id).filter(|id| *id != 0).or_else(|| {
                    crate::play::PlayLink::definition_appearance(item.item_definition_ref.get())
                });
                picture_first(commands, entity, appearance);
                if state
                    .carried_menu
                    .is_some_and(|(selected, _)| selected == row)
                {
                    commands.entity(entity).try_insert(Checked);
                }
            }
        }
        if let Some((_, container)) = state.carried_menu {
            let menu = line(commands, content);
            let actions: &[(Kind, &str)] = if container {
                &[(Kind::StowContents, "Stow contents")]
            } else {
                &[
                    (Kind::StowAmount, "Stow quantity"),
                    (Kind::StowStack, "Stow stack"),
                    (Kind::StowMatching, "Stow all matching"),
                ]
            };
            if panel.actions_selected {
                for &(kind, caption) in actions {
                    button(commands, skins, menu, state, kind, caption, enabled);
                }
            }
            if container && panel.container_selected {
                button(
                    commands,
                    skins,
                    menu,
                    state,
                    Kind::PreviewContainer,
                    "Preview whole container",
                    enabled,
                );
            }
        }
        commands.spawn((
            ChildOf(overlay),
            prices::Label,
            source::text("", source::font(skins.font.clone(), false)),
            prices::tooltip_node(None),
            BackgroundColor(Color::srgb(0.08, 0.08, 0.08)),
            ZIndex(1),
        ));
        status_parent = content;
        commands.spawn((
            ChildOf(root),
            sheet::background("stash.separator"),
            sheet::styled(
                "stash.separator",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            sheet::border_color("stash.separator"),
            crate::bevy_shell::local_art::skin::Dress::Groove,
        ));
        let footer = line(commands, root);
        button(
            commands,
            skins,
            footer,
            state,
            Kind::ManageContainers,
            "Manage Containers",
            enabled && state.loot_available,
        );
        for (kind, caption, enabled) in [
            (Kind::Refresh, "Refresh", enabled),
            (Kind::Market, "Open Market", state.market_available),
            (Kind::Close, "Close", true),
        ] {
            button(commands, skins, footer, state, kind, caption, enabled);
        }
    }
    if !panel.selected {
        label(
            commands,
            skins,
            status_parent,
            "Stash is unavailable in this session",
        );
    }
    // The list that is already shown stays where it is.
    if panel.pending && panel.rows.is_empty() {
        label(commands, skins, status_parent, "Waiting for the server…");
    }
    if let Some(feedback) = &panel.feedback {
        label(commands, skins, status_parent, feedback);
    }
}
/// The name of a row in its hover text and its tile.
fn row_title(state: &State, row: &oteryn_client_ui::stash::stash::StashRow) -> String {
    let mut name = item_facts::key_name(&state.names, &row.definition_key);
    if row.migration_required {
        name.push_str(tr(" · migration required"));
    }
    name
}
/// The name of the tile of a row.
pub(super) fn row_name(state: &State, row: &oteryn_client_ui::stash::stash::StashRow) -> String {
    format!("{} × {}", row_title(state, row), row.quantity)
}
/// The picture of an item with its number; the name stands in the hover text.
fn item(
    commands: &mut Commands,
    skins: &Skins,
    list: Entity,
    state: &State,
    row: &oteryn_client_ui::stash::stash::StashRow,
    (visible, enabled): (usize, bool),
) {
    let name = row_title(state, row);
    let entity = parts::tile(
        commands,
        skins,
        list,
        Tile {
            picture: Picture::item_key(&row.definition_key, row.quantity),
            count: row.quantity.into(),
            disabled: row.quantity == 0 || row.migration_required,
            hover: name,
            button: true,
            ..default()
        },
    );
    let mut tile = commands.entity(entity);
    tile.try_insert((
        Name::new(row_name(state, row)),
        Row(row.handle),
        Control {
            generation: state.generation,
            revision: state.revision,
            kind: Kind::Row(visible),
        },
    ));
    if !enabled {
        tile.try_insert(InteractionDisabled);
    }
    tile.observe(activate).observe(menu::open);
}

/// A check box that leaves items out.
fn supply_box(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    state: &State,
    selection: SupplySelection,
    (checked, enabled): (bool, bool),
) {
    let caption = match selection {
        SupplySelection::ExcludeDelivery => "Exclude Delivery Items",
        SupplySelection::ExcludeImbuement => "Exclude Imbuement Items",
    };
    let mut entity = commands.spawn((
        ChildOf(parent),
        bevy::ui_widgets::Button,
        bevy::picking::hover::Hovered::default(),
        TabIndex(0),
        sheet::styled("stash.supply_box", source::checkbox_row(false)),
        Control {
            generation: state.generation,
            revision: state.revision,
            kind: Kind::Supply(selection),
        },
    ));
    if checked {
        entity.try_insert(Checked);
    }
    if !enabled {
        entity.try_insert(InteractionDisabled);
    }
    let entity = entity.observe(activate).id();
    let image = if checked {
        &skins.checked
    } else {
        &skins.unchecked
    };
    commands.spawn((source::checkbox_indicator(image.clone()), ChildOf(entity)));
    label(commands, skins, entity, caption);
}

fn search_field(commands: &mut Commands, skins: &Skins, value: &str) -> Entity {
    let mut text = EditableText::new(value);
    text.max_characters = Some(128);
    commands
        .spawn((
            Search,
            TextInput,
            text,
            source::font(skins.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            TextLayout::no_wrap(),
            TextCursorStyle::default(),
            TabIndex(0),
            sheet::styled(
                "stash.search",
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
        ))
        .id()
}

/// The mark of a button that opens a list.
fn arrow(commands: &mut Commands, button: Entity) {
    for i in 0..4 {
        let line = i as f32;
        commands.entity(button).with_child((
            sheet::styled(
                "stash.arrow.line",
                Node {
                    position_type: PositionType::Absolute,
                    right: px(6. + line),
                    top: px(8. + line),
                    width: px(7. - 2. * line),
                    ..default()
                },
            ),
            BackgroundColor(source::TEXT_COLOR),
            Pickable::IGNORE,
        ));
    }
}

/// The picture of the item before the caption of its button.
fn picture_first(commands: &mut Commands, button: Entity, appearance: Option<u16>) {
    if let Some(appearance) = appearance {
        let picture = item_facts::picture(commands, button, appearance, 1, false);
        commands.entity(button).insert_children(0, &[picture]);
    }
}

fn label(commands: &mut Commands, skins: &Skins, parent: Entity, value: impl Into<String>) {
    let text = commands
        .spawn(source::text(
            tr(value.into().as_str()),
            source::font(skins.font.clone(), false),
        ))
        .id();
    commands.entity(parent).add_child(text);
}
// Every button carries the exact displayed session and projection revision.
pub fn button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    state: &State,
    kind: Kind,
    caption: &str,
    enabled: bool,
) -> Entity {
    let width = match kind {
        Kind::Menu(combo) => combo.width(),
        Kind::Pick(combo, _) => combo.width() - 4.,
        Kind::PreviewContainer => 175.,
        Kind::ManageContainers => 128.,
        Kind::Close | Kind::Refresh => 43.,
        Kind::Market => 86.,
        Kind::Stow(_) => 180.,
        _ => 130.,
    };
    let mut entity = commands.spawn((
        source::button(skins.buttons.clone(), width),
        Control {
            generation: state.generation,
            revision: state.revision,
            kind,
        },
    ));
    if !enabled {
        entity.try_insert(InteractionDisabled);
    }
    let entity = entity.observe(activate).id();
    if matches!(kind, Kind::Stow(_)) {
        commands.entity(entity).try_insert(sheet::styled(
            "stash.item",
            Node {
                width: px(width),
                height: Val::Auto,
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                ..default()
            },
        ));
    }
    if matches!(
        kind,
        Kind::ManageContainers | Kind::Close | Kind::Refresh | Kind::Market
    ) {
        // A longer translation widens its button.
        commands
            .entity(entity)
            .entry::<Node>()
            .and_modify(move |mut node| {
                node.width = auto();
                node.min_width = px(width);
                node.padding = px(4.).horizontal();
            });
    }
    let text = commands
        .spawn(source::button_caption(tr(caption), skins.font.clone()))
        .id();
    commands.entity(entity).add_child(text);
    commands.entity(parent).add_child(entity);
    entity
}

fn line(commands: &mut Commands, parent: Entity) -> Entity {
    let entity = commands
        .spawn(sheet::styled(
            "stash.line",
            Node {
                align_items: AlignItems::Center,
                justify_content: JustifyContent::SpaceBetween,
                flex_shrink: 0.,
                flex_wrap: FlexWrap::Wrap,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(entity);
    entity
}

pub(super) fn tr(text: &str) -> &str {
    if !polish() {
        return text;
    }
    match text {
        "Stash" => "Magazyn",
        "Confirm stow" => "Potwierdź",
        "Cancel (Esc)" => "Anuluj (Esc)",
        "Withdraw" => "Pobierz",
        "Withdraw (Enter)" => "Pobierz (Enter)",
        "Stow (Enter)" => "Odłóż (Enter)",
        "Amount" => "Ilość",
        "Up/Down: ±10 · PageUp: maximum · PageDown: minimum" => {
            "Góra/dół: ±10 · PageUp: maksimum · PageDown: minimum"
        }
        "Search" => "Szukaj",
        "No Trader Selected" => "Bez kupca",
        "Sell to" => "Sprzedaje się u:",
        "Name (A-Z)" => "Nazwa (A-Z)",
        "Name (Z-A)" => "Nazwa (Z-A)",
        "Quantity (High to Low)" => "Ilość (malejąco)",
        "Quantity (Low to High)" => "Ilość (rosnąco)",
        " · migration required" => " · wymaga migracji",
        "Stow" => "Odłóż",
        "Carried items" => "Przedmioty w ekwipunku",
        "Stow contents" => "Odłóż zawartość",
        "Stow quantity" => "Podaj ilość",
        "Stow stack" => "Odłóż stos",
        "Stow all matching" => "Odłóż wszystkie tego typu",
        "Preview whole container" => "Podgląd pojemnika",
        "No matching items" => "Brak pasujących przedmiotów",
        "Manage Containers" => "Zarządzaj pojemnikami",
        "Refresh" => "Odśwież",
        "Open Market" => "Otwórz rynek",
        "Close" => "Zamknij",
        "Stash is unavailable in this session" => "Magazyn jest niedostępny w tej sesji.",
        "Waiting for the server…" => "Oczekiwanie na serwer…",
        "Show All" => "Pokaż wszystko",
        "Show Ammunition" => "Pokaż amunicję",
        "Show Amulets" => "Pokaż amulety",
        "Show Armors" => "Pokaż zbroje",
        "Show Axes" => "Pokaż topory",
        "Show Boots" => "Pokaż buty",
        "Show Clubs" => "Pokaż broń obuchową",
        "Show Containers" => "Pokaż pojemniki",
        "Show Distance Weapons" => "Pokaż broń dystansową",
        "Show Fist Weapons" => "Pokaż broń do walki wręcz",
        "Show Food" => "Pokaż jedzenie",
        "Show Helmets/Hats" => "Pokaż hełmy i czapki",
        "Show Legs" => "Pokaż spodnie",
        "Show Others" => "Pokaż pozostałe",
        "Show Potions" => "Pokaż mikstury",
        "Show Rings" => "Pokaż pierścienie",
        "Show Runes" => "Pokaż runy",
        "Show Shields" => "Pokaż tarcze",
        "Show Swords" => "Pokaż miecze",
        "Show Wands/Rods" => "Pokaż różdżki i kostury",
        "Show Delivery Items" => "Pokaż przedmioty do dostawy",
        "Show Imbuement Items" => "Pokaż materiały do nasycania",
        "Exclude Delivery Items" => "Ukryj przedmioty do dostawy",
        "Exclude Imbuement Items" => "Ukryj materiały do nasycania",
        _ => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_client_ui::localization::{Language, with_language};
    #[test]
    fn stash_localization_preserves_unknown_item_keys() {
        with_language(Language::Pl, || {
            assert_eq!(tr("Stash"), "Magazyn");
            assert_eq!(tr("Show Delivery Items"), "Pokaż przedmioty do dostawy");
            assert_eq!(tr("item.apple"), "item.apple");
        });
    }
}
