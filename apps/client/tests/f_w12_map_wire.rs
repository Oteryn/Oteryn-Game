use oteryn_client::combat_input::{CombatCommand, CombatReport};
use oteryn_client::play::{PlayLink, Stepper, SubmissionStamp, play_channel, run_session};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_client_ui::cyclopedia_map::Intent;
use oteryn_protocol_oteryn::{MessageType, decode_command_result, decode_wire_envelope};
use oteryn_session::{
    ExchangeProgress, GatedCommandResult, LogoutResult, SessionError, SessionEvent, StepDirection,
    StepOutcome,
};
use std::{collections::VecDeque, time::Duration};

type TestResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

struct Exchange {
    kind: u32,
    intent: &'static [u8],
    frame: &'static [u8],
}

struct RecordedPeer(VecDeque<Exchange>);

impl Stepper for RecordedPeer {
    fn feature_selected(&self, capability: u32) -> bool {
        capability == 57
    }

    async fn feature_exchange(
        &mut self,
        command: &FeatureCommand,
        _: Option<SubmissionStamp>,
        progress: &ExchangeProgress,
    ) -> Result<GatedCommandResult, SessionError> {
        let recorded = self
            .exchanges
            .pop_front()
            .ok_or(SessionError::SessionUnusable)?;
        assert_eq!(command.capability, 57);
        assert_eq!(
            (command.kind, command.payload.as_slice()),
            (recorded.kind, recorded.intent)
        );
        let header =
            decode_wire_envelope(recorded.frame).map_err(|_| SessionError::SessionUnusable)?;
        assert_eq!(header.message_type(), MessageType::CommandResult);
        let reply =
            decode_command_result(header.payload()).map_err(|_| SessionError::SessionUnusable)?;
        assert!(progress.fixture_first_write(command.kind, reply.command_id));
        Ok(GatedCommandResult {
            command_id: reply.command_id,
            server_sequence: header.server_sequence(),
            status: reply.status,
            payload: reply.payload.to_vec(),
        })
    }

    async fn serve(&mut self, _: Duration) -> Result<(), SessionError> {
        tokio::task::yield_now().await;
        Ok(())
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        vec![]
    }

    async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Ok(None)
    }
}

async fn settle(link: &PlayLink) -> TestResult {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let panel = link.cyclopedia_map_panel();
            if panel.selected && !panel.pending && !panel.speed_pending {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

// CommandResult frames captured by the PostgreSQL case
// discovery_speed_boundaries_change_the_routed_step_wait.
// Keep them independent of the client-side encoder.
const EXPLORATION: &[u8] = &[
    0x08, 0x08, 0x10, 0x01, 0x18, 0x05, 0x22, 0x24, 0x08, 0x05, 0x10, 0x01, 0x2a, 0x1e, 0x00, 0x03,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x07, 0x64, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
];
const SPEED: &[u8] = &[
    0x08, 0x08, 0x10, 0x01, 0x18, 0x06, 0x22, 0x08, 0x08, 0x06, 0x10, 0x01, 0x2a, 0x02, 0xc3, 0x00,
];
const DONATION: &[u8] = &[
    0x08, 0x08, 0x10, 0x01, 0x18, 0x07, 0x22, 0x24, 0x08, 0x07, 0x10, 0x01, 0x2a, 0x1e, 0x00, 0x04,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x07, 0x64, 0x0f, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
];
const RESET: &[u8] = &[
    0x08, 0x08, 0x10, 0x01, 0x18, 0x09, 0x22, 0x24, 0x08, 0x08, 0x10, 0x01, 0x2a, 0x1e, 0x00, 0x05,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x32, 0x0f, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
];
const RESET_SPEED: &[u8] = &[
    0x08, 0x08, 0x10, 0x01, 0x18, 0x0a, 0x22, 0x08, 0x08, 0x09, 0x10, 0x01, 0x2a, 0x02, 0x00, 0x00,
];

#[test]
fn discovery_donation_and_reset_frames_update_the_map_panel() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(replay())
        })?
        .join()
        .map_err(|_| "W12 map panel test panicked")?
}

async fn replay() -> TestResult {
    let (link, commands, outbox) = play_channel();
    let exchanges = [
        Exchange {
            kind: 72,
            intent: &[],
            frame: EXPLORATION,
        },
        Exchange {
            kind: 6178,
            intent: &[],
            frame: SPEED,
        },
        Exchange {
            kind: 73,
            intent: &[4, 1, 0, 0, 0, 15, 0, 0, 0],
            frame: DONATION,
        },
        Exchange {
            kind: 73,
            intent: &[2, 1, 0, 0, 0, 0, 0, 0, 0],
            frame: RESET,
        },
        Exchange {
            kind: 6178,
            intent: &[],
            frame: RESET_SPEED,
        },
    ]
    .into();
    let task = tokio::spawn(run_session(RecordedPeer(exchanges), commands, outbox));
    settle(&link).await?;

    link.cyclopedia_map_request(Intent::Query);
    settle(&link).await?;
    let panel = link.cyclopedia_map_panel();
    let map = panel.map.ok_or("discovery state")?;
    assert_eq!(
        (
            map.discovered,
            map.found,
            map.area_percent,
            map.pool,
            map.epoch
        ),
        (true, 7, 100, 0, 0)
    );
    assert_eq!(panel.speed_bonus, Some(195));

    link.cyclopedia_map_edit(0, "15".into());
    link.cyclopedia_map_request(Intent::Donate);
    settle(&link).await?;
    let map = link.cyclopedia_map_panel().map.ok_or("donation state")?;
    assert_eq!(
        (map.discovered, map.area_percent, map.pool, map.epoch),
        (true, 100, 15, 0)
    );

    link.cyclopedia_map_request(Intent::Shuffle);
    settle(&link).await?;
    let panel = link.cyclopedia_map_panel();
    let map = panel.map.ok_or("reset state")?;
    assert_eq!(
        (
            map.discovered,
            map.found,
            map.area_percent,
            map.pool,
            map.epoch
        ),
        (false, 0, 50, 15, 0)
    );
    assert_eq!(panel.speed_bonus, Some(0));
    drop(link);
    tokio::time::timeout(Duration::from_secs(3), task).await??;
    Ok(())
}
