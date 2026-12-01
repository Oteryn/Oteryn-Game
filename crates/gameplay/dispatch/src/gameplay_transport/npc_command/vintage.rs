//! Vintage production orders at the two retained native NPC placements.
use super::*;
use crate::durability::quest_state::QuestTransitionOutcome;
use crate::durability::quest_world_callback::QuestWorldContext;
use crate::durability::world_event::production::{Phase, Supply};
use crate::durability::world_event::vintage::{
    Action, EMILIE, EMILIE_CELL, GRUFFY, GRUFFY_CELL, Handover, Source,
};
use crate::foundation::{CommandId, CommandRef};

#[derive(Clone, Copy)]
pub(super) enum Order {
    Status,
    Work(Action),
}

#[derive(Clone)]
pub(super) struct Pending {
    input: Handover,
    intent: NpcTalkIntent,
}

async fn accepted(
    admission: &super::super::ComposedFreshAdmission<'_, '_, '_>,
    intent: &NpcTalkIntent,
    action: Action,
) -> NpcTalkOutcome {
    let line = match action {
        Action::Join => {
            "You’re enrolled. Step one tile east of me for the cellar. Ask Gruffy for ‘status’."
                .into()
        }
        Action::Claim => "Your contribution to the vintage has been recorded.".into(),
        _ => admission
            .root
            .vintage_status(admission.world_id, admission.reset_epoch)
            .await
            .ok()
            .flatten()
            .map_or_else(|| "Vintage order accepted.".into(), status),
    };
    let mut outcome = NpcConversations::bank_reply(intent, line);
    outcome.inventory_changed = action.consumes_item();
    outcome
}

pub(super) async fn resume(
    admission: &super::super::ComposedFreshAdmission<'_, '_, '_>,
    command: crate::gameplay_transport::connection::UseCommand,
) -> Option<NpcTalkOutcome> {
    let pending = admission
        .states
        .npc_conversations
        .sessions
        .lock()
        .ok()?
        .get(&command.game_session_id)?
        .vintage
        .clone()?;
    let reference = CommandRef::new(
        command.game_session_id,
        CommandId::new(command.command_id).ok()?,
    );
    if pending.input.command != reference {
        return None;
    }
    let character = command.item_fence?.character_id;
    let action = pending.input.action;
    Some(
        match admission
            .root
            .reconcile_vintage_handover(admission.character, character, pending.input)
            .await
        {
            Ok(Some(_)) => accepted(admission, &pending.intent, action).await,
            Ok(None) => NpcTalkOutcome::only(NpcIntentDisposition::Rejected),
            Err(_) => {
                let mut outcome = NpcTalkOutcome::only(NpcIntentDisposition::Rejected);
                outcome.unknown = true;
                outcome
            }
        },
    )
}

impl super::super::ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn prepare_vintage_npc_resume(
        &self,
        admitted: &crate::gameplay_transport::connection::AdmittedSession,
    ) -> bool {
        let pending = match self.states.npc_conversations.sessions.lock() {
            Ok(sessions) => sessions
                .get(&admitted.game_session_id)
                .and_then(|state| state.vintage.as_ref())
                .map(|pending| pending.input.command),
            Err(_) => return false,
        };
        let Some(reference) = pending else {
            return true;
        };
        let ingress = &self.states.command_ingress;
        if ingress.reconcilable(reference) {
            let Some(outcome) = resume(
                self,
                crate::gameplay_transport::connection::UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: reference.command_id().get(),
                    item_fence: admitted.item_fence,
                },
            )
            .await
            else {
                return false;
            };
            if outcome.unknown
                || ingress
                    .complete_npc(reference, outcome.disposition)
                    .is_none()
            {
                return false;
            }
        } else if reference.command_id().get() >= admitted.continuity.next_command_id
            && !ingress.original_terminalized(reference)
        {
            return false;
        }
        if let Ok(mut sessions) = self.states.npc_conversations.sessions.lock()
            && let Some(state) = sessions.get_mut(&admitted.game_session_id)
            && state
                .vintage
                .as_ref()
                .is_some_and(|pending| pending.input.command == reference)
        {
            state.vintage = None;
        }
        true
    }
}

pub(super) fn prepare(
    admission: &super::super::ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: super::super::connection::UseCommand,
    intent: &NpcTalkIntent,
    runtime: &ChannelRuntimeV1,
) -> Option<Order> {
    let (_, _, key) = admission.states.npc_conversations.current_npc(
        &admission.states.chat,
        runtime,
        actor,
        command.game_session_id,
        intent,
    )?;
    let npc = service_context::live_npc(runtime, actor, command.game_session_id, intent.npc_actor)?;
    let [x, y, floor] = match key.as_str() {
        EMILIE => EMILIE_CELL,
        GRUFFY => GRUFFY_CELL,
        _ => return None,
    };
    if (npc.position.x, npc.position.y, npc.position.floor)
        != (i32::from(x), i32::from(y), i16::try_from(floor).ok()?)
    {
        return None;
    }
    let order = match (
        key.as_str(),
        intent.text.trim().to_ascii_lowercase().as_str(),
    ) {
        (_, "status") => Order::Status,
        (EMILIE, "join vintage") => Order::Work(Action::Join),
        (GRUFFY, "add sugar") => Order::Work(Action::Sugar),
        (GRUFFY, "add water") => Order::Work(Action::Water),
        (GRUFFY, "ship vintage") => Order::Work(Action::Ship),
        (GRUFFY, "claim vintage") => Order::Work(Action::Claim),
        _ => return None,
    };
    Some(order)
}

