//! Replay the live bed modal exchange through the shipped driver and mailbox.
use super::*;
use crate::combat_input::{CombatCommand, CombatReport};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_protocol_oteryn as wire;
use oteryn_session::{GatedCommandResult, LogoutResult, SessionEvent, StepDirection, StepOutcome};
use std::{collections::VecDeque, path::PathBuf};

struct CaptureReplay {
    exchanges: VecDeque<(Vec<u8>, Vec<u8>)>,
    last_sequence: u64,
    last_command: u64,
}

impl Stepper for CaptureReplay {
    fn feature_selected(&self, capability: u32) -> bool {
        capability == 450
    }

    async fn feature(
        &mut self,
        command: &FeatureCommand,
    ) -> Result<GatedCommandResult, SessionError> {
        let (sent, received) = self
            .exchanges
            .pop_front()
            .ok_or(SessionError::SessionUnusable)?;
        let sent = wire::decode_wire_envelope(&sent)?;
        let received = wire::decode_wire_envelope(&received)?;
        received.validate(wire::Direction::ServerToClient, true)?;
        let observed = sent.client_command(received.connection_generation())?;
        let result = wire::decode_command_result(received.payload())?;
        assert_eq!(received.message_type(), wire::MessageType::CommandResult);
        assert_eq!(command.capability, 450);
        assert_eq!(command.kind, observed.command_type);
        assert_eq!(command.payload, observed.payload);
        assert_eq!(result.command_id, observed.command_id);
        assert_eq!(result.status, wire::CommandStatus::Accepted);
        assert!(result.command_id > self.last_command);
        assert!(received.server_sequence() > self.last_sequence);
        self.last_command = result.command_id;
        self.last_sequence = received.server_sequence();
        Ok(GatedCommandResult {
            command_id: result.command_id,
            server_sequence: self.last_sequence,
            status: result.status,
            payload: result.payload.to_vec(),
        })
    }

    async fn serve(&mut self, _: Duration) -> Result<(), SessionError> {
        Err(SessionError::SessionUnusable)
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        Vec::new()
    }

    async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Err(SessionError::SessionUnusable)
    }
}

#[ignore = "requires the fresh G14 node-boot capture"]
#[test]
fn e2e_g14_live_bed_modal_cancel_and_sleep() -> Result<(), Box<dyn std::error::Error>> {
    let directory = PathBuf::from(
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("G14 capture directory missing")?,
    );
    let exchanges = [
        ("g14-opt-in-send.bin", "g14-opt-in-recv.bin"),
        ("g14-dialog-send.bin", "g14-dialog-recv.bin"),
        ("g14-cancel-send.bin", "g14-cancel-recv.bin"),
        ("g14-cleared-send.bin", "g14-cleared-recv.bin"),
        ("g14-selection-send.bin", "g14-selection-recv.bin"),
        ("g14-slept-send.bin", "g14-slept-recv.bin"),
    ]
    .into_iter()
    .map(|(sent, received)| {
        Ok((
            std::fs::read(directory.join(sent))?,
            std::fs::read(directory.join(received))?,
        ))
    })
    .collect::<Result<_, std::io::Error>>()?;
    let mut replay = CaptureReplay {
        exchanges,
        last_sequence: 0,
        last_command: 0,
    };
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let (link, _commands, outbox) = crate::play::play_channel();
            link.use_shared_frontend();
            let mut driver = Driver::new(true)
                .with_input(true)
                .with_defaults(true)
                .with_outbox(&outbox);
            assert_eq!(driver.poll(&mut replay).await?, None);
            assert!(!link.server_modal_active());

            driver.next_query = Instant::now();
            assert_eq!(driver.poll(&mut replay).await?, None);
            let visible = link
                .server_modal_panel()
                .ok_or("G14 bed modal was not published")?;
            let dialog = visible
                .panel
                .active
                .as_ref()
                .ok_or("G14 bed modal has no descriptor")?;
            assert_eq!(dialog.title, "Choose a Skill");
            assert_eq!(
                dialog.message,
                "Please choose a skill for offline training:"
            );
            assert!(dialog.choices.iter().map(|(_, label)| label.as_str()).eq([
                "Axe Fighting and Shielding",
                "Club Fighting and Shielding",
                "Distance Fighting and Shielding",
                "Fist Fighting and Shielding",
                "Magic Level and Shielding",
                "Sword Fighting and Shielding",
            ]));
            assert!(
                dialog
                    .buttons
                    .iter()
                    .map(|(_, label)| label.as_str())
                    .eq(["Okay", "Cancel"])
            );
            assert!(dialog.image.is_none());
            assert_eq!(ui::keyboard_button(&visible.panel, false), Some(1));
            let button_id =
                ui::keyboard_button(&visible.panel, true).ok_or("G14 Escape has no control")?;
            assert_eq!(button_id, 2);
            let answer = Answer {
                dialog_id: dialog.id,
                button_id,
                choice_id: None,
            };
            assert!(link.server_modal_submit(visible.revision, answer, Entry::default()));
            assert_eq!(
                driver.poll(&mut replay).await?,
                Some(Completion::Answered(answer))
            );
            assert!(!link.server_modal_active());

            driver.next_query = Instant::now();
            assert_eq!(driver.poll(&mut replay).await?, None);
            assert!(!link.server_modal_active());
            driver.next_query = Instant::now();
            assert_eq!(driver.poll(&mut replay).await?, None);
            let visible = link
                .server_modal_panel()
                .ok_or("G14 bed modal did not reopen")?;
            let dialog = visible
                .panel
                .active
                .as_ref()
                .ok_or("G14 reopened modal has no descriptor")?;
            assert_ne!(dialog.id, answer.dialog_id);
            let choice = dialog
                .choices
                .iter()
                .find(|(_, label)| label == "Magic Level and Shielding")
                .ok_or("G14 Magic Level choice missing")?;
            assert_eq!(choice.0, 6);
            let button_id =
                ui::keyboard_button(&visible.panel, false).ok_or("G14 Enter has no control")?;
            let selection = Answer {
                dialog_id: dialog.id,
                button_id,
                choice_id: Some(choice.0),
            };
            assert!(link.server_modal_submit(visible.revision, selection, Entry::default()));
            assert_eq!(driver.poll(&mut replay).await?, Some(Completion::LoggedOut));
            assert!(!link.server_modal_active());
            assert!(replay.exchanges.is_empty());
            Ok(())
        })
}
