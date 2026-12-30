//! Local availability and advisory cooldowns for multiactions.
use super::super::item_actions::{ItemUseMode, shortcut_cursor};
use super::{
    ArchiveBindings, BarAction, Mailbox, NonZeroU32, SpellAim, aim_supported, item_source,
    rune_entry,
};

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

pub(super) fn action_ready(mailbox: &Mailbox, action: &BarAction, preview: bool) -> bool {
    // The preview is drawn away from the pointer, so only a press checks the aim.
    if !preview && blocked_aim(mailbox, action) {
        return false;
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
                || mailbox.world_context.pending
            {
                return false;
            }
            rune_entry(mailbox, *definition)
        }
        BarAction::Equip { definition, .. } => {
            return mailbox.hotkey_equip.items.contains(&definition.get())
                && !mailbox.hotkey_equip.pending;
        }
        _ => return false,
    };
    let Some(entry) = entry else {
        return match action {
            BarAction::Use { definition, .. } => mailbox
                .bar_actions
                .item_cooldowns
                .get(&definition.get())
                .is_some_and(|(received, remaining)| {
                    u64::try_from(received.elapsed().as_millis()).unwrap_or(u64::MAX) >= *remaining
                }),
            _ => false,
        };
    };
    if !entry.available {
        return false;
    }
    if matches!(action, BarAction::Spell { .. })
        && entry.rune_item.is_none()
        && let Some(vitals) = mailbox.vitals
    {
        let mana = if entry.mana_percent {
            u64::from(vitals.max_mana) * u64::from(entry.mana) / 100
        } else {
            u64::from(entry.mana)
        };
        if u64::from(vitals.mana) < mana || vitals.soul < entry.soul {
            return false;
        }
    }
    NonZeroU32::new(entry.cast_index).is_some_and(|index| {
        // Preview and activation skip known cooldowns. The server still
        // resolves races when the local timer reaches zero first.
        mailbox.spell_bar.remaining_ms_at(
            index,
            &entry.cooldown_groups,
            std::time::Instant::now(),
        ) == 0
    })
}
