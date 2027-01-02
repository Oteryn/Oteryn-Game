//! What a slot shows about its action besides the picture: OTClient `ActionButtonLogic.lua`,
//! `updateButtonState` and `setupButtonTooltip`.
use super::{
    BarAction, PassiveAbility, amount,
    item_actions::{ItemUseMode, carried_items, rune_entry},
    spoken_spell,
};
use crate::play::{
    PreferenceStore, feature_0287_actor_spell_catalog::view::ArchiveBindings, mailbox::Mailbox,
};
use oteryn_session::spell_catalog::SpellCatalogEntry;
use std::num::NonZeroU32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SlotUse {
    /// The spell cannot be cast now, or no such item is carried.
    pub grey: bool,
    /// The item of an equip action is worn.
    pub equipped: bool,
}

/// `playerCanUseSpell`: learned, level, vocation, mana and soul; a cooldown does not count.
fn castable(mailbox: &Mailbox, entry: &SpellCatalogEntry) -> bool {
    entry.available
        && mailbox.vitals.is_none_or(|vitals| {
            let mana = if entry.mana_percent {
                u64::from(vitals.max_mana) * u64::from(entry.mana) / 100
            } else {
                u64::from(entry.mana)
            };
            u64::from(vitals.mana) >= mana && vitals.soul >= entry.soul
        })
}

/// The spell and its parameter that a slot casts, for a learned spell, a spell or a sent text.
fn slot_spell<'a>(
    mailbox: &'a Mailbox,
    slot: usize,
    action: Option<&'a BarAction>,
) -> Option<(&'a SpellCatalogEntry, Option<&'a str>)> {
    let entries = mailbox.spell_catalog.catalog.entries();
    match action {
        Some(BarAction::Spell { name, words, .. }) => {
            ArchiveBindings::matching_spell(name, words, entries).map(|entry| (entry, None))
        }
        Some(action) => spoken_spell(action.sent_text()?, entries),
        None => {
            let index = NonZeroU32::new(u32::try_from(slot + 1).ok()?)?;
            let cast = mailbox.spell_bar.bar.spell(index)?.get();
            entries
                .iter()
                .find(|entry| entry.cast_index == cast)
                .map(|entry| (entry, None))
        }
    }
}

fn slot_use(mailbox: &Mailbox, slot: usize, carried: &[oteryn_session::ItemEntry]) -> SlotUse {
    let saved = mailbox.bar_actions.saved.0.get(&slot);
    let Some(action) = saved.map(|action| super::assignments::shown_action(mailbox, action)) else {
        return SlotUse {
            grey: slot_spell(mailbox, slot, None)
                .is_some_and(|(entry, _)| !castable(mailbox, entry)),
            equipped: false,
        };
    };
    let (definition, sub_type) = match action {
        BarAction::Use {
            definition,
            sub_type,
            ..
        } => (*definition, *sub_type),
        BarAction::Equip { definition, .. } | BarAction::ToggleContainer { definition } => {
            (*definition, None)
        }
        _ => {
            return SlotUse {
                grey: slot_spell(mailbox, slot, Some(action))
                    .is_some_and(|(entry, _)| !castable(mailbox, entry)),
                equipped: false,
            };
        }
    };
    let Some(inventory) = &mailbox.inventory.inventory else {
        return SlotUse::default();
    };
    SlotUse {
        grey: !carried.iter().any(|item| {
            item.item_definition_ref == definition
                && sub_type.is_none_or(|value| item.sub_type == value)
        }) || rune_entry(mailbox, definition).is_some_and(|rune| !rune.available),
        equipped: matches!(action, BarAction::Equip { .. })
            && inventory
                .equipment
                .iter()
                .any(|worn| worn.item.item_definition_ref == definition),
    }
}

/// The picture of an item that the player does not carry now.
pub(super) fn missing_item(
    definition: NonZeroU32,
    sub_type: Option<u32>,
) -> Option<oteryn_session::ItemEntry> {
    let appearance = PreferenceStore::item_source_id(definition)?;
    Some(oteryn_session::ItemEntry {
        appearance_id: u16::try_from(appearance).ok()?,
        handle: oteryn_client_runtime::inventory::ItemHandle::MIN,
        item_definition_ref: definition,
        count: NonZeroU32::MIN,
        sub_type: sub_type.unwrap_or(0),
    })
}

