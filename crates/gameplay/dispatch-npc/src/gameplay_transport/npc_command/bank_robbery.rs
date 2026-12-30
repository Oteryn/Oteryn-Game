//! Native NPC dialogue for the World-owned Bank Robbery.
use super::*;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::world_event::bank_robbery::{
    Conversation, HandIn, Phase, RecognizedBag, banker_city,
};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::npc_command::dialogue::banking::TEXT as LINES;

pub(super) fn interested(key: &str) -> bool {
    banker_city(key).is_some()
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Dialogue {
    clue: String,
    recognition: String,
    paid: String,
    reopened: String,
}

fn dialogue(key: &str) -> Option<&'static Dialogue> {
    type Book = std::collections::BTreeMap<String, Dialogue>;
    static BOOK: std::sync::LazyLock<Result<Book, serde_json::Error>> =
        std::sync::LazyLock::new(|| {
            serde_json::from_str(include_str!(
                "../../../../../../content/npcs/bank-robbery-dialogue.json"
            ))
        });
    BOOK.as_ref().ok()?.get(banker_city(key)?)
}

pub(super) fn clue(key: &str) -> &'static str {
    dialogue(key).map_or(LINES.bank_robbery_unavailable, |lines| &lines.clue)
}

fn take<H: NpcHost>(
    admission: &super::host::NpcOwner<'_, '_, '_, '_, H>,
    session: GameSessionId,
) -> Option<RecognizedBag> {
    admission
        .host
        .npc_conversations()
        .sessions
        .lock()
        .ok()?
        .get_mut(&session)?
        .robbery
        .take()
}

pub(super) fn clear<H: NpcHost>(
    admission: &super::host::NpcOwner<'_, '_, '_, '_, H>,
    session: GameSessionId,
) {
    take(admission, session);
}

pub(super) async fn talk<H: NpcHost>(
    admission: &super::host::NpcOwner<'_, '_, '_, '_, H>,
    command: super::host::UseCommand,
    intent: &NpcTalkIntent,
    context: (u64, u64, String),
    permit: Option<&crate::durability::spell_owner_commit::SpellLanePermit>,
    native: Option<&crate::content::native_gameplay::NativeGameplayState>,
) -> Option<NpcTalkOutcome> {
    let (_, generation, key) = context;
    let pending = take(admission, command.game_session_id);
    let lines = dialogue(&key)?;
    let fence = command.item_fence?;
    let conversation = Conversation {
        generation,
        key,
        npc: intent.npc_actor,
        reset_epoch: admission.reset_epoch,
    };
    let reply = |line: &str| Some(NpcConversations::bank_reply(intent, line.into()));
    let greeting = intent.text.trim_matches(' ').eq_ignore_ascii_case("hi")
        || intent.text.trim_matches(' ').eq_ignore_ascii_case("hello")
        || intent.text.trim_matches(' ').eq_ignore_ascii_case("hail");
    if intent.text.trim_matches(' ').eq_ignore_ascii_case("yes")
        && let Some(bag) = pending
    {
        let reference = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).ok()?,
        );
        let (Some(native), Some(permit)) = (native, permit) else {
            return reply(LINES.bank_robbery_unavailable);
        };
        let weights = super::host::NativeItemWeights(native).for_admission(&admission.0);
        let result = admission
            .root
            .return_bank_robbery_bag(
                admission.character,
                admission.holder,
                fence,
                HandIn {
                    command: reference,
                    conversation,
                    text: intent.text.clone(),
                    bag: bag.clone(),
                },
                permit,
                &weights,
            )
            .await;
        return match result {
            Ok(Some(receipt)) => {
                #[cfg(any(test, feature = "test-support"))]
                if admission
                    .host
                    .npc_conversations()
                    .sessions
                    .lock()
                    .is_ok_and(|mut sessions| {
                        sessions
                            .get_mut(&command.game_session_id)
                            .is_some_and(|state| {
                                state.interrupt_robbery_after_commit.take()
                                    == Some(command.command_id)
                            })
                    })
                {
                    return Some(held_bank_outcome());
                }
                Some(completion(intent, &receipt.npc_key))
            }
            Ok(None) => reply(LINES.bank_robbery_unavailable),
            // The bag was not handed in, so the banker still recognises it.
            Err(CharacterProgressionError::Unavailable(error)) if error.is_holder_unavailable() => {
                Some(super::busy(
                    admission,
                    command,
                    intent,
                    error,
                    "bank_robbery_return",
                    |state| state.robbery = Some(bag),
                ))
            }
            Err(CharacterProgressionError::Unavailable(_)) => Some(held_bank_outcome()),
            Err(_) => Some(crate::gameplay_transport::npc_command::refused_talk()),
        };
    }

    let key = conversation.key.clone();
    // Almost every word at a banker falls while no robbery concerns this city. The Channel's
    // proof read knows that; a robbed city, or no current proof, is read below.
    if let Some(city) = banker_city(&key)
        && admission.host.owner_copies().robbery_in(city) == Some(false)
    {
        return None;
    }
    let state = match admission
        .root
        .bank_robbery_dialogue(
            admission.character,
            admission.holder,
            fence,
            conversation,
            greeting,
        )
        .await
    {
        Ok(state) => state?,
        // A read: whatever failed, this talk stored nothing.
        Err(CharacterProgressionError::Unavailable(error)) => {
            return Some(super::NpcReadRefusal::Durability(error).reply(
                intent,
                command,
                "bank_robbery_dialogue",
            ));
        }
        Err(_) => return Some(crate::gameplay_transport::npc_command::refused_talk()),
    };
    if state.phase.suspended() {
        admission
            .host
            .npc_conversations()
            .cancel_bank(command.game_session_id);
        if let Some(bag) = state.bag
            && let Ok(mut sessions) = admission.host.npc_conversations().sessions.lock()
        {
            sessions.entry(command.game_session_id).or_default().robbery = Some(bag);
            return reply(&lines.recognition);
        }
        return reply(clue(&key));
    }
    if greeting && state.phase == Phase::Returned {
        return reply(&lines.reopened);
    }
    None
}

