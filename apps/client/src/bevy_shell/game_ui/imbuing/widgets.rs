use super::*;
use bevy::{
    input_focus::tab_navigation::TabGroup, ui::InteractionDisabled, ui_widgets::ScrollArea,
};
use oteryn_client_ui_bevy as source;
pub(super) fn build(
    commands: &mut Commands,
    skins: &Skins,
    generation: u64,
    serial: u64,
    (panel, notice): (&ImbuePanel, Option<&str>),
    items: &[ItemEntry],
    selection: &Selection,
) -> Entity {
    let root = commands
        .spawn((
            super::super::GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("imbuing"),
            GlobalZIndex(165),
            TabGroup {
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
            Name::new("imbuing.window"),
            source::frame(skins.frame.clone(), [4., 17., 4., 4.]),
            Node {
                width: px(760.),
                max_width: percent(95.),
                max_height: percent(95.),
                padding: UiRect {
                    top: px(24.),
                    bottom: px(10.),
                    left: px(12.),
                    right: px(12.),
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(6.),
                ..default()
            },
        ))
        .id();
    commands.entity(root).add_child(window);
    source::dialog_caption(commands, window, "Imbuing", skins.font.clone());
    let selected_item = items.iter().find(|item| Some(item.handle) == panel.item);
    let selected_blank_scroll =
        selected_item.is_some_and(|item| item.appearance_id == LABELS.blank_scroll_appearance);
    let scroll_created = panel.refresh_required
        && panel.feedback.is_none()
        && selected_item
            .is_some_and(|item| selected_blank_scroll || filled_scroll(item.appearance_id));
    let control = |kind| Control {
        generation,
        serial,
        kind,
    };
    button(commands, skins, window, control(Kind::Close), "Close", true);
    if !panel.selected {
        text(
            commands,
            skins,
            window,
            "Imbuing is unavailable in this session.",
        );
        return root;
    }
    button(
        commands,
        skins,
        window,
        control(Kind::Tracker),
        "Imbuement tracker",
        true,
    );
    text(
        commands,
        skins,
        window,
        &costs::summary(panel, selection.offer),
    );
    let body = commands
        .spawn(Node {
            width: percent(100.),
            max_height: px(450.),
            column_gap: px(10.),
            ..default()
        })
        .id();
    commands.entity(window).add_child(body);
    let left = column(commands, body, 0);
    text(
        commands,
        skins,
        left,
        "Main backpack (definition id / count)",
    );
    for item in items {
        let selected = if panel.item == Some(item.handle) {
            "> "
        } else {
            ""
        };
        let label = if item.appearance_id == LABELS.blank_scroll_appearance {
            format!(
                "{selected}{} #{} × {}",
                LABELS.blank_scroll_label, item.handle, item.count
            )
        } else {
            format!(
                "{selected}Item #{} — {} × {}",
                item.handle, item.item_definition_ref, item.count
            )
        };
        button(
            commands,
            skins,
            left,
            control(Kind::Item(item.handle)),
            &label,
            !panel.pending,
        );
    }
    if items.is_empty() {
        text(commands, skins, left, "No items in the main backpack.");
    }
    text(commands, skins, left, "Item slots");
    for (index, label) in slot_rows(panel).iter().enumerate() {
        if let Ok(slot) = u8::try_from(index) {
            let label = format!(
                "{}{label}",
                if selection.slot == Some(slot) {
                    "> "
                } else {
                    ""
                }
            );
            button(
                commands,
                skins,
                left,
                control(Kind::Slot(slot)),
                &label,
                !panel.pending,
            );
        }
    }
    let right = column(commands, body, 1);
    text(commands, skins, right, "Base type");
    if let Some(model) = &panel.window {
        let tiers: std::collections::BTreeSet<_> =
            model.offers.iter().map(|offer| offer.tier).collect();
        for tier in tiers {
            button(
                commands,
                skins,
                right,
                control(Kind::BaseType(tier)),
                &format!(
                    "{}Tier {tier}",
                    if selection.base_type == Some(tier) {
                        "> "
                    } else {
                        ""
                    }
                ),
                !panel.pending,
            );
        }
        text(commands, skins, right, "Imbuements");
        for (index, label) in offer_rows(panel, selection.base_type) {
            let label = format!(
                "{}{label}",
                if selection.offer == Some(index) {
                    "> "
                } else {
                    ""
                }
            );
            button(
                commands,
                skins,
                right,
                control(Kind::Offer(index)),
                &label,
                !panel.pending,
            );
        }
        text(
            commands,
            skins,
            right,
            &format!("Clear cost: {} gold", model.clear_gold),
        );
        if selection.offer == Some(panel.offer)
            && let Some(offer) = model.offers.get(panel.offer)
            && let Some(quote) = panel
                .details
                .as_ref()
                .filter(|details| Some(details.item) == panel.item)
                .and_then(|details| {
                    details
                        .quotes
                        .iter()
                        .find(|quote| quote.family == offer.family && quote.tier == offer.tier)
                })
        {
            if quote.recipe_available {
                for material in &quote.materials {
                    text(
                        commands,
                        skins,
                        right,
                        &format!(
                            "{} × {}",
                            material.quantity,
                            material_name(&material.definition_key)
                        ),
                    );
                }
            } else {
                text(
                    commands,
                    skins,
                    right,
                    "No available recipe for this offer.",
                );
            }
        }
    }
    if let Some((expected, intent)) = &selection.confirmation
        && let Some(quote) = &expected.window
    {
        text(
            commands,
            skins,
            window,
            &match intent {
                Intent::Apply => quote.offers.get(expected.offer).map_or_else(String::new, |offer| {
                    let name = family_name(offer.family);
                    let tier = offer.tier;
                    let gold = offer.gold;
                    if selected_blank_scroll {
                        format!("Inscribe {name} tier {tier} onto the blank imbuement scroll? This consumes the blank scroll, required materials and {gold} gold.")
                    } else {
                        let slot = expected.slot + 1;
                        format!("Apply {name} tier {tier} to the selected item, slot {slot}? This consumes the required materials and {gold} gold.")
                    }
                }),
                _ => format!("Clear {} for {} gold?", slot_label(expected, expected.slot), quote.clear_gold),
            },
        );
        button(
            commands,
            skins,
            window,
            control(Kind::Confirm),
            match intent {
                Intent::Apply if selected_blank_scroll => "Confirm inscription",
                Intent::Apply => "Confirm imbuing",
                _ => "Confirm clear",
            },
            if *intent == Intent::Apply {
                selection.can_apply(panel)
            } else {
                panel.can_clear()
            },
        );
        button(
            commands,
            skins,
            window,
            control(Kind::Cancel),
            "Cancel",
            true,
        );
    } else {
        button(
            commands,
            skins,
            window,
            control(Kind::Apply),
            if selected_blank_scroll {
                "Inscribe"
            } else {
                "Imbue"
            },
            selection.can_apply(panel),
        );
        if panel.affordability_selected {
            button(
                commands,
                skins,
                window,
                control(Kind::RequestProtection),
                "Request protection",
                selection.has_apply_selection(panel) && panel.can_request_protection(),
            );
        }
        button(
            commands,
            skins,
            window,
            control(Kind::Clear),
            "Clear slot…",
            selection.slot == Some(panel.slot) && panel.can_clear(),
        );
    }
    button(
        commands,
        skins,
        window,
        control(Kind::Refresh),
        "Refresh item",
        !panel.pending && panel.item.is_some(),
    );
    if panel.pending {
        text(commands, skins, window, "Waiting for the server…");
    }
    if scroll_created {
        text(commands, skins, window, "Imbuement scroll created.");
    } else if panel.refresh_required && panel.feedback.is_none() {
        text(
            commands,
            skins,
            window,
            "Imbuement operation succeeded. Refresh the item to load its updated slots.",
        );
    }
    if let Some(feedback) = panel.feedback {
        text(commands, skins, window, feedback);
    }
    if let Some(notice) = notice {
        text(commands, skins, window, notice);
    }
    if let Some(feedback) = panel.details_feedback {
        text(commands, skins, window, feedback);
    }
    root
}
// A wire definition reference is generation-local. Use the Tibia appearance
// binding, including the filled appearance when the inventory update arrives
// in the same frame as the successful inscription receipt.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ImbuingLabels {
    blank_scroll_appearance: u16,
    blank_scroll_label: String,
    material_labels: std::collections::HashMap<String, String>,
}
static LABELS: std::sync::LazyLock<ImbuingLabels> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/presentations/bindings/imbuing.json"
    )))
    .unwrap_or_else(|error| unreachable!("Invalid imbuing labels: {error}"))
});

