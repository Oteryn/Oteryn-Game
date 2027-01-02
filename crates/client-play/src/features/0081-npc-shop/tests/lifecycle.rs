use super::*;
use crate::{
    combat_input::PlayCommand,
    play::{Outbox, PlayLink},
};
use oteryn_client_runtime::npc_shop::resources::ResourceBalances;
use oteryn_session::{AppliedDelta, npc_service};
use std::{
    future::Future,
    pin::pin,
    task::{Context, Waker},
};
use tokio::sync::{mpsc, oneshot};

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct ShopPeer {
    reply: NpcIntentDisposition,
    refresh: NpcIntentDisposition,
    balances: Option<oneshot::Receiver<Result<(), SessionError>>>,
    late_window: Option<oneshot::Receiver<SessionEvent>>,
    events: Vec<SessionEvent>,
    calls: Vec<u64>,
    fail_request: bool,
    /// Purchase command ids the inventory reports; `Some` selects capability 629.
    delivered: Option<Vec<u64>>,
    /// The server sends nothing: each wait lasts as long as it may.
    idle: bool,
    inventory: Option<oteryn_session::CharacterInventory>,
}

impl Default for ShopPeer {
    fn default() -> Self {
        Self {
            reply: NpcIntentDisposition::Ok,
            refresh: NpcIntentDisposition::Ok,
            balances: None,
            late_window: None,
            events: Vec::new(),
            calls: Vec::new(),
            fail_request: false,
            delivered: None,
            idle: false,
            inventory: None,
        }
    }
}

impl Stepper for ShopPeer {
    fn npc_shop_selected(&self) -> bool {
        true
    }

    fn feature_selected(&self, capability: u32) -> bool {
        matches!(capability, 3 | npc_shop::CAPABILITY_NPC_SHOP_OPTIONS_V1)
            || capability == 272 && self.balances.is_some()
            || capability == npc_service::CAPABILITY_NPC_PURCHASE_ATTRIBUTION_V1
                && self.delivered.is_some()
    }

    fn npc_inventory(&self) -> Option<oteryn_session::CharacterInventory> {
        self.inventory.clone()
    }

    fn next_command_id(&self) -> u64 {
        40 + self.calls.len() as u64
    }

    fn take_delivered_npc_purchases(&mut self) -> Vec<u64> {
        self.delivered
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    async fn npc_trade(
        &mut self,
        intent: &npc_service::NpcTradeIntent,
    ) -> Result<NpcIntentDisposition, SessionError> {
        self.calls.push(intent.catalogue_revision);
        if self.fail_request {
            return Err(SessionError::SessionUnusable);
        }
        Ok(self.reply)
    }

    async fn npc_shop(
        &mut self,
        command: &NpcShopCommand,
    ) -> Result<NpcShopResponse, SessionError> {
        self.calls.push(command.0.catalogue_revision);
        if self.fail_request {
            return Err(SessionError::SessionUnusable);
        }
        let result = match (self.reply, command.0.action) {
            (NpcIntentDisposition::Ok, npc_shop::NpcShopAction::Look) => npc_shop::NpcShopResult {
                disposition: self.reply,
                look_text: "A polished shield".into(),
                sold_units: 0,
                total_gold_units: 0,
            },
            (NpcIntentDisposition::Ok, npc_shop::NpcShopAction::SellAll) => {
                npc_shop::NpcShopResult {
                    disposition: self.reply,
                    look_text: String::new(),
                    sold_units: 1,
                    total_gold_units: 12,
                }
            }
            (disposition, _) => npc_shop::NpcShopResult::refused(disposition),
        };
        Ok(NpcShopResponse {
            status: CommandStatus::Accepted,
            result: Some(result),
        })
    }

    async fn feature(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
    ) -> Result<oteryn_session::GatedCommandResult, SessionError> {
        let payload = match command.kind {
            npc_service::COMMAND_TYPE_NPC_TRADE_INTENT => {
                let (intent, packed) =
                    npc_service::decode_npc_trade_intent_for(&command.payload, true)
                        .map_err(|_| SessionError::SessionUnusable)?;
                assert!(packed);
                npc_service::encode_npc_intent_result(self.npc_trade(&intent).await?)
            }
            npc_shop::COMMAND_TYPE_NPC_SHOP => {
                let (intent, equipped) =
                    npc_shop::decode_npc_shop_intent_for(&command.payload, true)
                        .map_err(|_| SessionError::SessionUnusable)?;
                assert!(equipped);
                let reply = self.npc_shop(&NpcShopCommand(intent)).await?;
                let result = reply.result.ok_or(SessionError::SessionUnusable)?;
                npc_shop::encode_npc_shop_result(&result)
                    .map_err(|_| SessionError::SessionUnusable)?
            }
            _ => return Err(SessionError::SessionUnusable),
        };
        Ok(oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload,
        })
    }

