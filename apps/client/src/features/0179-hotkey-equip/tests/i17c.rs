use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{Stepper, play_channel, run_session};
use oteryn_client_runtime::server_mechanic::{ServerMechanicCommand, ServerMechanicResponse};
use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
use oteryn_session::{
    CommandStatus, ItemMoveOutcome, LogoutResult, SessionError, SessionEvent, StepDirection,
    StepOutcome,
};
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

#[derive(serde::Deserialize)]
struct Receipt {
    definition: u32,
    tiered: bool,
    request: Vec<u8>,
    command_id: u64,
    server_sequence: u64,
    status: u32,
    response: Vec<u8>,
    outcome: String,
}

struct ReplayPeer {
    items: Vec<u32>,
    tiered: bool,
    receipts: VecDeque<Receipt>,
    dispatched: Arc<AtomicUsize>,
}

impl Stepper for ReplayPeer {
    fn hotkey_equip_items(&self) -> Vec<u32> {
        self.items.clone()
    }

    fn server_mechanic_selected(&self, capability: u32) -> bool {
        capability == 179
    }

    fn feature_selected(&self, capability: u32) -> bool {
        capability == oteryn_session::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_UPGRADE_TIER_V1
            && self.tiered
    }

    async fn server_mechanic(
        &mut self,
        command: &ServerMechanicCommand,
    ) -> Result<ServerMechanicResponse, SessionError> {
        let receipt = self
            .receipts
            .pop_front()
            .ok_or(SessionError::SessionUnusable)?;
        if (command.capability, command.command_type) != (179, 348)
            || command.payload != receipt.request
        {
            return Err(SessionError::SessionUnusable);
        }
        self.dispatched.fetch_add(1, Ordering::Release);
        Ok(ServerMechanicResponse {
            command_id: receipt.command_id,
            status: CommandStatus::Accepted,
            server_sequence: receipt.server_sequence,
            payload: receipt.response,
        })
    }

    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        tokio::time::sleep(duration).await;
        Ok(())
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

#[test]
#[ignore = "requires a fresh live I17c receipt capture"]
fn replays_i17c_native_hotkeys_from_live_capture() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::var_os("OTERYN_I17C_CAPTURE").ok_or("missing live I17c capture")?;
    let receipts: Vec<Receipt> = serde_json::from_slice(&std::fs::read(path)?)?;
    assert_eq!(receipts.len(), 10);
    let tiered = receipts[0].tiered;
    let mut previous = (0, 0);
    let mut inputs = Vec::new();
    for receipt in &receipts {
        assert!(receipt.command_id > previous.0 && receipt.server_sequence > previous.1);
        previous = (receipt.command_id, receipt.server_sequence);
        assert_eq!(receipt.status, CommandStatus::Accepted as u32);
        assert_eq!(receipt.tiered, tiered);
        let expected = match receipt.outcome.as_str() {
            "Moved" => ItemMoveOutcome::Moved,
            "SlotMismatch" => ItemMoveOutcome::SlotMismatch,
            "NoRoom" => ItemMoveOutcome::NoRoom,
            _ => return Err("unknown expected outcome".into()),
        };
        inputs.push((receipt.definition, expected));
    }
    let dispatched = Arc::new(AtomicUsize::new(0));
    let peer = ReplayPeer {
        items: inputs.iter().map(|(definition, _)| *definition).collect(),
        tiered,
        receipts: receipts.into(),
        dispatched: Arc::clone(&dispatched),
    };
    let (link, commands, outbox) = play_channel();
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    runtime.spawn(run_session(peer, commands, outbox))?;
    let key = |code| -> Result<NormalizedInputEvent, Box<dyn std::error::Error>> {
        Ok(NormalizedInputEvent::Key {
            code: KeyCode::new(code)?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::NONE,
            repeat: false,
        })
    };
    let event = key(58)?;
    let wrong_key = key(59)?;
    for (index, (definition, outcome)) in inputs.into_iter().enumerate() {
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while !link.hotkey_equip_panel().items.contains(&definition) {
            if std::time::Instant::now() >= deadline {
                return Err("native session did not publish bindable items".into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(link.hotkey_equip_assign(0, definition));
        assert!(!link.hotkey_equip_input(std::slice::from_ref(&wrong_key)));
        assert!(!link.hotkey_equip_panel().pending);
        assert!(link.hotkey_equip_input(std::slice::from_ref(&event)));
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        loop {
            let panel = link.hotkey_equip_panel();
            if !panel.pending && dispatched.load(Ordering::Acquire) == index + 1 {
                assert_eq!(panel.outcome, Some(outcome));
                assert!(panel.feedback.is_none());
                break;
            }
            if std::time::Instant::now() >= deadline {
                return Err(format!(
                    "native replay step {} definition {definition}: expected {outcome:?}, dispatched={}, panel={panel:?}",
                    index + 1, dispatched.load(Ordering::Acquire),
                ).into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    Ok(())
}