/// The item of an action.
fn action_item(action: &BarAction) -> Option<NonZeroU32> {
    match action {
        BarAction::Use { definition, .. }
        | BarAction::Equip { definition, .. }
        | BarAction::ToggleContainer { definition } => Some(*definition),
        _ => None,
    }
}

/// `named` is the name of the item, or nothing until the server tells it.
fn item_line(
    mailbox: &Mailbox,
    action: &BarAction,
    named: Option<&str>,
    pl: bool,
) -> Option<String> {
    let name = named.unwrap_or(if pl { "przedmiot" } else { "item" });
    let (line, definition, sub_type) = match action {
        BarAction::Use {
            definition,
            sub_type,
            mode,
        } => {
            let line = match (mode, pl) {
                (ItemUseMode::Use, false) => format!("Use {name}"),
                (ItemUseMode::SelfActor, false) => format!("Use {name} on Yourself"),
                (ItemUseMode::Target, false) => format!("Use {name} on Attack Target"),
                (ItemUseMode::Cursor, false) => format!("Use {name} with Crosshair"),
                (ItemUseMode::CursorPosition, false) => format!("Use {name} at Cursor Position"),
                (ItemUseMode::Use, true) => format!("Użyj: {name}"),
                (ItemUseMode::SelfActor, true) => format!("Użyj na sobie: {name}"),
                (ItemUseMode::Target, true) => format!("Użyj na celu ataku: {name}"),
                (ItemUseMode::Cursor, true) => format!("Użyj z celownikiem: {name}"),
                (ItemUseMode::CursorPosition, true) => format!("Użyj pod kursorem: {name}"),
            };
            (line, *definition, *sub_type)
        }
        BarAction::Equip {
            definition,
            upgrade_tier,
        } => {
            let worn = mailbox
                .inventory
                .inventory
                .as_ref()
                .is_some_and(|inventory| {
                    inventory
                        .equipment
                        .iter()
                        .any(|worn| worn.item.item_definition_ref == *definition)
                });
            let verb = match (worn, pl) {
                (false, false) => "Equip",
                (true, false) => "Unequip",
                (false, true) => "Załóż:",
                (true, true) => "Zdejmij:",
            };
            let tier = if *upgrade_tier > 0 {
                format!(" (Tier {upgrade_tier})")
            } else {
                String::new()
            };
            (
                format!("{verb} {name}{tier}"),
                *definition,
                None,
            )
        }
        BarAction::ToggleContainer { definition } => (
            format!(
                "{} {}",
                if pl { "Otwórz:" } else { "Use" },
                name
            ),
            *definition,
            None,
        ),
        _ => return None,
    };
    let amount = amount::visible_subtype_count(mailbox, definition.get(), sub_type)
        .map_or_else(|| "?".into(), |count| count.to_string());
    let mut line = format!(
        "{line}\n    {}:  {amount}",
        if pl { "Ilość" } else { "Amount" }
    );
    if let Some(rune) = rune_entry(mailbox, definition) {
        line.push('\n');
        line.push_str(&spell_stats(mailbox, rune, pl));
    }
    Some(line)
}

/// `spellStatsTooltip`; the cooldown stands there once the server told it.
fn spell_stats(mailbox: &Mailbox, entry: &SpellCatalogEntry, pl: bool) -> String {
    let cooldown = mailbox
        .spell_catalog
        .info
        .get(&entry.cast_index)
        .map_or_else(String::new, |info| {
            let seconds = (info.cooldown_ms as f64 / 1000.).to_string();
            if pl {
                format!(" Odnowienie:  {}s\n", seconds.replace('.', ","))
            } else {
                format!(" Cooldown:  {seconds}s\n")
            }
        });
    let percent = if entry.mana_percent { "%" } else { "" };
    format!("{cooldown}         Mana:  {}{percent}", entry.mana)
}

