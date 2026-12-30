//! A first "hi" in local chat meets the same quest dialogue as an addressed talk.
//!
//! Local chat opens the conversation and holds the ordinary welcome. This owner answers with
//! the greeting of the player's quest state, or leaves the welcome as it is.
use super::host::{NpcHost, NpcOwner, UseCommand};
use super::*;
use oteryn_gameplay_quests::quest::npc_rules::{NpcRuleCatalog, NpcRuleTrigger};
use std::collections::BTreeMap;

/// Whether a quest row or program greets for `npc`. Every other NPC answers in place.
pub fn has_quest_greeting<H: NpcHost>(admission: &NpcOwner<'_, '_, '_, '_, H>, npc: &str) -> bool {
    if crate::durability::quest_state::greeting_access::for_npc(npc).is_some() {
        return true;
    }
    if greeting_dismissal::configured(npc) {
        return true;
    }
    // These greetings already follow the quest copy inside the chat owner.
    if npc == jimmy::npc()
        || npc == GNOME_TROOPER
        || oteryn_gameplay_npc::quest_greetings::uses_quest_progress(npc)
    {
        return false;
    }
    let Some(catalogue) = admission.quest_catalogue.as_deref() else {
        return false;
    };
    reward_callbacks::answers_greeting(admission, catalogue, npc)
        || NpcRuleCatalog::runtime()
            .and_then(|rules| rules.admitted_for_npc(npc, catalogue))
            .ok()
            .flatten()
            .is_some_and(|rules| {
                rules
                    .programs()
                    .iter()
                    .flat_map(|program| &program.document.rules)
                    .any(|rule| rule.npc == npc && rule.trigger == NpcRuleTrigger::Greet)
            })
}

enum Selected {
    Quest(Box<quest_dialogue::Step>, Option<u64>),
    Program(catalogue::Step),
}

/// The lines of the quest greeting, or `None` when the ordinary welcome stands. `Err` closes
/// the conversation: its quest write failed or is unknown.
#[allow(clippy::result_unit_err)]
pub async fn local_quest_greeting<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    session: GameSessionId,
    command_id: u64,
    joined: u64,
    intent: NpcTalkIntent,
) -> Result<Option<Vec<String>>, ()> {
    if !greeting_access::allowed(admission, actor, session, &intent).await {
        return Err(());
    }
    let mut command = UseCommand {
        game_session_id: session,
        command_id,
        item_fence: None,
    };
    let current = |runtime: &ChannelRuntimeV1| {
        admission.host.npc_conversations().current_npc(
            admission.host.chat(),
            runtime,
            actor,
            session,
            &intent,
        )
    };
    let (context, needs_facts, needs_clock) = {
        let runtime = admission.runtime.lock().await;
        let context = current(&runtime)
            .filter(|context| context.1 == joined)
            .ok_or(())?;
        greeting_dismissal::schedule(admission, &runtime, actor, command, &context.2, joined);
        // A local greeting can be the session's first NPC interaction.
        admission
            .host
            .npc_conversations()
            .sessions
            .lock()
            .map_err(|_| ())?
            .entry(session)
            .or_default();
        let needs_facts =
            reward_callbacks::needs_facts(admission, actor, command, &intent, &runtime);
        let needs_clock =
            reward_callbacks::needs_quest_clock(admission, command, &context.2, &intent.text);
        (context, needs_facts, needs_clock)
    };
    // Only a row that asks for carried items, a level or a waiting time reads the database.
    // Without its facts no such row may answer.
    let mut inventory = None;
    if needs_facts {
        let Ok(Some(fence)) = admission.current_quest_fence(session).await else {
            return Ok(None);
        };
        command.item_fence = Some(fence.item_fence());
        let Ok(facts) = reward_facts::read(admission, command).await else {
            return Ok(None);
        };
        inventory = Some(facts);
    }
    let mut quest_now = None;
    if needs_clock {
        let Ok(now) = host::AdmissionRetryBudget::for_command(admission.root)
            .retry_command_guard(async || admission.root.read_quest_clock().await)
            .await
        else {
            return Ok(None);
        };
        quest_now = Some(now);
    }
    let selected = {
        let runtime = admission.runtime.lock().await;
        if current(&runtime).as_ref() != Some(&context) {
            return Err(());
        }
        let quest = |phase| {
            reward_callbacks::prepare(
                admission,
                actor,
                command,
                &intent,
                &runtime,
                reward_callbacks::RewardObservation {
                    inventory: inventory.as_ref(),
                    quest_now,
                },
                phase,
            )
            .map(|(step, dismiss)| Selected::Quest(Box::new(step), dismiss))
        };
        let program = || {
            // Hartford counts carried beaks, which only an addressed talk reads.
            if context.2 == crate::durability::stag_beaks::HARTFORD {
                return None;
            }
            catalogue::prepare(
                admission,
                actor,
                command,
                &intent,
                &runtime,
                &NpcTalkOutcome::only(NpcIntentDisposition::Ok),
                None,
                Some(&(BTreeMap::new(), 0)),
                None,
                None,
            )
            .map(Selected::Program)
        };
        quest(reward_callbacks::Phase::Rewards { skip_opening: None })
            .or_else(program)
            .or_else(|| quest(reward_callbacks::Phase::Offers))
    };
    let (outcome, writes) = match selected {
        None => return Ok(None),
        Some(Selected::Quest(mut step, dismiss)) => {
            step.local_chat = true;
            let writes = step.writes();
            if writes && command.item_fence.is_none() {
                command.item_fence = Some(
                    admission
                        .current_quest_fence(session)
                        .await?
                        .ok_or(())?
                        .item_fence(),
                );
            }
            (
                reward_dismissal::apply(admission, actor, command, intent, (*step, dismiss)).await,
                writes,
            )
        }
        // A program that writes or reads carried items on its greeting keeps the addressed
        // talk as its only entry.
        Some(Selected::Program(step @ catalogue::Step::Reply(_))) => (
            catalogue::apply(admission, actor, command, intent, step).await,
            false,
        ),
        Some(Selected::Program(_)) => return Ok(None),
    };
    let lines = outcome
        .conversation
        .map_or_else(Vec::new, |reply| reply.lines);
    // A refusal line is the greeting of a player who does not qualify yet.
    if outcome.unknown || (writes && outcome.disposition != NpcIntentDisposition::Ok) {
        return Err(());
    }
    Ok((!lines.is_empty()).then_some(lines))
}
