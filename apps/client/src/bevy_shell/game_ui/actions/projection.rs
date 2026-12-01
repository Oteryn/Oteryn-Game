use super::*;
use crate::bevy_shell::game_ui::{
    projection::{ItemArtwork, RenderedItem},
    spell_art,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SlotArtwork {
    Item(ItemArtwork),
    Spell(u8),
}
use bevy::picking::hover::Hovered;
use std::time::Duration;

#[derive(bevy::ecs::system::SystemParam)]
// Disjoint text/node filters are required for Bevy to prove the mutable queries do not alias.
#[allow(clippy::type_complexity)]
pub(super) struct Projection<'w, 's> {
    rows: Query<
        'w,
        's,
        (
            Entity,
            &'static BarRow,
            &'static mut Node,
            &'static ComputedNode,
            &'static ChildOf,
        ),
        Without<ActionControl>,
    >,
    groups: Query<
        'w,
        's,
        (&'static ArrowGroup, &'static mut Node),
        (Without<ActionControl>, Without<BarRow>),
    >,
    controls: Query<
        'w,
        's,
        (
            &'static ActionControl,
            &'static mut Generation,
            &'static mut Node,
        ),
        Without<BarRow>,
    >,
    icons: Query<'w, 's, (Entity, &'static mut SlotIcon, &'static mut ImageNode)>,
    assets: Res<'w, AssetServer>,
    images: Res<'w, Assets<Image>>,
    spell_sheet: Local<'s, Option<Handle<Image>>>,
    labels: Query<
        'w,
        's,
        (&'static SlotCaption, &'static mut Text),
        (
            Without<CooldownLine>,
            Without<ActionHint>,
            Without<SlotHotkey>,
        ),
    >,
    hotkeys: Query<
        'w,
        's,
        (&'static SlotHotkey, &'static mut Text),
        (
            Without<CooldownLine>,
            Without<ActionHint>,
            Without<SlotCaption>,
        ),
    >,
    locks: Query<'w, 's, (&'static ChildOf, &'static mut art::ArtIcon)>,
    hints: Query<
        'w,
        's,
        &'static mut Text,
        (
            With<ActionHint>,
            Without<CooldownLine>,
            Without<SlotCaption>,
            Without<SlotHotkey>,
        ),
    >,
    scale: Option<Res<'w, ModuleScale>>,
    /// The registered binding of each action-bar slot, by slot index.
    bindings: Local<'s, Option<Vec<Option<crate::play::PreferenceBinding>>>>,
    hovered: Query<'w, 's, (&'static Hovered, &'static ActionControl)>,
    hover_since: Local<'s, Option<(u64, usize, Duration)>>,
    time: Res<'w, Time<Real>>,
}

pub(super) fn project(
    mut commands: Commands,
    anchors: Query<(Entity, &DockAnchor)>,
    owner: NonSend<HostOwner>,
    mut ui: Projection,
    mut page_sizes: ResMut<BarCapacities>,
) {
    let Some(play) = &owner.play else {
        *ui.hover_since = None;
        for mut hint in &mut ui.hints {
            if !hint.0.is_empty() {
                hint.0.clear();
            }
        }
        return;
    };
    let layout = play.link.bar_layout();
    let labels = play.link.spell_slot_labels();
    let tips = play.link.spell_slot_tooltips();
    let zoom = ui
        .scale
        .as_ref()
        .map_or(1., |scale| scale.get(Module::ActionBars));
    let slot_size = SLOT_SIZE * zoom;
    let scroll_size = SCROLL_SIZE * zoom;
    let mut capacities = [12; 9];
    for (entity, bar, mut node, computed, parent) in &mut ui.rows {
        let row = &layout.rows[bar.0];
        let side = row.dock != crate::play::BarDock::Bottom;
        if let Some((anchor, _)) = anchors.iter().find(|(_, anchor)| anchor.0 == row.dock)
            && parent.parent() != anchor
        {
            commands.entity(anchor).add_child(entity);
        }
        node.flex_direction = if side {
            FlexDirection::Column
        } else {
            FlexDirection::Row
        };
        node.width = if side { px(slot_size) } else { percent(100.) };
        node.height = if side { percent(100.) } else { px(slot_size) };
        node.min_height = if side { px(0.) } else { px(slot_size) };
        let available = if side {
            computed.size().y
        } else {
            computed.size().x
        } * computed.inverse_scale_factor;
        if available > 0. {
            let lock_size = if side { LOCK_SIZE.y } else { LOCK_SIZE.x } * zoom;
            capacities[bar.0] = ((available - lock_size - 2. * (scroll_size + SLOT_GAP))
                / (slot_size + SLOT_GAP))
                .floor()
                .max(0.) as usize;
        }
        let display = if row.enabled && owner.settings.preferences.action_bar.visible {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    for (group, mut node) in &mut ui.groups {
        let side = layout.rows[group.0].dock != crate::play::BarDock::Bottom;
        node.flex_direction = if side {
            FlexDirection::Row
        } else {
            FlexDirection::Column
        };
        node.flex_shrink = 0.;
    }
    page_sizes.0 = capacities;
    for (control, mut generation, mut node) in &mut ui.controls {
        generation.0 = owner.generation();
        if let ActionControl::Scroll(bar, _) | ActionControl::Jump(bar, _) = control {
            let side = layout.rows[*bar].dock != crate::play::BarDock::Bottom;
            node.width = px(if side { slot_size / 2. } else { scroll_size });
            node.height = px(if side { scroll_size } else { slot_size / 2. });
            node.min_height = node.height;
            node.flex_shrink = 0.;
        }
        if let ActionControl::Slot(slot) = control {
            let row = &layout.rows[slot / ROW_SLOTS];
            let visible = row.visible_slots(capacities[slot / ROW_SLOTS]);
            let display = if row.enabled && visible.contains(&(slot % ROW_SLOTS)) {
                Display::Flex
            } else {
                Display::None
            };
            if node.display != display {
                node.display = display;
            }
        }
    }
    let action_prefs = owner.settings.preferences.action_bar;
    let mut artwork = play
        .link
        .slot_items()
        .into_iter()
        .filter_map(|(slot, item)| {
            let key = oteryn_client_ui::item_appearance::atlas_key(&item)?;
            Some((
                slot,
                SlotArtwork::Item(ItemArtwork {
                    key,
                    show_count: action_prefs.amounts,
                }),
            ))
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    artwork.extend(
        play.link
            .slot_spell_names()
            .into_iter()
            .filter_map(|(slot, name)| {
                let cell = spell_art::cell(&name)?;
                let sheet = ui
                    .spell_sheet
                    .get_or_insert_with(|| ui.assets.load(spell_art::SHEET));
                let image = ui.images.get(sheet.id())?;
                spell_art::cell_fits(image, cell).then_some((slot, SlotArtwork::Spell(cell)))
            }),
    );
    for (entity, mut icon, mut image) in &mut ui.icons {
        let visual = artwork.get(&icon.0).copied();
        if icon.1 == visual {
            continue;
        }
        icon.1 = visual;
        let mut entity = commands.entity(entity);
        match visual {
            Some(SlotArtwork::Item(item)) => {
                entity.insert(item);
            }
            other => {
                entity
                    .remove::<(ItemArtwork, RenderedItem)>()
                    .despawn_children();
                *image = match other {
                    Some(SlotArtwork::Spell(cell)) => spell_art::image(&ui.assets, cell),
                    _ => ImageNode {
                        color: Color::NONE,
                        ..default()
                    },
                };
            }
        }
    }
    for (slot, mut text) in &mut ui.labels {
        let value = labels.get(slot.0).map(String::as_str).unwrap_or("");
        let object = matches!(
            owner.settings.preferences.bar_actions.0.get(&slot.0),
            Some(crate::play::BarAction::Use { .. } | crate::play::BarAction::Equip { .. })
        );
        let object_caption;
        let value = match artwork.get(&slot.0) {
            Some(SlotArtwork::Spell(_)) if action_prefs.labels => {
                value.split_once('\n').map_or("", |(_, rest)| rest)
            }
            visual if object || matches!(visual, Some(SlotArtwork::Item(_))) => {
                let cooldown = value.lines().find(|line| {
                    line.strip_suffix(" ms")
                        .is_some_and(|ms| ms.parse::<u64>().is_ok())
                });
                if visual.is_some() {
                    cooldown.unwrap_or("")
                } else {
                    object_caption = cooldown.map_or_else(
                        || "Object".to_owned(),
                        |cooldown| format!("Object\n{cooldown}"),
                    );
                    &object_caption
                }
            }
            _ => value,
        };
        let compact = value
            .lines()
            .map(|line| line.chars().take(6).collect::<String>())
            .take(3)
            .collect::<Vec<_>>()
            .join("\n");
        if text.0 != compact {
            text.0 = compact;
        }
    }
    let bindings = ui.bindings.get_or_insert_with(|| {
        let mut slots = vec![None; ROW_SLOTS * 9];
        for binding in crate::play::preference_bindings().unwrap_or_default() {
            let slot = binding
                .id
                .strip_prefix("local-spell-action-bar-spell-")
                .and_then(|slot| slot.parse::<usize>().ok())
                .and_then(|slot| slot.checked_sub(1));
            if let Some(entry) = slot.and_then(|slot| slots.get_mut(slot)) {
                *entry = Some(binding);
            }
        }
        slots
    });
    let chat_on = play.link.preference_chat_open();
    for (hotkey, mut text) in &mut ui.hotkeys {
        let chord = bindings
            .get(hotkey.0)
            .and_then(Option::as_ref)
            .map_or("", |binding| {
                editor::slot_chord(&owner.settings.preferences, binding, hotkey.0, chat_on)
            });
        let label = if owner.settings.preferences.action_bar.show_hotkey {
            hotkey_label(chord)
        } else {
            String::new()
        };
        if text.0 != label {
            text.0 = label;
        }
    }
    for (parent, mut icon) in &mut ui.locks {
        let Ok((ActionControl::Lock(bar), _, _)) = ui.controls.get(parent.parent()) else {
            continue;
        };
        let slot = if layout.rows[*bar].locked {
            ArtSlot::ActionBarLocked
        } else {
            ArtSlot::ActionBarUnlocked
        };
        if icon.0 != slot {
            icon.0 = slot;
        }
    }
    let prefs = &owner.settings.preferences;
    let target = if prefs.tooltips_enabled && prefs.action_bar.tooltips {
        ui.hovered
            .iter()
            .find_map(|(hovered, control)| match control {
                ActionControl::Slot(slot) if hovered.get() => Some((owner.generation(), *slot)),
                _ => None,
            })
    } else {
        None
    };
    let now = ui.time.elapsed();
    if ui
        .hover_since
        .map(|(generation, slot, _)| (generation, slot))
        != target
    {
        *ui.hover_since = target.map(|(generation, slot)| (generation, slot, now));
    }
    let hint = ui
        .hover_since
        .filter(|(_, _, since)| {
            now.saturating_sub(*since) >= Duration::from_millis(prefs.tooltip_delay_ms.into())
        })
        .map_or_else(String::new, |(_, slot, _)| {
            tips.get(slot)
                .map_or("", String::as_str)
                .replace('\n', "  ")
        });
    for mut text in &mut ui.hints {
        if text.0 != hint {
            text.0.clone_from(&hint);
        }
    }
}

pub(super) fn parameter_feedback(
    owner: NonSend<HostOwner>,
    mut hints: Query<(&mut Text, &mut Node), With<ActionHint>>,
) {
    let feedback = owner
        .play
        .as_ref()
        .and_then(|play| play.link.spell_parameter_feedback());
    let max_height = if feedback.is_some() {
        Val::Auto
    } else {
        px(13.)
    };
    for (mut text, mut node) in &mut hints {
        if let Some(line) = &feedback
            && text.0 != *line
        {
            text.0.clone_from(line);
        }
        if node.max_height != max_height {
            node.max_height = max_height;
        }
    }
}

pub(super) fn slot_timers(
    owner: NonSend<HostOwner>,
    mut overlays: Query<(&SlotCooldown, &mut Node)>,
) {
    let prefs = owner.settings.preferences.action_bar;
    let fills = owner
        .play
        .as_ref()
        .filter(|_| prefs.cooldowns && prefs.graphical_cooldown)
        .map(|play| play.link.slot_cooldown_fills())
        .unwrap_or_default();
    for (slot, mut node) in &mut overlays {
        let fill = fills.get(slot.0).copied().unwrap_or(0);
        let height = percent(f32::from(fill) / 10.);
        let display = if fill == 0 {
            Display::None
        } else {
            Display::Flex
        };
        if node.height != height || node.display != display {
            node.height = height;
            node.display = display;
        }
    }
}

/// The corner label of a slot chord: "F1", "C+F1" for Ctrl+F1, "S+A" for Shift+A.
pub(super) fn hotkey_label(chord: &str) -> String {
    let mut parts: Vec<&str> = chord.split('+').filter(|part| !part.is_empty()).collect();
    let Some(key) = parts.pop() else {
        return String::new();
    };
    let mut label = String::new();
    for modifier in parts {
        label.push_str(match modifier {
            "CTRL" | "CONTROL" => "C+",
            "SHIFT" => "S+",
            "ALT" => "A+",
            _ => "M+",
        });
    }
    label.push_str(key);
    label
}
