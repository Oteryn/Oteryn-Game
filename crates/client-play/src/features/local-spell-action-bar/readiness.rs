//! Local availability and advisory cooldowns for multiactions.
use super::super::item_actions::{ItemUseMode, shortcut_cursor};
use super::{
    ArchiveBindings, BarAction, Mailbox, NonZeroU32, SpellAim, aim_supported, item_source,
    local_speech, rune_entry, waits_for_chat,
};
use crate::play::feature_local_spell_action_bar::view::spoken_spell;

/// Whether a press now would lack the cursor or use-with selection the action needs.
fn blocked_aim(mailbox: &Mailbox, action: &BarAction) -> bool {
    match action {
        BarAction::Spell { aim, .. } => {
            *aim == SpellAim::Cursor && mailbox.bar_actions.cursor.is_none()
        }
        BarAction::Use {
            definition, mode, ..
        } => {
            (*mode != ItemUseMode::Use && !mailbox.world_context.use_with)
                || (*mode == ItemUseMode::CursorPosition
                    && shortcut_cursor(mailbox, *definition).is_none())
        }
        _ => false,
    }
}

/// The action of a multiaction that its button shows: the first one a press would do, else the
/// one that is ready soonest, else the first. Any other action shows itself.
pub(in crate::play) fn shown_action<'a>(mailbox: &Mailbox, action: &'a BarAction) -> &'a BarAction {
    let BarAction::Multi { actions } = action else {
        return action;
    };
    actions
        .iter()
        .filter_map(|action| Some((remaining_ms(mailbox, action, true)?, action)))
        .min_by_key(|(remaining, _)| *remaining)
        .map(|(_, action)| action)
        .or(actions.first())
        .unwrap_or(action)
}

pub(super) fn action_ready(mailbox: &Mailbox, action: &BarAction, preview: bool) -> bool {
    remaining_ms(mailbox, action, preview) == Some(0)
}

/// Whether a press would only be refused because the server still answers an earlier one.
pub(in crate::play) fn waits_for_answer(mailbox: &Mailbox, action: &BarAction) -> bool {
    match action {
        BarAction::Equip { .. } => mailbox.hotkey_equip.pending,
        BarAction::Use { .. } => mailbox.world_context.pending,
        BarAction::Text { .. } | BarAction::ParameterSpell { .. } => {
            waits_for_chat(mailbox, action)
        }
        BarAction::Multi { actions } => {
            !actions
                .iter()
                .any(|action| super::action_ready(mailbox, action, false))
                && actions
                    .iter()
                    .any(|action| waits_for_answer(mailbox, action))
        }
        _ => false,
    }
}

/// The known cooldown of an action, or `None` when it cannot be used even after it.
pub(super) fn remaining_ms(mailbox: &Mailbox, action: &BarAction, preview: bool) -> Option<u64> {
    // The preview is drawn away from the pointer, so only a press checks the aim.
    if !preview && blocked_aim(mailbox, action) {
        return None;
    }
    let entry = match action {
        BarAction::Spell { name, words, aim } => {
            ArchiveBindings::matching_spell(name, words, mailbox.spell_catalog.catalog.entries())
                .filter(|entry| aim_supported(mailbox, *aim, entry))
        }
        BarAction::Use {
            definition,
            sub_type,
            ..
        } => {
            if item_source(mailbox, *definition, *sub_type).is_none()
                // A picture keeps still while the server answers the last use.
                || (mailbox.world_context.pending && !preview)
            {
                return None;
            }
            rune_entry(mailbox, *definition)
        }
        BarAction::Equip { definition, .. } => {
            return (mailbox.hotkey_equip.items.contains(&definition.get())
                && !mailbox.hotkey_equip.pending)
                .then_some(0);
        }
        BarAction::Text { .. } | BarAction::ParameterSpell { .. } => {
            if waits_for_chat(mailbox, action) {
                return None;
            }
            // Only words said aloud cast; a room or a conversation takes them as a text.
            let aloud = matches!(action, BarAction::ParameterSpell { .. }) || local_speech(mailbox);
            let spoken = action
                .sent_text()
                .filter(|_| aloud)
                .and_then(|text| spoken_spell(text, mailbox.spell_catalog.catalog.entries()));
            // Words that cast nothing can always be said.
            let Some((entry, _)) = spoken else {
                return Some(0);
            };
            Some(entry)
        }
        _ => return None,
    };
    let Some(entry) = entry else {
        return match action {
            BarAction::Use { definition, .. } => mailbox
                .bar_actions
                .item_cooldowns
                .get(&definition.get())
                .map(|(received, remaining)| {
                    let elapsed = u64::try_from(received.elapsed().as_millis()).unwrap_or(u64::MAX);
                    remaining.saturating_sub(elapsed)
                }),
            _ => None,
        };
    };
    if !entry.available {
        return None;
    }
    if !matches!(action, BarAction::Use { .. })
        && entry.rune_item.is_none()
        && let Some(vitals) = mailbox.vitals
    {
        let mana = if entry.mana_percent {
            u64::from(vitals.max_mana) * u64::from(entry.mana) / 100
        } else {
            u64::from(entry.mana)
        };
        if u64::from(vitals.mana) < mana || vitals.soul < entry.soul {
            return None;
        }
    }
    NonZeroU32::new(entry.cast_index).map(|index| {
        // Preview and activation skip known cooldowns. The server still
        // resolves races when the local timer reaches zero first.
        mailbox
            .spell_bar
            .remaining_ms_at(index, &entry.cooldown_groups, std::time::Instant::now())
    })
}
