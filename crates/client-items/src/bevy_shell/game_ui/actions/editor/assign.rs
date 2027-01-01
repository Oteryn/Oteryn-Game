//! Applying an edited action-bar assignment and the I-III multi-action draft.
use super::*;

pub const REFUSED: &str = "Choose a valid live spell, carried item, text or unused keyboard chord.";
pub(super) const SAVED: &str = "Saved action assignment";

/// The draft's slots I-III and how the window uses them.
pub(super) fn multi_message(actions: &[BarAction]) -> String {
    let slots = ["I", "II", "III"]
        .iter()
        .enumerate()
        .map(|(index, numeral)| {
            format!(
                "{numeral}: {}",
                actions
                    .get(index)
                    .map_or_else(|| tr!("Empty").into(), action_label)
            )
        })
        .collect::<Vec<_>>()
        .join("   ");
    lfmt!(
        "Multiaction {slots}\nChoose up to three spells, objects or texts, or drag buttons of the bar here, then press Multiaction to save. The first action off cooldown will execute.",
        slots = slots
    )
}

pub(super) fn action_label(action: &BarAction) -> String {
    match action {
        BarAction::ToggleContainer { definition } => format!("Toggle container #{definition}"),
        BarAction::Special { action } => action.label().into(),
        BarAction::Spell { name, .. } => name.clone(),
        BarAction::Use { definition, .. } => {
            lfmt!("Use object {definition}", definition = definition)
        }
        BarAction::Equip { definition, .. } => {
            lfmt!("Equip object {definition}", definition = definition)
        }
        BarAction::Text { text, .. } | BarAction::ParameterSpell { text } => text.clone(),
        BarAction::Passive { .. } => tr!("Passive ability").into(),
        BarAction::Multi { actions } => lfmt!("Multiaction ({} actions)", actions.len()),
    }
}

/// Adds one spell, object or text to the draft, at most three.
pub(super) fn add_to_multi(draft: &mut Vec<BarAction>, action: BarAction) -> String {
    if draft.len() >= 3 {
        return tr!("A multiaction holds at most three actions.").into();
    }
    draft.push(action);
    multi_message(draft)
}

/// Starts a draft from the slot's saved multiaction, or saves the draft into the slot.
pub(super) fn toggle_multi(
    link: &crate::play::PlayLink,
    slot: usize,
    saved: Option<&BarAction>,
    draft: &mut Option<Vec<BarAction>>,
) -> String {
    let Some(actions) = draft.take() else {
        let actions = match saved {
            Some(BarAction::Multi { actions }) => actions.clone(),
            _ => Vec::new(),
        };
        let message = multi_message(&actions);
        *draft = Some(actions);
        return message;
    };
    let tiered = link.hotkey_equip_panel().tiered;
    let supported = actions
        .iter()
        .all(|action| action.equip_tier_supported(tiered));
    if supported
        && !actions.is_empty()
        && link.assign_bar_action(
            slot,
            BarAction::Multi {
                actions: actions.clone(),
            },
        )
    {
        return tr!("Multiaction saved").into();
    }
    let message = if supported {
        lfmt!(
            "Assign at least one live spell or carried object.\n{}",
            multi_message(&actions)
        )
    } else {
        format!(
            "This world does not support exact upgrade tiers.\n{}",
            multi_message(&actions)
        )
    };
    *draft = Some(actions);
    message
}

/// The object action the item fields describe, or `None` when they hold no valid object.
fn object_action(action: Edit, values: &[String]) -> Option<BarAction> {
    let definition = values.get(1)?.trim().parse::<std::num::NonZeroU32>().ok()?;
    if matches!(action, Edit::Equip) {
        return Some(BarAction::Equip {
            definition,
            upgrade_tier: 0,
        });
    }
    let sub_type = match values
        .get(4)
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
    {
        Some(value) => Some(value.parse::<u32>().ok()?),
        None => None,
    };
    Some(BarAction::Use {
        definition,
        sub_type,
        mode: match action {
            Edit::SelfActor => ItemUseMode::SelfActor,
            Edit::Target => ItemUseMode::Target,
            Edit::Cursor => ItemUseMode::Cursor,
            Edit::Use => ItemUseMode::Use,
            _ => ItemUseMode::CursorPosition,
        },
    })
}

