#[test]
fn a_busy_holder_is_not_a_retryable_move() {
    use crate::durability::DurabilityError;
    assert!(!super::loop_move::retryable_move_error(
        &DurabilityError::RootNotReady
    ));
    assert!(super::checkout_outcome(&DurabilityError::RootNotReady).is_some());
    assert!(
        super::checkout_outcome(&DurabilityError::HolderBusy(
            crate::durability::HolderBusy::for_test()
        ))
        .is_some()
    );
    assert!(super::checkout_outcome(&DurabilityError::RootPassDeadlineExceeded).is_none());
}

/// A map read that lost a lock race is repeated like a busy holder; a read that proves
/// bad stored state, or lost its connection, still ends the view.
#[test]
fn only_contention_makes_a_map_read_repeatable() {
    use crate::durability::{DurabilityError, HolderBusy, SqlxFailureClass};
    for repeated in [
        DurabilityError::Database(SqlxFailureClass::RetryableStatement),
        DurabilityError::HolderBusy(HolderBusy::for_test()),
        DurabilityError::RootNotReady,
    ] {
        assert!(super::repeatable_read_refusal(&repeated).is_some());
    }
    for fatal in [
        DurabilityError::InvalidStoredState,
        DurabilityError::Unavailable,
        DurabilityError::RootPassDeadlineExceeded,
        DurabilityError::CommitOutcomeUnknown,
    ] {
        assert!(super::repeatable_read_refusal(&fatal).is_none());
    }
}

#[test]
fn lane_step_error_classifies_typed_and_root_busy() {
    use crate::durability::{DurabilityError, HolderBusy};
    assert!(matches!(
        super::LaneStepError::classify(&DurabilityError::HolderBusy(HolderBusy::for_test())),
        super::LaneStepError::Busy(_)
    ));
    assert!(matches!(
        super::LaneStepError::classify(&DurabilityError::RootNotReady),
        super::LaneStepError::Busy(_)
    ));
}

#[tokio::test]
async fn post_commit_followup_busy_cannot_replace_a_known_result() {
    use super::{HolderBusy, detect_parked_command, park_command, without_command_parking};
    use std::{cell::Cell, time::Duration};

    let applied = Cell::new(0);
    let budget = Duration::from_millis(1);
    let result = detect_parked_command(async {
        applied.set(applied.get() + 1);
        without_command_parking(async {
            park_command(HolderBusy::for_test());
            tokio::time::sleep(budget).await;
        })
        .await;
        "committed"
    })
    .await;
    assert_eq!(result, Ok("committed"));
    assert_eq!(applied.get(), 1);

    // An actual preflight busy verdict must still reach the socket's parking owner.
    let preflight = detect_parked_command(async {
        park_command(HolderBusy::for_test());
    })
    .await;
    assert!(preflight.is_err());
}

/// A lane attempt that a retry recovered from left its flag on the command, which then parked
/// and ran a second time after its commit.
#[tokio::test]
async fn a_recovered_step_refusal_does_not_park_the_command() {
    use super::{HolderBusy, detect_parked_command, observe_parking, park_command};

    let result = detect_parked_command(async {
        let ((), refused) = observe_parking(async { park_command(HolderBusy::for_test()) }).await;
        assert!(refused.is_some());
        let ((), recovered) = observe_parking(async {}).await;
        assert!(recovered.is_none());
        "committed"
    })
    .await;
    assert_eq!(result, Ok("committed"));
}

#[test]
fn only_a_step_the_holder_ended_refuses_a_cast() {
    use super::actor_spell::native_combat_cast::is_cast_contention;
    use crate::durability::{
        DurabilityError, HolderBusy, character_authority::CharacterAuthorityError,
    };
    for (error, contended) in [
        (DurabilityError::RootNotReady, true),
        (DurabilityError::HolderBusy(HolderBusy::for_test()), true),
        (DurabilityError::RootPassDeadlineExceeded, true),
        (DurabilityError::Unavailable, false),
        (DurabilityError::CommitOutcomeUnknown, false),
        (DurabilityError::RootTaskFailed, false),
        (DurabilityError::InvalidStoredState, false),
    ] {
        let token = super::durability_error_token(&error);
        assert_eq!(is_cast_contention(&error.into()), contended, "{token}");
    }
    assert!(!is_cast_contention(&CharacterAuthorityError::Conflict));
}

