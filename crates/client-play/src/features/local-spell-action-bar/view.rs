#[path = "hotkeys.rs"]
mod hotkeys;
#[path = "item_actions.rs"]
mod item_actions;
pub use hotkeys::ActionKeys;
#[cfg(any(test, feature = "test-support"))]
pub(in crate::play) use hotkeys::bind as bind_custom_key;
#[cfg(any(test, feature = "test-support"))]
pub(in crate::play) use hotkeys::native_key;
pub use item_actions::ItemUseMode;
#[cfg(any(test, feature = "test-support"))]
pub(in crate::play) use item_actions::editor_items;
pub(in crate::play) use item_actions::{
    carried_in, carried_items, definition_fallback, drink, item_source, item_target, potion,
    shortcut_cursor, shortcut_rune, used_definition,
};
#[path = "amount.rs"]
mod amount;
#[path = "layout.rs"]
mod layout;
pub use layout::{BarDock, BarGesture, BarLayout};
#[path = "assignments.rs"]
mod assignments;
#[path = "item_cooldowns.rs"]
mod item_cooldowns;
#[cfg(bevy_shell)]
#[path = "slot_state.rs"]
mod slot_state;
use crate::play::PlayView;
use crate::spell::SPELL_SLOTS;
use oteryn_client_ui::localization;
pub(crate) use assignments::BarActionsState;
pub use assignments::CursorPlace;
pub(in crate::play) use assignments::ItemCooldownRead;
#[cfg(any(test, feature = "test-support"))]
pub(in crate::play) use assignments::activate_shared as activate_extra_shared;
pub(in crate::play) use assignments::bar_cast_current;
pub(in crate::play) use assignments::label as action_label;
pub(in crate::play) use assignments::refresh_gift_status;
pub(in crate::play) use assignments::set_action as set_extra;
pub use assignments::{BarAction, BarActions, PassiveAbility, SpellAim};
pub(in crate::play) use assignments::{activate as activate_extra, clear_extra};
pub(in crate::play) use item_cooldowns::cast_at_waits;
pub(super) use item_cooldowns::spell_waits;

#[cfg(bevy_shell)]
#[derive(PartialEq, Eq)]
pub struct SlotSnapshot {
    pub action: Option<BarAction>,
    pub cast_index: Option<std::num::NonZeroU32>,
}

/// Whether an action-bar assignment, alone or in a multiaction, already casts `cast_index`.
fn saved_spell(mailbox: &crate::play::mailbox::Mailbox, cast_index: u32) -> bool {
    use crate::play::feature_0287_actor_spell_catalog::view::ArchiveBindings;
    let entries = mailbox.spell_catalog.catalog.entries();
    mailbox
        .bar_actions
        .saved
        .0
        .values()
        .flat_map(|action| match action {
            BarAction::Multi { actions } => actions.as_slice(),
            other => std::slice::from_ref(other),
        })
        .any(|action| {
            matches!(action, BarAction::Spell { name, words, .. }
                if ArchiveBindings::matching_spell(name, words, entries)
                    .is_some_and(|entry| entry.cast_index == cast_index))
        })
}

#[cfg(bevy_shell)]
impl crate::play::PlayLink {
    pub fn slot_snapshot(&self, slot: usize) -> Option<SlotSnapshot> {
        if slot >= oteryn_client_runtime::spell::ACTION_BAR_SLOTS {
            return None;
        }
        let index = std::num::NonZeroU32::new(u32::try_from(slot + 1).ok()?)?;
        let mut mailbox = crate::play::mailbox::lock(&self.mailbox);
        crate::play::feature_0287_actor_spell_catalog::view::resolve_archive_bindings(&mut mailbox);
        Some(SlotSnapshot {
            action: mailbox.bar_actions.saved.0.get(&slot).cloned(),
            // The first slots start with cast indices that the catalogue may not hold; such a
            // slot shows nothing and is empty.
            cast_index: mailbox.spell_bar.bar.spell(index).filter(|cast| {
                mailbox
                    .spell_catalog
                    .catalog
                    .entries()
                    .iter()
                    .any(|entry| entry.cast_index == cast.get())
            }),
        })
    }
}

impl PlayView {
    #[must_use]
    pub const fn actor_vitals(&self) -> Option<&oteryn_session::ActorVitals> {
        self.vitals.as_ref()
    }

