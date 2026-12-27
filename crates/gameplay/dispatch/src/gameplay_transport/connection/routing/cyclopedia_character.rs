use super::super::serve::busy_attempt;
use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use crate::durability::DurabilityError;
use oteryn_protocol_oteryn::{
    ClientCommandView, CommandStatus,
    cyclopedia_character::{COMMAND_TYPE_CYCLOPEDIA_BADGES, badge_visibility},
};

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Dispatch {
    let result = authority
        .cyclopedia_character_command(
            *admitted,
            command.command_id,
            command.command_type,
            command.payload,
        )
        .await;
    answer(command, result)
}

/// The owner does not name its failure. A page that the busy holder refused is read again; only
/// the badge visibility changes something, and the refreshes before a page may repeat.
fn answer(command: ClientCommandView<'_>, result: Result<Vec<u8>, ()>) -> Dispatch {
    let changes = command.command_type == COMMAND_TYPE_CYCLOPEDIA_BADGES
        && command.payload.first() == Some(&badge_visibility::PREFIX);
    match result {
        Ok(bytes) => Dispatch::Reply(CommandStatus::Accepted, bytes),
        Err(()) => busy_attempt(&DurabilityError::InvalidStoredState, !changes)
            .unwrap_or_else(|| Dispatch::Reply(CommandStatus::Rejected, Vec::new())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_protocol_oteryn::cyclopedia_character::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB;

    #[tokio::test]
    async fn a_page_refused_by_a_busy_holder_is_read_again() {
        let command = ClientCommandView {
            command_id: 1,
            command_type: COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            payload: &[1],
        };
        let refused = crate::durability::track_holder_use(async {
            crate::durability::note_refused_checkout_for_test();
            answer(command, Err(()))
        });
        assert!(matches!(refused.await, Dispatch::Retry(_)));
        let own = crate::durability::track_holder_use(async { answer(command, Err(())) });
        assert!(matches!(
            own.await,
            Dispatch::Reply(CommandStatus::Rejected, payload) if payload.is_empty()
        ));
    }
}
