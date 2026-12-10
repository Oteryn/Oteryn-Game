use super::*;
use crate::{combat_input::PlayCommand, play::Outbox};
use oteryn_session::{
    CommandStatus, GatedCommandResult,
    analyser_catalogue::{ItemInfo, decode_request, encode_reply},
    analyser_transport::{AnalyserFact, AnalyserItemCount},
};
use std::num::{NonZeroU16, NonZeroU32};

struct Hud {
    app: App,
    outbox: Outbox,
    commands: tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    text: Entity,
}

impl Hud {
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let mut owner = HostOwner::new(None)?;
        owner.settings.preferences.game_window.loot_messages = false;
        let (link, commands, outbox) = play_channel();
        outbox.bevy_analyser_initialize();
        link.analyser_auto_value("100");
        owner.play = Some(crate::bevy_shell::owner::ActivePlay {
            link,
            view: PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        });
        let mut app = App::new();
        app.insert_non_send(owner)
            .init_resource::<Time<Real>>()
            .init_resource::<ScreenMessages>()
            .add_systems(Update, (bind_alert_dismissals, project).chain());
        let text = app
            .world_mut()
            .spawn((TrackedDropAlert, Text::default()))
            .id();
        app.update();
        Ok(Self {
            app,
            outbox,
            commands,
            text,
        })
    }

    fn deliver(&self, ids: &[NonZeroU32], race: u32, count: usize) {
        let fact = AnalyserFact::KillLoot {
            race: NonZeroU32::new(race),
            corpse_items: ids
                .iter()
                .map(|&item_type| AnalyserItemCount {
                    item_type,
                    count: NonZeroU16::MIN,
                })
                .collect(),
            gold: 0,
        };
        let max_batch = oteryn_protocol_oteryn::analyser::MAX_ANALYSER_BATCH_FACTS;
        for offset in (0..count).step_by(max_batch) {
            self.outbox
                .push(vec![SessionEvent::AnalyserFacts(AppliedDelta {
                    server_sequence: 1,
                    base_revision: 0,
                    new_revision: 1,
                    value: vec![fact.clone(); max_batch.min(count - offset)],
                })]);
        }
    }

    fn resolve(&mut self) -> TestResult {
        self.app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .analyser_resolve_items();
        let PlayCommand::Feature(command) = self.commands.try_recv()? else {
            return Err("catalogue request".into());
        };
        let rows: Vec<_> = decode_request(&command.payload)?
            .into_iter()
            .map(|item_type| {
                let (name, coin_worth) = match item_type {
                    1 => ("Gold coin", 1),
                    2 => ("Platinum coin", 100),
                    _ => ("Crystal coin", 10_000),
                };
                ItemInfo {
                    item_type,
                    name: name.into(),
                    coin_worth,
                }
            })
            .collect();
        self.outbox.analyser_catalogue_result(&GatedCommandResult {
            command_id: 1,
            server_sequence: 2,
            status: CommandStatus::Accepted,
            payload: encode_reply(&rows)?,
        });
        Ok(())
    }

    fn shown(&self) -> Result<&str, &'static str> {
        Ok(&self
            .app
            .world()
            .get::<Text>(self.text)
            .ok_or("alert text")?
            .0)
    }

    fn advance(&mut self, duration: Duration) {
        self.app
            .world_mut()
            .resource_mut::<Time<Real>>()
            .advance_by(duration);
        self.app.update();
    }

    fn next_batch(&mut self) -> TestResult {
        self.advance(visible_time(self.shown()?));
        Ok(())
    }

    fn dismiss(&self) -> TestResult {
        use oteryn_input_actions::{
            ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent,
        };
        let owner = self.app.world().non_send::<HostOwner>();
        let input = NormalizedInputEvent::Key {
            code: KeyCode::new(69)?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::one(Modifier::Control)
                .with(Modifier::Alt)
                .with(Modifier::Shift),
            repeat: false,
        };
        assert!(
            owner
                .play
                .as_ref()
                .ok_or("play")?
                .view
                .notification_input(&[input])
        );
        Ok(())
    }
}