    async fn npc_talk(
        &mut self,
        intent: &npc_service::NpcTalkIntent,
    ) -> Result<NpcIntentDisposition, SessionError> {
        assert_eq!(intent.text, "trade");
        Ok(self.refresh)
    }

    async fn npc_resources(&mut self) -> Result<Option<ResourceBalances>, SessionError> {
        if let Some(reply) = self.balances.take() {
            reply.await.map_err(|_| SessionError::SessionUnusable)??;
        }
        Ok(Some(ResourceBalances {
            carried_gold: 120,
            ..Default::default()
        }))
    }

    async fn serve(&mut self, wait: Duration) -> Result<(), SessionError> {
        if self.idle {
            tokio::time::sleep(wait).await;
        }
        if let Some(window) = self.late_window.take() {
            self.events
                .push(window.await.map_err(|_| SessionError::SessionUnusable)?);
        }
        Ok(())
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        std::mem::take(&mut self.events)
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

pub(super) fn catalogue(revision: u64) -> SessionEvent {
    SessionEvent::NpcTradeWindow(AppliedDelta {
        server_sequence: revision + 1,
        base_revision: revision,
        new_revision: revision + 1,
        value: npc_service::NpcTradeWindow {
            open: Some((offer().npc_actor, revision)),
            offers: [NpcTradeSide::Sell, NpcTradeSide::Buy]
                .into_iter()
                .map(|side| npc_service::NpcOffer {
                    item_definition_ref: 42,
                    side,
                    count: 1,
                    unit_price: 12,
                })
                .collect(),
            details: Vec::new(),
        },
    })
}

fn setup(peer: &ShopPeer) -> (PlayLink, mpsc::UnboundedReceiver<PlayCommand>, Outbox) {
    let (link, commands, outbox) = play_channel();
    outbox.npc_shop_initialize(peer);
    outbox.push(vec![catalogue(7)]);
    (link, commands, outbox)
}

#[derive(Clone, Copy)]
enum Entry {
    Trade,
    Look,
    SellAll,
    RawLook,
    RawSellAll,
    PackedBuy,
    EquippedSellAll,
}

impl Entry {
    const ALL: [Self; 7] = [
        Self::Trade,
        Self::Look,
        Self::SellAll,
        Self::RawLook,
        Self::RawSellAll,
        Self::PackedBuy,
        Self::EquippedSellAll,
    ];

    fn submit(self, link: &PlayLink) {
        let shop = link.npc_shop_panel().live;
        let quote = shop.quotes()[0];
        match self {
            Self::Trade => link.npc_trade_request(quote, 1),
            Self::PackedBuy => {
                link.npc_shop_options(oteryn_client_ui::npc_shop::ShopOptions {
                    buy_in_backpacks: true,
                    ..shop.options
                });
                link.npc_trade_request(shop.quotes()[1], 1);
            }
            Self::EquippedSellAll => {
                link.npc_shop_options(oteryn_client_ui::npc_shop::ShopOptions {
                    ignore_equipped: false,
                    ..shop.options
                });
                link.npc_sell_all_request(quote);
            }
            Self::Look => link.npc_shop_look_request(quote),
            Self::SellAll => {
                link.npc_sell_all_request(quote);
            }
            Self::RawLook | Self::RawSellAll => {
                if let Some(intent) = shop.look(quote) {
                    link.npc_shop_request(if matches!(self, Self::RawLook) {
                        Intent::Look(intent)
                    } else {
                        Intent::SellAll(intent)
                    });
                }
            }
        }
    }
}

async fn run(
    outbox: &Outbox,
    peer: &mut ShopPeer,
    command: PlayCommand,
) -> Result<(), SessionError> {
    match command {
        PlayCommand::NpcTrade(intent) => outbox.npc_trade_run(peer, &intent).await,
        PlayCommand::NpcShop(command) => outbox.npc_shop_run(peer, &command).await,
        _ => Err(SessionError::SessionUnusable),
    }
}

fn is_pending(link: &PlayLink) -> bool {
    let panel = link.npc_shop_panel();
    panel.pending || panel.live.pending || panel.live.pending_pack_in_backpacks.is_some()
}

#[tokio::test]
async fn an_unsent_trade_stops_saying_pending() -> TestResult {
    let mut peer = ShopPeer::default();
    let (link, mut commands, outbox) = setup(&peer);
    Entry::Trade.submit(&link);
    assert!(is_pending(&link));
    assert_eq!(link.npc_shop_panel().live.feedback, "");
    outbox.push(vec![catalogue(8)]);
    run(&outbox, &mut peer, commands.try_recv()?).await?;
    assert!(peer.calls.is_empty());
    assert!(!is_pending(&link));
    assert_eq!(
        link.npc_shop_panel().live.feedback,
        "The shop quote changed. Check the new price before trading"
    );
    Ok(())
}

#[tokio::test]
async fn a_sale_out_of_a_closed_bag_lowers_what_can_still_be_sold() -> TestResult {
    for (entry, sold_outside, left) in [
        (Entry::Trade, false, 2),
        (Entry::Trade, true, 3),
        (Entry::SellAll, false, 2),
    ] {
        let mut peer = ShopPeer {
            inventory: Some(oteryn_session::CharacterInventory {
                entries: vec![oteryn_session::ItemEntry {
                    appearance_id: 0,
                    handle: 1.try_into()?,
                    item_definition_ref: 42.try_into()?,
                    count: 1.try_into()?,
                    sub_type: 0,
                }],
                ..Default::default()
            }),
            ..Default::default()
        };
        let (link, mut commands, outbox) = setup(&peer);
        let mut window = catalogue(8);
        if let SessionEvent::NpcTradeWindow(window) = &mut window {
            let row = npc_service::NpcQuoteDetails {
                nested_sell_units: 3,
                name: "cheese".into(),
                packed: None,
                maximum_quantity: 100,
            };
            window.value.details = vec![row.clone(), row];
        }
        outbox.push(vec![window]);
        entry.submit(&link);
        if sold_outside {
            peer.inventory = Some(Default::default());
        }
        run(&outbox, &mut peer, commands.try_recv()?).await?;
        let shop = link.npc_shop_panel().live;
        assert_eq!(shop.window.details[0].nested_sell_units, left);
        assert_eq!(shop.window.details[1].nested_sell_units, 3, "the purchase");
    }
    Ok(())
}

#[tokio::test]
async fn an_unsent_look_or_sell_all_says_why() -> TestResult {
    for entry in [Entry::Look, Entry::SellAll] {
        let mut peer = ShopPeer::default();
        let (link, mut commands, outbox) = setup(&peer);
        entry.submit(&link);
        outbox.push(vec![catalogue(8)]);
        run(&outbox, &mut peer, commands.try_recv()?).await?;
        assert!(peer.calls.is_empty());
        assert_eq!(
            link.npc_shop_panel().live.feedback,
            "The shop quote changed. Check the new price before trading"
        );
    }
    Ok(())
}

#[tokio::test]
async fn npc_shop_raw_entries_reject_retired_quote_after_terminal_reply() -> TestResult {
    for (entry, side) in [
        (Entry::RawLook, Intent::Look as fn(_) -> _),
        (Entry::RawSellAll, Intent::SellAll),
    ] {
        let mut peer = ShopPeer::default();
        let (link, mut commands, outbox) = setup(&peer);
        entry.submit(&link);
        assert!(is_pending(&link));
        run(&outbox, &mut peer, commands.try_recv()?).await?;
        assert!(!is_pending(&link));
        assert_eq!(peer.calls, [7]);
        outbox.push(vec![catalogue(8)]);
        link.npc_shop_request(side(npc_shop::NpcShopIntent {
            offer_index: 0,
            ..offer()
        }));
        assert!(
            matches!(commands.try_recv(), Err(mpsc::error::TryRecvError::Empty)),
            "raw entry accepted revision 7 after revision 8 was published"
        );
        entry.submit(&link);
        run(&outbox, &mut peer, commands.try_recv()?).await?;
        assert_eq!(peer.calls, [7, 8]);
    }
    Ok(())
}

#[tokio::test]
async fn npc_shop_stale_waits_for_late_catalogue_after_acknowledgement() -> TestResult {
    let (send, receive) = oneshot::channel();
    let mut peer = ShopPeer {
        reply: NpcIntentDisposition::Stale,
        late_window: Some(receive),
        ..Default::default()
    };
    let (link, mut commands, outbox) = setup(&peer);
    Entry::Trade.submit(&link);
    peer.events.push(catalogue(7));
    let mut action = pin!(run(&outbox, &mut peer, commands.try_recv()?));
    let poll = action
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()));
    assert!(
        poll.is_pending() && is_pending(&link),
        "a stale reply or an old window released the shop"
    );
    for entry in Entry::ALL {
        entry.submit(&link);
    }
    assert!(matches!(
        commands.try_recv(),
        Err(mpsc::error::TryRecvError::Empty)
    ));
    send.send(catalogue(8))
        .map_err(|_| "catalogue receiver dropped")?;
    action.await?;
    assert!(!is_pending(&link));
    assert_eq!(link.npc_shop_panel().live.quotes()[0].revision, 8);
    Ok(())
}