#[test]
fn n8_declining_probes_preserve_the_selected_production_writer()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::foundation::{ChannelId, CommandId, CommandRef, GameSessionId, WorldId};
    use crate::gameplay_transport::connection::{
        AdmittedSession, FirstEntryOutcome, SessionContinuity,
    };
    use crate::gameplay_transport::session_ingress::{
        CommandAction, SessionCommandStream, SessionCommands, UseReceipt,
    };

    let uuid = |tag| {
        let mut bytes = [tag; 16];
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        bytes
    };
    let admitted = AdmittedSession {
        game_session_id: GameSessionId::decode(&uuid(1))?,
        world_id: WorldId::decode(&uuid(2))?,
        channel_id: ChannelId::decode(&uuid(3))?,
        runtime_actor: None,
        first_entry: FirstEntryOutcome::NotApplicable,
        controller: None,
        continuity: SessionContinuity::FRESH,
        item_fence: None,
    };
    let ledger = SessionCommands::default();
    let mut stream = SessionCommandStream::open(Some(&ledger), &admitted).ok_or("open ledger")?;
    assert!(matches!(
        stream.begin(1, 1, 0, false),
        Ok(CommandAction::Execute)
    ));
    let command = CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
    let wire = [0x51, 0x52];
    assert_eq!(ledger.remember_use_wire(command, &wire), Some(()));
    assert_eq!(
        ledger.bind_use_receipt(command, &wire, UseReceipt::Planting(vec![7])),
        Some(())
    );
    // Drive the same decline operation used by each later production probe. A
    // decline must not erase the writer selected by the planting probe.
    assert_eq!(ledger.remember_use_wire(command, &wire), Some(()));
    assert_eq!(ledger.remember_use_wire(command, &wire), Some(()));

    // Guard the production probe order as well as the ledger primitive: the
    // planting writer is selected before its later declining outcome.
    let production =
        include_str!("../../../dispatch-items/src/gameplay_transport/item_craft/planting.rs");
    let selected = production
        .find("UseReceipt::Planting")
        .ok_or("selected planting writer")?;
    let decline = production[selected..]
        .find("self.mark_use_receipt(command, None)")
        .map(|offset| selected + offset)
        .ok_or("declining production probe")?;
    assert!(selected < decline);
    drop(stream);
    assert!(matches!(
        ledger.pending_use_receipt(admitted.game_session_id, admitted.item_fence),
        Some(Some((retained, payload, UseReceipt::Planting(owner))))
            if retained == command && payload == wire && owner == [7]
    ));
    Ok(())
}

#[test]
fn gameplay_fence_uses_one_holder_pass() {
    let source =
        include_str!("../../../dispatch-core/src/gameplay_transport/character_gameplay_fence.rs");
    assert!(source.contains(".read_gameplay_fence_matching("));
    assert!(!source.contains(".current_session_at("));
    assert!(!source.contains(".read_current_character("));
}

#[test]
fn a_training_result_reads_its_revision_without_the_holder() {
    let source = include_str!("loop_training/exercise.rs");
    assert!(source.contains(".observe_current_character("));
    assert!(!source.contains(".read_current_character("));
}

#[test]
fn vintage_admission_reads_wait_for_a_busy_holder() {
    let source =
        include_str!("../../../dispatch-quests/src/gameplay_transport/quest_callbacks/vintage.rs");
    assert_eq!(source.matches("\"vintage_cellar_admitted\"").count(), 2);
    assert_eq!(source.matches(".vintage_cellar_admitted(").count(), 2);
}
