use super::*;
use crate::{
    combat_input::{CombatCommand, CombatReport},
    play::Stepper,
};
use oteryn_client_runtime::{
    cyclopedia_character::{
        combat::{CombatStat, CombatStats},
        items::{Location, Page, filtered},
    },
    raw_feature::FeatureCommand,
};
use oteryn_session::{
    AppliedDelta, LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome,
    activity_scope::{ActivityScope, ActivityScopeSnapshot, encode_activity_scope},
};
use std::time::Duration;
use tokio::sync::mpsc;

struct Exchange {
    command: FeatureCommand,
    reply: tokio::sync::oneshot::Sender<Completion>,
}

enum Completion {
    Reply(CommandStatus, Vec<u8>),
    Handoff(ActivityScopeSnapshot),
}

impl Exchange {
    fn reply(self, status: CommandStatus, payload: Vec<u8>) -> TestResult {
        self.reply
            .send(Completion::Reply(status, payload))
            .map_err(|_| "exchange ended".into())
    }
}

struct Peer {
    exchanges: mpsc::UnboundedSender<Exchange>,
    destination: Option<ActivityScopeSnapshot>,
    events: Vec<SessionEvent>,
    id: u64,
}

impl Stepper for Peer {
    fn feature_selected(&self, capability: u32) -> bool {
        matches!(capability, 199 | filtered::CAPABILITY)
    }

    fn game_session_id(&self) -> Option<[u8; 16]> {
        Some(
            self.destination
                .as_ref()
                .map_or(scope_id(1), |scope| scope.session),
        )
    }

    fn feature_snapshot(&self, domain: u32) -> Option<Vec<u8>> {
        if domain != 99 {
            return None;
        }
        encode_activity_scope(self.destination.as_ref()?).ok()
    }

    async fn feature(
        &mut self,
        command: &FeatureCommand,
    ) -> Result<GatedCommandResult, SessionError> {
        let (reply, receive) = tokio::sync::oneshot::channel();
        self.exchanges
            .send(Exchange {
                command: command.clone(),
                reply,
            })
            .map_err(|_| SessionError::SessionUnusable)?;
        match receive.await.map_err(|_| SessionError::SessionUnusable)? {
            Completion::Reply(status, payload) => {
                self.id += 1;
                Ok(GatedCommandResult {
                    command_id: self.id,
                    server_sequence: self.id,
                    status,
                    payload,
                })
            }
            Completion::Handoff(scope) => {
                self.events.push(SessionEvent::ActivityScope(AppliedDelta {
                    server_sequence: 1,
                    base_revision: 0,
                    new_revision: 1,
                    value: scope.clone(),
                }));
                self.destination = Some(scope);
                Err(SessionError::ActivityScopeChanged)
            }
        }
    }

    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        tokio::time::sleep(duration).await;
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

fn scope_id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

type Exchanges = mpsc::UnboundedReceiver<Exchange>;

fn run_opening_case(
    test: impl AsyncFnOnce(&mut App, &mut Exchanges) -> TestResult + Send + 'static,
) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let run = || -> TestResult {
                let (mut app, commands, outbox) = fixture()?;
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                runtime.block_on(async {
                    let (exchanges, mut received) = mpsc::unbounded_channel();
                    let peer = Peer {
                        exchanges,
                        destination: None,
                        events: vec![],
                        id: 0,
                    };
                    let task = tokio::spawn(crate::play::run_session(peer, commands, outbox));
                    tokio::time::timeout(Duration::from_secs(10), test(&mut app, &mut received))
                        .await??;
                    task.abort();
                    Ok(())
                })
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "opening case panicked")??;
    Ok(())
}

async fn next_exchange(received: &mut Exchanges) -> Result<Exchange, Box<dyn std::error::Error>> {
    let exchange = received
        .recv()
        .await
        .ok_or("session ended before next Cyclopedia request")?;
    assert_eq!(
        (exchange.command.capability, exchange.command.kind),
        (199, 388)
    );
    Ok(exchange)
}

fn pending(app: &App) -> Result<bool, Box<dyn std::error::Error>> {
    let owner = app.world().non_send::<HostOwner>();
    Ok(owner
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .cyclopedia_character_panel()
        .request_pending())
}

fn present(app: &mut App) -> TestResult {
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    let play = owner.play.as_mut().ok_or("play")?;
    play.view
        .tick(&play.link)
        .map_err(|error| format!("{error:?}"))?;
    Ok(())
}