    #[must_use]
    pub fn hud_status(&self) -> String {
        if self.preferences().compact_status {
            return self.compact_hud_status(self.actor_vitals());
        }
        format!(
            "{}   {}   {}   {}   {}   {}   {}",
            self.served_channel_text().unwrap_or_default(),
            self.world_clock_text().unwrap_or_default(),
            self.resource_status(),
            self.battle_instinct
                .map_or_else(String::new, |status| lfmt!(
                    "Battle Instinct: {} (+{} melee, +{} shielding)",
                    if !status.active {
                        "inactive"
                    } else if status.melee == 0 && status.shielding == 0 {
                        "eligible"
                    } else {
                        "active"
                    },
                    status.melee,
                    status.shielding,
                )),
            self.combat_status(),
            self.target_walk_feedback().unwrap_or(""),
            localization::feedback(self.world_context_feedback.as_deref().unwrap_or(""))
        )
    }

    pub fn compact_hud_status(&self, vitals: Option<&oteryn_session::ActorVitals>) -> String {
        let mut status = oteryn_client_ui::spell_action_bar::vitals_text(vitals);
        for feedback in [
            self.target_walk_feedback(),
            self.world_context_feedback.as_deref(),
            self.movement.action,
        ]
        .into_iter()
        .flatten()
        .filter(|text| !text.is_empty())
        {
            status.push_str("   ");
            status.push_str(&localization::feedback(feedback));
        }
        status
    }

    /// The native status projection: spell hotkeys, combat/logout feedback and server notices.
    #[must_use]
    pub fn combat_status(&self) -> String {
        let line = self
            .logout_line
            .as_deref()
            .or(self.action_line)
            .or(self.combat_line)
            .map_or_else(String::new, localization::feedback);
        let mut status = match self.cursor_spell.filter(|_| self.logout_line.is_none()) {
            Some(spell) => lfmt!("Spell {spell}: Click a tile; Escape cancels", spell = spell),
            None => lfmt!(
                "spells 1-{SPELL_SLOTS} {line}",
                SPELL_SLOTS = SPELL_SLOTS,
                line = line
            )
            .trim_end()
            .to_owned(),
        };
        if let Some(notice) = self.death_notice() {
            status = format!("{notice} — {status}");
        }
        match self.server_message_status() {
            Some(message) => format!("{status} — {message}"),
            None => status,
        }
    }
}

fn spoken_slot<'a>(
    action: &'a BarAction,
    entries: &'a [oteryn_session::spell_catalog::SpellCatalogEntry],
) -> Option<(
    &'a oteryn_session::spell_catalog::SpellCatalogEntry,
    Option<&'a str>,
)> {
    spoken_spell(action.sent_text()?, entries)
}

pub(super) fn spoken_spell<'a>(
    text: &'a str,
    entries: &'a [oteryn_session::spell_catalog::SpellCatalogEntry],
) -> Option<(
    &'a oteryn_session::spell_catalog::SpellCatalogEntry,
    Option<&'a str>,
)> {
    let text = text.trim_matches(' ');
    let spell = entries
        .iter()
        .filter(|entry| {
            !entry.words.is_empty()
                && text
                    .as_bytes()
                    .get(..entry.words.len())
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case(entry.words.as_bytes()))
        })
        .max_by_key(|entry| entry.words.len())?;
    if text.len() == spell.words.len() {
        return Some((spell, None));
    }
    if !accepts_parameter(&spell.words) {
        return None;
    }
    let rest = text
        .get(spell.words.len()..)?
        .strip_prefix(' ')?
        .trim_matches(' ');
    let parameter = if let Some(quoted) = rest.strip_prefix('"') {
        let value = quoted.strip_suffix('"').unwrap_or(quoted);
        (!value.contains('"')).then_some(value)?
    } else {
        (!rest.contains([' ', '"'])).then_some(rest)?
    };
    Some((spell, Some(parameter)))
}

fn accepts_parameter(words: &str) -> bool {
    const PARAMETER_WORDS: &[&str] = include!(concat!(env!("OUT_DIR"), "/spell_parameters.rs"));
    PARAMETER_WORDS
        .iter()
        .any(|known| known.eq_ignore_ascii_case(words))
}

impl crate::play::PlayLink {
    #[cfg(any(test, feature = "test-support", bevy_shell))]
    pub fn spell_parameter_feedback(&self) -> Option<String> {
        let mailbox = crate::play::mailbox::lock(&self.mailbox);
        let (text, received) = mailbox.bar_actions.parameter_feedback.as_ref()?;
        (received.elapsed() < std::time::Duration::from_secs(5) && !text.is_empty())
            .then(|| text.clone())
    }

