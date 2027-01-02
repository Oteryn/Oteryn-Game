use super::*;
use crate::{
    combat_input::{CombatCommand, CombatReport},
    play::{Stepper, run_session},
};
use oteryn_client_runtime::npc_shop::{
    NpcShopCommand, NpcShopResponse,
    npc_shop::{NpcShopAction, NpcShopResult},
    resources::ResourceBalances,
};
use oteryn_session::{
    CharacterInventory, CommandStatus, LogoutResult, NpcIntentDisposition, SessionError,
    StepDirection, StepOutcome,
};
use std::{
    future::Future,
    pin::pin,
    task::{Context, Waker},
    time::Duration,
};
use tokio::sync::{mpsc, oneshot};

struct Peer {
    disposition: NpcIntentDisposition,
    pause: Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>,
    received: mpsc::UnboundedSender<u64>,
    refreshed: Vec<SessionEvent>,
    events: Vec<SessionEvent>,
    inventory: CharacterInventory,
}

impl Peer {
    fn reply(&self, revision: u64) -> std::result::Result<NpcIntentDisposition, SessionError> {
        self.received
            .send(revision)
            .map_err(|_| SessionError::SessionUnusable)?;
        Ok(if self.pause.is_some() {
            self.disposition
        } else {
            NpcIntentDisposition::Rejected
        })
    }

    async fn refresh(&mut self) -> std::result::Result<(), SessionError> {
        if let Some((entered, resume)) = self.pause.take() {
            entered
                .send(())
                .map_err(|_| SessionError::SessionUnusable)?;
            resume.await.map_err(|_| SessionError::SessionUnusable)?;
            self.events = std::mem::take(&mut self.refreshed);
            for event in &self.events {
                if let SessionEvent::Inventory(delta) = event {
                    self.inventory = delta.value.clone();
                }
            }
        }
        Ok(())
    }
}

impl Stepper for Peer {
    fn npc_shop_selected(&self) -> bool {
        true
    }

    fn feature_selected(&self, capability: u32) -> bool {
        capability == 3 || capability == 272 && self.disposition != NpcIntentDisposition::Stale
    }

    fn npc_inventory(&self) -> Option<CharacterInventory> {
        Some(self.inventory.clone())
    }

    async fn npc_trade(
        &mut self,
        intent: &npc_service::NpcTradeIntent,
    ) -> std::result::Result<NpcIntentDisposition, SessionError> {
        self.reply(intent.catalogue_revision)
    }

    async fn npc_shop(
        &mut self,
        command: &NpcShopCommand,
    ) -> std::result::Result<NpcShopResponse, SessionError> {
        let disposition = self.reply(command.0.catalogue_revision)?;
        Ok(NpcShopResponse {
            status: CommandStatus::Accepted,
            result: Some(if disposition == NpcIntentDisposition::Ok {
                assert_eq!(command.0.action, NpcShopAction::SellAll);
                NpcShopResult {
                    disposition,
                    look_text: String::new(),
                    sold_units: 1,
                    total_gold_units: 12,
                }
            } else {
                NpcShopResult::refused(disposition)
            }),
        })
    }

    async fn npc_talk(
        &mut self,
        intent: &npc_service::NpcTalkIntent,
    ) -> std::result::Result<NpcIntentDisposition, SessionError> {
        assert_eq!(intent.text, "trade");
        self.refresh().await?;
        Ok(NpcIntentDisposition::Ok)
    }

    async fn npc_resources(
        &mut self,
    ) -> std::result::Result<Option<ResourceBalances>, SessionError> {
        self.refresh().await?;
        Ok(Some(ResourceBalances {
            carried_gold: 120,
            ..default()
        }))
    }

