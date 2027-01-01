mod layout;
use super::{
    super::{item_facts, parts::HoverText},
    *,
};
use crate::bevy_shell::ui::sheet;
use bevy::{
    input_focus::tab_navigation::TabGroup, ui::InteractionDisabled, ui_widgets::ScrollArea,
};
use oteryn_client_ui_bevy as source;
/// The overlay and the window with its caption, which stay while the content is drawn again.
pub fn shell(commands: &mut Commands, skins: &Skins) -> (Entity, Entity) {
    let root = commands
        .spawn((
            super::super::GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("imbuing"),
            GlobalZIndex(165),
            TabGroup {
                order: 2,
                modal: true,
            },
            sheet::styled(
                "imbuing.overlay",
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
    let window = commands
        .spawn((
            crate::bevy_shell::game_ui::dialog::dialog_frame(skins.frame.clone()),
            sheet::styled(
                "imbuing.window",
                Node {
                    width: px(super::super::otui::IMBUING[0]),
                    max_width: percent(95.),
                    max_height: percent(95.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(root).add_child(window);
    source::dialog_caption(
        commands,
        window,
        localized("Imbuement Shrine", "Ołtarz nasycania"),
        skins.font.clone(),
    );
    (root, window)
}

pub fn build(
    commands: &mut Commands,
    skins: &Skins,
    window: Entity,
    (generation, serial): (u64, u64),
    (panel, notice): (&ImbuePanel, Option<&str>),
    items: &[ItemEntry],
    selection: &Selection,
) {
    let height = if panel.window.is_some() && selection.picker.is_none() {
        super::super::otui::IMBUING[1]
    } else {
        layout::EMPTY
    };
    let selected_item = items.iter().find(|item| Some(item.handle) == panel.item);
    let selected_blank_scroll =
        selected_item.is_some_and(|item| item.appearance_id == LABELS.blank_scroll_appearance);
    let scroll_created = scroll_created(panel, items);
    let control = |kind| Control {
        generation,
        serial,
        kind,
    };
    let body = commands
        .spawn((
            ScrollArea,
            crate::bevy_shell::game_ui::dialog::RememberScroll("imbuing", BODY),
            sheet::styled(
                "imbuing.body",
                Node {
                    // The page gives the window its height until the player sizes it.
                    height: px(height - layout::AROUND),
                    flex_grow: 1.,
                    min_height: px(0.),
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(window).add_child(body);
    let status = layout::footer(
        commands,
        skins,
        window,
        (panel, selection.carried.as_ref()),
        control,
    );
    if !panel.selected {
        text(
            commands,
            skins,
            body,
            localized(
                "Imbuing is unavailable in this session.",
                "Nasycanie jest niedostępne w tej sesji.",
            ),
        );
        return;
    }
    let top = layout::group(
        commands,
        skins,
        body,
        "itemOrScrollPanel",
        localized(
            "Pick Item or Imbue a Blank Scroll",
            "Wybierz przedmiot lub nasyć pusty zwój",
        ),
        if panel.window.is_some() && selection.picker.is_none() {
            95.
        } else {
            93.
        },
        [6., 6.],
    );
    for mode in [Picker::Item, Picker::Scroll] {
        layout::picker(
            commands,
            skins,
            top,
            control(Kind::Pick(mode)),
            mode,
            selection.picker == Some(mode),
            !panel.pending,
        );
    }
    if let Some(item) = selected_item {
        layout::chosen_item(commands, skins, top, item);
    }
    if let Some(mode) = selection.picker {
        let picker = layout::group(
            commands,
            skins,
            body,
            "backpack",
            match mode {
                Picker::Item => localized("Main backpack", "Główny plecak"),
                Picker::Scroll => localized("Blank Imbuement Scroll", "Pusty zwój nasycenia"),
            },
            198.,
            [11., 10.],
        );
        let list = column(commands, picker, 4);
        let mut available = items
            .iter()
            .filter(|item| matches_picker(item, mode))
            .peekable();
        if available.peek().is_none() {
            text(
                commands,
                skins,
                list,
                match mode {
                    Picker::Item => localized(
                        "No items in the main backpack.",
                        "Główny plecak jest pusty.",
                    ),
                    Picker::Scroll => localized(
                        "No blank imbuement scroll in the main backpack.",
                        "W głównym plecaku nie ma pustego zwoju nasycenia.",
                    ),
                },
            );
        }
        for item in available {
            let marker = if panel.item == Some(item.handle) {
                "> "
            } else {
                ""
            };
            let entry = button(
                commands,
                skins,
                list,
                control(Kind::Item(item.handle)),
                (panel, &item_label(item, marker)),
                !panel.pending,
            );
            commands.entity(entry).try_insert(sheet::styled(
                "imbuing.item_row",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ));
            item_picture(commands, entry, item);
        }
    } else if let Some(model) = &panel.window {
        let left = column(commands, top, 0);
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
                let entry = button(
                    commands,
                    skins,
                    left,
                    control(Kind::Slot(slot)),
                    (panel, &label),
                    !panel.pending,
                );
                if selection.slot == Some(slot) {
                    commands
                        .entity(entry)
                        .try_insert(BorderColor::all(Color::WHITE));
                }
            }
        }

        let active = selection.active(panel);
        if let Some(active) = active {
            layout::applied(commands, skins, body, active);
        } else {
            let quality = layout::group(
                commands,
                skins,
                body,
                if selected_blank_scroll {
                    "selectImbuementPanel"
                } else {
                    "qualityAndImbuementPanel"
                },
                localized("Select Quality and Imbuement", "Wybierz poziom i nasycenie"),
                161.,
                [11., 6.],
            );
            // The levels stand in a row over the imbuements of the chosen one.
            commands
                .entity(quality)
                .entry::<Node>()
                .and_modify(|mut node| {
                    node.flex_direction = FlexDirection::Column;
                    node.row_gap = px(4.);
                });
            let tiers_row = commands
                .spawn((
                    sheet::styled(
                        "imbuing.levels",
                        Node {
                            flex_shrink: 0.,
                            justify_content: JustifyContent::Center,
                            ..default()
                        },
                    ),
                    ChildOf(quality),
                ))
                .id();
            let right = column(commands, quality, 1);
            commands
                .entity(right)
                .entry::<Node>()
                .and_modify(|mut node| {
                    node.row_gap = px(2.);
                });
            let tiers: std::collections::BTreeSet<_> =
                model.offers.iter().map(|offer| offer.tier).collect();
            for tier in tiers {
                button(
                    commands,
                    skins,
                    tiers_row,
                    control(Kind::BaseType(tier)),
                    (
                        panel,
                        &format!(
                            "{}{}",
                            if selection.base_type == Some(tier) {
                                "> "
                            } else {
                                ""
                            },
                            layout::tier_name(tier)
                        ),
                    ),
                    !panel.pending,
                );
            }
            for (index, label) in offer_rows(panel, selection.base_type) {
                let label = format!(
                    "{}{label}",
                    if selection.offer == Some(index) {
                        "> "
                    } else {
                        ""
                    }
                );
                let entry = button(
                    commands,
                    skins,
                    right,
                    control(Kind::Offer(index)),
                    (panel, &label),
                    !panel.pending,
                );
                if selection.offer == Some(index) {
                    commands
                        .entity(entry)
                        .try_insert(BorderColor::all(Color::WHITE));
                }
                if model
                    .offers
                    .get(index)
                    .is_some_and(|offer| offer.requires_premium)
                {
                    pictures::crown(commands, skins, entry);
                }
            }
            // One line about the chosen imbuement; the rest of it scrolls and stands in the hint.
            if selection.offer.is_some() {
                let summary = costs::summary(panel, selection.offer);
                let line = column(commands, quality, 9);
                text(commands, skins, line, &summary);
                commands.entity(line).try_insert(HoverText(summary));
            }
        }

        let req = layout::group(
            commands,
            skins,
            body,
            "imbuementReqPanel",
            &layout::purpose(panel, selection),
            143.,
            [11., 10.],
        );
        let requirements = commands
            .spawn((
                sheet::styled(
                    "imbuing.requirements",
                    Node {
                        flex_grow: 1.,
                        flex_basis: px(0.),
                        min_width: px(0.),
                        align_items: AlignItems::Start,
                        ..default()
                    },
                ),
                ChildOf(req),
            ))
            .id();
        // Two or three large buttons beside each other, or a question.
        let wide = panel.affordability_selected || selection.confirmation.is_some();
        if !wide {
            pictures::arrow(commands, skins, req);
        }
        let buttons = column(commands, req, if wide { 8 } else { 7 });
        let offer = selection
            .offer
            .filter(|offer| active.is_none() && *offer == panel.offer)
            .and_then(|offer| model.offers.get(offer));
        if let Some(active) = active {
            layout::time_left(
                commands,
                skins,
                requirements,
                u64::from(active.remaining_ms),
            );
        }
        if let Some(offer) = offer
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
                    let have = selection
                        .carried
                        .as_ref()
                        .map(|carried| carried.count(&material.definition_key));
                    layout::material(commands, skins, requirements, material, have);
                }
            } else {
                text(
                    commands,
                    skins,
                    requirements,
                    localized(
                        "No available recipe for this offer.",
                        "Brak receptury dla tego nasycenia.",
                    ),
                );
            }
        }
        if let Some((expected, intent)) = &selection.confirmation
            && let Some(quote) = &expected.window
        {
            text(
            commands,
            skins,
            buttons,
            &match intent {
                Intent::Apply => quote.offers.get(expected.offer).map_or_else(String::new, |offer| {
                    let name = family_name(offer.family);
                    let tier = offer.tier;
                    let gold = offer.gold;
                    if selected_blank_scroll {
                        shrine_format!("Inscribe {name} tier {tier} onto the blank imbuement scroll? This consumes the blank scroll, required materials and {gold} gold.","Zapisać nasycenie {name} (poziom {tier}) na pustym zwoju? Zużyjesz zwój, wymagane materiały i {gold} szt. złota.")
                    } else {
                        let slot = expected.slot + 1;
                        shrine_format!("Apply {name} tier {tier} to the selected item, slot {slot}? This consumes the required materials and {gold} gold.","Nałożyć nasycenie {name} (poziom {tier}) na wybrany przedmiot w gnieździe {slot}? Zużyjesz wymagane materiały i {gold} szt. złota.")
                    }
                }),
                _ => shrine_format!("Clear {} for {} gold?","Usunąć nasycenie z gniazda „{}” za {} szt. złota?", slot_label(expected, expected.slot), quote.clear_gold),
            },
        );
            button(
                commands,
                skins,
                buttons,
                control(Kind::Confirm),
                (
                    panel,
                    match intent {
                        Intent::Apply if selected_blank_scroll => {
                            localized("Confirm inscription", "Potwierdź zapis na zwoju")
                        }
                        Intent::Apply => localized("Confirm imbuing", "Potwierdź nasycenie"),
                        _ => localized("Confirm clear", "Potwierdź usunięcie"),
                    },
                ),
                if *intent == Intent::Apply {
                    selection.can_apply(panel)
                } else {
                    panel.can_clear()
                },
            );
            button(
                commands,
                skins,
                buttons,
                control(Kind::Cancel),
                (panel, localized("Cancel", "Anuluj")),
                true,
            );
        } else {
            let actions = commands
                .spawn((
                    sheet::styled(
                        "imbuing.actions",
                        Node {
                            width: percent(100.),
                            flex_shrink: 0.,
                            ..default()
                        },
                    ),
                    ChildOf(buttons),
                ))
                .id();
            if active.is_none() {
                let apply = layout::action(commands, actions);
                button(
                    commands,
                    skins,
                    apply,
                    control(Kind::Apply),
                    (
                        panel,
                        if selected_blank_scroll {
                            localized("Inscribe", "Zapisz na zwoju")
                        } else {
                            localized("Imbue", "Nasyć")
                        },
                    ),
                    selection.can_apply(panel),
                );
                if let Some(offer) = offer {
                    let hover = shrine_format!("Price: {} gold", "Cena: {} szt. złota", offer.gold);
                    let short =
                        oteryn_client_ui::imbue::details::gold_affordable(panel, panel.offer)
                            == Some(false);
                    layout::price(
                        commands,
                        skins,
                        apply,
                        (u64::from(offer.gold), short),
                        hover,
                    );
                }
                if panel.affordability_selected {
                    let protection = layout::action(commands, actions);
                    button(
                        commands,
                        skins,
                        protection,
                        control(Kind::RequestProtection),
                        (panel, localized("Request protection", "Poproś o ochronę")),
                        selection.has_apply_selection(panel) && panel.can_request_protection(),
                    );
                }
            }
            let clear = layout::action(commands, actions);
            button(
                commands,
                skins,
                clear,
                control(Kind::Clear),
                (panel, localized("Clear slot…", "Usuń nasycenie…")),
                selection.slot == Some(panel.slot) && panel.can_clear(),
            );
            let hover = shrine_format!(
                "Clear cost: {} gold",
                "Koszt usunięcia: {} szt. złota",
                model.clear_gold
            );
            layout::price(
                commands,
                skins,
                clear,
                (u64::from(model.clear_gold), false),
                hover,
            );
        }
    } else {
        layout::blocked(commands, body, 49.);
        layout::blocked(commands, body, 143.);
    }

    if panel.pending {
        text(
            commands,
            skins,
            status,
            localized(
                "Waiting for the server…",
                "Oczekiwanie na odpowiedź serwera…",
            ),
        );
    }
    if scroll_created {
        text(
            commands,
            skins,
            status,
            localized("Imbuement scroll created.", "Utworzono zwój nasycenia."),
        );
    }
    if let Some(feedback) = panel.feedback
        && !matches!(
            feedback,
            "Select an item to imbue" | "Wybierz przedmiot do nasycenia"
        )
    {
        text(commands, skins, status, message(feedback));
    }
    if let Some(notice) = notice {
        text(commands, skins, status, message(notice));
    }
    if let Some(feedback) = panel.details_feedback {
        text(commands, skins, status, message(feedback));
    }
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

/// A scroll was inscribed; the item it was is gone, so there are no slots to load.
pub(super) fn scroll_created(panel: &ImbuePanel, items: &[ItemEntry]) -> bool {
    panel.refresh_required
        && panel.feedback.is_none()
        && items
            .iter()
            .find(|item| Some(item.handle) == panel.item)
            .is_some_and(|item| {
                item.appearance_id == LABELS.blank_scroll_appearance
                    || filled_scroll(item.appearance_id)
            })
}

fn item_picture(commands: &mut Commands, parent: Entity, item: &ItemEntry) -> Option<Entity> {
    let appearance = Some(item.appearance_id)
        .filter(|appearance| *appearance != 0)
        .or_else(|| crate::play::PlayLink::definition_appearance(item.item_definition_ref.get()));
    appearance
        .map(|appearance| item_facts::picture(commands, parent, appearance, item.count.get(), true))
}

pub fn matches_picker(item: &ItemEntry, mode: Picker) -> bool {
    (item.appearance_id == LABELS.blank_scroll_appearance) == (mode == Picker::Scroll)
}
fn item_label(item: &ItemEntry, selected: &str) -> String {
    if item.appearance_id == LABELS.blank_scroll_appearance {
        let label = localized(&LABELS.blank_scroll_label, "Pusty zwój nasycenia");
        format!("{selected}{label} × {}", item.count)
    } else {
        let name = item_facts::label(&item_facts::Names::new(), item.item_definition_ref.get());
        format!("{selected}{name} × {}", item.count)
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

pub(super) fn reference_definitions() -> impl Iterator<Item = &'static serde_json::Value> {
    static CATALOGUE: std::sync::LazyLock<serde_json::Value> = std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../rulesets/items/imbuements/catalogue.json"
        )))
        .unwrap_or_default()
    });
    CATALOGUE["definitions"].as_array().into_iter().flatten()
}

fn reference_tiers() -> impl Iterator<Item = &'static serde_json::Value> {
    reference_definitions()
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
        return match label.as_str() {
            "ghostly tissue" => localized(label, "widmowa tkanka"),
            _ => label,
        };
    }
    NAMES.get(key).map_or(key, String::as_str)
}
/// The scroll role of the whole page, apart from the roles of its columns.
const BODY: u32 = u32::MAX;
fn column(commands: &mut Commands, parent: Entity, role: u32) -> Entity {
    let entity = commands
        .spawn((
            ScrollArea,
            crate::bevy_shell::game_ui::dialog::RememberScroll("imbuing", role),
            sheet::styled(
                "imbuing.column",
                Node {
                    // One slot stands where the original has it; more of them grow to the left.
                    min_width: px(if role == 0 { 132. } else { 0. }),
                    margin: if role == 0 {
                        UiRect::left(Val::Auto)
                    } else {
                        UiRect::ZERO
                    },
                    height: if role == 9 { px(21.) } else { Val::Auto },
                    width: match role {
                        7 => px(261.),
                        8 => px(394.),
                        _ => Val::Auto,
                    },
                    flex_grow: if matches!(role, 0 | 7 | 8 | 9) {
                        0.
                    } else {
                        1.
                    },
                    flex_shrink: 0.,
                    flex_basis: if matches!(role, 0 | 7 | 8 | 9) {
                        Val::Auto
                    } else {
                        px(0.)
                    },
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
            ),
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
            sheet::styled(
                "imbuing.text",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(parent).add_child(entity);
}
fn button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    control: Control,
    (panel, label): (&ImbuePanel, &str),
    enabled: bool,
) -> Entity {
    // The levels and the actions have a size of their own; the rest are rows of a list.
    let (width, height) = match control.kind {
        Kind::BaseType(_) => (px(144.), 37.),
        Kind::Slot(_) => (px(288.), 24.),
        Kind::Apply | Kind::Clear | Kind::RequestProtection => (px(128.), 66.),
        _ => (percent(100.), 24.),
    };
    let row = height < 30.;
    let entity = commands
        .spawn((source::button(skins.buttons.clone(), 220.), control))
        .try_insert(sheet::styled(
            "imbuing.button",
            Node {
                width,
                min_height: px(height),
                flex_shrink: 0.,
                justify_content: if row {
                    JustifyContent::Default
                } else {
                    JustifyContent::Center
                },
                align_items: if row {
                    AlignItems::Default
                } else {
                    AlignItems::Center
                },
                ..default()
            },
        ))
        .observe(activate)
        .id();
    if !enabled {
        commands.entity(entity).try_insert(InteractionDisabled);
    }
    pictures::dress(commands, skins, entity, panel, (control.kind, label));
    let caption = commands
        .spawn(source::button_caption(label, skins.font.clone()))
        .try_insert((
            TextLayout::default(),
            sheet::styled(
                "imbuing.button.caption",
                Node {
                    max_width: percent(100.),
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(entity).add_child(caption);
    commands.entity(parent).add_child(entity);
    entity
}

// The retained panel may carry already-localized feedback from the legacy UI.
pub fn message(value: &str) -> &str {
    if polish() {
        for (en, pl) in [
            ("Select an item to imbue", "Wybierz przedmiot do nasycenia."),
            (
                "Select an item and refresh its shrine state",
                "Wybierz przedmiot i odśwież stan jego nasyceń.",
            ),
            (
                "Select an item in the current activity and refresh it",
                "Wybierz przedmiot i odśwież jego dane.",
            ),
            (
                "Refresh the selected item at the shrine",
                "Odśwież wybrany przedmiot przy ołtarzu.",
            ),
            (
                "This imbuement is not allowed",
                "Tego nasycenia nie można nałożyć.",
            ),
            (
                "Select an occupied slot to clear",
                "Wybierz zajęte gniazdo, aby usunąć nasycenie.",
            ),
            ("Insufficient funds", "Za mało złota."),
        ] {
            if value == en || value == oteryn_client_ui::localization::tr(en) {
                return pl;
            }
        }
    }
    value
}