fn described(
    mailbox: &Mailbox,
    slot: usize,
    action: Option<&BarAction>,
    named: Option<&str>,
    pl: bool,
) -> Option<String> {
    if let Some((entry, parameter)) = slot_spell(mailbox, slot, action) {
        let formula = parameter.map_or_else(
            || entry.words.clone(),
            |parameter| format!("{} \"{parameter}\"", entry.words),
        );
        let (cast, words) = if pl {
            ("Rzuć", "Formuła")
        } else {
            ("Cast", "Formula")
        };
        return Some(format!(
            "{cast} {}\n   {words}:  {formula}\n{}",
            entry.name,
            spell_stats(mailbox, entry, pl)
        ));
    }
    let action = action?;
    if let Some(line) = item_line(mailbox, action, named, pl) {
        return Some(line);
    }
    Some(match action {
        BarAction::Text {
            text,
            send_automatically,
        } => {
            let answer = match (send_automatically, pl) {
                (true, false) => "Yes",
                (false, false) => "No",
                (true, true) => "Tak",
                (false, true) => "Nie",
            };
            if pl {
                format!("Powiedz: \"{text}\"\nWysyłane od razu:  {answer}")
            } else {
                format!("Say: \"{text}\"\nAuto sent:  {answer}")
            }
        }
        BarAction::Passive {
            ability: PassiveAbility::GiftOfLife,
        } => "Gift of Life".into(),
        other => super::assignments::slot_label(mailbox, slot, other),
    })
}

impl crate::play::PlayLink {
    /// Whether a slot holds an action; an empty button cannot be dragged.
    pub fn slot_filled(&self, slot: usize) -> bool {
        let mailbox = crate::play::mailbox::lock(&self.mailbox);
        mailbox.bar_actions.saved.0.contains_key(&slot)
            || u32::try_from(slot + 1)
                .ok()
                .and_then(NonZeroU32::new)
                .and_then(|index| mailbox.spell_bar.bar.spell(index))
                .is_some()
    }

    pub fn slot_uses(&self) -> Vec<SlotUse> {
        let mailbox = crate::play::mailbox::lock(&self.mailbox);
        let carried = carried_items(&mailbox);
        (0..oteryn_client_runtime::spell::ACTION_BAR_SLOTS)
            .map(|slot| slot_use(&mailbox, slot, &carried))
            .collect()
    }

    /// The text beside the pointer. `row` is the number of slots of a bar, `key` the slot's key.
    pub fn slot_hint(&self, slot: usize, row: usize, key: &str, pl: bool) -> String {
        let item = {
            let mailbox = crate::play::mailbox::lock(&self.mailbox);
            let action = mailbox.bar_actions.saved.0.get(&slot);
            action.and_then(action_item)
        };
        let named = item.and_then(|item| {
            let names = self.item_names_in_a_gap(&[item.get()]);
            names.into_values().next()
        });
        let mailbox = crate::play::mailbox::lock(&self.mailbox);
        let action = mailbox.bar_actions.saved.0.get(&slot);
        let described = described(&mailbox, slot, action, named.as_deref(), pl);
        let key = match (key.is_empty(), pl) {
            (false, _) => key,
            (true, false) => "None",
            (true, true) => "Brak",
        };
        let [title, passive, verb, keys, none] = if pl {
            [
                "Przycisk akcji",
                "Zdolność pasywna",
                "Akcja",
                "Klawisze",
                "Brak",
            ]
        } else {
            [
                "Action Button",
                "Passive Ability",
                "Action",
                "Hotkeys",
                "None",
            ]
        };
        let title = format!("{title} {}.{:02}", slot / row + 1, slot % row + 1);
        match (described, action) {
            (None, _) => format!("{title}\n\n{verb}:  {none}\n{keys}:  {key}"),
            (Some(text), Some(BarAction::Passive { .. })) => {
                format!("{title}\n\n {passive}:  {text}\n            {keys}:  {key}")
            }
            (Some(text), _) => format!("{title}\n\n       {verb}:  {text}\n   {keys}:  {key}"),
        }
    }
}