fn status(state: crate::durability::world_event::production::Production) -> String {
    let instruction = match state.batch.phase {
        Phase::Filling => "Use a mould to deposit one carried bunch.",
        Phase::Treading => "Walk over the pressed berries to tread the vat.",
        Phase::Interrupted(Supply::Sugar) => "Ask Gruffy to ‘add sugar’ from the cellar supply.",
        Phase::Interrupted(Supply::Water) => "Ask Gruffy to ‘add water’ from the cellar supply.",
        Phase::Interrupted(Supply::Pests) => "Clear the pests from the vat.",
        Phase::Ready => "The load is ready. Say ‘ship vintage’.",
    };
    if state.success_at.is_some() {
        return format!(
            "{} loads shipped. The world’s potions have improved. Participants can say ‘claim vintage’.",
            state.shipped
        );
    }
    format!(
        "{} loads shipped. {} berries in the vat. {instruction} Step one tile south of me to return to Thais.",
        state.shipped, state.batch.berries
    )
}

pub(super) async fn apply(
    admission: &super::super::ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: super::super::connection::UseCommand,
    intent: NpcTalkIntent,
    order: Order,
) -> NpcTalkOutcome {
    let rejected = || NpcTalkOutcome::only(NpcIntentDisposition::Rejected);
    let reply = |line: String| NpcConversations::bank_reply(&intent, line);
    let world_status = || {
        admission
            .root
            .vintage_status(admission.world_id, admission.reset_epoch)
    };
    let Order::Work(action) = order else {
        return match world_status().await {
            Ok(Some(state)) => reply(status(state)),
            Ok(None) => reply("Vintage production is closed.".into()),
            Err(_) => rejected(),
        };
    };
    let Some(expected) = command.item_fence else {
        return rejected();
    };
    let Some(permit) = admission.spell_lane_permit().await else {
        return rejected();
    };
    let mut slot = admission
        .revision_sequencer
        .acquire(expected.character_id)
        .await;
    let Ok(Some(fence)) = admission.current_quest_fence(command.game_session_id).await else {
        return rejected();
    };
    if fence.item_fence() != expected {
        return rejected();
    }
    let Some(catalogue) = admission.quest_catalogue.as_ref() else {
        return rejected();
    };
    let Ok(id) = CommandId::new(command.command_id) else {
        return rejected();
    };
    let input = {
        let runtime = admission.runtime.lock().await;
        let Ok(states) = admission.states.spell_states.try_lock() else {
            return rejected();
        };
        let session = command.game_session_id;
        if !matches!(prepare(admission, actor, command, &intent, &runtime), Some(Order::Work(current)) if current == action)
            || states.is_dead(actor)
            || !states.spell_idle(&runtime, actor, session)
            || !admission.states.player_trades.physical_service(session)
            || !runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
            || !runtime
                .bound_attacker_lease(actor, session)
                .is_ok_and(|lease| {
                    lease.character_id().as_bytes() == fence.character_id.as_bytes()
                        && lease.generation() == fence.character_lease_generation
                })
        {
            return rejected();
        }
        let Ok(position) = runtime.read_actor_position(actor) else {
            return rejected();
        };
        let pin = runtime.content_pin();
        let hex = |bytes: [u8; 32]| {
            bytes
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        };
        Handover {
            command: CommandRef::new(session, id),
            action,
            source: Source::Npc {
                identity: intent.npc_actor.identity,
                generation: intent.npc_actor.generation,
            },
            world: QuestWorldContext {
                party: Vec::new(),
                map_revision: format!("sha256:{}", hex(pin.map_revision_digest())),
                content_revision: format!("sha256:{}", hex(pin.server_artifact_digest())),
                placement_context: pin.frame_binding_digest().to_vec(),
                reset_epoch: admission.reset_epoch,
                actor_placement: actor.placement_identity(),
                movement_revision: position.revision(),
            },
        }
    };
    {
        let Ok(mut sessions) = admission.states.npc_conversations.sessions.lock() else {
            return rejected();
        };
        sessions.entry(command.game_session_id).or_default().vintage = Some(Pending {
            input: input.clone(),
            intent: intent.clone(),
        });
    }
    let result = slot
        .commit_vintage_handover(
            admission.root,
            admission.character,
            admission.holder,
            fence,
            &permit,
            input,
            catalogue.clone(),
        )
        .await;
    drop(slot);
    drop(permit);
    match result {
        Ok(QuestTransitionOutcome::Committed(_) | QuestTransitionOutcome::AlreadyCommitted(_)) => {
            admission.refresh_quest_session(command.game_session_id, false).await;
            accepted(admission, &intent, action).await
        }
        Ok(QuestTransitionOutcome::Refused(_)) => reply(match action {
            Action::Join => "Accept a cellar assignment first and bring three bunches of winterberries during the Vintage.",
            Action::Claim => "You can claim credit after a load you helped produce has shipped.",
            _ => "That order cannot be filled. Check the vat status, your supplies, and your daily berry allowance.",
        }.into()),
        Err(crate::durability::character_progression::CharacterProgressionError::Unavailable(_)) => {
            let mut outcome = rejected();
            outcome.unknown = true;
            outcome
        }
        Ok(QuestTransitionOutcome::ObligationClosed) | Err(_) => rejected(),
    }
}