    #[cfg(bevy_shell)]
    pub fn spell_parameters_selected(&self) -> bool {
        crate::play::mailbox::lock(&self.mailbox)
            .bar_actions
            .parameters_selected
    }

    #[cfg(bevy_shell)]
    pub fn stored_spell_parameter(&self, text: &str) -> Option<String> {
        let mailbox = crate::play::mailbox::lock(&self.mailbox);
        spoken_spell(text, mailbox.spell_catalog.catalog.entries())?
            .1
            .map(str::to_owned)
    }

    /// The catalogue spell a saved, automatically sent text casts.
    #[cfg(bevy_shell)]
    pub fn stored_spell(&self, text: &str) -> Option<u32> {
        let mailbox = crate::play::mailbox::lock(&self.mailbox);
        spoken_spell(text, mailbox.spell_catalog.catalog.entries())
            .map(|(entry, _)| entry.cast_index)
    }

    /// A refusal of the action bar, shown on the game window like OTClient's failure text.
    #[cfg(bevy_shell)]
    pub fn action_bar_notice(&self, text: &str) {
        crate::play::mailbox::lock(&self.mailbox).window_notice(
            crate::play::feature_local_text_messages::view::NoticeKind::System,
            text.to_owned(),
        );
    }

    #[cfg(bevy_shell)]
    pub fn parameter_spell_assignment(words: &str, parameter: &str) -> Option<BarAction> {
        if !accepts_parameter(words)
            || parameter.len() > oteryn_session::actor_spell_v2::MAX_PARAMETER_BYTES
            || parameter.contains('"')
            || parameter.chars().any(char::is_control)
        {
            return None;
        }
        Some(BarAction::ParameterSpell {
            text: format!("{words} \"{parameter}\""),
        })
    }
}

fn slot_timer<'a>(
    mailbox: &crate::play::mailbox::Mailbox,
    slot: usize,
    icons: &'a [oteryn_client_ui::spell_action_bar::CooldownIcon],
) -> Option<&'a oteryn_client_ui::spell_action_bar::CooldownIcon> {
    use crate::play::feature_0287_actor_spell_catalog::view::ArchiveBindings;
    let entries = mailbox.spell_catalog.catalog.entries();
    let saved = mailbox.bar_actions.saved.0.get(&slot);
    let (id, groups) = match saved.map(|action| assignments::shown_action(mailbox, action)) {
        Some(BarAction::Spell { name, words, .. }) => {
            let entry = ArchiveBindings::matching_spell(name, words, entries)?;
            (entry.cast_index, entry.cooldown_groups.as_slice())
        }
        Some(BarAction::Use { definition, .. }) => {
            let entry = item_actions::rune_entry(mailbox, *definition)?;
            (entry.cast_index, entry.cooldown_groups.as_slice())
        }
        Some(action @ (BarAction::Text { .. } | BarAction::ParameterSpell { .. })) => {
            let (entry, _) = spoken_slot(action, entries)?;
            (entry.cast_index, entry.cooldown_groups.as_slice())
        }
        Some(_) => return None,
        None => {
            let index = std::num::NonZeroU32::new(u32::try_from(slot + 1).ok()?)?;
            let id = mailbox.spell_bar.bar.spell(index)?.get();
            let groups = entries
                .iter()
                .find(|entry| entry.cast_index == id)
                .map_or(&[][..], |entry| entry.cooldown_groups.as_slice());
            (id, groups)
        }
    };
    icons
        .iter()
        .filter(|icon| {
            icon.remaining_ms > 0
                && if icon.group {
                    groups.contains(&icon.id)
                } else {
                    icon.id == id
                }
        })
        .max_by_key(|icon| icon.remaining_ms)
}