/// The spell aim an aim button stands for.
pub fn aim(action: Edit) -> Option<crate::play::SpellAim> {
    use crate::play::SpellAim;
    Some(match action {
        Edit::AimTarget => SpellAim::Target,
        Edit::AimFacing => SpellAim::Facing,
        Edit::AimCursor => SpellAim::Cursor,
        Edit::AimSelfOrigin => SpellAim::SelfOrigin,
        _ => return None,
    })
}

/// Applies one editor button; a multiaction draft collects spells, objects and texts instead of assigning them.
pub fn apply(
    owner: &mut HostOwner,
    slot: usize,
    action: Edit,
    values: &[String],
    draft: &mut Option<Vec<BarAction>>,
) -> String {
    if slot >= oteryn_client_runtime::spell::ACTION_BAR_SLOTS {
        return REFUSED.into();
    }
    let Some(play) = &owner.play else {
        return REFUSED.into();
    };
    let link = &play.link;
    let assign_passive = |ability| link.assign_bar_action(slot, BarAction::Passive { ability });
    let saved = match action {
        Edit::AimTarget | Edit::AimFacing | Edit::AimCursor | Edit::AimSelfOrigin => {
            let Some(aim) = aim(action) else {
                return REFUSED.into();
            };
            // While a draft is open the aim is the last drafted spell's, not the saved slot's.
            if let Some(actions) = draft {
                let drafted = actions.iter_mut().rev().find_map(|action| match action {
                    BarAction::Spell { aim, .. } => Some(aim),
                    _ => None,
                });
                return match drafted {
                    Some(drafted) => {
                        *drafted = aim;
                        multi_message(actions)
                    }
                    None => REFUSED.into(),
                };
            }
            link.bar_gesture(BarGesture::Aim { slot, aim })
        }
        Edit::Key | Edit::ClearKey => {
            owner.settings.sync_bar_actions(link);
            let mut prefs = owner.settings.preferences.clone();
            let Some(binding) = slot_binding(slot) else {
                return REFUSED.into();
            };
            let chord = if matches!(action, Edit::ClearKey) {
                String::new()
            } else {
                values[3].trim().to_ascii_uppercase()
            };
            if capture::reserved(&chord)
                || prefs.chord_use(binding.id, &chord) == Some(crate::play::ChordUse::Keybind)
            {
                return REFUSED.into();
            }
            let chord = chord.as_str();
            let live_context = link.preference_chat_open();
            if !binding.is_extra_action_bar_slot() {
                if prefs.action_keys.0.get(&slot).is_some_and(|saved| {
                    saved.trim().eq_ignore_ascii_case(chord)
                        || slot_chord(&prefs, &binding, slot, live_context)
                            .trim()
                            .eq_ignore_ascii_case(chord)
                }) {
                    return SAVED.into();
                }
                // With the chat on, a typing key of the bar belongs to the other chat mode.
                if prefs.legacy_action_chord(slot, live_context).is_some() {
                    prefs.action_keys.0.remove(&slot);
                }
            }
            // Without a key the slot loses the one it has.
            let bind = |prefs: &mut crate::play::ReferencePreferences| {
                if chord.is_empty() {
                    prefs.clear_chord(binding.id, live_context)
                } else {
                    prefs.take_chord(binding.id, chord)
                }
            };
            let options_context = prefs.hotkey_contexts.chat_on;
            let switch_context = switches_context(&prefs, &binding, live_context);
            if (switch_context && prefs.select_hotkey_context(live_context).is_err())
                || bind(&mut prefs).is_err()
                || (switch_context && prefs.select_hotkey_context(options_context).is_err())
            {
                return REFUSED.into();
            }
            owner.settings.apply(prefs);
            owner.settings.sync_bar_actions(link);
            true
        }
        Edit::Clear => {
            // The multi-action window stays open and goes on collecting into an empty draft.
            if let Some(actions) = draft {
                actions.clear();
            }
            link.clear_bar_action(slot);
            link.assign_spell_slot(slot, None)
        }
        Edit::Text | Edit::InsertText => {
            let text = BarAction::Text {
                text: values[2].clone(),
                send_automatically: matches!(action, Edit::Text),
            };
            if let Some(actions) = draft {
                return if values[2].trim().is_empty() {
                    REFUSED.into()
                } else {
                    add_to_multi(actions, text)
                };
            }
            link.assign_bar_action(slot, text)
        }
        Edit::ToggleContainer => {
            let Some(BarAction::Use { definition, .. }) = object_action(Edit::Use, values) else {
                return REFUSED.into();
            };
            link.assign_bar_action(slot, BarAction::ToggleContainer { definition })
        }
        Edit::Special(action) => link.assign_bar_action(slot, BarAction::Special { action }),
        Edit::Instinct => assign_passive(PassiveAbility::BattleInstinct),
        Edit::Harmony => assign_passive(PassiveAbility::Harmony),
        Edit::Serene => assign_passive(PassiveAbility::Serene),
        Edit::GiftOfLife => assign_passive(PassiveAbility::GiftOfLife),
        Edit::Equip
        | Edit::Use
        | Edit::CursorPosition
        | Edit::SelfActor
        | Edit::Target
        | Edit::Cursor => {
            let Some(mut object) = object_action(action, values) else {
                return REFUSED.into();
            };
            if let BarAction::Equip { upgrade_tier, .. } = &mut object {
                let entered = values[5].trim();
                if link.hotkey_equip_panel().tiered {
                    let Some(exact) = entered.parse::<u8>().ok().filter(|&tier| {
                        tier <= oteryn_client_runtime::cui3::hotkey_equip::MAX_UPGRADE_TIER
                    }) else {
                        return "Enter the exact upgrade tier from 0 to 10.".into();
                    };
                    *upgrade_tier = exact;
                } else if !entered.is_empty() {
                    return "This world does not support exact upgrade tiers. Leave the tier blank.".into();
                }
            }
            if let Some(actions) = draft {
                return add_to_multi(actions, object);
            }
            link.assign_bar_action(slot, object)
        }
        Edit::Ok
        | Edit::Apply
        | Edit::SendAutomatically
        | Edit::SelectObject
        | Edit::RemoveMulti(_)
        | Edit::Close
        | Edit::PreviousSpells
        | Edit::NextSpells
        | Edit::Multi => false,
    };
    String::from(if saved { SAVED } else { REFUSED })
}

