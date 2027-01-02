use super::*;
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
pub(super) fn build(
    commands: &mut Commands,
    skins: &Skins,
    state: &State,
    panel: &StashPanel,
    focus: &mut InputFocus,
) -> Entity {
    let overlay = commands
        .spawn((
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("stash"),
            GlobalZIndex(166),
            TabGroup {
                order: 3,
                modal: true,
            },
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .id();
    let root = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            crate::bevy_shell::game_ui::install::dialog_frame(skins.frame.clone()),
            Node {
                width: px(super::super::otui::STASH[0]),
                height: px(super::super::otui::STASH[1]),
                max_width: percent(95.),
                max_height: percent(95.),
                padding: UiRect {
                    top: px(31.),
                    left: px(16.),
                    right: px(16.),
                    bottom: px(16.),
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(6.),
                ..default()
            },
        ))
        .id();
    commands.entity(overlay).add_child(root);
    source::dialog_caption(commands, root, tr("Supply Stash"), skins.font.clone());
    let mut status_parent = root;
    let question = match panel.container_stow {
        ContainerStow::Quoted { quantity, .. } if polish() => {
            Some(format!("Odłożyć przedmioty z pojemnika ({quantity})?"))
        }
        ContainerStow::Quoted { quantity, .. } => {
            Some(format!("Stow {quantity} objects from this container?"))
        }
        _ => state
            .contents
            .map(|_| "Stow everything in this container?".to_owned()),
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
                        format!("{} {}", tr("Withdraw"), panel.rows[*index].definition_key),
                    );
                }
                "Withdraw (Enter)"
            }
            AmountTarget::Stow(_) => "Stow (Enter)",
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
                source::frame(skins.inset.clone(), [1.; 4]),
                Node {
                    width: px(150.),
                    height: px(25.),
                    padding: px(4.).all(),
                    ..default()
                },
            ))
            .id();
        commands.entity(root).add_child(field);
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
        let supply = SupplyFilter::parse(&panel.category);
        let category = if supply.special_label().is_some() {
            ""
        } else {
            &supply.category
        };
        let top = line(commands, root);
        for (field, caption, value) in [
            (Field::Search, "Search", panel.query.as_str()),
            (Field::Category, "Category", category),
            (Field::Trader, "Trader", panel.trader.as_str()),
        ] {
            let width = if matches!(field, Field::Search) {
                160.
            } else {
                190.
            };
            let slot = commands
                .spawn((
                    ChildOf(top),
                    BackgroundColor(Color::srgb_u8(55, 55, 55)),
                    recessed(),
                    Node {
                        width: px(width),
                        height: px(20.),
                        border: px(1.).all(),
                        padding: px(2.).horizontal(),
                        align_items: AlignItems::Center,
                        column_gap: px(4.),
                        ..default()
                    },
                ))
                .id();
            label(commands, skins, slot, caption);
            let mut text = EditableText::new(value);
            text.max_characters = Some(128);
            let entity = commands
                .spawn((
                    field,
                    TextInput,
                    text,
                    source::font(skins.font.clone(), false),
                    TextColor(source::TEXT_COLOR),
                    TextLayout::no_wrap(),
                    TextCursorStyle::default(),
                    TabIndex(0),
                    Node {
                        flex_grow: 1.,
                        flex_basis: px(0.),
                        min_width: px(0.),
                        height: px(18.),
                        overflow: Overflow::clip(),
                        ..default()
                    },
                ))
                .id();
            commands.entity(slot).add_child(entity);
        }
        let enabled = panel.selected && !panel.pending;
        let caption = tr(supply.special_label().unwrap_or("Show All"));
        button(
            commands,
            skins,
            top,
            state,
            Kind::SupplyMenu,
            caption,
            enabled,
        );
        let content = commands
            .spawn((
                ChildOf(root),
                recessed(),
                Node {
                    margin: UiRect::top(px(3.)),
                    border: px(1.).all(),
                    padding: px(3.).all(),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(4.),
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_height: px(0.),
                    ..default()
                },
            ))
            .id();
        let filters = line(commands, content);
        supply_controls(commands, skins, content, filters, state, &supply, enabled);
        if !panel.carried.is_empty() {
            label(commands, skins, content, "Carried items");
            let carried = commands
                .spawn((
                    ScrollArea,
                    crate::bevy_shell::game_ui::install::RememberScroll("stash", 1),
                    Node {
                        max_height: px(90.),
                        overflow: Overflow::scroll_y(),
                        column_gap: px(5.),
                        flex_wrap: FlexWrap::Wrap,
                        ..default()
                    },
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
                        tr("Stow item"),
                        item.item_definition_ref,
                        item.count
                    ),
                    enabled,
                );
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
        for (kind, caption) in [
            (Kind::Filter, "Apply filters".to_owned()),
            (
                Kind::Reverse,
                match (panel.sort, panel.reverse) {
                    (oteryn_client_ui::stash::Sort::Name, false) => "Name: ascending",
                    (oteryn_client_ui::stash::Sort::Name, true) => "Name: descending",
                    (oteryn_client_ui::stash::Sort::Stock, false) => "Quantity: descending",
                    (oteryn_client_ui::stash::Sort::Stock, true) => "Quantity: ascending",
                }
                .into(),
            ),
            (
                Kind::Sort,
                match panel.sort {
                    oteryn_client_ui::stash::Sort::Name => "Sort: Name",
                    oteryn_client_ui::stash::Sort::Stock => "Sort: Stock",
                }
                .to_owned(),
            ),
        ] {
            button(commands, skins, filters, state, kind, &caption, enabled);
        }
        let list = commands
            .spawn((
                ScrollArea,
                crate::bevy_shell::game_ui::install::RememberScroll("stash", 0),
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_height: px(0.),
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(3.),
                    ..default()
                },
            ))
            .id();
        commands.entity(content).add_child(list);
        let rows = visible_rows(panel);
        if rows.is_empty() {
            label(commands, skins, list, "No matching items");
        }
        for (visible, index) in rows.into_iter().enumerate() {
            let row = &panel.rows[index];
            // Definition keys are the available names; no appearance binding is sent.
            let entity = button(
                commands,
                skins,
                list,
                state,
                Kind::Row(visible),
                &oteryn_client_ui::stash::row_label(row),
                enabled && row.quantity > 0,
            );
            commands.entity(entity).observe(open_row_menu).try_insert((
                Row(row.handle),
                TabIndex(0),
                bevy::picking::hover::Hovered::default(),
            ));
            if state.row_menu == Some(row.handle) {
                let menu = line(commands, list);
                for (action, caption, available) in [
                    (
                        StashRowAction::Market,
                        "Market",
                        state.market_available && row.can_open_market(),
                    ),
                    (StashRowAction::LootAdd, "Loot add", state.loot_available),
                    (
                        StashRowAction::LootRemove,
                        "Loot remove",
                        state.loot_available,
                    ),
                ] {
                    if available {
                        button(
                            commands,
                            skins,
                            menu,
                            state,
                            Kind::RowAction(row.handle, action),
                            caption,
                            enabled,
                        );
                    }
                }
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
            BackgroundColor(Color::srgb_u8(32, 32, 32)),
            Node {
                height: px(2.),
                border: UiRect::bottom(px(1.)),
                margin: UiRect::vertical(px(5.)),
                flex_shrink: 0.,
                ..default()
            },
            BorderColor::all(Color::srgb_u8(112, 112, 112)),
        ));
        let footer = line(commands, root);
        button(
            commands,
            skins,
            footer,
            state,
            Kind::ManageContainers,
            "Manage Containers",
            enabled,
        );
        label(
            commands,
            skins,
            footer,
            format!("{} {}", tr("Page"), panel.page.saturating_add(1)),
        );
        for (kind, caption, enabled) in [
            (Kind::Previous, "Previous", enabled && panel.page > 0),
            (Kind::Next, "Next", enabled && panel.has_more),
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
    if panel.pending {
        label(commands, skins, status_parent, "Waiting for the server…");
    }
    if let Some(feedback) = &panel.feedback {
        label(commands, skins, status_parent, feedback);
    }
    overlay
}
fn supply_controls(
    commands: &mut Commands,
    skins: &Skins,
    root: Entity,
    filters: Entity,
    state: &State,
    supply: &SupplyFilter,
    enabled: bool,
) {
    for (selection, checked, caption) in [
        (
            SupplySelection::ExcludeDelivery,
            supply.exclude_delivery,
            "Exclude Delivery Items",
        ),
        (
            SupplySelection::ExcludeImbuement,
            supply.exclude_imbuement,
            "Exclude Imbuement Items",
        ),
    ] {
        let entity = button(
            commands,
            skins,
            filters,
            state,
            Kind::Supply(selection),
            caption,
            enabled,
        );
        if checked {
            commands.entity(entity).try_insert(Checked);
        }
    }

    let menu = line(commands, root);
    commands.entity(menu).try_insert((
        SupplyMenu,
        Node {
            display: Display::None,
            column_gap: px(5.),
            flex_wrap: FlexWrap::Wrap,
            ..default()
        },
    ));
    for (selection, caption) in [
        (SupplySelection::ShowAll, "Show All"),
        (SupplySelection::Delivery, "Show Delivery Items"),
        (SupplySelection::Imbuement, "Show Imbuement Items"),
    ] {
        button(
            commands,
            skins,
            menu,
            state,
            Kind::Supply(selection),
            caption,
            enabled,
        );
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
fn button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    state: &State,
    kind: Kind,
    caption: &str,
    enabled: bool,
) -> Entity {
    let width = match kind {
        Kind::SupplyMenu => 190.,
        Kind::PreviewContainer => 175.,
        Kind::ManageContainers => 140.,
        Kind::Close => 110.,
        Kind::Previous | Kind::Next | Kind::Refresh | Kind::Filter => 88.,
        Kind::Market | Kind::Sort => 110.,
        Kind::Reverse => 145.,
        Kind::Stow(_) => 143.,
        Kind::Supply(SupplySelection::ExcludeDelivery | SupplySelection::ExcludeImbuement) => 177.,
        Kind::Supply(_) => 175.,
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
    if matches!(kind, Kind::Row(_)) {
        commands.entity(entity).try_insert(Node {
            width: percent(100.),
            min_height: px(28.),
            height: Val::Auto,
            padding: px(4.).all(),
            flex_shrink: 0.,
            align_items: AlignItems::Center,
            ..default()
        });
    }
    let text = commands
        .spawn(source::button_caption(tr(caption), skins.font.clone()))
        .id();
    if matches!(kind, Kind::Row(_)) {
        commands.entity(text).try_insert(Node {
            max_width: percent(100.),
            flex_shrink: 1.,
            ..default()
        });
    }
    commands.entity(entity).add_child(text);
    commands.entity(parent).add_child(entity);
    entity
}

fn line(commands: &mut Commands, parent: Entity) -> Entity {
    let entity = commands
        .spawn(Node {
            column_gap: px(5.),
            row_gap: px(3.),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::SpaceBetween,
            flex_shrink: 0.,
            flex_wrap: FlexWrap::Wrap,
            ..default()
        })
        .id();
    commands.entity(parent).add_child(entity);
    entity
}

fn tr(text: &str) -> &str {
    if !polish() {
        return text;
    }
    match text {
        "Supply Stash" => "Magazyn zapasów",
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
        "Category" => "Kategoria",
        "Trader" => "Kupiec",
        "Carried items" => "Przedmioty w ekwipunku",
        "Stow item" => "Odłóż",
        "Stow contents" => "Odłóż zawartość",
        "Stow everything in this container?" => "Odłożyć całą zawartość tego pojemnika?",
        "Stow quantity" => "Podaj ilość",
        "Stow stack" => "Odłóż stos",
        "Stow all matching" => "Odłóż wszystkie tego typu",
        "Preview whole container" => "Podgląd pojemnika",
        "Apply filters" => "Filtruj",
        "Name: ascending" => "Nazwa rosnąco",
        "Name: descending" => "Nazwa malejąco",
        "Quantity: descending" => "Ilość malejąco",
        "Quantity: ascending" => "Ilość rosnąco",
        "Sort: Name" => "Sortuj wg nazwy",
        "Sort: Stock" => "Sortuj wg ilości",
        "No matching items" => "Brak pasujących przedmiotów",
        "Market" => "Rynek",
        "Loot add" => "Dodaj do łupów",
        "Loot remove" => "Usuń z łupów",
        "Page" => "Strona",
        "Manage Containers" => "Zarządzaj pojemnikami",
        "Previous" => "Wstecz",
        "Next" => "Dalej",
        "Refresh" => "Odśwież",
        "Open Market" => "Otwórz rynek",
        "Close" => "Zamknij",
        "Stash is unavailable in this session" => "Magazyn jest niedostępny w tej sesji.",
        "Waiting for the server…" => "Oczekiwanie na serwer…",
        "You can’t use stash right now." => "Nie możesz teraz korzystać z magazynu.",
        "You can't use stash right now." => "Nie możesz teraz korzystać z magazynu.",
        "Show All" => "Pokaż wszystko",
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
            assert_eq!(tr("Supply Stash"), "Magazyn zapasów");
            assert_eq!(tr("Show Delivery Items"), "Pokaż przedmioty do dostawy");
            assert_eq!(tr("item.apple"), "item.apple");
        });
    }
}