impl crate::play::PlayLink {
    pub fn assign_spell_slot(&self, slot: usize, cast_index: Option<u32>) -> bool {
        super::super::feature_0287_actor_spell_catalog::view::assign_cast_index(
            &mut crate::play::mailbox::lock(&self.mailbox),
            slot,
            cast_index,
        )
    }
    pub fn spell_slot_tooltips(&self) -> Vec<String> {
        let mailbox = crate::play::mailbox::lock(&self.mailbox);
        let mut labels = oteryn_client_ui::spell_action_bar::slot_labels(
            &mailbox.spell_bar,
            &mailbox.spell_catalog.catalog,
        );
        for (slot, action) in &mailbox.bar_actions.saved.0 {
            if let Some(label) = labels.get_mut(*slot) {
                *label = assignments::slot_label(&mailbox, *slot, action);
            }
        }
        if !mailbox.local_preferences.action_bar.tooltips {
            labels.iter_mut().for_each(String::clear);
        }
        labels
    }
    pub fn action_bar_grid(&self) -> (usize, usize) {
        crate::play::mailbox::lock(&self.mailbox)
            .local_preferences
            .action_bar
            .grid()
    }
    #[cfg(bevy_shell)]
    pub fn slot_items(&self) -> Vec<(usize, oteryn_session::ItemEntry)> {
        use item_actions::matching_item;
        let mailbox = crate::play::mailbox::lock(&self.mailbox);
        let mut items = None;
        mailbox
            .bar_actions
            .saved
            .0
            .iter()
            .filter_map(|(&slot, action)| {
                let (definition, subtype) = match assignments::shown_action(&mailbox, action) {
                    BarAction::Use {
                        definition,
                        sub_type,
                        ..
                    } => (*definition, *sub_type),
                    BarAction::Equip { definition, .. }
                    | BarAction::ToggleContainer { definition } => (*definition, None),
                    _ => return None,
                };
                let items = items.get_or_insert_with(|| carried_items(&mailbox));
                let Some(mut shown) = matching_item(items, definition, subtype) else {
                    // An item that is used up keeps its picture; the slot greys it.
                    return Some((slot, slot_state::missing_item(definition, subtype)?));
                };
                // The slot shows the carried total, not the stack the next use takes.
                let total = items
                    .iter()
                    .filter(|item| {
                        item.item_definition_ref == definition
                            && subtype.is_none_or(|value| item.sub_type == value)
                    })
                    .fold(0_u32, |sum, item| sum.saturating_add(item.count.get()));
                shown.count = std::num::NonZeroU32::new(total).unwrap_or(shown.count);
                Some((slot, shown))
            })
            .collect()
    }

    /// The picture of a spell in the sheet of all spells.
    #[cfg(bevy_shell)]
    pub fn spell_cell(&self, cast_index: u32) -> Option<u8> {
        let mailbox = crate::play::mailbox::lock(&self.mailbox);
        let entries = mailbox.spell_catalog.catalog.entries();
        let entry = entries.iter().find(|entry| entry.cast_index == cast_index)?;
        crate::spell::catalogue_icon_cell(entry)
    }

    #[cfg(bevy_shell)]
    pub fn slot_spell_cells(&self) -> Vec<(usize, u8)> {
        use crate::play::feature_0287_actor_spell_catalog::view::ArchiveBindings;
        use crate::spell::catalogue_icon_cell;

        let mailbox = crate::play::mailbox::lock(&self.mailbox);
        let entries = mailbox.spell_catalog.catalog.entries();
        (1..=oteryn_client_runtime::spell::ACTION_BAR_SLOTS)
            .filter_map(|index| {
                let slot = index - 1;
                let saved = mailbox.bar_actions.saved.0.get(&slot);
                let shown = saved.map(|action| assignments::shown_action(&mailbox, action));
                let cell = match shown {
                    Some(BarAction::Spell { name, words, .. }) => {
                        catalogue_icon_cell(ArchiveBindings::matching_spell(name, words, entries)?)
                    }
                    Some(action) => catalogue_icon_cell(spoken_slot(action, entries)?.0),
                    None => {
                        let index = std::num::NonZeroU32::new(u32::try_from(index).ok()?)?;
                        let cast_index = mailbox.spell_bar.bar.spell(index)?.get();
                        catalogue_icon_cell(
                            entries
                                .iter()
                                .find(|entry| entry.cast_index == cast_index)?,
                        )
                    }
                }?;
                Some((slot, cell))
            })
            .collect()
    }

    #[cfg(bevy_shell)]
    pub fn slot_cooldown_fills(&self) -> Vec<u16> {
        let mailbox = crate::play::mailbox::lock(&self.mailbox);
        let icons = oteryn_client_ui::spell_action_bar::cooldown_icons(
            &mailbox.spell_bar,
            &mailbox.spell_catalog.catalog,
        );
        if !icons.iter().any(|icon| icon.remaining_ms > 0) {
            return Vec::new();
        }
        (0..oteryn_client_runtime::spell::ACTION_BAR_SLOTS)
            .map(|slot| slot_timer(&mailbox, slot, &icons).map_or(0, |icon| icon.overlay_per_mille))
            .collect()
    }
    pub fn spell_slot_labels(&self) -> Vec<String> {
        self.spell_slot_labels_at(std::time::Instant::now())
    }