#[test]
fn imbuing_labels_load() {
    assert_ne!(LABELS.blank_scroll_appearance, 0);
    assert!(!LABELS.blank_scroll_label.is_empty());
    assert!(!LABELS.material_labels.is_empty());
    for (key, label) in &LABELS.material_labels {
        assert_eq!(material_name(key), label);
    }
}

fn filled_scroll(appearance: u16) -> bool {
    use std::{collections::HashSet, sync::LazyLock};

    static FILLED_SCROLLS: LazyLock<HashSet<u16>> = LazyLock::new(|| {
        reference_tiers()
            .filter_map(|tier| {
                tier["scroll_item"]["key"]
                    .as_str()?
                    .strip_prefix("oteryn:item.tibia.i")?
                    .parse()
                    .ok()
            })
            .collect()
    });
    FILLED_SCROLLS.contains(&appearance)
}

fn reference_tiers() -> impl Iterator<Item = &'static serde_json::Value> {
    static CATALOGUE: std::sync::LazyLock<serde_json::Value> = std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../rulesets/items/imbuements/catalogue.json"
        )))
        .unwrap_or_default()
    });
    CATALOGUE["definitions"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|definition| definition["tiers"].as_array().into_iter().flatten())
}

fn material_name(key: &str) -> &str {
    use std::{collections::HashMap, sync::LazyLock};

    // Only presentation names come from the reference catalogue. The live
    // quote supplies the material identities, quantities, and availability.
    static NAMES: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
        reference_tiers()
            .flat_map(|tier| tier["materials"].as_array().into_iter().flatten())
            .filter_map(|material| {
                Some((
                    material["item_binding"]["key"].as_str()?.to_owned(),
                    material["source_name"].as_str()?.to_owned(),
                ))
            })
            .collect()
    });
    if let Some(label) = LABELS.material_labels.get(key) {
        return label;
    }
    NAMES.get(key).map_or(key, String::as_str)
}
fn column(commands: &mut Commands, parent: Entity, role: u32) -> Entity {
    let entity = commands
        .spawn((
            ScrollArea,
            crate::bevy_shell::game_ui::install::RememberScroll("imbuing", role),
            Node {
                width: percent(50.),
                min_width: px(0.),
                flex_direction: FlexDirection::Column,
                row_gap: px(4.),
                overflow: Overflow::scroll_y(),
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(entity);
    entity
}
fn text(commands: &mut Commands, skins: &Skins, parent: Entity, label: &str) {
    let entity = commands
        .spawn(source::text(label, source::font(skins.font.clone(), false)))
        .try_insert((
            TextLayout::default(),
            Node {
                width: percent(100.),
                min_width: px(0.),
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(entity);
}
fn button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    control: Control,
    label: &str,
    enabled: bool,
) {
    let entity = commands
        .spawn((source::button(skins.buttons.clone(), 220.), control))
        .try_insert(Node {
            width: percent(100.),
            min_height: px(24.),
            flex_shrink: 0.,
            padding: px(3.).all(),
            ..default()
        })
        .observe(activate)
        .id();
    if !enabled {
        commands.entity(entity).try_insert(InteractionDisabled);
    }
    let caption = commands
        .spawn(source::button_caption(label, skins.font.clone()))
        .try_insert(TextLayout::default())
        .id();
    commands.entity(entity).add_child(caption);
    commands.entity(parent).add_child(entity);
}
