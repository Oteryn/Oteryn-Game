//! Read carried facts only for source branches that actually need them.
use super::*;

pub(in crate::gameplay_transport::npc_command) fn needs_facts<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &NpcTalkIntent,
    runtime: &ChannelRuntimeV1,
) -> bool {
    let Some(context) = admission.host.npc_conversations().current_npc(
        admission.host.chat(),
        runtime,
        actor,
        command.game_session_id,
        intent,
    ) else {
        return false;
    };
    let text = callback_keyword(admission, command, &context.2, &intent.text);
    let collection = &*storkus::DUST_COLLECTION;
    if context.2 == collection.npc
        && text == collection.mission
        && storkus::track(admission, command, collection.questline)
            == Some(collection.collection_stage)
        && storkus::track(admission, command, collection.dust).is_some_and(|saved| {
            (collection.minimum_saved..=collection.maximum_saved).contains(&saved)
        })
    {
        return true;
    }
    let Some(catalogue) = admission.quest_catalogue.as_deref() else {
        return false;
    };
    let callbacks = reward_callbacks::offered_rows(catalogue).unwrap_or_default();
    #[cfg(any(test, feature = "test-support"))]
    let callbacks = admission
        .host
        .npc_conversations()
        .fixture_callback_rows
        .get()
        .map_or(callbacks, |rows| rows.iter().collect());
    callbacks.iter().any(|callback| {
        callback.npc == context.2
            && matches_reward_keyword(callback, &text)
            && (!callback.inventory.is_empty() || callback.minimum_level.is_some())
    }) || offers::load(admission).is_some_and(|document| {
        document.iter().any(|offer| {
            offer.matches_npc(&context.2)
                && offer.matches_keyword(&text)
                && (offer.account_mount.is_some()
                    || offer.minimum_level.is_some()
                    || !offer.inventory.is_empty())
        })
    })
}
