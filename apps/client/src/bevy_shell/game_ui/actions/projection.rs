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
    arrow_buttons: Query<
        'w,
        's,
        (Entity, &'static ActionControl, Has<InteractionDisabled>),
        With<arrows::Arrow>,
    >,
    arrow_glyphs: Query<'w, 's, (&'static ChildOf, &'static mut UiTransform), With<arrows::Glyph>>,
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
    hover_since: Local<'s, Option<(u64, ActionControl, Duration)>>,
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
        let direction = if side {
            FlexDirection::Column
        } else {
            FlexDirection::Row
        };
        let alignment = if side {
            JustifyContent::FlexStart
        } else {
            JustifyContent::Center
        };
        if node.justify_content != alignment {
            node.justify_content = alignment;
        }
        let width = if side { px(slot_size) } else { percent(100.) };
        let height = if side { percent(100.) } else { px(slot_size) };
        let min_height = if side { px(0.) } else { px(slot_size) };
        // A mutable Node dereference invalidates Bevy's layout even on equal writes.
        if node.flex_direction != direction
            || node.width != width
            || node.height != height
            || node.min_height != min_height
        {
            node.flex_direction = direction;
            node.width = width;
            node.height = height;
            node.min_height = min_height;
        }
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
        let direction = if side {
            FlexDirection::Row
        } else {
            FlexDirection::Column
        };
        if node.flex_direction != direction || node.flex_shrink != 0. {
            node.flex_direction = direction;
            node.flex_shrink = 0.;
        }
    }
    if page_sizes.0 != capacities {
        page_sizes.0 = capacities;
    }
    for (control, mut generation, mut node) in &mut ui.controls {
        if generation.0 != owner.generation() {
            generation.0 = owner.generation();
        }
        if let ActionControl::Scroll(bar, _) | ActionControl::Jump(bar, _) = control {
            let side = layout.rows[*bar].dock != crate::play::BarDock::Bottom;
            let width = px(if side { slot_size / 2. } else { scroll_size });
            let height = px(if side { scroll_size } else { slot_size / 2. });
            if node.width != width
                || node.height != height
                || node.min_height != height
                || node.flex_shrink != 0.
            {
                node.width = width;
                node.height = height;
                node.min_height = height;
                node.flex_shrink = 0.;
            }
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
    for (entity, control, disabled) in &ui.arrow_buttons {
        let (ActionControl::Scroll(bar, _) | ActionControl::Jump(bar, _)) = *control else {
            continue;
        };
        let row = &layout.rows[bar];
        let side = row.dock != crate::play::BarDock::Bottom;
        let enabled = arrows::delta(
            *control,
            side,
            row.visible_slots(capacities[bar]),
            row.count,
            row.offset,
        )
        .is_some();
        if disabled && enabled {
            commands.entity(entity).remove::<InteractionDisabled>();
        } else if !disabled && !enabled {
            commands.entity(entity).try_insert(InteractionDisabled);
        }
    }
    for (parent, mut glyph) in &mut ui.arrow_glyphs {
        let Ok((ActionControl::Scroll(bar, _) | ActionControl::Jump(bar, _), _, _)) =
            ui.controls.get(parent.parent())
        else {
            continue;
        };
        let rotation = if layout.rows[*bar].dock == crate::play::BarDock::Bottom {
            Rot2::IDENTITY
        } else {
            Rot2::degrees(90.)
        };
        if glyph.rotation != rotation {
            glyph.rotation = rotation;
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
            .slot_spell_cells()
            .into_iter()
            .filter_map(|(slot, cell)| {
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
                entity.try_insert(item);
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
    let pl = super::cooldown::polish();
    let mut compact = String::new();
    for (slot, mut text) in &mut ui.labels {
        let value = labels.get(slot.0).map(String::as_str).unwrap_or("");
        let action = owner.settings.preferences.bar_actions.0.get(&slot.0);
        let object = matches!(
            action,
            Some(crate::play::BarAction::Use { .. } | crate::play::BarAction::Equip { .. })
        );
        let object_caption;
        let value = match artwork.get(&slot.0) {
            Some(SlotArtwork::Spell(_)) => {
                spell_caption(value, action_prefs.labels, action.is_none())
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
        let chord = owner
            .settings
            .preferences
            .action_keys
            .0
            .get(&slot.0)
            .filter(|_| action_prefs.show_hotkey)
            .map(String::as_str);
        compact_caption(&mut compact, value, slot.0, action, chord, pl);
        if text.0 != compact {
            text.0.clone_from(&compact);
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
    let mut label = String::new();
    for (hotkey, mut text) in &mut ui.hotkeys {
        let chord = bindings
            .get(hotkey.0)
            .and_then(Option::as_ref)
            .map_or("", |binding| {
                editor::slot_chord(&owner.settings.preferences, binding, hotkey.0, chat_on)
            });
        label.clear();
        if owner.settings.preferences.action_bar.show_hotkey {
            push_hotkey(&mut label, chord);
        }
        if text.0 != label {
            text.0.clone_from(&label);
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
                ActionControl::Lock(_) => None,
                _ if hovered.get() => Some((owner.generation(), *control)),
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
        .map_or_else(String::new, |(_, control, _)| {
            let slot = match control {
                ActionControl::Scroll(bar, _) | ActionControl::Jump(bar, _) => {
                    let row = &layout.rows[bar];
                    let side = row.dock != crate::play::BarDock::Bottom;
                    let enabled = arrows::delta(
                        control,
                        side,
                        row.visible_slots(capacities[bar]),
                        row.count,
                        row.offset,
                    )
                    .is_some();
                    return arrows::hint(control, side, enabled, pl).into();
                }
                ActionControl::Slot(slot) => slot,
                ActionControl::Lock(_) => return String::new(),
            };
            let labels = play.link.spell_slot_tooltips();
            let raw = labels.get(slot).map_or("", String::as_str);
            if !pl {
                return raw.replace('\n', "  ");
            }
            let multi = matches!(
                owner.settings.preferences.bar_actions.0.get(&slot),
                Some(crate::play::BarAction::Multi { .. })
            );
            if multi && let Some(next) = raw.strip_prefix("Next ") {
                return format!("Następna akcja {}", next.replace('\n', "  "));
            }
            if multi || !owner.settings.preferences.bar_actions.0.contains_key(&slot) {
                return raw.lines().map(slot_state).collect::<Vec<_>>().join("  ");
            }
            raw.replace('\n', "  ")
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

/// Compact action bar labels. Keep the saved chord and the tooltip unchanged.
#[cfg(test)]
pub(super) fn hotkey_label(chord: &str) -> String {
    let mut label = String::new();
    push_hotkey(&mut label, chord);
    label
}

mod hotkey_labels {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/build_support/otclient/hotkeys/labels.rs"
    ));
}

// Physical bindings may list modifiers in any order. The generated table uses
// the order and short labels emitted by OTClient's keyboard and action bar.
fn push_hotkey(label: &mut String, chord: &str) {
    if chord.is_empty() {
        return;
    }
    let mut modifiers = 0;
    let mut key = "";
    for part in chord.split('+') {
        match part {
            "CTRL" | "CONTROL" => modifiers |= 1,
            "SUPER" | "META" => modifiers |= 2,
            "ALT" => modifiers |= 4,
            "SHIFT" => modifiers |= 8,
            name => key = name,
        }
    }
    label.push_str(hotkey_labels::display(key, modifiers).unwrap_or(chord));
}

// A learned spell already has an icon. Keep its timer and rune count, but
// leave readiness in the tooltip. Custom parameters can literally be "Ready".
fn spell_caption(value: &str, labels: bool, learned: bool) -> &str {
    let details = if labels {
        value.split_once('\n').map_or("", |(_, rest)| rest)
    } else {
        value
    };
    if learned {
        let (first, rest) = details.split_once('\n').unwrap_or((details, ""));
        if first == "Ready" {
            return rest;
        }
    }
    details
}

// The runtime shares verbose labels with the non-graphical client. Hotkeys have
// their own corner and the tooltip retains the full assignment and ready state.
fn compact_caption(
    out: &mut String,
    value: &str,
    slot: usize,
    action: Option<&crate::play::BarAction>,
    chord: Option<&str>,
    pl: bool,
) {
    use crate::play::BarAction;
    use std::fmt::Write as _;
    out.clear();
    let value = chord
        .and_then(|key| value.strip_suffix(key))
        .and_then(|v| {
            if v.is_empty() {
                Some("")
            } else {
                v.strip_suffix('\n')
            }
        })
        .unwrap_or(value);
    let mut count = 0;
    for (index, line) in value.lines().enumerate() {
        let header = (index == 0)
            .then(|| line.split_once(": "))
            .flatten()
            .filter(|(number, _)| number.parse::<usize>().ok() == Some(slot + 1));
        let mut line = header.map_or(line, |(_, label)| label);
        // The textual client reports missing cooldown observations before the
        // first snapshot. Never abbreviate that status into a slot caption.
        if action.is_none() && header.is_none() && matches!(line, "Ready" | "Empty" | "Cooldown ?")
        {
            continue;
        }
        if action.is_none() && header.is_some() && line.parse::<u32>().is_ok() {
            // Unresolved cast indices are not spell names. Don't repeat a slot number.
            continue;
        }
        if let Some(BarAction::Text { .. }) = action
            && header.is_some()
        {
            line = line
                .strip_prefix("Say: ")
                .or_else(|| line.strip_prefix("Insert: "))
                .unwrap_or(line);
        }
        if line.is_empty() {
            continue;
        }
        if count > 0 {
            out.push('\n');
        }
        if let Some(ms) = line.strip_suffix(" ms").and_then(|n| n.parse::<u64>().ok())
            && header.is_none()
        {
            if ms < 10_000 {
                let tenths = ms.div_ceil(100);
                let _ = write!(
                    out,
                    "{}{}{}",
                    tenths / 10,
                    if pl { ',' } else { '.' },
                    tenths % 10
                );
            } else {
                let _ = write!(out, "{}s", ms.div_ceil(1000));
            }
        } else {
            if matches!(action, Some(BarAction::Multi { .. })) && header.is_some() {
                line = sequence_caption(line, pl);
            } else if pl
                && header.is_none()
                && (action.is_none()
                    || matches!(
                        action,
                        Some(BarAction::Use { .. } | BarAction::Equip { .. })
                    ))
            {
                line = slot_state(line);
            }
            out.extend(line.chars().take(6));
        }
        count += 1;
        if count == 2 {
            break;
        }
    }
}

fn sequence_caption(state: &str, pl: bool) -> &str {
    state
        .strip_prefix("Next ")
        .and_then(|next| next.split_once(": "))
        .map_or_else(
            || if pl { slot_state(state) } else { state },
            |(position, _)| position,
        )
}

#[test]
fn compact_slots_keep_keys_separate_from_actions_and_timers() {
    let mut text = String::new();
    for (raw, pl, expected) in [
        ("1: \nEmpty", true, ""),
        ("1: \nEmpty", false, ""),
        ("1: 1\nReady", true, ""),
        ("SHIFT+K", true, ""),
        ("1: 1\nCooldown ?\nSHIFT+K", false, ""),
        ("1: 1\nCooldown ?", true, ""),
        ("Cooldown ?", false, ""),
        ("1: Heal\nCooldown ?", true, "Heal"),
        ("1: Cooldown ?\nReady", false, "Cooldo"),
        ("1: Heal\nReady\nSHIFT+K", false, "Heal"),
        ("1: Heal\n250 ms", true, "Heal\n0,3"),
        ("10001 ms", false, "11s"),
        ("1: Empty\nReady", true, "Empty"),
    ] {
        compact_caption(&mut text, raw, 0, None, Some("SHIFT+K"), pl);
        assert_eq!(text, expected);
    }
}

#[test]
fn artwork_keeps_timers_and_parameters_without_ready_overlay() {
    assert_eq!(spell_caption("2: Light Healing\nReady", true, true), "");
    assert_eq!(spell_caption("Ready", false, true), "");
    assert_eq!(
        spell_caption("Ready\nVisible: 4", false, true),
        "Visible: 4"
    );
    assert_eq!(spell_caption("2: Heal\n250 ms", true, true), "250 ms");
    assert_eq!(spell_caption("2: Heal\nReady", true, false), "Ready");
    assert_eq!(sequence_caption("Next 2/3: Spell", true), "2/3");
    assert_eq!(sequence_caption("Next 3/3: exura: Alice", true), "3/3");
}

fn slot_state(line: &str) -> &str {
    match line {
        "Empty" => "Puste",
        "Ready" => "Gotowe",
        "Cooldown ?" => "Czas ?",
        "Object" => "Obiekt",
        "Multiaction: cooling down" => "Odnowienie",
        "Checking item cooldowns" => "Sprawdzanie odnowienia przedmiotów",
        "Item cooldown data unavailable" => "Brak danych o odnowieniu przedmiotów",
        _ => line,
    }
}

#[test]
fn slot_state_localizes_only_complete_status_lines() {
    assert_eq!(slot_state("Empty"), "Puste");
    assert_eq!(slot_state("Ready"), "Gotowe");
    assert_eq!(slot_state("1: Ready"), "1: Ready");
    assert_eq!(slot_state("250 ms"), "250 ms");
}
