use super::*;

#[derive(Clone, Copy, Debug)]
enum TerminalCaller {
    House,
    Channel,
    Training,
}

impl TerminalCaller {
    fn slot(self) -> ExchangeSlot {
        match self {
            Self::House => ExchangeSlot::HouseTransfer,
            Self::Channel => ExchangeSlot::ChannelSwitch,
            Self::Training => ExchangeSlot::Training,
        }
    }

    fn pending(self, mailbox: &Mailbox) -> bool {
        match self {
            Self::House => mailbox.properties.house_transfer.pending,
            Self::Channel => mailbox.channel_switch.pending,
            Self::Training => mailbox.properties.training.pending,
        }
    }

    fn has_feedback(self, mailbox: &Mailbox) -> bool {
        match self {
            Self::House => !mailbox.properties.house_transfer.feedback.is_empty(),
            Self::Channel => mailbox.channel_switch.error.is_some(),
            Self::Training => !mailbox.properties.training.feedback.is_empty(),
        }
    }
}

fn terminal_case(row: StashRowCase, caller: TerminalCaller) -> Result<(), WireError> {
    use oteryn_client_runtime::{
        channel_switch::COMMAND_TYPE_CHANNEL_SWITCH_REQUEST, house_transfer as wire,
    };
    use oteryn_session::property_services::loop_training::COMMAND_TYPE_OFFLINE_TRAINING;
    wire_test(async move {
        let (link, mut commands, outbox) = play_channel();
        let (kind, bytes) = match caller {
            TerminalCaller::House => {
                lock(&outbox.0).properties.house_transfer.selected = true;
                link.house_transfer_edit(0, "oteryn:content.house.test".into());
                link.house_transfer_request(oteryn_client_ui::house_transfer::Intent::Enter);
                let bytes = wire::encode_house_transfer_intent(&wire::HouseTransferIntent {
                    house: "oteryn:content.house.test".into(),
                    exit: false,
                })
                .map_err(|error| format!("{error:?}"))?;
                (wire::COMMAND_TYPE_HOUSE_TRANSFER, bytes)
            }
            TerminalCaller::Channel => {
                let target = [7; 16];
                {
                    let mut mailbox = lock(&outbox.0);
                    mailbox.channel_switch.selected = true;
                    mailbox.channel_switch.confirming = Some(target);
                    mailbox.channel_switch.rows.push(
                        oteryn_client_ui::channel_switch::ChannelRow {
                            channel: target,
                            name: "Destination".into(),
                            pvp: None,
                            ping_ms: None,
                            online: None,
                            full: false,
                        },
                    );
                }
                assert!(link.channel_switch_confirm());
                (COMMAND_TYPE_CHANNEL_SWITCH_REQUEST, target.to_vec())
            }
            TerminalCaller::Training => {
                lock(&outbox.0).properties.training.selected = true;
                link.training_edit(0, "123".into());
                link.training_request(oteryn_client_ui::training::Intent::Offline);
                (
                    COMMAND_TYPE_OFFLINE_TRAINING,
                    oteryn_session::property_services::offline_payload(123u64.try_into()?),
                )
            }
        };
        let marker = commands.try_recv()?;
        assert!(
            matches!(marker, PlayCommand::RegisteredExchange { .. }),
            "{caller:?} {row:?}/terminal must reserve the registry at submission"
        );
        let attempt = outbox.take_fifo_feature(marker).ok_or("terminal marker")?;
        assert_eq!(
            (attempt.command.kind, attempt.command.payload.as_slice()),
            (kind, bytes.as_slice())
        );
        assert!(caller.pending(&lock(&outbox.0)));
        if row == StashRowCase::A0 {
            link.request_logout();
            assert!(
                !attempt
                    .progress
                    .fixture_first_write(attempt.command.kind, 7)
            );
            assert!(attempt.progress.command_id().is_none());
            assert!(!caller.pending(&lock(&outbox.0)));
            return Ok(());
        }
        assert!(
            attempt
                .progress
                .fixture_first_write(attempt.command.kind, 7)
        );
        if row == StashRowCase::A1 {
            link.request_logout();
            assert!(caller.pending(&lock(&outbox.0)));
        }
        outbox.hold_exchange_reply(
            attempt.id,
            Ok(oteryn_session::GatedCommandResult {
                command_id: 7,
                server_sequence: 41,
                status: CommandStatus::Rejected,
                payload: Vec::new(),
            }),
        )?;
        if matches!(
            row,
            StashRowCase::A2 | StashRowCase::F | StashRowCase::E | StashRowCase::H1
        ) {
            link.request_logout();
        }
        match row {
            StashRowCase::A1 | StashRowCase::A2 => {
                assert!(!outbox.publish_exchange_reply(attempt.id));
                let mailbox = lock(&outbox.0);
                assert!(mailbox.logout_pending());
                assert!(!caller.pending(&mailbox));
                assert!(caller.has_feedback(&mailbox));
            }
            StashRowCase::F => {
                outbox.logout_refused(None);
                assert!(!outbox.logout_pending());
                assert!(!caller.pending(&lock(&outbox.0)));
                assert!(caller.has_feedback(&lock(&outbox.0)));
            }
            StashRowCase::E => {
                outbox.accepted_logout_request();
                assert!(outbox.logout_pending());
                assert!(!outbox.owns_exchange_slot(caller.slot()));
            }
            StashRowCase::H0 | StashRowCase::H1 => {
                let mut mailbox = lock(&outbox.0);
                assert!(mailbox.commit_exchange_handoff(Some([8; 16])));
                assert!(!caller.pending(&mailbox));
                assert!(!mailbox.owns_exchange_slot(caller.slot()));
            }
            StashRowCase::A0 => return Err("unsent terminal already retired".into()),
        }
        assert!(outbox.next_registered_exchange().is_none());
        Ok(())
    })
}

macro_rules! house_terminal_rows {
    ($($test:ident: $row:ident, $caller:ident;)*) => {$(
        #[test]
        fn $test() -> Result<(), WireError> {
            terminal_case(StashRowCase::$row, TerminalCaller::$caller)
        }
    )*};
}

house_terminal_rows! {
    house_a0_terminal: A0, House;
    house_a1_terminal: A1, House;
    house_a2_terminal: A2, House;
    house_f_terminal: F, House;
    house_e_terminal: E, House;
    house_h0_terminal: H0, House;
    house_h1_terminal: H1, House;
    channel_a0_terminal: A0, Channel;
    channel_a1_terminal: A1, Channel;
    channel_a2_terminal: A2, Channel;
    channel_f_terminal: F, Channel;
    channel_e_terminal: E, Channel;
    channel_h0_terminal: H0, Channel;
    channel_h1_terminal: H1, Channel;
    training_a0_terminal: A0, Training;
    training_a1_terminal: A1, Training;
    training_a2_terminal: A2, Training;
    training_f_terminal: F, Training;
    training_e_terminal: E, Training;
    training_h0_terminal: H0, Training;
    training_h1_terminal: H1, Training;
}
