//! Disengage on a failed greeting condition, scoped to the original customer queue entry.
use super::host::{NpcHost, NpcOwner, UseCommand};
use super::*;
use oteryn_gameplay_quests::quest::reward_callbacks::ActorConditionRequirement;
use std::{collections::BTreeMap, sync::LazyLock, time::Duration};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    condition: ActorConditionRequirement,
    delay_ms: u32,
    until: Option<Threshold>,
    #[serde(rename = "source")]
    _source: String,
}

#[derive(serde::Deserialize)]
struct Threshold {
    track: String,
    value: i64,
}

static RULES: LazyLock<Result<BTreeMap<String, Rule>, serde_json::Error>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/npcs/greeting-dismissals.json"
    ))
});

pub(super) fn configured(key: &str) -> bool {
    RULES.as_ref().is_ok_and(|rules| rules.contains_key(key))
}

pub(in crate::gameplay_transport) async fn addressed<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &NpcTalkIntent,
) {
    let chat = admission.host.chat();
    let session = command.game_session_id;
    let Some(npc) = chat.engaged(session) else {
        return;
    };
    let runtime = admission.runtime.lock().await;
    if let Some(key) = runtime.npc_key(npc)
        && configured(key)
        && chat
            .npc_talk()
            .and_then(|book| book.get(key))
            .is_some_and(|entry| entry.matches_greeting(&intent.text))
        && let Some((_, joined, _)) = admission
            .host
            .npc_conversations()
            .current_npc(chat, &runtime, actor, session, intent)
    {
        schedule(admission, &runtime, actor, command, key, joined);
    }
}

pub(super) fn schedule<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    command: UseCommand,
    key: &str,
    joined: u64,
) {
    let Some(rule) = RULES.as_ref().ok().and_then(|rules| rules.get(key)) else {
        return;
    };
    let session = command.game_session_id;
    if let Some(limit) = &rule.until
        && admission
            .host
            .quest_sessions()
            .lock()
            .is_ok_and(|sessions| {
                sessions
                    .get(&session)
                    .and_then(|state| state.copy.as_ref())
                    .and_then(|copy| copy.tracks().get(&limit.track))
                    .is_some_and(|value| *value >= limit.value)
            })
    {
        return;
    }
    if reward_callbacks::actor_conditions(admission, runtime, actor, command)
        .is_some_and(|active| active.contains(&rule.condition))
    {
        return;
    }
    admission.host.chat().dismiss_after(
        session,
        joined,
        Duration::from_millis(rule.delay_ms.into()),
    );
}
