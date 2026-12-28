//! Source offers can explicitly restart a prompt from any conversation topic.
use super::quest_dialogue::Context;
use super::{GameSessionId, NpcHost, NpcOwner};

use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::reward_callbacks::offer_topic::SMITH_SERVICES;

pub(super) const CYCLOPS: &str = crate::gameplay_transport::npc_command::A_SWEATY_CYCLOPS;

/// Crystal checks the unlocked smithing branches before the amulet service.
pub(super) fn keyword(text: &str, unlocked: bool) -> &str {
    SMITH_SERVICES
        .cyclops_services
        .into_iter()
        .find(|word| {
            (unlocked || SMITH_SERVICES.always.contains(word)) && super::crystal_keyword(text, word)
        })
        .unwrap_or(text)
}

pub(super) fn waiting_reply(remaining: i64) -> String {
    let mut parts = Vec::new();
    for (value, unit) in [
        (remaining / 3600, "hour"),
        (remaining % 3600 / 60, "minute"),
    ] {
        if value > 0 {
            let plural = if value == 1 { "" } else { "s" };
            parts.push(format!("{value} {unit}{plural}"));
        }
    }
    let time = if parts.is_empty() {
        SMITH_SERVICES.short_time.into()
    } else {
        parts.join(" and ")
    };
    SMITH_SERVICES.reply.replace("{time}", &time)
}

/// An admitted service entering at topic zero supersedes the previous quote.
pub(super) fn retire_cyclops_offer<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    session: GameSessionId,
    context: &Context,
    text: &str,
) -> Option<()> {
    if context.2 != CYCLOPS {
        return Some(());
    }
    if matches!(
        text,
        "forge royal steel"
            | "dragon slayer trial"
            | "dragon slayer report"
            | "forging friendship"
            | "deliver skirts"
    ) {
        let mut sessions = admission.host.npc_conversations().sessions.lock().ok()?;
        let state = &mut sessions.get_mut(&session)?.quest_dialogue;
        if !state.retire_for_source(context) {
            return None;
        }
    }
    Some(())
}