#[test]
fn replay_hud_displays_all_129_alerts_for_the_full_reading_interval() -> TestResult {
    let mut hud = Hud::new()?;
    hud.deliver(&[NonZeroU32::new(2).ok_or("platinum")?], 41, 1);
    hud.deliver(&[NonZeroU32::new(3).ok_or("crystal")?], 42, 128);
    hud.deliver(&[NonZeroU32::MIN], 43, 896);
    hud.resolve()?;
    hud.app.update();
    let first = hud.shown()?.to_owned();
    assert_eq!(first.lines().count(), 4);
    assert!(first.starts_with("Tracked drop: Platinum coin from Creature race #41"));
    let almost = visible_time(&first) - Duration::from_millis(1);
    hud.advance(almost);
    assert_eq!(hud.shown()?, first);
    hud.advance(Duration::from_millis(1));
    assert_ne!(hud.shown()?, first);

    let mut crystal = first
        .lines()
        .filter(|line| line.contains("Crystal coin"))
        .count();
    for _ in 0..32 {
        crystal += hud
            .shown()?
            .lines()
            .filter(|line| line.contains("Crystal coin"))
            .count();
        hud.next_batch()?;
    }
    assert_eq!(crystal, 128);
    assert!(hud.shown()?.is_empty());
    Ok(())
}

#[test]
fn replay_hud_progresses_with_a_fresh_receipt_each_reading_interval() -> TestResult {
    let mut hud = Hud::new()?;
    let platinum = NonZeroU32::new(2).ok_or("platinum")?;
    hud.deliver(&[platinum], 41, 129);
    hud.resolve()?;
    hud.app.update();
    let mut replay = 0;
    let mut fresh = Vec::new();
    for race in 100..145 {
        let shown = hud.shown()?;
        replay += shown.lines().filter(|line| line.ends_with("#41")).count();
        fresh.extend(shown.lines().filter_map(|line| {
            let race = line.rsplit_once('#')?.1.parse::<u32>().ok()?;
            (race >= 100).then_some(race)
        }));
        hud.deliver(&[platinum], race, 1);
        hud.next_batch()?;
    }
    assert_eq!(replay, 129);
    assert_eq!(fresh, (100..144).collect::<Vec<_>>());
    assert!(hud.shown()?.ends_with("#144"));
    Ok(())
}

#[test]
fn replay_hud_keeps_a_fresh_alert_behind_a_saturated_replay() -> TestResult {
    use oteryn_client_ui::analyser::tracking::{MAX_DEFERRED_RECEIPTS, MAX_TRACKED};

    let mut hud = Hud::new()?;
    let platinum = NonZeroU32::new(2).ok_or("platinum")?;
    let crystal = NonZeroU32::new(3).ok_or("crystal")?;
    hud.deliver(&[platinum, crystal], 41, MAX_TRACKED);
    hud.deliver(&[crystal], 41, MAX_DEFERRED_RECEIPTS - MAX_TRACKED);
    hud.resolve()?;
    hud.deliver(&[platinum], 77, 1);
    hud.app.update();
    let total = MAX_DEFERRED_RECEIPTS + MAX_TRACKED;
    let mut replay = 0;
    for _ in 0..total.div_ceil(4) {
        let shown = hud.shown()?;
        assert!(!shown.contains("#77"));
        replay += shown.lines().filter(|line| line.ends_with("#41")).count();
        hud.next_batch()?;
    }
    assert_eq!(replay, total);
    assert_eq!(
        hud.shown()?,
        "Tracked drop: Platinum coin from Creature race #77"
    );
    Ok(())
}

#[test]
fn replay_hud_dismissal_clears_visible_and_queued_alerts_before_fresh_drops() -> TestResult {
    let mut hud = Hud::new()?;
    let platinum = NonZeroU32::new(2).ok_or("platinum")?;
    hud.deliver(&[platinum], 41, 9);
    hud.resolve()?;
    hud.app.update();
    assert!(!hud.shown()?.is_empty());
    hud.deliver(&[platinum], 41, 2);
    hud.dismiss()?;
    hud.app.update();
    assert!(hud.shown()?.is_empty());
    hud.advance(Duration::from_secs(30));
    assert!(hud.shown()?.is_empty());

    // A drop arriving after the chord but before projection belongs to the next batch.
    hud.deliver(&[platinum], 42, 9);
    hud.app.update();
    hud.dismiss()?;
    hud.deliver(&[platinum], 43, 1);
    hud.app.update();
    assert_eq!(
        hud.shown()?,
        "Tracked drop: Platinum coin from Creature race #43"
    );
    hud.next_batch()?;
    assert!(hud.shown()?.is_empty());
    Ok(())
}

struct HandoffPeer {
    scope: oteryn_session::activity_scope::ActivityScopeSnapshot,
    destination: bool,
    events: Vec<SessionEvent>,
    resume: tokio::sync::mpsc::UnboundedReceiver<()>,
    idle: tokio::sync::mpsc::UnboundedSender<()>,
}

