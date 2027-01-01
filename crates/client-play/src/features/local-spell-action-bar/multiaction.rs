//! Multiaction slot activation and the resumed fallback cast after a refused spell.
use super::*;

pub(super) fn activate_multi(
    mailbox: &mut Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
    slot: usize,
    start: usize,
    actions: Vec<BarAction>,
) {
    let count = actions.len();
    let ready = actions
        .iter()
        .enumerate()
        .skip(start)
        .find(|(_, action)| action_ready(mailbox, action, false))
        .map(|(index, _)| index);
    // OTClient's `closestCooldownAction`: the server answers the press. A resumed cast was
    // refused already and tries nothing that still cools down.
    let soonest = if start == 0 && ready.is_none() {
        actions
            .iter()
            .enumerate()
            .filter(|(_, action)| action.equip_tier_supported(mailbox.hotkey_equip.tiered))
            .filter_map(|(index, action)| {
                Some((readiness::remaining_ms(mailbox, action, false)?, index))
            })
            .min()
            .map(|(_, index)| index)
    } else {
        None
    };
    let Some((index, action)) = ready
        .or(soonest)
        .and_then(|index| Some((index, actions.into_iter().nth(index)?)))
    else {
        mailbox.spell_bar.feedback =
            tr!("All multiaction slots are cooling down or unavailable").into();
        return;
    };
    let next = index + 1;
    let resumes = ready.is_some() && matches!(action, BarAction::Spell { .. }) && next < count;
    let fallback = resumes.then(|| {
        Box::new(BarFallback {
            slot,
            next,
            scope: mailbox.bar_actions.scope,
            action: mailbox.bar_actions.saved.0.get(&slot).cloned(),
            cursor: mailbox.bar_actions.cursor.clone(),
            cursor_place: mailbox.bar_actions.cursor_place,
            tab: mailbox.chat.console.current.clone(),
        })
    });
    activate_action(mailbox, commands, action, fallback);
}

impl crate::play::Outbox {
    pub(in crate::play) fn resume_bar_cast(&self, fallback: BarFallback) -> Option<PlayCommand> {
        let mut mailbox = lock(&self.0);
        if !bar_cast_current(&mailbox, &fallback) {
            return None;
        }
        let BarAction::Multi { actions } = mailbox.bar_actions.saved.0.get(&fallback.slot)?.clone()
        else {
            return None;
        };
        let (commands, mut queued) = tokio::sync::mpsc::unbounded_channel();
        let cursor = std::mem::replace(&mut mailbox.bar_actions.cursor, fallback.cursor);
        let place = std::mem::replace(
            &mut mailbox.bar_actions.cursor_place,
            fallback.cursor_place,
        );
        let tab = std::mem::replace(&mut mailbox.chat.console.current, fallback.tab);
        // The session takes one command here, so the notice that the composer stopped typing is
        // not sent: the composer tells the server again what the player's own draft needs.
        let typing = mailbox.player_typing.clone();
        with_notice(&mut mailbox, |mailbox| {
            activate_multi(mailbox, &commands, fallback.slot, fallback.next, actions);
        });
        mailbox.bar_actions.cursor = cursor;
        mailbox.chat.console.current = tab;
        open_for_paste(&mut mailbox);
        mailbox.bar_actions.cursor_place = place;
        let mut command = queued.try_recv().ok();
        if matches!(command, Some(PlayCommand::PlayerTyping(_))) {
            mailbox.player_typing = typing;
            command = queued.try_recv().ok();
        }
        command
    }
}

/// A text that a delayed press puts into the chat input needs the open chat as well.
pub(in crate::play) fn open_for_paste(mailbox: &mut Mailbox) {
    if mailbox.custom_chat_paste.is_some() {
        mailbox.chat.open = true;
    }
}

pub(in crate::play) fn bar_cast_current(mailbox: &Mailbox, fallback: &BarFallback) -> bool {
    !mailbox.world_input_blocked()
        && !mailbox.activity_reset_commands
        && mailbox.bar_actions.scope == fallback.scope
        && mailbox.bar_actions.saved.0.get(&fallback.slot) == fallback.action.as_ref()
}