/// Whether the edit goes to the key set of the live chat mode, which Options does not show now.
fn switches_context(
    prefs: &crate::play::ReferencePreferences,
    binding: &crate::play::PreferenceBinding,
    live_context: bool,
) -> bool {
    !binding.is_extra_action_bar_slot() && other_context(prefs, live_context)
}

#[cfg(any(test, feature = "test-support"))]
pub fn spell_catalogue() -> Result<Vec<u8>, String> {
    use oteryn_session::spell_catalog::{SpellCatalogEntry, encode_catalog};
    encode_catalog(&[SpellCatalogEntry {
        cast_index: 71,
        name: "Mending".into(),
        words: "exura".into(),
        level: 1,
        mana: 0,
        mana_percent: false,
        soul: 0,
        learned: true,
        available: true,
        cooldown_groups: vec![],
        rune_item: None,
        needs_direction: None,
        target_or_direction: None,
    }])
    .map_err(|error| format!("{error:?}"))
}

/// Whether the keys that answer now are not the ones the options page shows.
fn other_context(prefs: &crate::play::ReferencePreferences, live: bool) -> bool {
    !prefs.manual_hotkey_profile
        && !prefs.chat_context_hotkeys
        && prefs.hotkey_contexts.chat_on != live
}

/// Who loses `chord` when the slot takes it, in the chat mode the slot is assigned in.
pub(super) fn chord_use(
    prefs: &crate::play::ReferencePreferences,
    id: &str,
    chord: &str,
    live: bool,
) -> Option<crate::play::ChordUse> {
    if !other_context(prefs, live) {
        return prefs.chord_use(id, chord);
    }
    let mut candidate = prefs.clone();
    let _ = candidate.select_hotkey_context(live);
    candidate.chord_use(id, chord)
}