impl crate::play::Stepper for HandoffPeer {
    fn feature_selected(&self, capability: u32) -> bool {
        capability == 10
    }

    fn feature_snapshot(&self, domain: u32) -> Option<Vec<u8>> {
        (self.destination && domain == 99)
            .then(|| oteryn_session::activity_scope::encode_activity_scope(&self.scope).ok())
            .flatten()
    }

    fn game_session_id(&self) -> Option<[u8; 16]> {
        Some(if self.destination {
            self.scope.session
        } else {
            self.scope.source_session
        })
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        std::mem::take(&mut self.events)
    }

    async fn serve(&mut self, _: Duration) -> Result<(), oteryn_session::SessionError> {
        use oteryn_session::SessionError;
        self.idle
            .send(())
            .map_err(|_| SessionError::SessionUnusable)?;
        self.resume
            .recv()
            .await
            .ok_or(SessionError::SessionUnusable)?;
        if !self.destination {
            self.destination = true;
            self.events.push(SessionEvent::ActivityScope(AppliedDelta {
                server_sequence: 1,
                base_revision: 0,
                new_revision: 1,
                value: self.scope.clone(),
            }));
        }
        Ok(())
    }

    async fn step(
        &mut self,
        _: oteryn_session::StepDirection,
    ) -> Result<oteryn_session::StepOutcome, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }

    async fn combat(
        &mut self,
        _: crate::combat_input::CombatCommand,
    ) -> Result<crate::combat_input::CombatReport, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }

    async fn logout(
        &mut self,
    ) -> Result<Option<oteryn_session::LogoutResult>, oteryn_session::SessionError> {
        Ok(None)
    }
}

#[tokio::test]
async fn analyser_handoff_preserves_a_fresh_hud_alert_after_dismissal() -> TestResult {
    exercise_analyser_handoff(true).await
}

#[tokio::test]
async fn analyser_handoff_and_reinit_preserve_a_fresh_alert_before_hud_projection() -> TestResult {
    exercise_analyser_handoff(false).await
}

#[test]
fn analyser_reinit_preserves_a_fresh_alert_before_hud_projection() -> TestResult {
    let mut hud = Hud::new()?;
    hud.outbox.bevy_analyser_initialize();
    hud.outbox.bevy_drop_tracker_names();
    let owner = hud.app.world().non_send::<HostOwner>();
    owner
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .analyser_auto_value("100");
    hud.dismiss()?;
    hud.deliver(&[NonZeroU32::MIN], 43, 1);
    hud.app.update();
    assert_eq!(
        hud.shown()?,
        "Tracked drop: Crystal coin from Creature race #43"
    );
    Ok(())
}

async fn exercise_analyser_handoff(project_before_reinit: bool) -> TestResult {
    use oteryn_session::activity_scope::{ActivityScope, ActivityScopeSnapshot};

    let mut hud = Hud::new()?;
    let commands = std::mem::replace(&mut hud.commands, tokio::sync::mpsc::unbounded_channel().1);
    let (resume, gate) = tokio::sync::mpsc::unbounded_channel();
    let (idle, mut ready) = tokio::sync::mpsc::unbounded_channel();
    let mut source = [1; 16];
    source[6] = 0x71;
    source[8] = 0x81;
    let mut destination = source;
    destination[15] = 2;
    let peer = HandoffPeer {
        scope: ActivityScopeSnapshot {
            handoff: destination,
            source_session: source,
            session: destination,
            scope: ActivityScope::Instance {
                world: source,
                instance: destination,
            },
            scope_generation: 2,
            connection_generation: 1,
            lease_generation: 2,
            selection: vec![
                10,
                oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
            ],
            requires_ack: false,
        },
        destination: false,
        events: Vec::new(),
        resume: gate,
        idle,
    };
    let session = tokio::spawn(crate::play::run_session(peer, commands, hud.outbox.clone()));
    let wait_for_idle = |message: Option<()>| -> Result<(), &'static str> {
        message.ok_or("session loop idle signal")
    };
    wait_for_idle(tokio::time::timeout(Duration::from_secs(2), ready.recv()).await?)?;
    resume.send(())?;
    wait_for_idle(tokio::time::timeout(Duration::from_secs(2), ready.recv()).await?)?;
    {
        let mut owner = hud.app.world_mut().non_send_mut::<HostOwner>();
        let play = owner.play.as_mut().ok_or("play")?;
        let source_namespace = play.view.screen_message_controls().3;
        play.view
            .tick(&play.link)
            .map_err(|error| format!("{error:?}"))?;
        assert_ne!(play.view.screen_message_controls().3, source_namespace);
        assert!(!play.link.analyser_panel().selected);
    }
    if project_before_reinit {
        hud.app.update();
    }
    resume.send(())?;
    wait_for_idle(tokio::time::timeout(Duration::from_secs(2), ready.recv()).await?)?;
    hud.outbox.bevy_drop_tracker_names();
    {
        let owner = hud.app.world().non_send::<HostOwner>();
        let link = &owner.play.as_ref().ok_or("play")?.link;
        assert!(link.analyser_panel().selected);
        link.analyser_auto_value("100");
    }
    hud.dismiss()?;
    hud.deliver(&[NonZeroU32::MIN], 43, 1);
    hud.app.update();
    assert_eq!(
        hud.shown()?,
        "Tracked drop: Crystal coin from Creature race #43"
    );
    session.abort();
    Ok(())
}

