use super::*;
use crate::{
    combat_input::{CombatCommand, CombatReport},
    play::{Stepper, run_session},
};
use oteryn_session::{
    LogoutResult, NpcIntentDisposition, SessionError, StepDirection, StepOutcome,
};
use std::time::Duration;

struct Peer {
    replies: std::collections::VecDeque<NpcIntentDisposition>,
    trades: tokio::sync::mpsc::UnboundedSender<npc_service::NpcTradeIntent>,
}

impl Stepper for Peer {
    fn feature_selected(&self, capability: u32) -> bool {
        capability == 3
    }

    fn npc_shop_selected(&self) -> bool {
        true
    }

    async fn npc_trade(
        &mut self,
        intent: &npc_service::NpcTradeIntent,
    ) -> std::result::Result<NpcIntentDisposition, SessionError> {
        self.trades
            .send(*intent)
            .map_err(|_| SessionError::SessionUnusable)?;
        self.replies
            .pop_front()
            .ok_or(SessionError::SessionUnusable)
    }

    async fn npc_talk(
        &mut self,
        _: &npc_service::NpcTalkIntent,
    ) -> std::result::Result<NpcIntentDisposition, SessionError> {
        Ok(NpcIntentDisposition::Ok)
    }

    async fn serve(&mut self, duration: Duration) -> std::result::Result<(), SessionError> {
        tokio::time::sleep(duration).await;
        Ok(())
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        Vec::new()
    }

    async fn step(&mut self, _: StepDirection) -> std::result::Result<StepOutcome, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn combat(
        &mut self,
        _: CombatCommand,
    ) -> std::result::Result<CombatReport, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn logout(&mut self) -> std::result::Result<Option<LogoutResult>, SessionError> {
        Ok(None)
    }
}

#[test]
fn npc_shop_native_trade_renders_every_server_disposition() -> Result {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || run().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "NPC trade test thread failed")??;
    Ok(())
}

fn run() -> Result {
    let (host, commands, outbox) = fixture()?;
    let mut app = open_trade(host)?;
    let buy = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(entity, action)| matches!(action.kind, Kind::Trade).then_some(entity))
        .ok_or("Buy action missing")?;
    let status = app
        .world()
        .resource::<State>()
        .widgets
        .ok_or("shop widgets")?
        .status;
    let labels = [
        "Completed",
        "NPC shop refused: not in range\nTrade refused: Move closer to the NPC",
        "NPC shop refused: no open conversation\nTrade refused: Start a conversation with the NPC first",
        "NPC shop refused: rate limited\nTrade refused: Too many requests. Wait a moment and try again",
        "NPC shop refused: stale catalogue or price\nThe shop quote changed. Check the new price before trading",
        "NPC shop request rejected\nTrade refused: The NPC could not complete the request",
        "Insufficient funds",
        "Trade refused: insufficient backpack space or carrying capacity",
    ];
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let (trades, mut received) = tokio::sync::mpsc::unbounded_channel();
        let peer = Peer {
            replies: NpcIntentDisposition::ALL.into(),
            trades,
        };
        let task = tokio::spawn(run_session(peer, commands, outbox.clone()));
        for label in labels {
            // A previously displayed Look/Sell All result must never mask a trade result.
            outbox.bevy_npc_sale_accepted();
            app.world_mut().trigger(Activate { entity: buy });
            let intent = tokio::time::timeout(Duration::from_secs(3), received.recv())
                .await?
                .ok_or("native trade missing")?;
            assert_eq!(intent.quantity, 1);
            assert_eq!(intent.catalogue_revision, 7);
            assert_eq!(intent.expected_unit_price, 12);
            tokio::time::timeout(Duration::from_secs(3), async {
                while app
                    .world()
                    .non_send::<HostOwner>()
                    .play
                    .as_ref()
                    .is_some_and(|play| play.link.npc_shop_panel().live.pending)
                {
                    tokio::task::yield_now().await;
                }
            })
            .await?;
            app.update();
            assert_eq!(
                app.world()
                    .get::<Text>(status)
                    .ok_or("trade status missing")?
                    .0,
                label
            );
        }
        task.abort();
        Ok(())
    })
}
