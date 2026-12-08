use super::*;
use crate::{
    combat_input::{CombatCommand, CombatReport},
    play::{Stepper, run_session},
};
use oteryn_client_runtime::npc_shop::{
    NpcShopCommand, NpcShopResponse,
    npc_shop::{NpcShopAction, NpcShopResult},
};
use oteryn_session::{
    LogoutResult, NpcIntentDisposition, SessionError, StepDirection, StepOutcome,
};
use std::time::Duration;

struct Peer {
    replies: std::collections::VecDeque<NpcIntentDisposition>,
    shop: Option<(NpcShopAction, tokio::sync::oneshot::Sender<()>)>,
    trades: tokio::sync::mpsc::UnboundedSender<npc_service::NpcTradeIntent>,
    refresh: Option<npc_service::NpcTradeWindow>,
    events: Vec<SessionEvent>,
    refresh_delivered: bool,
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

    async fn npc_shop(
        &mut self,
        command: &NpcShopCommand,
    ) -> std::result::Result<NpcShopResponse, SessionError> {
        assert_eq!(
            Some(command.0.action),
            self.shop.as_ref().map(|(action, _)| *action)
        );
        Ok(NpcShopResponse {
            status: oteryn_session::CommandStatus::Accepted,
            result: Some(NpcShopResult::refused(NpcIntentDisposition::Stale)),
        })
    }

    async fn npc_talk(
        &mut self,
        intent: &npc_service::NpcTalkIntent,
    ) -> std::result::Result<NpcIntentDisposition, SessionError> {
        if let Some((_, refreshed)) = self.shop.take() {
            assert_eq!(intent.text, "trade");
            refreshed
                .send(())
                .map_err(|_| SessionError::SessionUnusable)?;
            return Ok(NpcIntentDisposition::NotInRange);
        }
        if let Some(value) = self.refresh.take() {
            assert_eq!(intent.text, "trade");
            self.refresh_delivered = false;
            self.events.push(SessionEvent::NpcTradeWindow(AppliedDelta {
                server_sequence: 8,
                base_revision: 7,
                new_revision: 8,
                value,
            }));
        }
        Ok(NpcIntentDisposition::Ok)
    }

    async fn serve(&mut self, duration: Duration) -> std::result::Result<(), SessionError> {
        tokio::time::sleep(duration).await;
        self.refresh_delivered = true;
        Ok(())
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        if self.refresh_delivered {
            std::mem::take(&mut self.events)
        } else {
            Vec::new()
        }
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
    let refresh = host
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .npc_shop_panel()
        .live
        .window;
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
            shop: None,
            trades,
            refresh: Some(refresh),
            events: Vec::new(),
            refresh_delivered: false,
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

#[test]
fn npc_shop_stale_actions_render_quote_refresh_refusal() -> Result {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| run_stale_actions().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "NPC quote refresh test thread failed")??;
    Ok(())
}

fn run_stale_actions() -> Result {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        for action in [NpcShopAction::Look, NpcShopAction::SellAll] {
            let (host, commands, outbox) = fixture()?;
            let mut window = host
                .play
                .as_ref()
                .ok_or("play")?
                .link
                .npc_shop_panel()
                .live
                .window;
            window.offers[0].side = NpcTradeSide::Sell;
            window.offers[0].count = 1;
            outbox.push(vec![
                SessionEvent::NpcTradeWindow(AppliedDelta {
                    server_sequence: 8,
                    base_revision: 7,
                    new_revision: 8,
                    value: window,
                }),
                SessionEvent::Inventory(AppliedDelta {
                    server_sequence: 9,
                    base_revision: 0,
                    new_revision: 1,
                    value: oteryn_session::CharacterInventory {
                        entries: vec![oteryn_session::ItemEntry {
                            appearance_id: 0,
                            handle: 6.try_into()?,
                            item_definition_ref: 42.try_into()?,
                            count: 1.try_into()?,
                            sub_type: 0,
                        }],
                        ..default()
                    },
                }),
            ]);
            let mut app = open_trade(host)?;
            let control = app
                .world_mut()
                .query::<(Entity, &Action)>()
                .iter(app.world())
                .find_map(|(entity, button)| {
                    matches!(
                        (action, button.kind),
                        (NpcShopAction::Look, Kind::Look) | (NpcShopAction::SellAll, Kind::SellAll)
                    )
                    .then_some(entity)
                })
                .ok_or("shop action")?;
            let status = app
                .world()
                .resource::<State>()
                .widgets
                .ok_or("shop widgets")?
                .status;
            app.world_mut().trigger(Activate { entity: control });
            let (refreshed, received) = tokio::sync::oneshot::channel();
            let (trades, _) = tokio::sync::mpsc::unbounded_channel();
            let peer = Peer {
                replies: Default::default(),
                shop: Some((action, refreshed)),
                trades,
                refresh: None,
                events: Vec::new(),
                refresh_delivered: false,
            };
            let task = tokio::spawn(run_session(peer, commands, outbox));
            tokio::time::timeout(Duration::from_secs(3), received).await??;
            app.update();
            let text = &app.world().get::<Text>(status).ok_or("shop status")?.0;
            assert!(
                text.contains("Quote refresh refused: Move closer to the NPC"),
                "{action:?}: {text}"
            );
            task.abort();
        }
        Ok(())
    })
}
