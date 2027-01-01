use super::*;
use crate::bevy_shell::gameplay_dialogs::popup::context_caption as localized;
use bevy::{
    input_focus::tab_navigation::TabGroup, ui::InteractionDisabled, ui_widgets::ScrollArea,
};
use oteryn_client_ui_bevy as source;

/// One scroll position per catalogue category and page, search results apart.
fn scroll_key(catalogue: &oteryn_client_ui::charm_progression::catalogue::Catalogue) -> u32 {
    (u32::from(catalogue.search.is_some()) << 24)
        | (u32::from(catalogue.category) << 16)
        | u32::from(catalogue.cursor)
}

pub(super) fn build(
    commands: &mut Commands,
    skin: &Skins,
    control: Control,
    (panel, draft, charm_page): (&Panel, Option<&str>, Option<bool>),
    loot: Option<&quick_loot::Panel>,
    confirm: Option<Pending>,
    tracking: Option<Tracking>,
) -> (Entity, Option<Entity>) {
    let root = commands
        .spawn((
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("bestiary"),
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
            crate::bevy_shell::window_drag::DraggableDialog,
            crate::bevy_shell::game_ui::install::dialog_frame(skin.frame.clone()),
            Node {
                width: px(super::super::otui::CYCLOPEDIA[0]),
                height: px(super::super::otui::CYCLOPEDIA[1]),
                max_width: percent(96.),
                max_height: percent(94.),
                padding: UiRect {
                    top: px(34.),
                    bottom: px(8.),
                    left: px(14.),
                    right: px(14.),
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(6.),
                ..default()
            },
        ))
        .id();
    commands.entity(root).add_child(window);
    source::dialog_caption(
        commands,
        window,
        if charm_page == Some(true) {
            localized("Charms", "Amulety")
        } else {
            localized("Bestiary", "Bestiariusz")
        },
        skin.font.clone(),
    );
    use crate::bevy_shell::game_ui::cyclopedia_navigation::{Subject, bar};
    bar(
        commands,
        skin,
        window,
        control.generation,
        if charm_page == Some(true) {
            Subject::Charms
        } else {
            Subject::Bestiary
        },
    );
    text(
        commands,
        skin,
        window,
        if !panel.selected {
            localized(
                "Bestiary unavailable in this session",
                "Bestiariusz jest niedostępny w tej sesji",
            )
        } else if panel.pending {
            localized("Waiting for the server", "Oczekiwanie na serwer")
        } else {
            &panel.feedback
        },
    );
    if let Some(feedback) = panel.capture_feedback {
        text(commands, skin, window, feedback);
    }
    if charm_page == Some(true) {
        let row = commands
            .spawn((
                ChildOf(window),
                Node {
                    flex_wrap: FlexWrap::Wrap,
                    column_gap: px(4.),
                    row_gap: px(4.),
                    flex_shrink: 0.,
                    ..default()
                },
            ))
            .id();
        button(
            commands,
            skin,
            row,
            Control {
                kind: Kind::Progress,
                ..control
            },
            localized("Refresh progress", "Odśwież postęp"),
            panel.pending || !panel.selected,
        );
        button(
            commands,
            skin,
            row,
            control,
            localized("Close", "Zamknij"),
            false,
        );
        if let Some(card) = panel.catalogue.selected_card(&panel.fields[1]) {
            text(
                commands,
                skin,
                window,
                format!(
                    "{}: {}",
                    localized("Selected creature", "Wybrane stworzenie"),
                    card.name
                ),
            );
        } else {
            text(
                commands,
                skin,
                window,
                localized(
                    "Choose a creature in the Bestiary to assign a charm.",
                    "Aby przypisać amulet, wybierz stworzenie w bestiariuszu.",
                ),
            );
        }
        let body = commands
            .spawn((
                ChildOf(window),
                ScrollArea,
                crate::bevy_shell::game_ui::install::RememberScroll("bestiary_charms", 0),
                Node {
                    flex_direction: FlexDirection::Column,
                    flex_grow: 1.,
                    min_height: px(0.),
                    overflow: Overflow::scroll_y(),
                    row_gap: px(5.),
                    ..default()
                },
            ))
            .id();
        charms(commands, skin, body, control, panel, confirm, true);
        return (root, None);
    }
    let category = panel
        .catalogue
        .category
        .checked_sub(1)
        .and_then(|i| panel.catalogue.page.categories.get(usize::from(i)))
        .map_or(
            localized("All categories", "Wszystkie kategorie"),
            String::as_str,
        );
    text(commands, skin, window, category);
    let navigation = commands
        .spawn(Node {
            flex_wrap: FlexWrap::Wrap,
            column_gap: px(4.),
            row_gap: px(4.),
            ..default()
        })
        .id();
    commands.entity(window).add_child(navigation);
    let editor = commands
        .spawn((
            CreatureSearch,
            BackgroundColor(Color::srgb_u8(29, 29, 29)),
            bevy::ui_widgets::TextInput,
            bevy::input_focus::tab_navigation::TabIndex(0),
            bevy::text::EditableText::new(
                draft.unwrap_or_else(|| panel.catalogue.search.as_ref().map_or("", |s| &s.name)),
            ),
            source::font(skin.font.clone(), false),
            Node {
                width: px(210.),
                padding: UiRect::all(px(4.)),
                min_height: px(24.),
                ..default()
            },
        ))
        .id();
    commands.entity(navigation).add_child(editor);
    for (kind, label) in [
        (
            Kind::Search(false),
            localized("Search creatures", "Szukaj stworzeń"),
        ),
        (
            Kind::Search(true),
            localized("Search charm targets", "Cele amuletów"),
        ),
        (Kind::EndSearch, localized("End search", "Wyczyść")),
    ] {
        button(
            commands,
            skin,
            navigation,
            Control { kind, ..control },
            label,
            panel.pending || !panel.selected,
        );
    }
    let categories = !panel.catalogue.page.categories.is_empty();
    for (action, label, available) in [
        (0, localized("First page / Refresh", "Odśwież"), true),
        (
            8,
            localized("Previous page", "Poprzednia strona"),
            !panel.catalogue.previous.is_empty(),
        ),
        (
            9,
            localized("Back to results", "Wróć do wyników"),
            panel.catalogue.detail_card.is_some(),
        ),
        (
            1,
            localized("Next page", "Następna strona"),
            panel.catalogue.page.next.is_some(),
        ),
        (
            4,
            localized("Previous category", "Poprzednia kategoria"),
            categories,
        ),
        (
            5,
            localized("Next category", "Następna kategoria"),
            categories,
        ),
        (
            2,
            localized("Creature details", "Szczegóły stworzenia"),
            !panel.fields[1].is_empty(),
        ),
        (
            3,
            localized("More loot", "Więcej łupów"),
            panel.catalogue.next_loot.is_some(),
        ),
    ] {
        button(
            commands,
            skin,
            navigation,
            Control {
                kind: Kind::Catalogue(action),
                ..control
            },
            label,
            panel.pending
                || !panel.selected
                || !available
                || (panel.catalogue.search.is_some() && matches!(action, 0 | 1 | 4 | 5 | 8)),
        );
    }
    button(
        commands,
        skin,
        navigation,
        Control {
            kind: Kind::Progress,
            ..control
        },
        localized("Refresh progress", "Odśwież postęp"),
        panel.pending || !panel.selected,
    );
    button(
        commands,
        skin,
        navigation,
        control,
        localized("Close", "Zamknij"),
        false,
    );
    let body = commands
        .spawn((
            ScrollArea,
            crate::bevy_shell::game_ui::install::RememberScroll(
                "bestiary",
                scroll_key(&panel.catalogue),
            ),
            Node {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.,
                min_height: px(0.),
                overflow: Overflow::scroll(),
                row_gap: px(5.),
                ..default()
            },
        ))
        .id();
    commands.entity(window).add_child(body);
    if panel.catalogue.visible_cards().is_empty() && !panel.pending && panel.selected {
        text(
            commands,
            skin,
            body,
            localized("No creatures on this page", "Brak stworzeń na tej stronie"),
        );
    }

    // Five columns at the native width; wrap earlier on a small display.
    let grid = commands
        .spawn((
            ChildOf(body),
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                flex_wrap: FlexWrap::Wrap,
                column_gap: px(4.),
                row_gap: px(4.),
                ..default()
            },
        ))
        .id();
    for card in panel.catalogue.visible_cards() {
        let progress = panel.reply.as_ref().and_then(|reply| {
            reply
                .bestiary
                .iter()
                .find(|p| p.race.get() == u32::from(card.race))
        });

        let selected = panel.fields[1] == card.race.to_string();
        let tile = commands
            .spawn((
                ChildOf(grid),
                Control {
                    kind: Kind::Select(card.race),
                    ..control
                },
                source::button(skin.buttons.clone(), 128.),
            ))
            .observe(activate)
            .id();
        commands.entity(tile).try_insert(Node {
            width: px(128.),
            min_height: px(121.),
            padding: UiRect::all(px(3.)),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::SpaceBetween,
            row_gap: px(2.),
            border: UiRect::all(px(1.)),
            ..default()
        });
        if panel.pending || !panel.selected {
            commands.entity(tile).try_insert(InteractionDisabled);
        }
        let title = format!(
            "{}{} [{}]",
            if selected { "> " } else { "" },
            card.name,
            card.category
        );
        commands.spawn((
            ChildOf(tile),
            Text::new(title),
            TextFont {
                font: skin.font.clone().into(),
                font_size: 10.0.into(),
                ..default()
            },
            TextColor(if selected {
                Color::srgb_u8(255, 215, 128)
            } else {
                Color::WHITE
            }),
            TextLayout::justify(Justify::Center),
            Pickable::IGNORE,
            Node {
                max_width: percent(100.),
                ..default()
            },
        ));
        let portrait = commands
            .spawn((
                ChildOf(tile),
                Pickable::IGNORE,
                Node {
                    width: px(66.),
                    height: px(66.),
                    overflow: Overflow::clip(),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
                BackgroundColor(Color::srgb_u8(34, 34, 34)),
            ))
            .id();
        if let Some(id) = card
            .object_look_type
            .and_then(|id| u16::try_from(id).ok())
            .filter(|id| *id != 0)
        {
            commands.entity(portrait).try_insert((
                super::super::projection::ItemArtwork {
                    key: (id, 1, 0),
                    show_count: false,
                },
                ImageNode {
                    color: Color::NONE,
                    ..default()
                },
            ));
        } else if card.outfit_look_type != 0 {
            commands
                .entity(portrait)
                .try_insert(super::super::cyclopedia::artwork::Portrait(
                    card.outfit_look_type,
                ));
        } else {
            commands.spawn((
                ChildOf(portrait),
                source::text("?", source::font(skin.font.clone(), true)),
            ));
        }
        let status = progress.map_or_else(
            || localized("Progress not reported", "Brak danych").to_string(),
            |p| {
                format!(
                    "{}: {} | {} {}/3",
                    localized("Kills", "Zabicia"),
                    p.kill_count,
                    localized("Stage", "Etap"),
                    p.unlocked_stage()
                )
            },
        );
        commands.spawn((
            ChildOf(tile),
            Text::new(status),
            Pickable::IGNORE,
            TextFont {
                font: skin.font.clone().into(),
                font_size: 9.0.into(),
                ..default()
            },
        ));
        if let Some(p) = progress {
            let bar = commands
                .spawn((
                    ChildOf(tile),
                    Pickable::IGNORE,
                    Node {
                        width: px(65.),
                        height: px(5.),
                        column_gap: px(1.),
                        ..default()
                    },
                ))
                .id();
            let mut last = 0;
            for &goal in &p.kill_thresholds {
                let segment = commands
                    .spawn((
                        ChildOf(bar),
                        Pickable::IGNORE,
                        BackgroundColor(Color::srgb_u8(25, 25, 25)),
                        Node {
                            width: px(21.),
                            height: percent(100.),
                            ..default()
                        },
                    ))
                    .id();
                let span = goal.saturating_sub(last).max(1);
                let ratio = p.kill_count.saturating_sub(last).min(span) as f32 / span as f32;
                commands.spawn((
                    ChildOf(segment),
                    Pickable::IGNORE,
                    BackgroundColor(Color::srgb_u8(120, 196, 156)),
                    Node {
                        width: percent(100. * ratio),
                        height: percent(100.),
                        ..default()
                    },
                ));
                last = goal;
            }
        }
    }
    if let Some(card) = panel.catalogue.selected_card(&panel.fields[1]) {
        if let Some(progress) = panel.reply.as_ref().and_then(|reply| {
            reply
                .bestiary
                .iter()
                .find(|p| p.race.get() == u32::from(card.race))
        }) {
            for (index, threshold) in progress.kill_thresholds.iter().enumerate() {
                let stage = index + 1;
                let kills = progress.kill_count.min(*threshold);
                let status = if kills == *threshold {
                    "complete"
                } else {
                    "in progress"
                };
                let label = format!("Stage {stage}: {kills}/{threshold} {status}");
                text(commands, skin, body, label);
            }
        }
        if let Some((current, goal)) = panel.catalogue.echo_warden_progress(&panel.fields[1]) {
            let status = if current == goal {
                "complete"
            } else {
                "incomplete"
            };
            text(
                commands,
                skin,
                body,
                format!("Echo Warden: {current}/{goal} first defeat ({status})"),
            );
        }
        if let Some(detail) = panel
            .catalogue
            .detail_card
            .as_ref()
            .filter(|detail| detail.race == card.race)
        {
            if let Some(bonus) = panel.catalogue.animus_bonus(&panel.fields[1]) {
                text(commands, skin, body, bonus);
            }
            if let Some((description, lines)) = detail
                .detail
                .split_once(oteryn_client_ui::charm_progression::catalogue::LOOT_HEADER)
            {
                text(commands, skin, body, description);
                if let Some(loot) = loot.filter(|_| !panel.catalogue.drops.is_empty()) {
                    loot_rows(commands, skin, body, control, panel, loot);
                } else {
                    text(commands, skin, body, tr!("Loot"));
                    for line in lines.lines() {
                        loot_label(commands, skin, body, line);
                    }
                }
            } else {
                text(commands, skin, body, detail.detail.as_str());
            }
            if let Some(tracking) = tracking {
                let entity = commands
                    .spawn((
                        source::checkbox(source::checkbox_row(false)),
                        Control {
                            kind: Kind::TrackKills,
                            ..control
                        },
                    ))
                    .observe(super::toggle_tracking)
                    .id();
                if tracking.checked {
                    commands.entity(entity).try_insert(bevy::ui::Checked);
                }
                if tracking.busy || panel.pending {
                    commands.entity(entity).try_insert(InteractionDisabled);
                }
                let image = if tracking.checked {
                    &skin.checked
                } else {
                    &skin.unchecked
                };
                let indicator = commands
                    .spawn(source::checkbox_indicator(image.clone()))
                    .id();
                commands.entity(entity).add_child(indicator);
                text(commands, skin, entity, "Track Kills");
                commands.entity(body).add_child(entity);
            }
        }
    }
    if charm_page.is_none() {
        charms(commands, skin, body, control, panel, confirm, false);
    }
    (root, Some(editor))
}
#[path = "loot_display.rs"]
mod loot_display;
use loot_display::loot_label;

fn loot_rows(
    commands: &mut Commands,
    skin: &Skins,
    body: Entity,
    control: Control,
    panel: &Panel,
    loot: &quick_loot::Panel,
) {
    use quick_loot::QuickLootFilterMode::{Accept, Skip};
    text(commands, skin, body, tr!("Loot"));
    if !loot.feedback.is_empty() {
        text(commands, skin, body, &loot.feedback);
    }
    for (index, drop) in panel.catalogue.drops.iter().enumerate() {
        loot_label(commands, skin, body, &drop.label);
        let Some(definition) = drop.definition else {
            continue;
        };
        let row = commands
            .spawn(Node {
                flex_wrap: FlexWrap::Wrap,
                column_gap: px(4.),
                ..default()
            })
            .id();
        commands.entity(body).add_child(row);
        for mode in [Skip, Accept] {
            let remove = loot_contains(loot, mode, definition.get());
            let label = match (mode, remove) {
                (Skip, false) => tr!("Add to Skip List"),
                (Skip, true) => tr!("Remove from Skip List"),
                (Accept, false) => tr!("Add to Accept List"),
                (Accept, true) => tr!("Remove from Accept List"),
            };
            button(
                commands,
                skin,
                row,
                Control {
                    kind: Kind::LootFilter {
                        row: index,
                        mode,
                        remove,
                    },
                    ..control
                },
                label,
                panel.pending || !loot.selected || loot.pending.is_some(),
            );
        }
    }
}

/// Charm runes from the last progression reply, with the actions on the chosen charm.
fn charms(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    control: Control,
    panel: &Panel,
    confirm: Option<Pending>,
    separate: bool,
) {
    let Some(reply) = &panel.reply else {
        if separate && !panel.pending && panel.selected {
            text(
                commands,
                skin,
                parent,
                localized("No charm data", "Brak danych o amuletach"),
            );
        }
        return;
    };
    let view = &reply.charms;
    text(
        commands,
        skin,
        parent,
        format!(
            "{}: {} | {}: {} | {}: {}",
            localized("Charms — points", "Amulety — punkty"),
            view.charm_points_available,
            localized("minor echoes", "mniejsze echa"),
            view.minor_charm_echoes_available,
            localized("assignment slots", "miejsca"),
            view.assignment_slot_limit.map_or_else(
                || localized("unlimited", "bez limitu").into(),
                |limit| limit.to_string()
            )
        ),
    );
    let busy = panel.pending || !panel.selected;
    let chosen = view
        .charms
        .iter()
        .find(|charm| panel.fields[0] == charm.charm.get().to_string());
    // Keep actions and confirmations in reach even with a long list.
    let list = if separate {
        commands
            .spawn((
                ChildOf(parent),
                ScrollArea,
                crate::bevy_shell::game_ui::install::RememberScroll("bestiary_runes", 0),
                BackgroundColor(Color::srgb_u8(34, 34, 34)),
                Node {
                    width: percent(100.),
                    height: px(211.),
                    flex_shrink: 0.,
                    padding: UiRect::all(px(3.)),
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    row_gap: px(2.),
                    ..default()
                },
            ))
            .id()
    } else {
        parent
    };
    for charm in &view.charms {
        let name = u16::try_from(charm.charm.get())
            .ok()
            .and_then(|id| panel.charm_browser.cards.get(&id))
            .map_or_else(
                || format!("{} {}", localized("Charm", "Amulet"), charm.charm),
                |card| card.name.clone(),
            );
        let race = charm.assigned_race.map_or_else(
            || localized("unassigned", "nieprzypisany").into(),
            |race| {
                u16::try_from(race.get())
                    .ok()
                    .and_then(|race| panel.catalogue.names.get(&race))
                    .map_or_else(|| format!("race {race}"), Clone::clone)
            },
        );
        let label = format!(
            "{}{name} ({}) — {} {}/3, {} {}, {race}{}",
            if chosen == Some(charm) { "> " } else { "" },
            match charm.kind {
                oteryn_client_runtime::charm_progression::charm::CharmKind::Major => tr!("Major"),
                oteryn_client_runtime::charm_progression::charm::CharmKind::Minor => tr!("Minor"),
            },
            localized("stage", "etap"),
            charm.unlocked_stage,
            localized("next cost", "koszt ulepszenia"),
            charm.next_stage_cost,
            if charm.effect_active {
                ""
            } else {
                localized(", not yet active", ", nieaktywny")
            }
        );
        button(
            commands,
            skin,
            list,
            Control {
                kind: Kind::Charm(charm.charm.get()),
                ..control
            },
            &label,
            busy,
        );
    }
    if let Some(card) = chosen
        .and_then(|charm| u16::try_from(charm.charm.get()).ok())
        .and_then(|id| panel.charm_browser.cards.get(&id))
    {
        text(
            commands,
            skin,
            parent,
            format!("{} — {}", card.name, card.category),
        );
        text(commands, skin, parent, card.detail.as_str());
    }
    let creature = panel.catalogue.selected_card(&panel.fields[1]).is_some();
    let actions = commands
        .spawn(Node {
            flex_wrap: FlexWrap::Wrap,
            column_gap: px(4.),
            row_gap: px(4.),
            flex_shrink: 0.,
            ..default()
        })
        .id();
    commands.entity(parent).add_child(actions);
    for (intent, label, available) in [
        (
            Intent::Unlock,
            localized("Unlock next stage", "Odblokuj kolejny etap"),
            chosen.is_some_and(|charm| charm.next_stage_cost != 0),
        ),
        (
            Intent::Assign,
            localized("Assign to selected creature", "Przypisz do stworzenia"),
            creature && chosen.is_some_and(|charm| charm.assigned_race.is_none()),
        ),
        (
            Intent::Remove,
            tr!("Remove from creature"),
            chosen.is_some_and(|charm| charm.assigned_race.is_some()),
        ),
        (
            Intent::ResetAll,
            tr!("Reset all charms"),
            // The reset refunds unlocked stages too, assigned or not.
            view.charms.iter().any(|charm| charm.unlocked_stage > 0),
        ),
    ] {
        button(
            commands,
            skin,
            actions,
            Control {
                kind: Kind::CharmAction(intent),
                ..control
            },
            label,
            busy || !available,
        );
    }
    let Some((intent, fee)) = confirm else {
        return;
    };
    let name = chosen
        .and_then(|charm| u16::try_from(charm.charm.get()).ok())
        .and_then(|id| panel.charm_browser.cards.get(&id))
        .map(|card| card.name.as_str())
        .unwrap_or(&panel.fields[0]);
    let prompt = match intent {
        Intent::Unlock => chosen.map(|charm| {
            let currency = match charm.kind {
                oteryn_client_runtime::charm_progression::charm::CharmKind::Major => "charm points",
                oteryn_client_runtime::charm_progression::charm::CharmKind::Minor => {
                    "minor charm echoes"
                }
            };
            if oteryn_client_ui::localization::current()
                == oteryn_client_ui::localization::Language::Pl
            {
                let unit = match charm.kind {
                    oteryn_client_runtime::charm_progression::charm::CharmKind::Major => {
                        "punkty amuletów"
                    }
                    oteryn_client_runtime::charm_progression::charm::CharmKind::Minor => {
                        "mniejsze echa"
                    }
                };
                format!(
                    "Odblokować {name}? Koszt ({unit}): {}",
                    charm.next_stage_cost
                )
            } else {
                format!("Unlock {name} for {} {currency}?", charm.next_stage_cost)
            }
        }),
        Intent::Assign => panel.catalogue.selected_card(&panel.fields[1]).map(|card| {
            if oteryn_client_ui::localization::current()
                == oteryn_client_ui::localization::Language::Pl
            {
                format!("Przypisać {name} do stworzenia {}?", card.name)
            } else {
                format!("Assign {name} to {}?", card.name)
            }
        }),
        _ => None,
    };
    let action = if intent == Intent::ResetAll {
        tr!("Reset all charms").to_string()
    } else {
        chosen.map_or_else(
            || tr!("Remove the charm").into(),
            |charm| {
                let name = u16::try_from(charm.charm.get())
                    .ok()
                    .and_then(|id| panel.charm_browser.cards.get(&id))
                    .map_or_else(
                        || format!("{} {}", localized("Charm", "Amulet"), charm.charm),
                        |card| card.name.clone(),
                    );
                lfmt!("Remove {name} from its creature", name = name)
            },
        )
    };
    text(
        commands,
        skin,
        parent,
        prompt.clone().unwrap_or_else(|| {
            fee.map_or_else(
                || {
                    lfmt!(
                        "{action}? The gold fee depends on your level, which is not reported yet.",
                        action = action
                    )
                },
                |fee| lfmt!("{action} for {fee} gold?", action = action, fee = fee),
            )
        }),
    );
    let answer = commands
        .spawn(Node {
            column_gap: px(4.),
            flex_shrink: 0.,
            ..default()
        })
        .id();
    commands.entity(parent).add_child(answer);
    button(
        commands,
        skin,
        answer,
        Control {
            kind: Kind::Confirm(intent),
            ..control
        },
        &fee.map_or_else(
            || tr!("Confirm").into(),
            |fee| lfmt!("Confirm ({fee} gold)", fee = fee),
        ),
        busy || (prompt.is_none() && fee.is_none()),
    );
    button(
        commands,
        skin,
        answer,
        Control {
            kind: Kind::Cancel,
            ..control
        },
        tr!("Cancel"),
        false,
    );
}
fn text(commands: &mut Commands, skin: &Skins, parent: Entity, value: impl Into<String>) {
    let entity = commands
        .spawn((
            source::text(value, source::font(skin.font.clone(), false)),
            Node {
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(entity);
}
fn button(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    control: Control,
    label: &str,
    disabled: bool,
) {
    let width = match control.kind {
        Kind::Close | Kind::EndSearch => 88.,
        Kind::Catalogue(_) | Kind::Progress | Kind::Search(_) => 143.,
        _ => 200.,
    };
    let entity = commands
        .spawn((source::button(skin.buttons.clone(), width), control))
        .observe(activate)
        .id();
    if matches!(control.kind, Kind::Charm(_)) {
        commands.entity(entity).entry::<Node>().and_modify(|mut n| {
            n.width = percent(100.);
            n.flex_shrink = 0.;
            n.justify_content = JustifyContent::Start;
            n.padding = UiRect::horizontal(px(6.));
            n.overflow = Overflow::clip();
        });
    }
    if disabled {
        commands.entity(entity).try_insert(InteractionDisabled);
    }
    let caption = commands
        .spawn(source::button_caption(label, skin.font.clone()))
        .id();
    commands.entity(entity).add_child(caption);
    commands.entity(parent).add_child(entity);
}
