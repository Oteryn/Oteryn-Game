use super::{super::projection::ItemArtwork, *};
use crate::bevy_shell::gameplay_dialogs::popup::context_caption;
use crate::bevy_shell::ui::sheet;
use bevy::{
    input_focus::tab_navigation::{TabGroup, TabIndex},
    ui::InteractionDisabled,
    ui_widgets::{Button, ScrollArea},
};
use oteryn_client_ui::player_trade::{offer_artwork, picker, player_trade::Offer};

/// What the trade itself does not say.
pub(super) struct Known<'a> {
    pub(super) partner_name: Option<&'a str>,
    pub(super) openable: std::collections::BTreeSet<oteryn_session::ItemHandle>,
}
pub(super) fn build(
    commands: &mut Commands,
    skins: &Skins,
    dock: Entity,
    generation: u64,
    revision: u64,
    panel: &PlayerTradePanel,
    known: Known<'_>,
) -> Entity {
    let root = commands
        .spawn((
            TabGroup::new(3),
            source::frame(skins.frame.clone(), [2., 17., 2., 2.]),
            sheet::styled(
                "trade.sidebar",
                Node {
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(dock).add_child(root);
    source::dialog_caption(commands, root, "Trade", skins.font.clone());
    let labels = row(commands, root);
    for label in ["Your offer", known.partner_name.unwrap_or("Their offer")] {
        let text = label_text(commands, skins, labels, label);
        commands
            .entity(text)
            .try_insert(sheet::styled("trade.label", Node::default()));
    }
    let grids = row(commands, root);
    commands.entity(grids).try_insert(sheet::styled(
        "trade.grids",
        Node {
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
                    sheet::styled("trade.separator", Node::default()),
                    BackgroundColor(Color::srgb(0.1, 0.1, 0.1)),
                ))
                .id();
            commands.entity(grids).add_child(separator);
        }
        let side = row(commands, grids);
        // Each offer scrolls by itself.
        commands.entity(side).try_insert((
            ScrollArea,
            crate::bevy_shell::game_ui::dialog::RememberScroll("trade", 2 + u32::from(counter)),
            sheet::styled(
                "trade.side",
                Node {
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
            ),
        ));
        // Every item of the offer has one cell, as in `playertrade.lua`: the offered item, then
        // what it holds. The place in the list is the number that looks at a held item.
        let cells = row(commands, side);
        commands.entity(cells).try_insert(sheet::styled(
            "trade.cells",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                flex_wrap: FlexWrap::Wrap,
                ..default()
            },
        ));
        let contents = state
            .map(|state| state.contents[usize::from(counter)].as_slice())
            .unwrap_or_default();
        let held = (0..=u8::MAX)
            .zip(contents)
            .filter(|(_, node)| node.parent.is_some())
            .map(|(index, node)| (Kind::Inspect(counter, index), Some(node.item)));
        // Until both sides offered, the server looks at the offered item by its number only.
        let first = Kind::Inspect(counter, 0);
        let look = Kind::Look(counter);
        let root_cell = if !trade_action_enabled(panel, look.action())
            && trade_action_enabled(panel, first.action())
        {
            first
        } else {
            look
        };
        for (kind, item) in std::iter::once((root_cell, offer)).chain(held) {
            let action = Action {
                generation,
                revision,
                kind,
            };
            slot(commands, skins, cells, action, item, panel);
        }
        if contents.len() < 2 {
            let action = Action {
                generation,
                revision,
                kind: Kind::Look(counter),
            };
            slot(commands, skins, cells, action, None, panel);
        }
    }
    // Server Look text is bounded by the protocol, but may still be longer than
    // the sidebar. Keep the canonical action row reachable below its scroll area.
    let details = commands
        .spawn((
            ScrollArea,
            crate::bevy_shell::game_ui::dialog::RememberScroll("trade", 0),
            sheet::styled(
                "trade.details",
                Node {
                    width: percent(100.),
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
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
    if trade_phase(panel).active() {
        // Accept waits, greyed out, for the offer of the partner.
        for (kind, caption) in [(Kind::Accept, "Accept"), (Kind::Cancel, "Reject")] {
            button(commands, skins, footer, action(kind), caption, 76., panel);
        }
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
                crate::bevy_shell::game_ui::dialog::RememberScroll("trade", 1),
                sheet::styled(
                    "trade.list",
                    Node {
                        width: percent(100.),
                        overflow: Overflow::scroll_y(),
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ),
            ))
            .id();
        commands.entity(root).add_child(list);
        for (source, item) in picker::rows(&panel.items) {
            let row = row(commands, list);
            let selected = panel
                .offer
                .is_some_and(|(_, handle)| handle == item.handle.get());
            let caption = format!("{} x{}", source, item.count);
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
            commands.entity(select).try_insert(sheet::styled(
                "trade.choice",
                Node {
                    flex_shrink: 0.,
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ));
            let shown = Offer {
                definition: item.item_definition_ref.get(),
                count: item.count.get(),
                sub_type: item.sub_type,
                appearance_id: std::num::NonZeroU16::new(item.appearance_id),
            };
            if let Some(icon) = artwork(commands, shown, false) {
                commands.entity(select).add_child(icon);
            }
            if selected {
                let mark = commands
                    .spawn((
                        crate::bevy_shell::local_art::controls::Sign::new(
                            "images/icon-yes.png",
                            12,
                            9,
                        ),
                        sheet::styled("trade.item.selected", Node::default()),
                        Pickable::IGNORE,
                    ))
                    .with_child(source::text("✓", source::font(skins.font.clone(), false)))
                    .id();
                commands.entity(select).insert_children(0, &[mark]);
            }
            if known.openable.contains(&item.handle) {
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
        .spawn(sheet::styled(
            "trade.buttons",
            Node {
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(row);
    row
}
fn label_text(commands: &mut Commands, skins: &Skins, parent: Entity, value: &str) -> Entity {
    let label = commands
        .spawn((
            source::text(value, source::font(skins.font.clone(), true)),
            sheet::styled(
                "trade.text",
                Node {
                    max_width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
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
    if !trade_action_enabled(panel, action.kind.action()) {
        button.try_insert(InteractionDisabled);
    }
    let button = button.observe(activate).id();
    let label = commands
        .spawn(source::button_caption(caption, skins.font.clone()))
        .id();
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
        crate::bevy_shell::local_art::skin::slot_frame(&skins.inset),
        sheet::styled(
            "trade.slot",
            Node {
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ),
    ));
    if offer.is_some() {
        slot.try_insert((Button, TabIndex(0), action))
            .observe(activate);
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
                commands.entity(count).try_insert(sheet::styled(
                    "trade.count",
                    Node {
                        position_type: PositionType::Absolute,
                        ..default()
                    },
                ));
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
                sheet::styled(
                    "trade.picture",
                    Node {
                        flex_shrink: 0.,
                        ..default()
                    },
                ),
                Pickable::IGNORE,
            ))
            .id(),
    )
}

/// What the server says of the trade: the look at an offer, a refusal, the end.
fn status(panel: &PlayerTradePanel) -> String {
    let mut lines = Vec::new();
    if let Some(state) = &panel.state {
        if trade_phase(panel).active() {
            let [own, partner] = state.accepted;
            if own {
                lines.push(
                    context_caption("You have accepted the trade.", "Zaakceptowano wymianę.")
                        .to_owned(),
                );
            }
            if partner {
                lines.push(
                    context_caption(
                        "The other player has accepted the trade.",
                        "Drugi gracz zaakceptował wymianę.",
                    )
                    .to_owned(),
                );
            }
        }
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
