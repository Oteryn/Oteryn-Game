use super::*;
#[path = "captions.rs"]
mod captions;
use captions::{caption, polish};

pub(super) fn build(
    commands: &mut Commands,
    skin: &Skins,
    panel: &Panel,
    details: &str,
    (search_value, own_draft): (&str, Option<&str>),
    control: Control,
    (can_continue_drops, loot, filters): (bool, LootControls, Filters),
) -> Entity {
    let overlay = commands
        .spawn((
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("cyclopedia_items"),
            GlobalZIndex(170),
            bevy::input_focus::tab_navigation::TabGroup {
                order: 2,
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
    let window = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            crate::bevy_shell::game_ui::install::dialog_frame(skin.frame.clone()),
            Node {
                width: px(super::super::otui::CYCLOPEDIA[0]),
                height: px(super::super::otui::CYCLOPEDIA[1]),
                max_width: percent(95.),
                max_height: percent(94.),
                padding: UiRect {
                    top: px(34.),
                    bottom: px(10.),
                    left: px(14.),
                    right: px(14.),
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(6.),
                ..default()
            },
        ))
        .id();
    commands.entity(overlay).add_child(window);
    source::dialog_caption(
        commands,
        window,
        caption("Cyclopedia Items"),
        skin.font.clone(),
    );
    use crate::bevy_shell::game_ui::cyclopedia_navigation::{Subject, bar};
    bar(commands, skin, window, control.generation, Subject::Items);
    let controls = viewport(commands, window, true);
    label(
        commands,
        skin,
        controls,
        if polish() {
            "Wpisz nazwę, wybierz kategorię i kliknij „Przeglądaj”. Ceny uwzględniają oferty i zawarte transakcje."
        } else {
            "Search item name; choose a category, then Browse. Prices include market offers and completed trades."
        },
    );
    let search = commands
        .spawn((
            Search,
            TextInput,
            bevy::input_focus::tab_navigation::TabIndex(0),
            EditableText::new(search_value),
            source::font(skin.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            BackgroundColor(Color::srgb_u8(34, 34, 34)),
            Node {
                width: percent(100.),
                min_height: px(24.),
                flex_shrink: 0.,
                padding: UiRect::all(px(4.)),
                overflow: Overflow::clip(),
                ..default()
            },
        ))
        .id();
    if panel.pending || !panel.selected {
        commands.entity(search).try_insert(InteractionDisabled);
    }
    commands.entity(controls).add_child(search);
    commands.spawn((
        ChildOf(controls),
        Notice,
        Node {
            width: percent(100.),
            flex_shrink: 0.,
            ..default()
        },
        Text::new(""),
        source::font(skin.font.clone(), false),
        TextColor(source::TEXT_COLOR),
    ));
    label(
        commands,
        skin,
        controls,
        &format!(
            "{}: {}",
            caption("Category"),
            if panel.category.is_empty() {
                caption("All")
            } else {
                &panel.category
            }
        ),
    );
    let buttons = commands
        .spawn(Node {
            width: percent(100.),
            flex_shrink: 0.,
            flex_wrap: FlexWrap::Wrap,
            column_gap: px(4.),
            row_gap: px(4.),
            ..default()
        })
        .id();
    commands.entity(controls).add_child(buttons);
    let selected = panel
        .catalogue_definition
        .parse::<u32>()
        .ok()
        .is_some_and(|id| panel.catalogue.contains_key(&id));
    if selected && loot.analyser {
        let price_row = commands
            .spawn((
                ChildOf(controls),
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    column_gap: px(6.),
                    ..default()
                },
            ))
            .id();
        let price_label = loot.source.zip(loot.value).map_or_else(
            || caption("Loot unit value").into(),
            |(source, value)| captions::unit_price(source, value),
        );
        commands
            .spawn((
                ChildOf(price_row),
                source::text(price_label, source::font(skin.font.clone(), false)),
                Node {
                    min_width: px(0.),
                    ..default()
                },
            ))
            .try_insert(TextLayout::linebreak(
                bevy::text::LineBreak::WordOrCharacter,
            ));
        commands.spawn((
            ChildOf(price_row),
            OwnPrice,
            TextInput,
            bevy::input_focus::tab_navigation::TabIndex(1),
            EditableText::new(
                own_draft
                    .or(loot.value.map(|v| v.to_string()).as_deref())
                    .unwrap_or(""),
            ),
            source::font(skin.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            BackgroundColor(Color::srgb_u8(34, 34, 34)),
            Node {
                width: px(160.),
                min_height: px(24.),
                flex_shrink: 0.,
                padding: UiRect::all(px(4.)),
                overflow: Overflow::clip(),
                ..default()
            },
        ));
    }
    for (action, key, enabled) in [
        (Action::Browse, "Browse", true),
        (Action::Next, "Next page", panel.catalogue_next.is_some()),
        (
            Action::Category(true),
            "Previous category",
            !panel.categories().is_empty(),
        ),
        (
            Action::Category(false),
            "Next category",
            !panel.categories().is_empty(),
        ),
        (Action::Details, "Item details", selected),
        (Action::DropSources, "Drop sources", selected),
        (
            Action::NextDropSources,
            "Next drop sources",
            can_continue_drops,
        ),
        (
            Action::Track,
            if loot.tracked {
                "Stop tracking drops"
            } else {
                "Track drops"
            },
            selected && loot.analyser,
        ),
        (
            Action::ExcludeSale,
            if loot.excluded {
                "Allow quick selling"
            } else {
                "Exclude from quick selling"
            },
            selected,
        ),
        (
            Action::MarketValue,
            "Use market average",
            selected && loot.analyser && loot.market.is_some(),
        ),
        (
            Action::MerchantValue,
            "Use merchant buy price",
            selected && loot.analyser && loot.merchant.is_some(),
        ),
        (Action::OwnValue, "Use own value", selected && loot.analyser),
        (Action::Prices, "Market prices", selected),
        (
            Action::Hands,
            ["Hands: all", "One-handed weapons", "Two-handed weapons"][usize::from(filters.hands)],
            true,
        ),
        (
            Action::Class,
            filters.class.map_or("Class: all", |c| {
                ["Unclassified", "Class 1", "Class 2", "Class 3", "Class 4"][usize::from(c)]
            }),
            true,
        ),
        (
            Action::Level,
            if filters.level {
                "Own level only"
            } else {
                "All levels"
            },
            true,
        ),
        (
            Action::Vocation,
            if filters.vocation {
                "Own vocation only"
            } else {
                "All vocations"
            },
            true,
        ),
        (
            Action::ManageLoot,
            "Manage loot containers",
            selected && loot.available,
        ),
        (
            Action::LootFilter(Mode::Skip),
            if loot.skipped {
                "Remove from skip list"
            } else {
                "Add to skip list"
            },
            selected && loot.ready,
        ),
        (
            Action::LootFilter(Mode::Accept),
            if loot.accepted {
                "Remove from accept list"
            } else {
                "Add to accept list"
            },
            selected && loot.ready,
        ),
        (Action::Close, "Close", true),
    ] {
        button(
            commands,
            skin,
            buttons,
            Control { action, ..control },
            caption(key),
            action != Action::Close && (!enabled || panel.pending || !panel.selected),
        );
    }
    let scroll = viewport(commands, window, false);
    for item in panel.ordered_items() {
        let row = commands
            .spawn((
                ChildOf(scroll),
                Node {
                    align_items: AlignItems::Center,
                    column_gap: px(4.),
                    flex_shrink: 0.,
                    ..default()
                },
            ))
            .id();
        if let Some(id) = item
            .attributes
            .iter()
            .find(|(key, _)| key == "Appearance")
            .and_then(|(_, value)| value.parse::<u16>().ok())
            .filter(|id| *id != 0)
        {
            commands.spawn((
                ChildOf(row),
                Pickable::IGNORE,
                Node {
                    width: px(32.),
                    height: px(32.),
                    flex_shrink: 0.,
                    ..default()
                },
                super::super::projection::ItemArtwork {
                    key: (id, 1, 0),
                    show_count: false,
                },
                ImageNode {
                    color: Color::NONE,
                    ..default()
                },
            ));
        }
        button(
            commands,
            skin,
            row,
            Control {
                action: Action::Select(item.definition_ref),
                ..control
            },
            &item.name,
            panel.pending || !panel.selected,
        );
        if let Some((_, maximum)) = item
            .attributes
            .iter()
            .find(|(key, _)| key == "Maximum tier")
        {
            label(
                commands,
                skin,
                row,
                &format!("Tier {}/{maximum}", item.tier),
            );
        }
    }
    label(commands, skin, scroll, &captions::details_text(details));
    if panel.pending {
        label(commands, skin, scroll, caption("Waiting for the server"));
    }
    overlay
}

// Keep navigation fixed and let narrow windows scroll the wrapped tools independently.
// Height follows the preferred content size until the controls reach their cap.
fn viewport(commands: &mut Commands, window: Entity, controls: bool) -> Entity {
    use crate::bevy_shell::game_ui::{hud_panes, otui};
    let frame = commands
        .spawn((
            ChildOf(window),
            Node {
                width: percent(100.),
                min_height: px(0.),
                max_height: if controls { percent(54.) } else { Val::Auto },
                flex_basis: if controls { Val::Auto } else { px(0.) },
                flex_grow: if controls { 0. } else { 1. },
                flex_direction: FlexDirection::Column,
                overflow: Overflow::clip(),
                ..default()
            },
        ))
        .id();
    let area = commands
        .spawn((
            ChildOf(frame),
            ScrollArea,
            ScrollPosition::default(),
            Node {
                width: percent(100.),
                flex_grow: 1.,
                min_height: px(0.),
                padding: UiRect::right(px(otui::SCROLL_W + otui::SCROLL_RIGHT + 3.)),
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                row_gap: px(4.),
                ..default()
            },
        ))
        .id();
    hud_panes::scroll::spawn(commands, frame, None, area);
    area
}
fn label(commands: &mut Commands, skin: &Skins, parent: Entity, text: &str) {
    let child = commands
        .spawn((
            source::text(text, source::font(skin.font.clone(), false)),
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .try_insert(TextLayout::linebreak(
            bevy::text::LineBreak::WordOrCharacter,
        ))
        .id();
    commands.entity(parent).add_child(child);
}
fn button(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    control: Control,
    caption: &str,
    disabled: bool,
) {
    let button = commands
        .spawn((source::button(skin.buttons.clone(), 130.), control))
        .observe(activate)
        .id();
    commands
        .entity(button)
        .entry::<Node>()
        .and_modify(move |mut node| {
            size_button(&mut node, control.action);
        });
    if disabled {
        commands.entity(button).try_insert(InteractionDisabled);
    }
    let caption = commands
        .spawn(source::button_caption(caption, skin.font.clone()))
        .try_insert((
            TextLayout::linebreak(bevy::text::LineBreak::WordOrCharacter),
            Node {
                min_width: px(0.),
                max_width: percent(100.),
                ..default()
            },
        ))
        .id();
    commands.entity(button).add_child(caption);
    commands.entity(parent).add_child(button);
}

fn size_button(node: &mut Node, action: Action) {
    node.width = if matches!(action, Action::Select(_)) {
        percent(100.)
    } else {
        Val::Auto
    };
    node.min_width = if matches!(action, Action::Select(_)) {
        px(0.)
    } else {
        px(72.)
    };
    node.max_width = percent(100.);
    node.height = Val::Auto;
    node.min_height = px(20.);
    node.flex_shrink = 0.;
    node.padding = UiRect::axes(px(6.), px(3.));
}

#[test]
fn catalogue_items_fill_available_width_and_controls_can_wrap() {
    let mut node = Node {
        width: px(130.),
        height: px(20.),
        ..default()
    };
    size_button(&mut node, Action::Select(42));
    assert_eq!(node.width, percent(100.));
    assert_eq!(node.height, Val::Auto);
    assert_eq!(node.flex_shrink, 0.);
    size_button(&mut node, Action::ExcludeSale);
    assert_eq!(node.width, Val::Auto);
    assert_eq!(node.max_width, percent(100.));
    assert_eq!(node.min_height, px(20.));
}