#[tokio::test]
async fn npc_shop_close_retires_queued_actions_even_if_same_catalogue_reopens() -> TestResult {
    for entry in Entry::ALL {
        let mut peer = ShopPeer::default();
        let (link, mut commands, outbox) = setup(&peer);
        entry.submit(&link);
        let retired = commands.try_recv()?;
        outbox.push(vec![SessionEvent::NpcTradeWindow(AppliedDelta {
            server_sequence: 9,
            base_revision: 8,
            new_revision: 9,
            value: Default::default(),
        })]);
        assert!(
            !is_pending(&link),
            "server close left the pending owner occupied"
        );
        outbox.push(vec![catalogue(7)]);
        entry.submit(&link);
        run(&outbox, &mut peer, retired).await?;
        assert!(
            peer.calls.is_empty(),
            "a retired queued action reached the session"
        );
        assert!(is_pending(&link));
        run(&outbox, &mut peer, commands.try_recv()?).await?;
        assert_eq!(peer.calls, [7]);
        assert!(!is_pending(&link));
        entry.submit(&link);
        let obsolete = commands.try_recv()?;
        outbox.push(vec![catalogue(8)]);
        assert!(
            is_pending(&link),
            "an open catalogue update settled a queued action"
        );
        run(&outbox, &mut peer, obsolete).await?;
        assert_eq!(
            peer.calls,
            [7],
            "an obsolete open quote reached the session"
        );
        assert!(!is_pending(&link));
        drop(commands);
        entry.submit(&link);
        assert!(
            !is_pending(&link),
            "closed command channel left a pending action"
        );
    }
    Ok(())
}

