use super::*;
use oteryn_session::{
    ItemMoveDestination, ItemMoveOutcome,
    container_tree::{ContainerView, ContainerViews},
    item_movement::MoveResponse,
};

#[derive(Clone, Copy, Debug)]
enum Caller {
    Arrow,
    Bulk,
}

fn exercise(row: StashRowCase, caller: Caller) -> Result<(), WireError> {
    wire_test(async move {
        let (link, mut commands, outbox) = play_channel();
        match caller {
            Caller::Arrow => {
                let mut view = crate::play::tests::view().map_err(|error| format!("{error:?}"))?;
                view.arrow(StepDir::East);
                view.tick(&link).map_err(|error| format!("{error:?}"))?;
            }
            Caller::Bulk => {
                outbox.container_initialize(Some(ContainerViews {
                    views: vec![
                        ContainerView {
                            view_id: 0,
                            container_handle: 10.try_into()?,
                            parent_handle: None,
                            capacity: 20,
                            entries: (11..13)
                                .map(|handle| oteryn_session::ItemEntry {
                                    appearance_id: 0,
                                    handle: std::num::NonZeroU64::MIN.saturating_add(handle - 1),
                                    item_definition_ref: std::num::NonZeroU32::MIN,
                                    count: std::num::NonZeroU32::MIN,
                                    sub_type: 0,
                                })
                                .collect(),
                            browse: None,
                        },
                        ContainerView {
                            view_id: 1,
                            container_handle: 20.try_into()?,
                            parent_handle: None,
                            capacity: 20,
                            entries: vec![],
                            browse: None,
                        },
                    ],
                }));
                assert!(link.container_activate(0));
                assert!(link.container_move_all(1));
            }
        }
        let marker = commands.try_recv()?;
        assert!(
            matches!(marker, PlayCommand::RegisteredExchange { .. }),
            "{caller:?} {row:?}/continuation must reserve and queue a marker"
        );
        let PlayCommand::RegisteredExchange { epoch, serial } = marker else {
            return Err("registered movement marker".into());
        };
        let attempt = outbox
            .take_ordered_exchange(epoch, serial)
            .ok_or("ordered movement")?;
        assert!(
            commands.try_recv().is_err(),
            "only one attempt starts in the FIFO"
        );
        let (command_type, reply) = match caller {
            Caller::Arrow => {
                assert!(matches!(
                    attempt.command,
                    ExchangeCommand::Step {
                        direction: StepDirection::East,
                        ..
                    }
                ));
                (
                    1,
                    ExchangeReply::Step {
                        outcome: StepOutcome {
                            command_id: 41,
                            status: CommandStatus::Rejected,
                            disposition: StepDisposition::TooEarly,
                            step_wait_ms: 0,
                            result_server_sequence: 45,
                            world_spatial_delta: None,
                            world_object_overlay_delta: None,
                            gate_message_id: None,
                        },
                        detail: None,
                    },
                )
            }
            Caller::Bulk => {
                let ExchangeCommand::ItemMove(request) = attempt.command else {
                    return Err("typed move".into());
                };
                assert_eq!(request.source.get(), 11);
                assert_eq!(
                    request.destination,
                    ItemMoveDestination::Container(20.try_into()?, None)
                );
                assert!(lock(&outbox.0).item_movement.pending);
                (
                    9,
                    ExchangeReply::ItemMove {
                        command_id: 41,
                        response: MoveResponse {
                            outcome: ItemMoveOutcome::Moved,
                            detail: None,
                        },
                    },
                )
            }
        };
        if row == StashRowCase::A0 {
            link.request_logout();
            assert!(!attempt.progress.fixture_first_write(command_type, 41));
            assert!(!lock(&outbox.0).item_movement.pending);
            assert!(outbox.take_ordered_exchange(epoch, serial).is_none());
            return Ok(());
        }
        assert!(attempt.progress.fixture_first_write(command_type, 41));
        if row == StashRowCase::A1 {
            link.request_logout();
        }
        outbox.hold_registered_reply(attempt.id, Ok(reply))?;
        if matches!(
            row,
            StashRowCase::A2 | StashRowCase::F | StashRowCase::E | StashRowCase::H1
        ) {
            link.request_logout();
        }
        match row {
            StashRowCase::A1 | StashRowCase::A2 | StashRowCase::F => {
                assert!(!outbox.publish_exchange_reply(attempt.id));
                assert!(
                    !std::iter::from_fn(|| link.poll())
                        .any(|event| matches!(event, PlayEvent::Stepped(_)))
                );
                assert_eq!(link.container_panel().bulk.completed, 0);
                outbox.logout_refused(None);
                match caller {
                    Caller::Arrow => assert!(
                        std::iter::from_fn(|| link.poll())
                            .any(|event| matches!(event, PlayEvent::Stepped(_)))
                    ),
                    Caller::Bulk => assert_eq!(link.container_panel().bulk.completed, 1),
                }
            }
            StashRowCase::E => outbox.accepted_logout_request(),
            StashRowCase::H0 | StashRowCase::H1 => {
                let mut mailbox = lock(&outbox.0);
                assert!(mailbox.commit_exchange_handoff(Some([8; 16])));
                if matches!(caller, Caller::Bulk) {
                    assert_eq!(mailbox.containers.bulk.completed, 1);
                }
            }
            StashRowCase::A0 => return Err("unsent continuation already retired".into()),
        }
        assert!(!lock(&outbox.0).item_movement.pending);
        assert!(!link.container_panel().bulk.pending);
        tokio::time::advance(Duration::from_secs(1)).await;
        outbox.enqueue_eligible_ordered_exchange();
        assert!(outbox.next_registered_exchange().is_none());
        while let Ok(command) = commands.try_recv() {
            assert_eq!(command, PlayCommand::Logout);
        }
        Ok(())
    })
}

macro_rules! legacy_rows {
    ($($test:ident: $row:ident;)*) => {$(
        #[test]
        fn $test() -> Result<(), WireError> {
            for caller in [Caller::Arrow, Caller::Bulk] {
                exercise(StashRowCase::$row, caller)?;
            }
            Ok(())
        }
    )*};
}

legacy_rows! {
    legacy_a0_continuation: A0;
    legacy_a1_continuation: A1;
    legacy_a2_continuation: A2;
    legacy_f_continuation: F;
    legacy_e_continuation: E;
    legacy_h0_continuation: H0;
    legacy_h1_continuation: H1;
}
