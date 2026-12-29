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
use oteryn_client_ui::localization::{Language, with_language};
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
    gate: oteryn_session::LogoutGate,
    exchanges: mpsc::UnboundedSender<Exchange>,
    destination: Option<ActivityScopeSnapshot>,
    events: Vec<SessionEvent>,
    id: u64,
    achievement_filter: bool,
}

impl Stepper for Peer {
    fn set_logout_gate(&mut self, gate: oteryn_session::LogoutGate) {
        self.gate = gate;
    }

    async fn feature_exchange(
        &mut self,
        command: &FeatureCommand,
        _: Option<crate::play::feature_0195_weapon_proficiency::protocol::receipt::SubmissionStamp>,
        progress: &oteryn_session::ExchangeProgress,
    ) -> Result<GatedCommandResult, SessionError> {
        crate::play::feature_local_account_achievements::protocol::test_support::character_exchange(
            self.gate.clone(),
            command,
            progress,
            self.feature(command),
        )
        .await
    }

    fn feature_selected(&self, capability: u32) -> bool {
        matches!(capability, 199 | filtered::CAPABILITY)
            || (self.achievement_filter && capability == 738)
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
    run_opening_case_with(Language::En, None, test)
}

fn run_opening_case_with(
    language: Language,
    achievement_character: Option<&'static str>,
    test: impl AsyncFnOnce(&mut App, &mut Exchanges) -> TestResult + Send + 'static,
) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let run = || -> TestResult {
                let (mut app, commands, outbox) = fixture()?;
                if let Some(character) = achievement_character {
                    app.world()
                        .non_send::<HostOwner>()
                        .play
                        .as_ref()
                        .ok_or("play")?
                        .link
                        .world_channels(character, "", &[]);
                }
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                with_language(language, || {
                    runtime.block_on(async {
                        let (exchanges, mut received) = mpsc::unbounded_channel();
                        let peer = Peer {
                            gate: Default::default(),
                            exchanges,
                            destination: None,
                            events: vec![],
                            id: 0,
                            achievement_filter: achievement_character.is_some(),
                        };
                        let task = tokio::spawn(crate::play::run_session(peer, commands, outbox));
                        tokio::time::timeout(
                            Duration::from_secs(10),
                            test(&mut app, &mut received),
                        )
                        .await??;
                        task.abort();
                        Ok(())
                    })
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

const ACHIEVEMENT_CHARACTER: &str = "01890a5d-ac96-774b-bcce-b302099a8058";

async fn open_achievement_page(app: &mut App, received: &mut Exchanges) -> TestResult {
    use oteryn_client_runtime::{
        account_achievements::{AccountAchievementRow, AccountAchievementsResult},
        cyclopedia_character::achievements::{AchievementPage, Completion, FilteredRequest},
    };

    next_exchange(received)
        .await?
        .reply(CommandStatus::Rejected, vec![])?;
    while pending(app)? {
        tokio::task::yield_now().await;
    }
    present(app)?;
    app.update();
    click(app, Kind::Tab(Tab::Character(CharacterTab::Achievements)))?;
    let first = received.recv().await.ok_or("initial achievement request")?;
    assert_eq!((first.command.capability, first.command.kind), (738, 6478));
    assert_eq!(
        first.command.payload,
        FilteredRequest {
            completion: Completion::Completed,
            page: 0,
            target: None,
        }
        .encode()
    );
    first.reply(CommandStatus::Rejected, vec![])?;
    while pending(app)? {
        tokio::task::yield_now().await;
    }
    app.update();
    let button = parent_of_caption(app, "Alle")
        .or_else(|| parent_of_caption(app, "All"))
        .ok_or("all achievements filter control")?;
    app.world_mut().trigger(Activate { entity: button });
    let all = received.recv().await.ok_or("all achievements request")?;
    assert_eq!((all.command.capability, all.command.kind), (738, 6478));
    assert_eq!(
        all.command.payload,
        FilteredRequest {
            completion: Completion::All,
            page: 0,
            target: None
        }
        .encode()
    );
    all.reply(
        CommandStatus::Accepted,
        AchievementPage {
            character: oteryn_platform_client::native_login::parse_uuid_v7(ACHIEVEMENT_CHARACTER)
                .ok_or("own Character UUID")?,
            name: "Test Hero".into(),
            page: AccountAchievementsResult {
                page: 0,
                has_more: false,
                total_points: 0,
                fact_count: 0,
                rows: vec![AccountAchievementRow {
                    key: "oteryn:achievement/explorer".into(),
                    name: "Explorer".into(),
                    description: "Discover a new place".into(),
                    grade: 1,
                    points: 7,
                    earned_at: 0,
                    secret: false,
                }],
            },
        }
        .encode()
        .map_err(|_| "encode achievement page")?,
    )?;
    while pending(app)? {
        tokio::task::yield_now().await;
    }
    app.update();
    Ok(())
}

#[test]
fn cyclopedia_achievement_controls_and_incomplete_row_r60_german() -> TestResult {
    run_opening_case_with(
        Language::De,
        Some(ACHIEVEMENT_CHARACTER),
        async |app, received| {
            open_achievement_page(app, received).await?;
            let labels = texts(app);
            let expected = [
                "Alle",
                "abgeschlossen",
                "Nicht abgeschlossen",
                "Zurück",
                "Weiter",
                "Seite 1",
                "Explorer | Stufe 1 | 7 Punkte | Nicht abgeschlossen\nDiscover a new place",
            ];
            let missing: Vec<_> = expected
                .into_iter()
                .filter(|label| !labels.iter().any(|text| text == label))
                .collect();
            assert!(missing.is_empty(), "Missing {missing:?} among {labels:?}");
            Ok(())
        },
    )
}

#[test]
fn cyclopedia_achievement_refusals_r60_german() -> TestResult {
    use oteryn_client_runtime::cyclopedia_character::achievements::{Completion, FilteredRequest};

    run_opening_case_with(
        Language::De,
        Some(ACHIEVEMENT_CHARACTER),
        async |app, received| {
            open_achievement_page(app, received).await?;
            let mut incorrect = Vec::new();
            for status in [CommandStatus::Rejected, CommandStatus::DuplicateReplay] {
                let button = parent_of_caption(app, "Nicht abgeschlossen")
                    .or_else(|| parent_of_caption(app, "Not Completed"))
                    .ok_or("incomplete filter control")?;
                app.world_mut().trigger(Activate { entity: button });
                let request = received
                    .recv()
                    .await
                    .ok_or("filtered achievement request")?;
                assert_eq!(
                    (request.command.capability, request.command.kind),
                    (738, 6478)
                );
                assert_eq!(
                    request.command.payload,
                    FilteredRequest {
                        completion: Completion::Incomplete,
                        page: 0,
                        target: None,
                    }
                    .encode()
                );
                app.update();
                request.reply(status, vec![])?;
                while pending(app)? {
                    tokio::task::yield_now().await;
                }
                app.update();
                let labels = texts(app);
                if !labels
                    .iter()
                    .any(|text| text == "Du kannst die Erfolge dieses Charakters nicht ansehen.")
                {
                    incorrect.push((status, labels));
                }
            }
            assert!(
                incorrect.is_empty(),
                "Missing German refusal: {incorrect:?}"
            );
            Ok(())
        },
    )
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
            assert_eq!(query(&all)?.location, Some(Location::Inventory));
            all.reply(CommandStatus::Accepted, empty.clone())?;
            while pending(app)? {
                tokio::task::yield_now().await;
            }
            app.update();
            click(app, Kind::HoldingsLocation(Location::Stash))?;
            let retired = next_exchange(received).await?;
            assert_eq!(query(&retired)?.location, None);
            if queue_filter {
                click(app, Kind::HoldingsLocation(Location::Inventory))?;
            }
            click(app, Kind::Close)?;
            open_cyclopedia(app)?;
            click(app, Kind::Tab(Tab::Items))?;
            set_holdings_search(app, "shield")?;
            app.update();

            retired.reply(CommandStatus::Accepted, empty.clone())?;
            let general = next_exchange(received).await?;
            assert_eq!(general.command.payload, [1, 0, 0, 20]);
            general.reply(CommandStatus::Rejected, vec![])?;
            let mut search = next_exchange(received).await?;
            if query(&search)?.search.is_empty() {
                // The summary was asked for before the text; the text follows its answer.
                assert_eq!(query(&search)?.location, Some(Location::Inventory));
                search.reply(CommandStatus::Accepted, empty.clone())?;
                while pending(app)? {
                    tokio::task::yield_now().await;
                }
                app.update();
                search = next_exchange(received).await?;
            }
            let input = query(&search)?;
            assert_eq!(input.search, "shield");
            assert_eq!(
                input.location,
                Some(Location::Inventory),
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
            // The item catalogue is a tab of this window now; it would replace the open one.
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
            assert!(!link.inspection_panel().catalogue_open);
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