    /// Sample cooldown labels from the live bar at one instant.
    pub fn spell_slot_labels_at(&self, now: std::time::Instant) -> Vec<String> {
        let mut mailbox = crate::play::mailbox::lock(&self.mailbox);
        crate::play::feature_0287_actor_spell_catalog::view::resolve_archive_bindings(&mut mailbox);
        if mailbox.local_preferences.action_bar.auto_insert {
            let learned: Vec<_> = mailbox
                .spell_catalog
                .catalog
                .entries()
                .iter()
                .filter(|entry| entry.learned)
                .map(|entry| entry.cast_index)
                .collect();
            for id in learned {
                if !mailbox.spell_bar.observed_spells.insert(id) {
                    continue;
                }
                let fields = mailbox.spell_bar.bar.fields();
                if fields
                    .iter()
                    .any(|field| field.parse::<u32>().ok() == Some(id))
                    || saved_spell(&mailbox, id)
                {
                    continue;
                }
                if let Some(slot) = fields.iter().enumerate().position(|(slot, field)| {
                    field.is_empty() && !mailbox.bar_actions.saved.0.contains_key(&slot)
                }) {
                    crate::play::feature_0287_actor_spell_catalog::view::assign_cast_index(
                        &mut mailbox,
                        slot,
                        Some(id),
                    );
                }
            }
        }
        let mut labels = oteryn_client_ui::spell_action_bar::slot_labels_at(
            &mailbox.spell_bar,
            &mailbox.spell_catalog.catalog,
            now,
        );
        for (slot, label) in labels.iter_mut().enumerate() {
            if !mailbox.local_preferences.action_bar.amounts {
                continue;
            }
            let Some(spell) = u32::try_from(slot + 1)
                .ok()
                .and_then(std::num::NonZeroU32::new)
                .and_then(|slot| mailbox.spell_bar.bar.spell(slot))
            else {
                continue;
            };
            if let Some(source_id) = mailbox
                .spell_catalog
                .catalog
                .entries()
                .iter()
                .find(|entry| entry.cast_index == spell.get())
                .and_then(|entry| entry.rune_item)
            {
                label.push_str(&format!(
                    "\nVisible: {}",
                    crate::play::PreferenceStore::item_definition_ref(source_id)
                        .and_then(|definition| amount::visible_count(&mailbox, definition))
                        .map_or_else(|| "?".into(), |count| count.to_string())
                ));
            }
        }
        let prefs = mailbox.local_preferences.action_bar;
        let timers =
            if prefs.cooldowns && prefs.cooldown_numbers && !mailbox.bar_actions.saved.0.is_empty()
            {
                oteryn_client_ui::spell_action_bar::cooldown_icons_at(
                    &mailbox.spell_bar,
                    &mailbox.spell_catalog.catalog,
                    now,
                )
            } else {
                Vec::new()
            };
        for (slot, action) in &mailbox.bar_actions.saved.0 {
            if let Some(label) = labels.get_mut(*slot) {
                if matches!(
                    action,
                    BarAction::Passive {
                        ability: PassiveAbility::GiftOfLife
                    }
                ) {
                    *label = assignments::gift_status_label(
                        &mailbox,
                        true,
                        prefs.cooldowns && prefs.cooldown_numbers,
                    );
                    continue;
                }
                *label = format!(
                    "{}: {}",
                    slot + 1,
                    assignments::slot_label(&mailbox, *slot, action)
                );
                if let Some((spell, Some(parameter))) =
                    spoken_slot(action, mailbox.spell_catalog.catalog.entries())
                {
                    *label = format!("{}: {}", slot + 1, spell.name);
                    if mailbox.local_preferences.action_bar.show_spell_parameters {
                        label.push('\n');
                        label.push_str(parameter);
                    }
                }
                if !timers.is_empty()
                    && let Some(timer) = slot_timer(&mailbox, *slot, &timers)
                {
                    label.push_str(&format!("\n{} ms", timer.remaining_ms));
                }
                if !mailbox.local_preferences.action_bar.amounts {
                    *label = label
                        .lines()
                        .filter(|line| !line.starts_with("Visible:"))
                        .collect::<Vec<_>>()
                        .join("\n");
                }
            }
        }
        for (slot, key) in &mailbox.bar_actions.keys.0 {
            if mailbox.local_preferences.action_bar.show_hotkey
                && let Some(label) = labels.get_mut(*slot)
            {
                label.push_str(&format!("\n{key}"));
            }
        }
        mailbox.local_preferences.action_bar.project(&mut labels);
        labels
    }
    pub fn cast_spell_slot(&self, slot: std::num::NonZeroU32) {
        super::input::send_cast(self, slot);
    }
}