    async fn serve(&mut self, _: Duration) -> std::result::Result<(), SessionError> {
        tokio::task::yield_now().await;
        Ok(())
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        std::mem::take(&mut self.events)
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

fn press(app: &mut App, matches: impl Fn(Kind) -> bool) -> Result {
    let button = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(entity, action)| matches(action.kind).then_some(entity))
        .ok_or("missing NPC shop button")?;
    app.world_mut().trigger(Activate { entity: button });
    app.update();
    Ok(())
}

fn check(side: NpcTradeSide, action: Kind, disposition: NpcIntentDisposition) -> Result {
    let (host, commands, outbox) = fixture()?;
    let link = &host.play.as_ref().ok_or("play")?.link;
    let mut window = link.npc_shop_panel().live.window;
    window.offers[0].side = side;
    window.offers[0].count = 1;
    let catalogue = |revision, mut window: npc_service::NpcTradeWindow| {
        window.open = window.open.map(|(npc, _)| (npc, revision));
        SessionEvent::NpcTradeWindow(AppliedDelta {
            server_sequence: revision,
            base_revision: revision - 1,
            new_revision: revision,
            value: window,
        })
    };
    let inventory = CharacterInventory {
        entries: vec![oteryn_session::ItemEntry {
            appearance_id: 0,
            handle: 6.try_into()?,
            item_definition_ref: 42.try_into()?,
            count: 2.try_into()?,
            sub_type: 0,
        }],
        ..default()
    };
    let stock = |revision, value| {
        SessionEvent::Inventory(AppliedDelta {
            server_sequence: revision,
            base_revision: revision - 1,
            new_revision: revision,
            value,
        })
    };
    outbox.push(vec![
        catalogue(7, window.clone()),
        stock(7, inventory.clone()),
    ]);
    let stale = disposition == NpcIntentDisposition::Stale;
    let refreshed = if stale {
        window.offers[0].unit_price = 15;
        vec![catalogue(8, window)]
    } else {
        let mut updated = inventory.clone();
        updated.entries[0].count = 1.try_into()?;
        vec![stock(8, updated)]
    };
    let mut app = open_trade(host)?;
    let (entered, mut entered_rx) = oneshot::channel();
    let (resume, resume_rx) = oneshot::channel();
    let (received, mut received_rx) = mpsc::unbounded_channel();
    let peer = Peer {
        disposition,
        pause: Some((entered, resume_rx)),
        received,
        refreshed,
        events: Vec::new(),
        inventory,
    };
    let mut session = pin!(run_session(peer, commands, outbox));
    let mut cx = Context::from_waker(Waker::noop());
    let press_action = |app: &mut App| {
        press(app, |kind| {
            matches!(
                (action, kind),
                (Kind::Trade, Kind::Trade)
                    | (Kind::Look, Kind::Look)
                    | (Kind::SellAll, Kind::SellAll)
            )
        })
    };

    press_action(&mut app)?;
    assert!(session.as_mut().poll(&mut cx).is_pending());
    assert_eq!(received_rx.try_recv()?, 7);
    entered_rx.try_recv()?;

    press_action(&mut app)?;
    resume.send(()).map_err(|()| "peer dropped follow-up")?;
    assert!(session.as_mut().poll(&mut cx).is_pending());
    assert_eq!(
        received_rx.try_recv(),
        Err(mpsc::error::TryRecvError::Empty),
        "a second activation reached the session before the refresh completed"
    );

    let panel = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .npc_shop_panel();
    assert!(!panel.pending && !panel.live.pending);
    if stale {
        assert_eq!(panel.live.quotes()[0].revision, 8);
        app.update();
        press(&mut app, |kind| matches!(kind, Kind::Select(_)))?;
    } else {
        assert_eq!(panel.live.owned(42), 1);
        assert_eq!(
            panel.live.balances.map(|balance| balance.carried_gold),
            Some(120)
        );
        // A frame ends the answered Sell All.
        app.update();
    }
    press_action(&mut app)?;
    assert!(session.as_mut().poll(&mut cx).is_pending());
    assert_eq!(received_rx.try_recv()?, if stale { 8 } else { 7 });
    Ok(())
}

fn on_test_thread(test: impl FnOnce() -> Result + Send + 'static) -> Result {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?;
            runtime.block_on(async { test().map_err(|error| error.to_string()) })
        })?
        .join()
        .map_err(|_| "NPC shop follow-up test thread failed")??;
    Ok(())
}

#[test]
fn npc_trade_blocks_buy_and_sell_during_stale_quote_refresh() -> Result {
    on_test_thread(|| {
        for side in [NpcTradeSide::Buy, NpcTradeSide::Sell] {
            check(side, Kind::Trade, NpcIntentDisposition::Stale)?;
        }
        Ok(())
    })
}

#[test]
fn npc_shop_blocks_look_and_sell_all_during_stale_quote_refresh() -> Result {
    on_test_thread(|| {
        for action in [Kind::Look, Kind::SellAll] {
            check(NpcTradeSide::Sell, action, NpcIntentDisposition::Stale)?;
        }
        Ok(())
    })
}

