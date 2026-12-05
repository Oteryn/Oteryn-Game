//! Combat intent command body; predicate and connection control flow stay in `connection.rs`.

use super::super::{
    AdmittedSession, ExactActorRef, FreshAdmissionAuthority, decode_attack_target_intent,
    decode_fight_modes_intent,
};
use super::Dispatch;
use oteryn_protocol_oteryn::ClientCommandView;

pub(in super::super) async fn route_expert_modes<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    command: ClientCommandView<'_>,
) -> Dispatch {
    // Both fight-mode commands share ATTACK0-RL-02; alternating them cannot bypass the rate.
    let mut rate = admitted.continuity.combat.mode_intents;
    let admitted_rate = rate.admit(tokio::time::Instant::now());
    let dispatch = match oteryn_protocol_oteryn::pvp_expert::decode_expert_fight_modes(command.payload) {
        Ok(modes) if admitted_rate => match authority
            .expert_fight_modes(actor, admitted.game_session_id, command.command_id, modes)
            .await
        {
            Ok(disposition) => Dispatch::Attack(disposition),
            Err(
                crate::durability::DurabilityError::RootNotReady | crate::durability::DurabilityError::HolderBusy(_)
                | crate::durability::DurabilityError::RootPassDeadlineExceeded,
            ) => {
                // An unexecuted command has no combat changes to refresh.
                use oteryn_protocol_oteryn::attack::{
                    AttackIntentDisposition, encode_attack_intent_result,
                };
                Dispatch::Reply(
                    crate::foundation::CommandStatus::Rejected,
                    encode_attack_intent_result(AttackIntentDisposition::Rejected),
                )
            }
            Err(_) => Dispatch::Unregistered,
        },
        _ => Dispatch::Unregistered,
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
    // ATTACK-1b: over ATTACK0-RL-01 (25 per second per GameSession, sliding window) it is
    // REJECTED with an empty payload before decoding, as is a malformed intent.
    let mut rate = admitted.continuity.combat.target_intents;
    let admitted_rate = rate.admit(tokio::time::Instant::now());
    let dispatch = match decode_attack_target_intent(command.payload) {
        Ok(target) if admitted_rate => Dispatch::Attack(
            authority
                .attack_target(actor, admitted.game_session_id, command.command_id, target)
                .await,
        ),
        _ => Dispatch::Unregistered,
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