impl crate::play::PlayLink {
    pub fn cooldown_bar_icons(&self) -> Vec<oteryn_client_ui::spell_action_bar::CooldownIcon> {
        self.cooldown_bar_icons_at(std::time::Instant::now())
    }

    /// Sample cooldown icons from the live bar at one instant.
    pub fn cooldown_bar_icons_at(
        &self,
        now: std::time::Instant,
    ) -> Vec<oteryn_client_ui::spell_action_bar::CooldownIcon> {
        let mailbox = crate::play::mailbox::lock(&self.mailbox);
        cooldown_bar_icons(&mailbox, now)
    }
}
fn cooldown_bar_icons(
    mailbox: &crate::play::mailbox::Mailbox,
    now: std::time::Instant,
) -> Vec<oteryn_client_ui::spell_action_bar::CooldownIcon> {
    if !mailbox.local_preferences.action_bar.cooldown_bar_enabled {
        return Vec::new();
    }
    let mut icons = oteryn_client_ui::spell_action_bar::cooldown_icons_at(
        &mailbox.spell_bar,
        &mailbox.spell_catalog.catalog,
        now,
    );
    for icon in icons.iter_mut().filter(|icon| !icon.group) {
        let info = mailbox.spell_catalog.info.get(&icon.id);
        icon.cooldown_ms = info.map(|info| info.cooldown_ms);
    }
    icons
}

impl PlayView {
    /// Refresh before dispatching hotkeys, using the same target and generation as a world click.
    pub fn observe_bar_pointer(&self, link: &crate::play::PlayLink) {
        use oteryn_client_runtime::world_interaction::{Selection, Target};
        let tile = self
            .creature_drag
            .pointer
            .and_then(|(x, y)| self.click_tile(x, y));
        let place = match tile {
            Some(tile) if tile == self.own => CursorPlace::Own,
            Some(tile)
                if self.live_map
                    && !self.scene.on_map(tile)
                    && self.world_context_target(tile).is_none() =>
            {
                CursorPlace::OffMap
            }
            _ => CursorPlace::Tile,
        };
        let cursor = tile.map(|tile| {
            let position = oteryn_session::ActorPosition {
                x: tile.x,
                y: tile.y,
                floor: self.floor,
            };
            let target = self
                .world_context_target(tile)
                .unwrap_or(Target::Position(position));
            let binding = match self.scene.target_at(tile).and_then(|target| target.item) {
                Some(crate::play::GroundItem::Map { header, .. }) => Some((
                    header.content_generation,
                    header.bundle_digest,
                    header.reset_epoch,
                )),
                _ => None,
            };
            (target, Selection { position, binding })
        });
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.bar_actions.cursor = cursor;
        mailbox.bar_actions.cursor_place = place;
    }
}

impl PlayView {
    pub fn clear_bar_pointer(&mut self, link: &crate::play::PlayLink) {
        self.creature_drag.pointer = None;
        crate::play::mailbox::lock(&link.mailbox).bar_actions.cursor = None;
    }
}

// Kept outside Win32 so the editor transactions can be exercised on every test host.
#[cfg(any(test, feature = "test-support"))]
pub(in crate::play) fn choose_editor_assignment(
    target: &mut Option<BarAction>,
    selected: Option<BarAction>,
) {
    if let Some(action) = selected {
        *target = Some(action);
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(in crate::play) fn editor_active(mailbox: &crate::play::mailbox::Mailbox, scope: u64) -> bool {
    mailbox.bar_actions.scope == scope
        && !mailbox.world_input_blocked()
        && !mailbox.custom_hotkeys_ended
}

#[cfg(any(test, feature = "test-support"))]
#[path = "tests/spell_wire.rs"]
pub mod spell_wire_test;
