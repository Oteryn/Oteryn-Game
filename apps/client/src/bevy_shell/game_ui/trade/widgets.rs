use super::{super::projection::ItemArtwork, *};
use bevy::{
    input_focus::tab_navigation::TabGroup,
    ui::InteractionDisabled,
    ui_widgets::{Button, ScrollArea},
};
use oteryn_client_ui::player_trade::{offer_artwork, picker, player_trade::Offer};

pub(super) fn build(
    commands: &mut Commands,
    skins: &Skins,
    dock: Entity,
    generation: u64,
    revision: u64,
    panel: &PlayerTradePanel,
    partner_name: Option<&str>,
) -> Entity {
    let root = commands
        .spawn((
            Name::new("trade.sidebar"),
            TabGroup::new(3),
            source::frame(skins.frame.clone(), [2., 17., 2., 2.]),
            Node {
                width: px(176.),
                flex_shrink: 0.,
                padding: UiRect {
                    top: px(20.),
                    bottom: px(4.),
                    left: px(4.),
                    right: px(4.),
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(3.),
                ..default()
            },
        ))
        .id();
    commands.entity(dock).add_child(root);
    source::dialog_caption(commands, root, "Trade", skins.font.clone());
    let labels = row(commands, root);
    for label in ["Your offer", partner_name.unwrap_or("Their offer")] {
        let text = label_text(commands, skins, labels, label);
        commands.entity(text).try_insert(Node {
            width: px(80.),
            ..default()
        });
    }
    let grids = row(commands, root);
    commands.entity(grids).try_insert((
        ScrollArea,
        crate::bevy_shell::game_ui::install::RememberScroll("trade", 2),
        Node {
            max_height: px(240.),
            overflow: Overflow::scroll_y(),
            align_items: AlignItems::Start,
            flex_shrink: 0.,
            ..default()
        },
    ));
    let state = panel.state.as_ref();
    for (counter, offer) in [
        (false, state.and_then(|s| s.own)),
        (true, state.and_then(|s| s.counter)),
    ] {
        if counter {
            let separator = commands
                .spawn((
                    Node {
                        width: px(2.),
                        height: px(37.),
                        margin: UiRect::horizontal(px(2.)),
                        ..default()
                    },
                    BackgroundColor(Color::srgb(0.1, 0.1, 0.1)),
                ))
                .id();
            commands.entity(grids).add_child(separator);
        }
        let side = row(commands, grids);
        commands.entity(side).try_insert(Node {
            flex_direction: FlexDirection::Column,
            width: px(80.),
            column_gap: px(0.),
            ..default()
        });
        let slots = row(commands, side);
        for index in 0..2 {
            slot(
                commands,
                skins,
                slots,
                Action {
                    generation,
                    revision,
                    kind: Kind::Look(counter),
                },
                (index == 0).then_some(offer).flatten(),
                panel,
            );
        }
        if let Some(state) = state {
            contents(
                commands,
                skins,
                side,
                generation,
                revision,
                panel,
                counter,
                &state.contents[usize::from(counter)],
                None,
            );
        }
    }
    // Keep inspection discoverable and keyboard reachable even without artwork.
    let inspections = row(commands, root);
    for (counter, caption) in [(false, "Inspect yours"), (true, "Inspect theirs")] {
        button(
            commands,
            skins,
            inspections,
            Action {
                generation,
                revision,
                kind: Kind::Look(counter),
            },
            caption,
            80.,
            panel,
        );
    }
    // Server Look text is bounded by the protocol, but may still be longer than
    // the sidebar. Keep the canonical action row reachable below its scroll area.
    let details = commands
        .spawn((
            ScrollArea,
            crate::bevy_shell::game_ui::install::RememberScroll("trade", 0),
            Node {
                width: percent(100.),
                max_height: px(80.),
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(root).add_child(details);
    let status = status(panel);
    label_text(commands, skins, details, &status);
    let footer = row(commands, root);
    let action = |kind| Action {
        generation,
        revision,
        kind,
    };
    if trade_phase(panel) == TradePhase::Ready {
        button(
            commands,
            skins,
            footer,
            action(Kind::Accept),
            "Accept",
            76.,
            panel,
        );
    }
    if trade_phase(panel).active() {
        let caption = if state.is_some_and(|s| s.counter.is_some()) {
            "Reject"
        } else {
            "Cancel"
        };
        button(
            commands,
            skins,
            footer,
            action(Kind::Cancel),
            caption,
            76.,
            panel,
        );
    } else {
        button(
            commands,
            skins,
            footer,
            action(Kind::Close),
            "Close",
            76.,
            panel,
        );
    }
    if (panel.open || trade_phase(panel).active()) && trade_picker_available(panel) {
        label_text(commands, skins, root, "Choose an inventory item:");
        let list = commands
            .spawn((
                ScrollArea,
                crate::bevy_shell::game_ui::install::RememberScroll("trade", 1),
                Node {
                    width: percent(100.),
                    max_height: px(120.),
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(2.),
                    ..default()
                },
            ))
            .id();
        commands.entity(root).add_child(list);
        for (source, item) in picker::rows(&panel.items) {
            let row = row(commands, list);
            let selected = panel
                .offer
                .is_some_and(|(_, handle)| handle == item.handle.get());
            let caption = format!(
                "{}{} x{}",
                if selected { "✓ " } else { "" },
                source,
                item.count
            );
            let select = button(
                commands,
                skins,
                row,
                action(Kind::Select(item.handle)),
                &caption,
                120.,
                panel,
            );
            // Grow around the icon instead of keeping the fixed button height.
            commands.entity(select).try_insert(Node {
                width: px(120.),
                min_height: px(20.),
                border: px(1.).all(),
                flex_shrink: 0.,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            });
            let shown = Offer {
                definition: item.item_definition_ref.get(),
                count: item.count.get(),
                sub_type: item.sub_type,
                appearance_id: std::num::NonZeroU16::new(item.appearance_id),
            };
            if let Some(icon) = artwork(commands, shown, false) {
                commands.entity(select).add_child(icon);
            }
            if panel.items.can_open {
                button(
                    commands,
                    skins,
                    row,
                    action(Kind::Open(item.handle)),
                    "Open",
                    42.,
                    panel,
                );
            }
        }
        button(
            commands,
            skins,
            root,
            action(Kind::Offer),
            "Offer selected",
            155.,
            panel,
        );
    }
    root
}
fn row(commands: &mut Commands, parent: Entity) -> Entity {
    let row = commands
        .spawn(Node {
            column_gap: px(2.),
            flex_shrink: 0.,
            ..default()
        })
        .id();
    commands.entity(parent).add_child(row);
    row
}
fn label_text(commands: &mut Commands, skins: &Skins, parent: Entity, value: &str) -> Entity {
    let label = commands
        .spawn((
            source::text(value, source::font(skins.font.clone(), true)),
            Node {
                max_width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(label).try_insert(TextLayout::default());
    commands.entity(parent).add_child(label);
    label
}
fn button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    action: Action,
    caption: &str,
    width: f32,
    panel: &PlayerTradePanel,
) -> Entity {
    let mut button = commands.spawn((source::button(skins.buttons.clone(), width), action));
    if matches!(action.kind, Kind::Inspect(..)) {
        button.try_insert(Node {
            width: percent(100.),
            min_height: px(20.),
            padding: UiRect::all(px(2.)),
            flex_shrink: 0.,
            align_items: AlignItems::Center,
            ..default()
        });
    }
    if !trade_action_enabled(panel, action.kind.action()) {
        button.try_insert(InteractionDisabled);
    }
    let button = button.observe(activate).id();
    let label = commands
        .spawn(source::button_caption(caption, skins.font.clone()))
        .id();
    if matches!(action.kind, Kind::Inspect(..)) {
        commands.entity(label).try_insert(Node {
            width: percent(100.),
            ..default()
        });
    }
    commands.entity(button).add_child(label);
    commands.entity(parent).add_child(button);
    button
}
fn slot(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    action: Action,
    offer: Option<Offer>,
    panel: &PlayerTradePanel,
) {
    let mut slot = commands.spawn((
        OfferSlot,
        source::frame(skins.inset.clone(), [1.; 4]),
        Node {
            width: px(37.),
            height: px(37.),
            flex_shrink: 0.,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..default()
        },
    ));
    if offer.is_some() {
        slot.try_insert((Button, action)).observe(activate);
        if !trade_action_enabled(panel, action.kind.action()) {
            slot.try_insert(InteractionDisabled);
        }
    }
    let slot = slot.id();
    commands.entity(parent).add_child(slot);
    if let Some(offer) = offer {
        if let Some(icon) = artwork(commands, offer, true) {
            commands.entity(slot).add_child(icon);
        } else {
            label_text(commands, skins, slot, "?");
            if offer.count > 1 {
                let count = label_text(commands, skins, slot, &offer.count.to_string());
                commands.entity(count).try_insert(Node {
                    position_type: PositionType::Absolute,
                    bottom: px(2.),
                    right: px(2.),
                    ..default()
                });
            }
        }
    }
}
fn artwork(commands: &mut Commands, offer: Offer, show_count: bool) -> Option<Entity> {
    let key = offer_artwork(offer)?;
    Some(
        commands
            .spawn((
                ItemArtwork { key, show_count },
                ImageNode {
                    color: Color::NONE,
                    ..default()
                },
                Node {
                    width: px(32.),
                    height: px(32.),
                    flex_shrink: 0.,
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .id(),
    )
}

fn status(panel: &PlayerTradePanel) -> String {
    let mut lines = Vec::new();
    if panel.pending || panel.items.pending {
        lines.push("Please wait.".to_owned());
    }
    if let Some(state) = &panel.state {
        lines.push(
            match trade_phase(panel) {
                TradePhase::Offered => "Waiting for an offer.",
                TradePhase::Ready if state.accepted[0] => "Waiting for partner.",
                TradePhase::Ready if state.accepted[1] => "Your partner has accepted.",
                TradePhase::Ready => "Review both offers before accepting.",
                TradePhase::Transferring => "Transferring trade.",
                TradePhase::Inactive => "Trade closed.",
                TradePhase::Unknown => "Trade unavailable.",
            }
            .to_owned(),
        );
        for text in [&state.message, &state.look] {
            if !text.is_empty() {
                lines.push(text.clone());
            }
        }
    } else {
        lines.push("Choose Trade with from a player's world context menu.".to_owned());
    }
    if let Some(feedback) = panel.feedback {
        lines.push(feedback.to_owned());
    }
    lines.join("\n")
}

// Parent links, rather than item handles, define both display nesting and look indices.
#[allow(
    clippy::too_many_arguments,
    reason = "the retained sidebar's existing widget context"
)]
fn contents(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    generation: u64,
    revision: u64,
    panel: &PlayerTradePanel,
    counter: bool,
    tree: &[oteryn_client_ui::player_trade::player_trade::ContentsItem],
    parent_index: Option<u8>,
) {
    for (index, node) in tree
        .iter()
        .enumerate()
        .filter(|(_, node)| node.parent == parent_index)
    {
        let Ok(index) = u8::try_from(index) else {
            return;
        };
        let button = button(
            commands,
            skins,
            parent,
            Action {
                generation,
                revision,
                kind: Kind::Inspect(counter, index),
            },
            &format!("{} ×{}", node.name, node.item.count),
            76.,
            panel,
        );
        if let Some(icon) = artwork(commands, node.item, false) {
            commands.entity(button).insert_children(0, &[icon]);
        }
        let nested = commands
            .spawn(Node {
                flex_direction: FlexDirection::Column,
                width: percent(100.),
                padding: UiRect::left(px(4.)),
                ..default()
            })
            .id();
        commands.entity(parent).add_child(nested);
        contents(
            commands,
            skins,
            nested,
            generation,
            revision,
            panel,
            counter,
            tree,
            Some(index),
        );
    }
}
