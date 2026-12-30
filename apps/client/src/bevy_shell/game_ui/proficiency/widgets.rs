#[path = "catalogue.rs"]
mod catalogue;
use super::*;
use bevy::{
    input_focus::tab_navigation::TabGroup, ui::InteractionDisabled, ui_widgets::ScrollArea,
};
use oteryn_client_ui::weapon_proficiency::{
    Intent, mastery_target, progress_level, progress_percent,
};
use oteryn_client_ui_bevy as source;

pub(super) struct Widgets {
    pub overlay: Entity,
    pub(super) window: Entity,
    pub(super) content: Option<Entity>,
}
pub(super) fn build(commands: &mut Commands, skin: &Skins) -> Widgets {
    let overlay = commands
        .spawn((
            Overlay,
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("proficiency"),
            GlobalZIndex(160),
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
    let window = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            crate::bevy_shell::game_ui::install::dialog_frame(skin.frame.clone()),
            Node {
                width: px(1000.),
                height: px(600.),
                max_width: percent(96.),
                max_height: percent(94.),
                padding: UiRect {
                    top: px(24.),
                    bottom: px(10.),
                    left: px(10.),
                    right: px(10.),
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(8.),
                ..default()
            },
        ))
        .id();
    commands.entity(overlay).add_child(window);
    source::dialog_caption(commands, window, "Weapon proficiency", skin.font.clone());
    text(commands, skin, window, "Search weapons");
    let search = commands
        .spawn((
            Search,
            bevy::ui_widgets::TextInput,
            bevy::text::EditableText::new(""),
            source::font(skin.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            bevy::text::TextCursorStyle::default(),
            bevy::input_focus::tab_navigation::TabIndex(0),
            Node {
                min_height: px(26.),
                ..default()
            },
            BackgroundColor(Color::srgb(0.1, 0.1, 0.1)),
        ))
        .id();
    commands.entity(window).add_child(search);
    Widgets {
        overlay,
        window,
        content: None,
    }
}
pub(super) fn render(
    commands: &mut Commands,
    skin: &Skins,
    widgets: &mut Widgets,
    key: Key,
    panel: &WeaponProficiencyPanel,
    filters: &filters::Filters,
    recovery_notice: Option<&str>,
) {
    let previous = widgets.content;
    let window = commands
        .spawn(Node {
            width: percent(100.),
            flex_grow: 1.,
            min_height: px(0.),
            flex_direction: FlexDirection::Column,
            row_gap: px(8.),
            ..default()
        })
        .id();
    commands.entity(widgets.window).add_child(window);
    widgets.content = Some(window);
    let body = commands
        .spawn(Node {
            width: percent(100.),
            flex_grow: 1.,
            min_height: px(0.),
            column_gap: px(8.),
            ..default()
        })
        .id();
    commands.entity(window).add_child(body);
    catalogue::render(commands, skin, body, key, panel, filters);
    let tree = pane(commands, skin, body, Val::Auto, 1);
    if let Some(entry) = panel.weapon_entry() {
        text(commands, skin, tree, &entry.name);
        if entry.levels.iter().any(|level| level.selected.is_some()) {
            button(
                commands,
                skin,
                tree,
                Control {
                    key,
                    kind: Kind::ResetCommitted,
                },
                "Reset committed perks",
                panel.selected && !draft::busy(panel) && !panel.mutation_uncertain,
            );
        }
        let grid = commands
            .spawn(Node {
                width: percent(100.),
                display: Display::Grid,
                grid_template_columns: vec![RepeatedGridTrack::flex(entry.levels.len() as u16, 1.)],
                column_gap: px(6.),
                align_items: AlignItems::Start,
                ..default()
            })
            .id();
        commands.entity(tree).add_child(grid);
        for (level, data) in entry.levels.iter().enumerate() {
            let Some(required) = entry.thresholds.get(level) else {
                continue;
            };
            let unlocked = entry.experience >= *required;
            let column = commands
                .spawn(Node {
                    min_width: px(0.),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(6.),
                    ..default()
                })
                .id();
            commands.entity(grid).add_child(column);
            text(
                commands,
                skin,
                column,
                &format!(
                    "Level {}\n{} — {} XP",
                    level + 1,
                    if unlocked { "Unlocked" } else { "Locked" },
                    required
                ),
            );
            for (perk, description) in data.perks.iter().enumerate() {
                let selected = data
                    .selected
                    .is_some_and(|selected| usize::from(selected) == perk);
                let caption = format!(
                    "{}{}",
                    if selected { "Selected: " } else { "" },
                    description
                );
                button(
                    commands,
                    skin,
                    column,
                    Control {
                        key,
                        kind: Kind::Perk(level, perk),
                    },
                    &caption,
                    panel.selected
                        && !draft::busy(panel)
                        && !panel.mutation_uncertain
                        && unlocked
                        && !selected,
                );
            }
        }
    } else {
        text(commands, skin, tree, "Select a weapon to view its perks");
    }
    shaping(commands, skin, tree, key, panel);
    let mut status = Vec::new();
    if !panel.selected {
        status.push("Weapon proficiency is unavailable in this session");
    }
    if panel.pending {
        status.push(tr!("Waiting for the server…"));
    }
    if let Some(feedback) = panel.feedback {
        status.push(feedback);
    }
    if let Some(guidance) = panel.recovery_guidance {
        status.push(guidance);
    }
    if let Some(notice) = recovery_notice
        && panel.feedback != Some(notice)
    {
        status.push(notice);
    }
    if let Some(result) = &panel.result {
        status.push(result);
    }
    text(commands, skin, window, &status.join("\n"));
    let footer = commands
        .spawn(Node {
            width: percent(100.),
            display: Display::Grid,
            grid_template_columns: vec![RepeatedGridTrack::flex(
                2 + u16::from(recovery_notice.is_some())
                    + u16::from(panel.recovery_guidance.is_some()),
                1.,
            )],
            column_gap: px(8.),
            ..default()
        })
        .id();
    commands.entity(window).add_child(footer);
    button(
        commands,
        skin,
        footer,
        Control {
            key,
            kind: Kind::Refresh,
        },
        tr!("Refresh"),
        panel.selected && !draft::busy(panel),
    );
    button(
        commands,
        skin,
        footer,
        Control {
            key,
            kind: Kind::Close,
        },
        tr!("Close"),
        true,
    );
    if recovery_notice.is_some() {
        button(
            commands,
            skin,
            footer,
            Control {
                key,
                kind: Kind::AcknowledgeNotice,
            },
            tr!("Dismiss"),
            true,
        );
    }
    if panel.recovery_guidance.is_some() {
        button(
            commands,
            skin,
            footer,
            Control {
                key,
                kind: Kind::LogoutToReconnect,
            },
            tr!("Logout"),
            true,
        );
    }
    if let Some(previous) = previous {
        // Polls update text, progress and action fences without replacing pane/control identities.
        commands.queue(move |world: &mut World| {
            update_tree(world, previous, window);
            world.despawn(window);
        });
        widgets.content = Some(previous);
    }
}
/// Committed slot shaping (modify, rank, reshape, clear) over the server's state projection.
fn shaping(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    key: Key,
    panel: &WeaponProficiencyPanel,
) {
    let Some(state) = panel
        .shaping
        .as_ref()
        .filter(|state| state.definition == panel.weapon)
    else {
        if panel.state_selected && panel.weapon != 0 {
            text(
                commands,
                skin,
                parent,
                tr!("Shaping: waiting for the committed slot state"),
            );
        }
        return;
    };
    let enabled = panel.selected && !draft::busy(panel) && !panel.mutation_uncertain;
    let control = |kind| Control { key, kind };
    text(
        commands,
        skin,
        parent,
        &format!("Shaping (revision {})", state.revision),
    );
    for (number, slot) in (1u8..).zip(&state.slots) {
        let marker = if panel.slot == number { "> " } else { "" };
        let line = match slot {
            Some(slot) => format!(
                "{marker}Slot {number}: level {}, rank {}\nCurrent: {}\nNext: {}\nMaximum: {}",
                slot.level + 1,
                slot.rank,
                slot.current,
                slot.next,
                slot.maximum
            ),
            None => format!("{marker}Slot {number}: empty"),
        };
        text(commands, skin, parent, &line);
        button(
            commands,
            skin,
            parent,
            control(Kind::Slot(number)),
            &format!("Select slot {number}"),
            enabled && panel.slot != number,
        );
    }
    let rank_dust = state
        .rank_dust
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(" / ");
    text(
        commands,
        skin,
        parent,
        &format!(
            "Modify dust: {} / {} | Rank dust: {rank_dust}\nReshape dust: {} | Clear dust: {} | Orbs: {}",
            state.modify_dust[0],
            state.modify_dust[1],
            state.reshape_dust,
            state.clear_dust,
            state.orbs
        ),
    );
    if !(1..=2).contains(&panel.slot) {
        text(commands, skin, parent, "Select a slot to shape it");
        return;
    }
    let current = state
        .slots
        .get(usize::from(panel.slot - 1))
        .and_then(Option::as_ref);
    let offers = current.map_or(&[][..], |slot| slot.offers.as_slice());
    for (choice, offer) in (0u8..).zip(offers) {
        let chosen = panel.shaping_choice == choice;
        button(
            commands,
            skin,
            parent,
            control(Kind::Offer(choice)),
            &format!(
                "{}Offer {}: {offer}",
                if chosen { "Chosen: " } else { "" },
                choice + 1
            ),
            enabled && !chosen,
        );
    }
    if let Some(entry) = panel.weapon_entry() {
        for (level, data) in entry.levels.iter().enumerate() {
            if data.selected.is_some() {
                button(
                    commands,
                    skin,
                    parent,
                    control(Kind::Modify(level)),
                    &format!("Modify slot with level {} perk", level + 1),
                    enabled,
                );
            }
        }
    }
    let shaped = enabled && current.is_some();
    // The projection carries one dust cost per rank increase from rank zero.
    let can_rank_up =
        enabled && current.is_some_and(|slot| usize::from(slot.rank) < state.rank_dust.len());
    for (intent, caption, allowed) in [
        (Intent::RankUp, "Rank up", can_rank_up),
        (Intent::OrbRank, "Rank up with orb", can_rank_up),
        (Intent::ReshapeOffer, "Request reshape offers", shaped),
        (
            Intent::ReshapeChoose,
            "Choose selected offer",
            shaped && !offers.is_empty(),
        ),
        (
            Intent::DeclineOffer,
            "Decline offers",
            shaped && !offers.is_empty(),
        ),
    ] {
        button(
            commands,
            skin,
            parent,
            control(Kind::Shape(intent)),
            caption,
            allowed,
        );
    }
    if panel.clear_confirmation.is_some() {
        button(
            commands,
            skin,
            parent,
            control(Kind::Shape(Intent::ConfirmClear)),
            &format!("Confirm clear ({} clear dust)", state.clear_dust),
            enabled,
        );
        button(
            commands,
            skin,
            parent,
            control(Kind::Shape(Intent::CancelClear)),
            "Cancel clear",
            true,
        );
    } else {
        button(
            commands,
            skin,
            parent,
            control(Kind::Shape(Intent::Clear)),
            "Clear slot",
            shaped,
        );
    }
}
fn pane(commands: &mut Commands, skin: &Skins, parent: Entity, width: Val, role: u32) -> Entity {
    let entity = commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            ScrollArea,
            crate::bevy_shell::game_ui::install::RememberScroll("proficiency", role),
            Node {
                width,
                min_width: px(0.),
                min_height: px(0.),
                flex_grow: if width == Val::Auto { 1. } else { 0. },
                flex_direction: FlexDirection::Column,
                row_gap: px(6.),
                padding: px(5.).all(),
                overflow: Overflow::scroll_y(),
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(entity);
    entity
}
fn text(commands: &mut Commands, skin: &Skins, parent: Entity, value: &str) {
    let entity = commands
        .spawn(source::text(value, source::font(skin.font.clone(), false)))
        .try_insert((
            TextLayout::default(),
            Node {
                width: percent(100.),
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
    value: &str,
    enabled: bool,
) {
    let entity = commands
        .spawn((source::button(skin.buttons.clone(), 100.), control))
        .try_insert(Node {
            width: percent(100.),
            min_height: px(24.),
            flex_shrink: 0.,
            padding: px(4.).all(),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..default()
        })
        .observe(activate)
        .id();
    if !enabled {
        commands.entity(entity).try_insert(InteractionDisabled);
    }
    let caption = commands
        .spawn(source::button_caption(value, skin.font.clone()))
        .try_insert((
            TextLayout::default(),
            Node {
                width: percent(100.),
                ..default()
            },
        ))
        .id();
    commands.entity(entity).add_child(caption);
    commands.entity(parent).add_child(entity);
}

fn copy_component<T: Component + Clone>(world: &mut World, target: Entity, source: Entity) {
    if let Some(value) = world.get::<T>(source).cloned() {
        world.entity_mut(target).insert(value);
    }
}
fn control_identity(control: &Control) -> (u8, usize, usize) {
    match control.kind {
        Kind::Close => (0, 0, 0),
        Kind::Refresh => (1, 0, 0),
        Kind::Weapon(row) => (2, row, 0),
        Kind::Perk(level, perk) => (3, level, perk),
        Kind::Apply => (4, 0, 0),
        Kind::Reset => (5, 0, 0),
        Kind::SaveClose => (6, 0, 0),
        Kind::DiscardClose => (7, 0, 0),
        Kind::CancelClose => (8, 0, 0),
        Kind::Slot(slot) => (9, usize::from(slot), 0),
        Kind::Offer(choice) => (10, usize::from(choice), 0),
        Kind::Modify(level) => (11, level, 0),
        Kind::Shape(intent) => (12, intent as usize, 0),
        Kind::ResetCommitted => (13, 0, 0),
        Kind::Filter(change) => (14, change as usize, 0),
        Kind::AcknowledgeNotice => (15, 0, 0),
        Kind::LogoutToReconnect => (16, 0, 0),
    }
}
fn same_role(world: &World, target: Entity, source: Entity) -> bool {
    world.get::<Control>(target).map(control_identity)
        == world.get::<Control>(source).map(control_identity)
        && world.get::<Text>(target).is_some() == world.get::<Text>(source).is_some()
        && world.get::<ScrollArea>(target).is_some() == world.get::<ScrollArea>(source).is_some()
}
fn update_tree(world: &mut World, target: Entity, source: Entity) {
    copy_component::<Node>(world, target, source);
    copy_component::<Text>(world, target, source);
    copy_component::<Control>(world, target, source);
    copy_component::<BackgroundColor>(world, target, source);
    if world.get::<InteractionDisabled>(source).is_some() {
        world.entity_mut(target).insert(InteractionDisabled);
    } else {
        world.entity_mut(target).remove::<InteractionDisabled>();
    }
    let before = world
        .get::<Children>(target)
        .map(|children| children.to_vec())
        .unwrap_or_default();
    let after = world
        .get::<Children>(source)
        .map(|children| children.to_vec())
        .unwrap_or_default();
    let mut retained = Vec::with_capacity(after.len());
    for (index, child) in after.into_iter().enumerate() {
        if let Some(old) = before
            .get(index)
            .copied()
            .filter(|old| same_role(world, *old, child))
        {
            update_tree(world, old, child);
            retained.push(old);
        } else {
            world.entity_mut(child).remove::<ChildOf>();
            retained.push(child);
        }
    }
    world.entity_mut(target).replace_children(&retained);
    for old in before {
        if !retained.contains(&old) {
            world.despawn(old);
        }
    }
}
