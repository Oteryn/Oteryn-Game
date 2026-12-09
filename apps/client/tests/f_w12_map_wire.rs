use oteryn_client::combat_input::{CombatCommand, CombatReport};
use oteryn_client::play::{PlayLink, Stepper, SubmissionStamp, play_channel, run_session};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_client_ui::cyclopedia_map::Intent;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_session::{
    ExchangeProgress, GatedCommandResult, LogoutResult, SessionError, SessionEvent, StepDirection,
    StepOutcome,
};
use std::{collections::VecDeque, time::Duration};

type TestResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

struct Exchange {
    kind: u32,
    intent: &'static [u8],
    payload: &'static [u8],
}

struct WirePeer {
    exchanges: VecDeque<Exchange>,
    next: u64,
}

impl Stepper for WirePeer {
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
        let id = self.next;
        self.next += 1;
        assert!(progress.fixture_first_write(command.kind, id));
        Ok(GatedCommandResult {
            command_id: id,
            server_sequence: id,
            status: CommandStatus::Accepted,
            payload: recorded.payload.to_vec(),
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

// Fixed protocol payloads for initial discovery, a 15-gold donation, and reset.
// Replace these draft vectors with the real dispatch CommandResult recordings.
const DISCOVERED: &[u8] = &[
    0, 2, 0, 0, 0, 0, 0, 0, 0, 1, 7, 100, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0,
];
const DONATED: &[u8] = &[
    0, 3, 0, 0, 0, 0, 0, 0, 0, 1, 7, 100, 15, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0,
];
const RESET: &[u8] = &[
    0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 50, 15, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0,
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
            payload: DISCOVERED,
        },
        Exchange {
            kind: 6178,
            intent: &[],
            payload: &[195, 0],
        },
        Exchange {
            kind: 73,
            intent: &[4, 1, 0, 0, 0, 15, 0, 0, 0],
            payload: DONATED,
        },
        Exchange {
            kind: 73,
            intent: &[2, 1, 0, 0, 0, 0, 0, 0, 0],
            payload: RESET,
        },
        Exchange {
            kind: 6178,
            intent: &[],
            payload: &[0, 0],
        },
    ]
    .into();
    let task = tokio::spawn(run_session(
        WirePeer { exchanges, next: 1 },
        commands,
        outbox,
    ));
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