#[test]
fn receipts_are_retired_only_when_chat_renders_them() -> TestResult {
    use crate::play::UtilityAction;
    use oteryn_client_ui::chat::{ChannelEntry, ChannelTab};

    let mut hud = Hud::new()?;
    {
        let mut owner = hud.app.world_mut().non_send_mut::<HostOwner>();
        let owner = &mut *owner;
        owner.settings.preferences.game_window.messages = false;
        let link = &owner.play.as_ref().ok_or("play")?.link;
        link.chat_open_entry(&ChannelEntry::Local(ChannelTab::ServerLog));
        assert!(
            owner
                .settings
                .run_utility(link, UtilityAction::ToggleServerMessages)
        );
    }

    hud.outbox.report_test_receipts();
    hud.app.update();
    let messages = ["Sold 3 units", "Offline training started"];
    {
        let mut owner = hud.app.world_mut().non_send_mut::<HostOwner>();
        let owner = &mut *owner;
        let link = &owner.play.as_ref().ok_or("play")?.link;
        let rows = crate::bevy_shell::game_ui::fixture_transcript_text(&link.chat_panel());
        for message in messages {
            assert!(!rows.contains(message), "{rows}");
            assert!(link.terminal_outcomes().contains(message));
        }
        assert!(
            owner
                .settings
                .run_utility(link, UtilityAction::ToggleServerMessages)
        );
    }

    hud.app.update();
    let link = &hud
        .app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    let rows = crate::bevy_shell::game_ui::fixture_transcript_text(&link.chat_panel());
    for message in messages {
        assert_eq!(rows.matches(message).count(), 1, "{rows}");
    }
    assert!(link.terminal_outcomes().is_empty());
    Ok(())
}

#[test]
fn hidden_chat_preserves_sell_all_receipt_at_exit() -> TestResult {
    use crate::bevy_shell::ui::{Control, toolbar::open_toolbar};
    use oteryn_client_ui::chat::{ChannelEntry, ChannelTab};
    use oteryn_platform_client::native_login::PublicClass;

    let mut hud = Hud::new()?;
    {
        let mut owner = hud.app.world_mut().non_send_mut::<HostOwner>();
        owner.phase = crate::bevy_shell::owner::Phase::Playing;
        owner.settings.preferences.game_window.messages = false;
        let link = &owner.play.as_ref().ok_or("play")?.link;
        link.chat_open_entry(&ChannelEntry::Local(ChannelTab::ServerLog));
        assert_eq!(
            link.chat_panel().console.current,
            Some(ChannelTab::ServerLog)
        );
        assert!(link.chat_panel().console.show_server_messages);
        assert!(link.chat_panel().console.filters.status);
        assert!(owner.settings.preferences.panel_visible("chat"));
        assert!(open_toolbar(&mut owner, Control::Panel("chat")));
        assert!(!owner.settings.preferences.panel_visible("chat"));
    }

    hud.outbox.report_test_receipts();
    hud.app.update();
    let class = PublicClass::SessionUnavailable;
    let mut owner = hud.app.world_mut().non_send_mut::<HostOwner>();
    owner.finish_play(crate::play::PlayEnd::Ended(class));
    assert_eq!(owner.status.matches("Sold 3 units for 36 gold").count(), 1);
    assert_eq!(owner.status.matches("Offline training started").count(), 1);
    Ok(())
}
