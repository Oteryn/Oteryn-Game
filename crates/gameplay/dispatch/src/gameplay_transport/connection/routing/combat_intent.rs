//! Combat intent command body; predicate and connection control flow stay in `connection.rs`.

use super::super::{
    AdmittedSession, ExactActorRef, FreshAdmissionAuthority, decode_attack_target_intent,
    decode_fight_modes_intent,
};
use super::Dispatch;
use oteryn_protocol_oteryn::{
    ClientCommandView, CommandStatus,
    attack::{AttackIntentDisposition, encode_attack_intent_result},
    refusal_detail::{RefusalDetail, append_command_refusal_detail, command_refusal_detail_selected},
};

fn refusal(capabilities: &[u32], mut payload: Vec<u8>, detail: RefusalDetail) -> Dispatch {
    append_command_refusal_detail(&mut payload, capabilities, detail);
    Dispatch::Reply(CommandStatus::Rejected, payload)
}

fn evaluated_refusal(capabilities: &[u32], detail: RefusalDetail) -> Dispatch {
    if !command_refusal_detail_selected(capabilities) {
        return Dispatch::Attack(AttackIntentDisposition::Rejected);
    }
    refusal(
        capabilities,
        encode_attack_intent_result(AttackIntentDisposition::Rejected),
        detail,
    )
}

pub(in super::super) async fn route_expert_modes<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    command: ClientCommandView<'_>,
) -> Dispatch {
    // Both fight-mode commands share ATTACK0-RL-02; alternating them cannot bypass the rate.
    let mut rate = admitted.continuity.combat.mode_intents;
    let selected = admitted.continuity.selected_capabilities.as_slice();
    let dispatch = if !rate.admit(tokio::time::Instant::now()) {
        refusal(selected, Vec::new(), RefusalDetail::RateLimited)
    } else if let Ok(modes) = oteryn_protocol_oteryn::pvp_expert::decode_expert_fight_modes(command.payload) {
        match authority
            .expert_fight_modes_with_refusal(actor, admitted.game_session_id, command.command_id, modes)
            .await
        {
            Ok(Ok(disposition)) => Dispatch::Attack(disposition),
            Ok(Err(detail)) => evaluated_refusal(selected, detail),
            Err(error) => {
                let detail = crate::gameplay_transport::pvp_expert::root_refusal(&error);
                let payload = if detail == RefusalDetail::Busy {
                    encode_attack_intent_result(AttackIntentDisposition::Rejected)
                } else {
                    Vec::new()
                };
                refusal(selected, payload, detail)
            }
        }
    } else {
        refusal(selected, Vec::new(), RefusalDetail::InvalidRequest)
    };
    if !super::super::super::pending_holder_busy() {
        admitted.continuity.combat.mode_intents = rate;
    }
    dispatch
}

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    command: ClientCommandView<'_>,
) -> Dispatch {
    let mut rate = admitted.continuity.combat.target_intents;
    let selected = admitted.continuity.selected_capabilities.as_slice();
    let dispatch = if !rate.admit(tokio::time::Instant::now()) {
        refusal(selected, Vec::new(), RefusalDetail::RateLimited)
    } else if let Ok(target) = decode_attack_target_intent(command.payload) {
        match authority
            .attack_target_with_refusal(actor, admitted.game_session_id, command.command_id, target)
            .await
        {
            Ok(disposition) => Dispatch::Attack(disposition),
            // A retryable busy refusal still consumes its ATTACK0-RL-02 slot.
            Err(RefusalDetail::Busy) => Dispatch::Reply(
                CommandStatus::Rejected,
                oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL.to_vec(),
            ),
            Err(detail) => evaluated_refusal(selected, detail),
        }
    } else {
        refusal(selected, Vec::new(), RefusalDetail::InvalidRequest)
    };
    if !super::super::super::pending_holder_busy() {
        admitted.continuity.combat.target_intents = rate;
    }
    dispatch
}

pub(in super::super) async fn route_modes<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    command: ClientCommandView<'_>,
) -> Dispatch {
    // ATTACK-1b: ATTACK0-RL-02, as command 11.
    let admitted_rate = admitted
        .continuity
        .combat
        .mode_intents
        .admit(tokio::time::Instant::now());
    match decode_fight_modes_intent(command.payload) {
        Ok(modes) if admitted_rate => Dispatch::Attack(
            authority
                .fight_modes(actor, admitted.game_session_id, modes)
                .await,
        ),
        _ => Dispatch::Unregistered,
    }
}
