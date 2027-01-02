use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{PlayLink, Stepper, play_channel, run_session};
use oteryn_client_runtime::raw_feature::{FeatureCommand, GatedCommandResult};
use oteryn_client_ui::boss_encounter::panel_text;
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_session::{
    CommandStatus, LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome,
};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
type Error = Box<dyn std::error::Error + Send + Sync>;
type Commands = Arc<Mutex<Vec<(u32, Vec<u8>)>>>;
struct Peer {
    commands: Commands,
}
impl Stepper for Peer {
    fn feature_selected(&self, capability: u32) -> bool {
        capability == 117
    }
    async fn feature(
        &mut self,
        command: &FeatureCommand,
    ) -> Result<GatedCommandResult, SessionError> {
        self.commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((command.kind, command.payload.clone()));
        if let Some(query) =
            oteryn_client_runtime::boss_encounter::catalogue::Query::decode(&command.payload)
        {
            use oteryn_client_runtime::boss_encounter::catalogue::{Entry, Page};
            let page = Page {
                next: (query.after == 0).then_some(64),
                points: 140,
                entries: vec![Entry {
                    key: "oteryn:creature.grand_master_oberon".into(),
                    name: "Grand Master Oberon".into(),
                    category: 2,
                    kills: if query.after == 0 { 20 } else { 60 },
                    thresholds: [5, 20, 60],
                    points: [10, 40, 100],
                    look: 1250,
                    object: false,
                }],
            };
            return Ok(GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: page.encode().ok_or(SessionError::SessionUnusable)?,
            });
        }
        Ok(GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: vec![
                8, 100, 34, 7, 10, 3, b'a', b':', b'b', 16, 3, 40, 5, 58, 8, 8, 5, 16, 3, 24, 15,
                32, 1,
            ],
        })
    }
    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        tokio::time::sleep(duration).await;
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
async fn ready(link: &PlayLink, loaded: bool) -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let p = link.boss_encounter_panel();
            if p.selected && !p.pending && (!loaded || p.snapshot.is_some()) {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}
#[test]
fn boss_encounter_play_input_queries_and_displays_server_snapshot() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                let commands = Arc::new(Mutex::new(Vec::new()));
                let (link, incoming, outbox) = play_channel();
                let task = tokio::spawn(run_session(
                    Peer {
                        commands: Arc::clone(&commands),
                    },
                    incoming,
                    outbox,
                ));
                ready(&link, false).await?;
                let event = NormalizedInputEvent::Key {
                    code: KeyCode::new(13)?,
                    state: ButtonState::Pressed,
                    modifiers: Modifiers::NONE
                        .with(Modifier::Control)
                        .with(Modifier::Shift),
                    repeat: false,
                };
                assert!(link.boss_encounter_input(&[event]));
                ready(&link, true).await?;
                let text = panel_text(&link.boss_encounter_panel());
                assert!(text.contains("a:b: 3 kills"));
                assert!(text.contains("Boss points: 5"));
                assert!(text.contains("Soul War taints: 5"));
                assert!(text.contains("Rotten Blood taints: 3; final taint: yes"));
                assert!(
                    text.contains("Rotten Blood bosses defeated: Ichgahal Murcion Vemiath Chagorz")
                );
                assert!(link.boss_encounter_panel().open);
                assert_eq!(
                    *commands.lock().unwrap_or_else(PoisonError::into_inner),
                    vec![(133, vec![16, 1])]
                );
                drop(link);
                task.await?;
                Ok::<(), Error>(())
            })?
        })?
        .join()
        .map_err(|_| "boss status test thread panicked")?
}

#[path = "activity.rs"]
mod activity;

#[test]
fn cooldown_shortcut_opens_only_the_tracker_and_queries_real_command() -> Result<(), Error> {
    let (link, mut commands, outbox) = play_channel();
    outbox.boss_encounter_initialize(true);
    let event = NormalizedInputEvent::Key {
        code: KeyCode::new(13)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::NONE
            .with(Modifier::Control)
            .with(Modifier::Alt)
            .with(Modifier::Shift),
        repeat: false,
    };
    assert!(link.boss_encounter_input(&[event]));
    assert!(link.boss_encounter_panel().cooldowns_open);
    assert!(!link.boss_encounter_panel().open);
    assert!(matches!(
        commands.try_recv(),
        Ok(crate::combat_input::PlayCommand::Feature(FeatureCommand {
            capability: 117,
            kind: 133,
            ..
        }))
    ));
    Ok(())
}