#[tokio::test]
async fn npc_trade_scope_reset_retires_packed_request() -> TestResult {
    let mut peer = ShopPeer::default();
    let (link, mut commands, outbox) = setup(&peer);
    Entry::Trade.submit(&link);
    assert_eq!(
        link.npc_shop_panel().live.pending_pack_in_backpacks,
        Some(false)
    );
    outbox.reset_unbound_scope();
    assert!(
        !is_pending(&link),
        "activity reset left the packed trade pending"
    );
    run(&outbox, &mut peer, commands.try_recv()?).await?;
    assert!(peer.calls.is_empty());
    Ok(())
}

#[tokio::test]
async fn npc_shop_follow_up_errors_release_only_their_own_action() -> TestResult {
    for reset in [false, true] {
        let (send, receive) = oneshot::channel();
        let mut peer = ShopPeer {
            balances: Some(receive),
            ..Default::default()
        };
        let (link, mut commands, outbox) = setup(&peer);
        Entry::SellAll.submit(&link);
        let mut action = pin!(run(&outbox, &mut peer, commands.try_recv()?));
        assert!(
            action
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        assert!(
            is_pending(&link),
            "Sell All released before the failing balance reply"
        );
        if reset {
            outbox.reset_unbound_scope();
            Entry::Look.submit(&link);
        }
        send.send(Err(SessionError::SessionUnusable))
            .map_err(|_| "balance receiver dropped")?;
        assert!(matches!(action.await, Err(SessionError::SessionUnusable)));
        assert_eq!(
            is_pending(&link),
            reset,
            "balance error released the wrong request"
        );
        if reset {
            assert!(matches!(commands.try_recv()?, PlayCommand::NpcShop(_)));
        }
    }
    Ok(())
}

#[tokio::test]
async fn npc_shop_refusals_publish_feedback_and_release_the_gate() -> TestResult {
    let (send, receive) = oneshot::channel();
    let mut peer = ShopPeer {
        reply: NpcIntentDisposition::Rejected,
        balances: Some(receive),
        ..Default::default()
    };
    let (link, mut commands, outbox) = setup(&peer);
    Entry::SellAll.submit(&link);
    {
        let mut action = pin!(run(&outbox, &mut peer, commands.try_recv()?));
        assert!(
            action
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        Entry::RawLook.submit(&link);
        assert!(
            matches!(commands.try_recv(), Err(mpsc::error::TryRecvError::Empty)),
            "refusal allowed a new action before its balance read completed"
        );
        send.send(Ok(())).map_err(|_| "balance receiver dropped")?;
        action.await?;
    }
    assert!(!is_pending(&link));
    assert_eq!(link.npc_shop_panel().feedback, Some("Sorry, not possible."));
    peer.reply = NpcIntentDisposition::Stale;
    peer.refresh = NpcIntentDisposition::NotInRange;
    Entry::Look.submit(&link);
    run(&outbox, &mut peer, commands.try_recv()?).await?;
    let panel = link.npc_shop_panel();
    assert!(!is_pending(&link));
    assert!(panel.live.feedback.contains("Too far away."));
    Ok(())
}

#[tokio::test]
async fn npc_shop_command_errors_rollback_every_entry() -> TestResult {
    for entry in Entry::ALL {
        let mut peer = ShopPeer {
            fail_request: true,
            ..Default::default()
        };
        let (link, mut commands, outbox) = setup(&peer);
        entry.submit(&link);
        assert!(matches!(
            run(&outbox, &mut peer, commands.try_recv()?).await,
            Err(SessionError::SessionUnusable)
        ));
        assert!(
            !is_pending(&link),
            "the exchange failed without retiring its request"
        );
        assert_eq!(peer.calls, [7]);
    }
    Ok(())
}

#[test]
fn npc_shop_names_the_purchase_each_result_and_delivery_belongs_to() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(purchase_attribution())
}

async fn purchase_attribution() -> TestResult {
    let mut peer = ShopPeer {
        delivered: Some(Vec::new()),
        ..Default::default()
    };
    let (link, mut commands, outbox) = setup(&peer);
    let line = || link.npc_shop_panel().live.purchase_text();
    let [sell, buy] = link.npc_shop_panel().live.quotes()[..] else {
        return Err("two quotes expected".into());
    };
    link.npc_trade_request(buy, 3);
    assert_eq!(line().as_deref(), Some("Buying 3 × item #42"));
    run(&outbox, &mut peer, commands.try_recv()?).await?;
    assert_eq!(line().as_deref(), Some("Bought 3 × item #42"));
    link.npc_trade_request(buy, 5);
    run(&outbox, &mut peer, commands.try_recv()?).await?;
    // Command 40 was the first purchase; its late delivery is not the second one's.
    peer.delivered = Some(vec![40]);
    outbox.npc_purchases_publish(&mut peer);
    assert_eq!(line().as_deref(), Some("Bought 5 × item #42"));
    peer.delivered = Some(vec![41]);
    outbox.npc_purchases_publish(&mut peer);
    assert_eq!(
        line().as_deref(),
        Some("Bought 5 × item #42: now in your inventory")
    );
    peer.reply = NpcIntentDisposition::InsufficientFunds;
    link.npc_trade_request(buy, 2);
    run(&outbox, &mut peer, commands.try_recv()?).await?;
    assert_eq!(line().as_deref(), Some("Not bought: 2 × item #42"));
    // A sale is no purchase, and a lost exchange leaves no claim behind.
    peer.fail_request = true;
    link.npc_trade_request(buy, 1);
    assert!(run(&outbox, &mut peer, commands.try_recv()?).await.is_err());
    assert_eq!(line(), None);
    peer.fail_request = false;
    link.npc_trade_request(sell, 1);
    run(&outbox, &mut peer, commands.try_recv()?).await?;
    assert_eq!(line(), None);

    let mut legacy = ShopPeer::default();
    let (link, mut commands, outbox) = setup(&legacy);
    link.npc_trade_request(buy, 1);
    run(&outbox, &mut legacy, commands.try_recv()?).await?;
    assert_eq!(link.npc_shop_panel().live.purchase_text(), None);
    Ok(())
}

#[tokio::test]
async fn a_quote_that_never_comes_ends_the_wait_but_not_the_session() -> TestResult {
    tokio::time::pause();
    let mut peer = ShopPeer {
        reply: NpcIntentDisposition::Stale,
        idle: true,
        ..Default::default()
    };
    let (link, mut commands, outbox) = setup(&peer);
    Entry::Trade.submit(&link);
    run(&outbox, &mut peer, commands.try_recv()?).await?;
    assert!(!is_pending(&link));
    Ok(())
}

#[tokio::test]
async fn an_unanswered_balance_keeps_the_events_that_came_before_it() -> TestResult {
    let (send, receive) = oneshot::channel();
    let mut peer = ShopPeer {
        balances: Some(receive),
        ..Default::default()
    };
    let (link, mut commands, outbox) = setup(&peer);
    Entry::SellAll.submit(&link);
    peer.events.push(catalogue(8));
    send.send(Err(SessionError::LogoutInterrupted { sent: true }))
        .map_err(|_| "balance receiver dropped")?;
    let _ = run(&outbox, &mut peer, commands.try_recv()?).await;
    outbox.push(peer.drain());
    assert_eq!(link.npc_shop_panel().live.quotes()[0].revision, 8);
    Ok(())
}