fn completion(intent: &NpcTalkIntent, key: &str) -> NpcTalkOutcome {
    let paid = dialogue(key).map_or(LINES.bank_robbery_unavailable, |lines| lines.paid.as_str());
    let mut outcome = NpcConversations::bank_reply(intent, paid.into());
    outcome.inventory_changed = true;
    outcome
}

pub(super) async fn replay<H: NpcHost>(
    admission: &super::host::NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: super::host::UseCommand,
    intent: Option<&NpcTalkIntent>,
) -> Option<NpcTalkOutcome> {
    // Fresh talk can only match a committed confirmation. The reconnect caller
    // has the exact retained CommandRef and need not supply the original payload.
    if let Some(intent) = intent {
        if !intent.text.trim_matches(' ').eq_ignore_ascii_case("yes") {
            return None;
        }
        let runtime = admission.runtime.lock().await;
        if super::service_context::live_npc(
            &runtime,
            actor,
            command.game_session_id,
            intent.npc_actor,
        )
        .is_some_and(|npc| !interested(&npc.key))
        {
            return None;
        }
    }
    let (fence, reference) = retained_bank_key(&command).ok().flatten()?;
    let budget = super::host::AdmissionRetryBudget::for_command(admission.root);
    let refusal = |error: crate::durability::DurabilityError| {
        if let Some(input) = intent
            && (error.is_holder_unavailable()
                || matches!(
                    error,
                    crate::durability::DurabilityError::RootPassDeadlineExceeded
                ))
        {
            return super::NpcReadRefusal::Durability(error).reply(
                input,
                command,
                "bank_robbery_receipt",
            );
        }
        super::host::operator_event(&format!(
            "event=session_durability_failed stage=bank_robbery_receipt kind={}",
            super::host::durability_failure_kind(&error)
        ));
        held_bank_outcome()
    };
    if intent.is_some() {
        match admission
            .root
            .bank_robbery_return_receipt_exists(reference, budget.deadline)
            .await
        {
            Ok(false) => return None,
            Ok(true) => {}
            Err(error) => return Some(refusal(error)),
        }
    }
    let result = budget
        .retry_command_guard(async || {
            super::npc_read_attempt(
                admission
                    .root
                    .reconcile_bank_robbery_return(
                        admission.character,
                        admission.holder,
                        fence,
                        reference,
                        intent.cloned(),
                    )
                    .await,
                super::progression_read_error,
            )
        })
        .await;
    match result {
        Ok(Ok(Some(receipt))) => {
            let intent = NpcTalkIntent {
                npc_actor: receipt.npc,
                text: String::new(),
            };
            let mut outcome = completion(&intent, &receipt.npc_key);
            let runtime = admission.runtime.lock().await;
            if admission
                .host
                .npc_conversations()
                .current_npc(
                    admission.host.chat(),
                    &runtime,
                    actor,
                    command.game_session_id,
                    &intent,
                )
                .is_none()
                && let Some(conversation) = outcome.conversation.as_mut()
            {
                conversation.open = None;
            }
            Some(outcome)
        }
        Ok(Ok(None)) => None,
        Err(error) => Some(refusal(error)),
        Ok(Err(CharacterProgressionError::Unavailable(_))) => Some(held_bank_outcome()),
        Ok(Err(_)) => Some(crate::gameplay_transport::npc_command::refused_talk()),
    }
}