#[test]
fn npc_shop_blocks_buy_sell_and_sell_all_until_balances_are_published() -> Result {
    on_test_thread(|| {
        for (side, action) in [
            (NpcTradeSide::Buy, Kind::Trade),
            (NpcTradeSide::Sell, Kind::Trade),
            (NpcTradeSide::Sell, Kind::SellAll),
        ] {
            check(side, action, NpcIntentDisposition::Ok)?;
        }
        Ok(())
    })
}

#[test]
fn npc_shop_bulk_continuation_waits_for_the_refused_sale_balance_read() -> Result {
    on_test_thread(|| {
        let (host, commands, outbox) = fixture()?;
        let link = &host.play.as_ref().ok_or("play")?.link;
        let mut window = link.npc_shop_panel().live.window;
        window.offers = [42, 43]
            .map(|item| npc_service::NpcOffer {
                item_definition_ref: item,
                side: NpcTradeSide::Sell,
                count: 1,
                unit_price: 12,
            })
            .into();
        let mut entries = Vec::new();
        for id in [42_u32, 43] {
            entries.push(oteryn_session::ItemEntry {
                appearance_id: 0,
                handle: u64::from(id).try_into()?,
                item_definition_ref: id.try_into()?,
                count: 1.try_into()?,
                sub_type: 0,
            });
        }
        let inventory = CharacterInventory {
            entries,
            ..default()
        };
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
                value: inventory.clone(),
            }),
        ]);
        let mut app = open_trade(host)?;
        let (entered, mut entered_rx) = oneshot::channel();
        let (resume, resume_rx) = oneshot::channel();
        let (received, mut received_rx) = mpsc::unbounded_channel();
        let peer = Peer {
            disposition: NpcIntentDisposition::Rejected,
            pause: Some((entered, resume_rx)),
            received,
            refreshed: Vec::new(),
            events: Vec::new(),
            inventory,
        };
        let mut session = pin!(run_session(peer, commands, outbox));
        let mut cx = Context::from_waker(Waker::noop());
        press(&mut app, |kind| matches!(kind, Kind::SellAll))?;
        assert!(session.as_mut().poll(&mut cx).is_pending());
        assert_eq!(received_rx.try_recv()?, 7);
        entered_rx.try_recv()?;
        app.update();
        resume.send(()).map_err(|()| "peer dropped balance read")?;
        assert!(session.as_mut().poll(&mut cx).is_pending());
        assert!(
            matches!(
                received_rx.try_recv(),
                Err(mpsc::error::TryRecvError::Empty)
            ),
            "bulk continuation was enqueued during the first sale's balance read"
        );
        app.update();
        assert!(session.as_mut().poll(&mut cx).is_pending());
        assert_eq!(received_rx.try_recv()?, 7);
        Ok(())
    })
}

#[test]
fn npc_shop_clipboard_completion_cannot_replay_during_the_balance_read() -> Result {
    use std::sync::{Arc, Mutex};
    on_test_thread(|| {
        let (mut app, amount, buy, commands, outbox) = super::text_tests::editor_app()?;
        let (entered, mut entered_rx) = oneshot::channel();
        let (resume, resume_rx) = oneshot::channel();
        let (received, mut received_rx) = mpsc::unbounded_channel();
        let peer = Peer {
            disposition: NpcIntentDisposition::Ok,
            pause: Some((entered, resume_rx)),
            received,
            refreshed: Vec::new(),
            events: Vec::new(),
            inventory: CharacterInventory::default(),
        };
        let mut session = pin!(run_session(peer, commands, outbox));
        let mut cx = Context::from_waker(Waker::noop());
        app.world_mut().trigger(Activate { entity: buy });
        assert!(session.as_mut().poll(&mut cx).is_pending());
        assert_eq!(received_rx.try_recv()?, 7);
        entered_rx.try_recv()?;
        let clipboard = Arc::new(Mutex::new(None));
        app.world_mut()
            .get_mut::<EditableText>(amount)
            .ok_or("amount")?
            .pending_paste = Some(bevy::clipboard::ClipboardRead::Pending(Arc::clone(
            &clipboard,
        )));
        app.world_mut().trigger(Activate { entity: buy });
        app.update();
        *clipboard.lock().map_err(|_| "clipboard lock")? = Some(Ok("2".into()));
        app.update();
        resume.send(()).map_err(|()| "peer dropped balance read")?;
        assert!(session.as_mut().poll(&mut cx).is_pending());
        assert!(
            matches!(
                received_rx.try_recv(),
                Err(mpsc::error::TryRecvError::Empty)
            ),
            "a deferred clipboard activation reached the session while the balance read was pending"
        );
        Ok(())
    })
}
