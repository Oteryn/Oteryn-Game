use super::*;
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
    (panel, draft): (&Panel, Option<&str>),
    loot: Option<&quick_loot::Panel>,
    confirm: Option<Pending>,
    tracking: Option<Tracking>,
) -> (Entity, Entity) {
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
            source::frame(skin.frame.clone(), [4., 17., 4., 4.]),
            Node {
                width: px(940.),
                height: px(650.),
                max_width: percent(96.),
                max_height: percent(94.),
                padding: UiRect::all(px(20.)),
                flex_direction: FlexDirection::Column,
                row_gap: px(6.),
                ..default()
            },
        ))
        .id();
    commands.entity(root).add_child(window);
    source::dialog_caption(commands, window, "Bestiary", skin.font.clone());
    use crate::bevy_shell::game_ui::cyclopedia_navigation::{Subject, bar};
    bar(
        commands,
        skin,
        window,
        control.generation,
        Subject::Bestiary,
    );
    text(
        commands,
        skin,
        window,
        if !panel.selected {
            "Bestiary unavailable in this session"
        } else if panel.pending {
            "Waiting for the server"
        } else {
            &panel.feedback
        },
    );
    if let Some(feedback) = panel.capture_feedback {
        text(commands, skin, window, feedback);
    }
    let category = panel
        .catalogue
        .category
        .checked_sub(1)
        .and_then(|i| panel.catalogue.page.categories.get(usize::from(i)))
        .map_or("All categories", String::as_str);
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
            bevy::ui_widgets::TextInput,
            bevy::input_focus::tab_navigation::TabIndex(0),
            bevy::text::EditableText::new(
                draft.unwrap_or_else(|| panel.catalogue.search.as_ref().map_or("", |s| &s.name)),
            ),
            source::font(skin.font.clone(), false),
            Node {
                width: px(180.),
                min_height: px(24.),
                ..default()
            },
        ))
        .id();
    commands.entity(navigation).add_child(editor);
    for (kind, label) in [
        (Kind::Search(false), "Search creatures"),
        (Kind::Search(true), "Search charm targets"),
        (Kind::EndSearch, "End search"),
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
        (0, "First page / Refresh", true),
        (8, "Previous page", !panel.catalogue.previous.is_empty()),
        (9, "Back to results", panel.catalogue.detail_card.is_some()),
        (1, "Next page", panel.catalogue.page.next.is_some()),
        (4, "Previous category", categories),
        (5, "Next category", categories),
        (2, "Creature details", !panel.fields[1].is_empty()),
        (3, "More loot", panel.catalogue.next_loot.is_some()),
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
        "Refresh progress",
        panel.pending || !panel.selected,
    );
    button(commands, skin, navigation, control, "Close", false);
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
        text(commands, skin, body, "No creatures on this page");
    }
    for card in panel.catalogue.visible_cards() {
        let progress = panel.reply.as_ref().and_then(|reply| {
            reply
                .bestiary
                .iter()
                .find(|p| p.race.get() == u32::from(card.race))
        });
        let label = format!(
            "{}{} [{}] — {}",
            if panel.fields[1] == card.race.to_string() {
                "> "
            } else {
                ""
            },
            card.name,
            card.category,
            progress.map_or_else(
                || "Progress not reported".into(),
                |p| format!("{} kills | Stage {}/3", p.kill_count, p.unlocked_stage())
            )
        );
        button(
            commands,
            skin,
            body,
            Control {
                kind: Kind::Select(card.race),
                ..control
            },
            &label,
            panel.pending || !panel.selected,
        );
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
            if let Some(loot) = loot
                && let Some((description, _)) = detail
                    .detail
                    .split_once(oteryn_client_ui::charm_progression::catalogue::LOOT_HEADER)
            {
                text(commands, skin, body, description);
                loot_rows(commands, skin, body, control, panel, loot);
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
    charms(commands, skin, body, control, panel, confirm);
    (root, editor)
}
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
        text(commands, skin, body, &drop.label);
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
) {
    let Some(reply) = &panel.reply else {
        return;
    };
    let view = &reply.charms;
    text(
        commands,
        skin,
        parent,
        format!(
            "Charms — points: {} | minor echoes: {} | assignment slots: {}",
            view.charm_points_available,
            view.minor_charm_echoes_available,
            view.assignment_slot_limit
                .map_or_else(|| "unlimited".into(), |limit| limit.to_string())
        ),
    );
    let busy = panel.pending || !panel.selected;
    let chosen = view
        .charms
        .iter()
        .find(|charm| panel.fields[0] == charm.charm.get().to_string());
    for charm in &view.charms {
        let name = u16::try_from(charm.charm.get())
            .ok()
            .and_then(|id| panel.charm_browser.cards.get(&id))
            .map_or_else(
                || format!("Charm {}", charm.charm),
                |card| card.name.clone(),
            );
        let race = charm.assigned_race.map_or_else(
            || "unassigned".into(),
            |race| {
                u16::try_from(race.get())
                    .ok()
                    .and_then(|race| panel.catalogue.names.get(&race))
                    .map_or_else(|| format!("race {race}"), Clone::clone)
            },
        );
        let label = format!(
            "{}{name} ({}) — stage {}/3, next cost {}, {race}{}",
            if chosen == Some(charm) { "> " } else { "" },
            match charm.kind {
                oteryn_client_runtime::charm_progression::charm::CharmKind::Major => tr!("Major"),
                oteryn_client_runtime::charm_progression::charm::CharmKind::Minor => tr!("Minor"),
            },
            charm.unlocked_stage,
            charm.next_stage_cost,
            if charm.effect_active {
                ""
            } else {
                ", not yet active"
            }
        );
        button(
            commands,
            skin,
            parent,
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
            "Unlock next stage",
            chosen.is_some_and(|charm| charm.next_stage_cost != 0),
        ),
        (
            Intent::Assign,
            "Assign to selected creature",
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
            format!("Unlock {name} for {} {currency}?", charm.next_stage_cost)
        }),
        Intent::Assign => panel
            .catalogue
            .selected_card(&panel.fields[1])
            .map(|card| format!("Assign {name} to {}?", card.name)),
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
                        || format!("Charm {}", charm.charm),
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
    let entity = commands
        .spawn((source::button(skin.buttons.clone(), 200.), control))
        .observe(activate)
        .id();
    if matches!(control.kind, Kind::Select(_)) {
        commands.entity(entity).try_insert(Node {
            width: percent(100.),
            min_height: px(24.),
            border: UiRect::all(px(1.)),
            padding: UiRect::all(px(3.)),
            flex_shrink: 0.,
            align_items: AlignItems::Center,
            ..default()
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