#[path = "hazard.rs"]
mod hazard;

#[path = "browser.rs"]
mod browser;

#[path = "catalogue.rs"]
mod catalogue;

#[path = "slots.rs"]
mod slots;

#[path = "actual_capture.rs"]
mod actual_capture;

#[test]
fn boss_catalogue_next_rejects_changed_filters() -> Result<(), Error> {
    use crate::play::mailbox::lock;
    use oteryn_client_runtime::boss_encounter::catalogue::{Page, Query};
    let (link, mut incoming, outbox) = play_channel();
    outbox.boss_encounter_initialize(true);
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.boss_encounter.catalogue_query = Some(Query {
            after: 0,
            category: 0,
            search: "old".into(),
        });
        mailbox.boss_encounter.catalogue = Some(Page {
            next: Some(64),
            points: 0,
            entries: vec![],
        });
        mailbox.boss_encounter.browser_search = "new".into();
    }
    link.boss_encounter_request(oteryn_client_ui::boss_encounter::Intent::CatalogueNext);
    assert!(incoming.try_recv().is_err());
    assert!(link.boss_encounter_panel().feedback.is_some());
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.boss_encounter.browser_search = "old".into();
        mailbox.boss_encounter.browser_category =
            oteryn_client_ui::boss_encounter::BossCategory::Bane;
    }
    link.boss_encounter_request(oteryn_client_ui::boss_encounter::Intent::CatalogueNext);
    assert!(
        incoming.try_recv().is_err(),
        "changed category reused old query"
    );
    lock(&link.mailbox).boss_encounter.browser_category =
        oteryn_client_ui::boss_encounter::BossCategory::All;
    link.boss_encounter_request(oteryn_client_ui::boss_encounter::Intent::CatalogueNext);
    let crate::combat_input::PlayCommand::Feature(command) = incoming.try_recv()? else {
        return Err("missing valid boss continuation".into());
    };
    let query = Query::decode(&command.payload).ok_or("invalid boss query")?;
    assert_eq!(query.after, 64);
    assert_eq!(query.search, "old");
    Ok(())
}

/// A background read of another boss window must not cost the opened window its own read.
#[test]
fn a_boss_window_opened_during_another_boss_request_reads_after_its_answer() -> Result<(), Error> {
    use crate::play::FeatureForm;
    let (link, mut commands, outbox) = play_channel();
    outbox.boss_encounter_initialize(true);
    let mut sent = || match commands.try_recv() {
        Ok(crate::combat_input::PlayCommand::Feature(command)) => Some(command.kind),
        _ => None,
    };
    let key = |code, modifiers| -> Result<_, Error> {
        Ok(NormalizedInputEvent::Key {
            code: KeyCode::new(code)?,
            state: ButtonState::Pressed,
            modifiers,
            repeat: false,
        })
    };
    let tick = || {
        for form in FeatureForm::all() {
            link.feature_form_tick(*form);
        }
    };
    crate::play::mailbox::lock(&link.mailbox)
        .boss_encounter
        .pending = true;
    let all = Modifiers::NONE
        .with(Modifier::Control)
        .with(Modifier::Alt)
        .with(Modifier::Shift);
    assert!(link.boss_encounter_input(&[key(13, all)?]));
    assert!(link.boss_rewards_input(&[key(
        30,
        Modifiers::one(Modifier::Control).with(Modifier::Shift)
    )?]));
    tick();
    assert_eq!(sent(), None, "the other request still waits");

    let answer = || {
        crate::play::mailbox::lock(&link.mailbox)
            .boss_encounter
            .pending = false
    };
    let mut kinds = Vec::new();
    for _ in 0..3 {
        answer();
        tick();
        kinds.extend(sent());
    }
    assert_eq!(kinds, [133, 340], "each window reads once");
    Ok(())
}