#[test]
fn reopened_holdings_search_uses_current_opening_filters() -> TestResult {
    for queue_filter in [false, true] {
        run_opening_case(async move |app, received| {
            let general = next_exchange(received).await?;
            assert_eq!(general.command.payload, [1, 0, 0, 20]);
            general.reply(CommandStatus::Rejected, vec![])?;
            while pending(app)? {
                tokio::task::yield_now().await;
            }
            app.update();
            click(app, Kind::Tab(Tab::Items))?;
            let query = |exchange: &Exchange| {
                filtered::Query::decode(&exchange.command.payload)
                    .map_err(|error| format!("{error:?}"))
            };
            let empty = filtered::Page {
                holdings: Page {
                    offset: 0,
                    total: 0,
                    rows: vec![],
                },
                names: vec![],
            }
            .encode()
            .map_err(|_| "encode empty holdings page")?;
            let all = next_exchange(received).await?;
            assert_eq!(query(&all)?.location, None);
            all.reply(CommandStatus::Accepted, empty.clone())?;
            while pending(app)? {
                tokio::task::yield_now().await;
            }
            app.update();
            click(app, Kind::HoldingsLocation(Some(Location::Stash)))?;
            let retired = next_exchange(received).await?;
            assert_eq!(query(&retired)?.location, Some(Location::Stash));
            if queue_filter {
                click(app, Kind::HoldingsLocation(Some(Location::Depot)))?;
            }
            click(app, Kind::Close)?;
            open_cyclopedia(app)?;
            click(app, Kind::Tab(Tab::Items))?;
            set_holdings_search(app, "shield")?;
            click(app, Kind::HoldingsFilter)?;

            retired.reply(CommandStatus::Accepted, empty.clone())?;
            let general = next_exchange(received).await?;
            assert_eq!(general.command.payload, [1, 0, 0, 20]);
            general.reply(CommandStatus::Rejected, vec![])?;
            let all = next_exchange(received).await?;
            assert_eq!(query(&all)?.location, None);
            all.reply(CommandStatus::Accepted, empty.clone())?;
            let search = next_exchange(received).await?;
            let input = query(&search)?;
            assert_eq!(input.search, "shield");
            assert_eq!(
                input.location, None,
                "a search in the new opening borrowed a retired filter"
            );
            search.reply(CommandStatus::Accepted, empty)?;
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn open_cyclopedia_offence_intent_survives_committed_activity_handoff() -> TestResult {
    run_opening_case(async |app, received| {
        let general = next_exchange(received).await?;
        assert_eq!(general.command.payload, [1, 0, 0, 20]);
        click(app, Kind::Tab(Tab::Character(CharacterTab::Offence)))?;
        {
            let owner = app.world().non_send::<HostOwner>();
            let link = &owner.play.as_ref().ok_or("play")?.link;
            link.blessings_set_open(true);
            link.appearance_open();
            link.item_catalogue_set_open(true);
            link.market_set_open(true);
            link.store_inbox_set_open(true);
        }
        general
            .reply
            .send(Completion::Handoff(ActivityScopeSnapshot {
                handoff: scope_id(2),
                source_session: scope_id(1),
                session: scope_id(3),
                scope: ActivityScope::Instance {
                    world: scope_id(4),
                    instance: scope_id(5),
                },
                scope_generation: 2,
                connection_generation: 1,
                lease_generation: 2,
                selection: vec![199, filtered::CAPABILITY],
                requires_ack: false,
            }))
            .map_err(|_| "source request ended before activity handoff")?;

        let offence = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                present(app)?;
                app.update();
                if let Ok(exchange) = received.try_recv() {
                    break Ok::<_, Box<dyn std::error::Error>>(exchange);
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .map_err(|_| "handoff discarded the queued Offence request from the open Cyclopedia")??;
        assert_eq!(offence.command.payload, [8, 0, 0, 20]);
        {
            let owner = app.world().non_send::<HostOwner>();
            let link = &owner.play.as_ref().ok_or("play")?.link;
            let character = link.cyclopedia_character_panel();
            assert!(character.open);
            assert!(character.blessings.open);
            assert!(character.inbox_items.open);
            assert!(link.appearance_panel().open);
            assert!(link.inspection_panel().catalogue_open);
            assert!(link.market_panel().open);
        }

        let mut stats =
            CombatStats::new(CharacterTab::Offence, 1, 1, 1).map_err(|_| "combat stats")?;
        stats
            .set(CombatStat::CriticalChance, 123_000)
            .map_err(|_| "critical chance")?;
        offence.reply(
            CommandStatus::Accepted,
            TabView::Combat(stats)
                .encode()
                .map_err(|_| "encode offence")?,
        )?;
        let inbox = next_exchange(received).await?;
        let query = filtered::Query::decode(&inbox.command.payload)
            .map_err(|_| "expected Inbox refresh")?;
        assert_eq!((query.location, query.offset), (None, 0));
        inbox.reply(CommandStatus::Rejected, vec![])?;
        while pending(app)? {
            tokio::task::yield_now().await;
        }
        app.update();
        assert!(
            texts(app)
                .iter()
                .any(|row| row.contains("Critical Chance: 12.3000%"))
        );
        Ok(())
    })
}

#[test]
fn cyclopedia_opened_before_handoff_initialization_requests_general_stats() -> TestResult {
    use crate::bevy_shell::ui::{Control as ToolbarControl, toolbar};

    run_opening_case(async |app, received| {
        let source = next_exchange(received).await?;
        click(app, Kind::Close)?;
        source
            .reply
            .send(Completion::Handoff(ActivityScopeSnapshot {
                handoff: scope_id(2),
                source_session: scope_id(1),
                session: scope_id(3),
                scope: ActivityScope::Instance {
                    world: scope_id(4),
                    instance: scope_id(5),
                },
                scope_generation: 2,
                connection_generation: 1,
                lease_generation: 2,
                selection: vec![199, filtered::CAPABILITY],
                requires_ack: false,
            }))
            .map_err(|_| "source request ended before activity handoff")?;

        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                present(app)?;
                let owner = app.world().non_send::<HostOwner>();
                let panel = owner
                    .play
                    .as_ref()
                    .ok_or("play")?
                    .link
                    .cyclopedia_character_panel();
                if !panel.selected {
                    assert!(!panel.open);
                    break Ok::<_, Box<dyn std::error::Error>>(());
                }
                tokio::task::yield_now().await;
            }
        })
        .await??;

        // The session shares this thread. The first projection runs before it can publish 199.
        assert!(toolbar::open_toolbar(
            &mut app.world_mut().non_send_mut::<HostOwner>(),
            ToolbarControl::Shortcut("cyclopedia"),
        ));
        app.update();
        assert!(received.try_recv().is_err());

        let general = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                app.update();
                if let Ok(exchange) = received.try_recv() {
                    break exchange;
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .map_err(|_| "initial General Stats request was lost during handoff initialization")?;
        assert_eq!(
            (general.command.capability, general.command.kind),
            (199, 388)
        );
        assert_eq!(general.command.payload, [1, 0, 0, 20]);
        general.reply(
            CommandStatus::Accepted,
            TabView::GeneralStats(GeneralStats {
                level: 42,
                ..Default::default()
            })
            .encode()
            .map_err(|_| "encode General Stats")?,
        )?;
        tokio::time::timeout(Duration::from_secs(3), async {
            while !texts(app).iter().any(|line| line == "Level: 42") {
                app.update();
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await?;
        Ok(())
    })
}
use super::*;
use crate::{
    combat_input::{CombatCommand, CombatReport},
    play::Stepper,
};
use oteryn_client_runtime::{
    cyclopedia_character::{
        combat::{CombatStat, CombatStats},
        items::{Location, Page, filtered},
    },
    raw_feature::FeatureCommand,
};
use oteryn_session::{
    AppliedDelta, LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome,
    activity_scope::{ActivityScope, ActivityScopeSnapshot, encode_activity_scope},
};
use std::time::Duration;
use tokio::sync::mpsc;

struct Exchange {
    command: FeatureCommand,
    reply: tokio::sync::oneshot::Sender<Completion>,
}

enum Completion {
    Reply(CommandStatus, Vec<u8>),
    Handoff(ActivityScopeSnapshot),
}

impl Exchange {
    fn reply(self, status: CommandStatus, payload: Vec<u8>) -> TestResult {
        self.reply
            .send(Completion::Reply(status, payload))
            .map_err(|_| "exchange ended".into())
    }
}

struct Peer {
    exchanges: mpsc::UnboundedSender<Exchange>,
    destination: Option<ActivityScopeSnapshot>,
    events: Vec<SessionEvent>,
    id: u64,
}

impl Stepper for Peer {
    fn feature_selected(&self, capability: u32) -> bool {
        matches!(capability, 199 | filtered::CAPABILITY)
    }

    fn game_session_id(&self) -> Option<[u8; 16]> {
        Some(
            self.destination
                .as_ref()
                .map_or(scope_id(1), |scope| scope.session),
        )
    }

    fn feature_snapshot(&self, domain: u32) -> Option<Vec<u8>> {
        if domain != 99 {
            return None;
        }
        encode_activity_scope(self.destination.as_ref()?).ok()
    }

    async fn feature(
        &mut self,
        command: &FeatureCommand,
    ) -> Result<GatedCommandResult, SessionError> {
        let (reply, receive) = tokio::sync::oneshot::channel();
        self.exchanges
            .send(Exchange {
                command: command.clone(),
                reply,
            })
            .map_err(|_| SessionError::SessionUnusable)?;
        match receive.await.map_err(|_| SessionError::SessionUnusable)? {
            Completion::Reply(status, payload) => {
                self.id += 1;
                Ok(GatedCommandResult {
                    command_id: self.id,
                    server_sequence: self.id,
                    status,
                    payload,
                })
            }
            Completion::Handoff(scope) => {
                self.events.push(SessionEvent::ActivityScope(AppliedDelta {
                    server_sequence: 1,
                    base_revision: 0,
                    new_revision: 1,
                    value: scope.clone(),
                }));
                self.destination = Some(scope);
                Err(SessionError::ActivityScopeChanged)
            }
        }
    }

    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        tokio::time::sleep(duration).await;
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

fn scope_id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

type Exchanges = mpsc::UnboundedReceiver<Exchange>;

fn run_opening_case(
    test: impl AsyncFnOnce(&mut App, &mut Exchanges) -> TestResult + Send + 'static,
) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let run = || -> TestResult {
                let (mut app, commands, outbox) = fixture()?;
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                runtime.block_on(async {
                    let (exchanges, mut received) = mpsc::unbounded_channel();
                    let peer = Peer {
                        exchanges,
                        destination: None,
                        events: vec![],
                        id: 0,
                    };
                    let task = tokio::spawn(crate::play::run_session(peer, commands, outbox));
                    tokio::time::timeout(Duration::from_secs(10), test(&mut app, &mut received))
                        .await??;
                    task.abort();
                    Ok(())
                })
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "opening case panicked")??;
    Ok(())
}

async fn next_exchange(received: &mut Exchanges) -> Result<Exchange, Box<dyn std::error::Error>> {
    let exchange = received
        .recv()
        .await
        .ok_or("session ended before next Cyclopedia request")?;
    assert_eq!(
        (exchange.command.capability, exchange.command.kind),
        (199, 388)
    );
    Ok(exchange)
}

fn pending(app: &App) -> Result<bool, Box<dyn std::error::Error>> {
    let owner = app.world().non_send::<HostOwner>();
    Ok(owner
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .cyclopedia_character_panel()
        .request_pending())
}

fn present(app: &mut App) -> TestResult {
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    let play = owner.play.as_mut().ok_or("play")?;
    play.view
        .tick(&play.link)
        .map_err(|error| format!("{error:?}"))?;
    Ok(())
}

#[test]
fn reopened_holdings_search_uses_current_opening_filters() -> TestResult {
    for queue_filter in [false, true] {
        run_opening_case(async move |app, received| {
            let general = next_exchange(received).await?;
            assert_eq!(general.command.payload, [1, 0, 0, 20]);
            general.reply(CommandStatus::Rejected, vec![])?;
            while pending(app)? {
                tokio::task::yield_now().await;
            }
            app.update();
            click(app, Kind::Tab(Tab::Items))?;
            let query = |exchange: &Exchange| {
                filtered::Query::decode(&exchange.command.payload)
                    .map_err(|error| format!("{error:?}"))
            };
            let empty = filtered::Page {
                holdings: Page {
                    offset: 0,
                    total: 0,
                    rows: vec![],
                },
                names: vec![],
            }
            .encode()
            .map_err(|_| "encode empty holdings page")?;
            let all = next_exchange(received).await?;
            assert_eq!(query(&all)?.location, None);
            all.reply(CommandStatus::Accepted, empty.clone())?;
            while pending(app)? {
                tokio::task::yield_now().await;
            }
            app.update();
            click(app, Kind::HoldingsLocation(Some(Location::Stash)))?;
            let retired = next_exchange(received).await?;
            assert_eq!(query(&retired)?.location, Some(Location::Stash));
            if queue_filter {
                click(app, Kind::HoldingsLocation(Some(Location::Depot)))?;
            }
            click(app, Kind::Close)?;
            open_cyclopedia(app)?;
            click(app, Kind::Tab(Tab::Items))?;
            set_holdings_search(app, "shield")?;
            click(app, Kind::HoldingsFilter)?;

            retired.reply(CommandStatus::Accepted, empty.clone())?;
            let general = next_exchange(received).await?;
            assert_eq!(general.command.payload, [1, 0, 0, 20]);
            general.reply(CommandStatus::Rejected, vec![])?;
            let all = next_exchange(received).await?;
            assert_eq!(query(&all)?.location, None);
            all.reply(CommandStatus::Accepted, empty.clone())?;
            let search = next_exchange(received).await?;
            let input = query(&search)?;
            assert_eq!(input.search, "shield");
            assert_eq!(
                input.location, None,
                "a search in the new opening borrowed a retired filter"
            );
            search.reply(CommandStatus::Accepted, empty)?;
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn open_cyclopedia_offence_intent_survives_committed_activity_handoff() -> TestResult {
    run_opening_case(async |app, received| {
        let general = next_exchange(received).await?;
        assert_eq!(general.command.payload, [1, 0, 0, 20]);
        click(app, Kind::Tab(Tab::Character(CharacterTab::Offence)))?;
        {
            let owner = app.world().non_send::<HostOwner>();
            let link = &owner.play.as_ref().ok_or("play")?.link;
            link.blessings_set_open(true);
            link.appearance_open();
            link.item_catalogue_set_open(true);
            link.market_set_open(true);
            link.store_inbox_set_open(true);
        }
        general
            .reply
            .send(Completion::Handoff(ActivityScopeSnapshot {
                handoff: scope_id(2),
                source_session: scope_id(1),
                session: scope_id(3),
                scope: ActivityScope::Instance {
                    world: scope_id(4),
                    instance: scope_id(5),
                },
                scope_generation: 2,
                connection_generation: 1,
                lease_generation: 2,
                selection: vec![199, filtered::CAPABILITY],
                requires_ack: false,
            }))
            .map_err(|_| "source request ended before activity handoff")?;

        let offence = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                present(app)?;
                app.update();
                if let Ok(exchange) = received.try_recv() {
                    break Ok::<_, Box<dyn std::error::Error>>(exchange);
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .map_err(|_| "handoff discarded the queued Offence request from the open Cyclopedia")??;
        assert_eq!(offence.command.payload, [8, 0, 0, 20]);
        {
            let owner = app.world().non_send::<HostOwner>();
            let link = &owner.play.as_ref().ok_or("play")?.link;
            let character = link.cyclopedia_character_panel();
            assert!(character.open);
            assert!(character.blessings.open);
            assert!(character.inbox_items.open);
            assert!(link.appearance_panel().open);
            assert!(link.inspection_panel().catalogue_open);
            assert!(link.market_panel().open);
        }

        let mut stats =
            CombatStats::new(CharacterTab::Offence, 1, 1, 1).map_err(|_| "combat stats")?;
        stats
            .set(CombatStat::CriticalChance, 123_000)
            .map_err(|_| "critical chance")?;
        offence.reply(
            CommandStatus::Accepted,
            TabView::Combat(stats)
                .encode()
                .map_err(|_| "encode offence")?,
        )?;
        let inbox = next_exchange(received).await?;
        let query = filtered::Query::decode(&inbox.command.payload)
            .map_err(|_| "expected Inbox refresh")?;
        assert_eq!((query.location, query.offset), (None, 0));
        inbox.reply(CommandStatus::Rejected, vec![])?;
        while pending(app)? {
            tokio::task::yield_now().await;
        }
        app.update();
        assert!(
            texts(app)
                .iter()
                .any(|row| row.contains("Critical Chance: 12.3000%"))
        );
        Ok(())
    })
}
