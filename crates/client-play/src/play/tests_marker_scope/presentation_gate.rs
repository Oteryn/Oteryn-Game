use super::*;
use crate::play::mailbox::lock;

type Error = Box<dyn std::error::Error + Send + Sync>;

struct Destination {
    scope: ActivityScopeSnapshot,
    events: Vec<SessionEvent>,
    cooldown_snapshot: oteryn_session::ActorCooldownUpdate,
    queries: Arc<Mutex<Vec<u32>>>,
    served: Arc<tokio::sync::Notify>,
}
impl Stepper for Destination {
    async fn feature_exchange(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
        _: Option<crate::play::feature_0195_weapon_proficiency::protocol::receipt::SubmissionStamp>,
        progress: &oteryn_session::ExchangeProgress,
    ) -> Result<oteryn_session::GatedCommandResult, SessionError> {
        let reply = self.feature(command).await?;
        crate::play::tests::tests_audit::fixture_feature_exchange(command, progress, reply)
    }

    fn feature_selected(&self, capability: u32) -> bool {
        matches!(capability, 199 | 449 | 450 | 451 | 487 | 506 | 611)
            && self.scope.selection.contains(&capability)
    }
    fn server_mechanic_selected(&self, capability: u32) -> bool {
        capability == 154 && self.scope.selection.contains(&capability)
    }
    fn feature_snapshot(&self, domain: u32) -> Option<Vec<u8>> {
        (domain == 99)
            .then(|| encode_activity_scope(&self.scope).ok())
            .flatten()
    }
    fn actor_cooldown_snapshot(&self) -> Option<oteryn_session::ActorCooldownUpdate> {
        Some(self.cooldown_snapshot.clone())
    }
    async fn feature(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
    ) -> Result<oteryn_session::GatedCommandResult, SessionError> {
        self.queries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(command.capability);
        Ok(oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: if command.capability == 451 {
                CommandStatus::Accepted
            } else {
                CommandStatus::Rejected
            },
            payload: if command.capability == 451 {
                marks().encode().ok_or(SessionError::SessionUnusable)?
            } else {
                vec![]
            },
        })
    }
    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        self.served.notify_one();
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

fn marks() -> oteryn_client_ui::personal_map_marks::PersonalMapMarks {
    use oteryn_client_ui::personal_map_marks::{PersonalMapMark, PersonalMapMarks};
    PersonalMapMarks(vec![PersonalMapMark {
        key: "destination".into(),
        x: 31948,
        y: 31924,
        floor: 7,
        text: "Treasure".into(),
    }])
}

#[tokio::test]
async fn modal_and_marks_wait_for_presentation_then_keep_fetched_marks() -> Result<(), Error> {
    let mut id = [1; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    let mut session = id;
    session[15] = 2;
    let scope = ActivityScopeSnapshot {
        handoff: id,
        source_session: id,
        session,
        scope: ActivityScope::Instance {
            world: id,
            instance: id,
        },
        scope_generation: 2,
        connection_generation: 1,
        lease_generation: 2,
        selection: vec![117, 450, 451],
        requires_ack: false,
    };
    let (link, commands, outbox) = play_channel();
    let queries = Arc::<Mutex<Vec<u32>>>::default();
    let served = Arc::new(tokio::sync::Notify::new());
    use oteryn_session::{ActorCooldown, ActorCooldownKind, ActorCooldownUpdate, ActorCooldowns};
    let decoded_at = std::time::Instant::now();
    let spell = std::num::NonZeroU32::MIN;
    let cooldown_snapshot = ActorCooldownUpdate {
        value: ActorCooldowns {
            server_now_ms: 1000,
            rtt_ms: None,
            entries: vec![ActorCooldown {
                kind: ActorCooldownKind::Spell,
                id: spell.get(),
                expires_at_ms: 91_000,
            }],
        },
        received_at: decoded_at,
        snapshot: true,
    };
    let unaffected = std::num::NonZeroU32::new(2).ok_or("unaffected spell")?;
    let mut cooldown_snapshot = cooldown_snapshot;
    cooldown_snapshot.value.entries.push(ActorCooldown {
        kind: ActorCooldownKind::Spell,
        id: unaffected.get(),
        expires_at_ms: 11_000,
    });
    let mut shortened = cooldown_snapshot.clone();
    shortened.value.entries.truncate(1);
    shortened.snapshot = false;
    shortened.value.server_now_ms = 0;
    shortened.value.entries[0].expires_at_ms = 30_000;
    let task = tokio::spawn(run_session(
        Destination {
            events: vec![
                SessionEvent::ActivityScope(AppliedDelta {
                    server_sequence: 1,
                    base_revision: 0,
                    new_revision: 1,
                    value: scope.clone(),
                }),
                SessionEvent::ActorCooldowns(AppliedDelta {
                    server_sequence: 2,
                    base_revision: 0,
                    new_revision: 1,
                    value: shortened,
                }),
            ],
            cooldown_snapshot,
            scope,
            queries: queries.clone(),
            served: served.clone(),
        },
        commands,
        outbox,
    ));
    tokio::time::timeout(Duration::from_secs(2), served.notified()).await?;
    assert!(
        queries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty(),
        "destination modal or mark query ran before presentation"
    );
    assert_eq!(
        lock(&link.mailbox)
            .spell_bar
            .remaining_ms_at(spell, &[], decoded_at),
        30_000,
        "destination delta must apply while the scope waits for presentation"
    );
    assert_eq!(
        lock(&link.mailbox)
            .spell_bar
            .remaining_ms_at(unaffected, &[], decoded_at),
        10_000,
        "destination snapshot must be installed before presentation"
    );
    let mut view = view()?;
    view.tick(&link).map_err(|error| format!("{error:?}"))?;
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            served.notified().await;
            if queries
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .contains(&451)
            {
                break;
            }
        }
    })
    .await?;
    assert_eq!(
        lock(&link.mailbox).pushed.personal_map_marks,
        Some(Ok(marks()))
    );
    assert_eq!(
        *queries.lock().unwrap_or_else(PoisonError::into_inner),
        vec![450, 451]
    );
    assert_eq!(
        lock(&link.mailbox)
            .spell_bar
            .remaining_ms_at(spell, &[], decoded_at),
        30_000,
        "destination initialization must preserve the shortened cooldown"
    );
    drop(link);
    task.await?;
    Ok(())
}

#[test]
fn ambient_stop_before_activity_scope_reaches_shell() -> Result<(), Error> {
    use oteryn_session::{PresentationEvent, PresentationEventKind, PresentationSource};

    let mut id = [1; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    let mut session = id;
    session[15] = 2;
    let scope = ActivityScopeSnapshot {
        handoff: id,
        source_session: id,
        session,
        scope: ActivityScope::Instance {
            world: id,
            instance: id,
        },
        scope_generation: 2,
        connection_generation: 1,
        lease_generation: 2,
        selection: vec![288],
        requires_ack: false,
    };
    let ambient = |cue_id, server_sequence| {
        SessionEvent::Presentation(AppliedDelta {
            server_sequence,
            base_revision: server_sequence - 1,
            new_revision: server_sequence,
            value: vec![PresentationEvent {
                decision_ordinal: 1,
                emission_ordinal: 1,
                kind: PresentationEventKind::AmbientSound { cue_id },
            }],
        })
    };
    let (link, _commands, outbox) = play_channel();
    outbox.push(vec![
        ambient(7, 1),
        ambient(0, 2),
        SessionEvent::ActivityScope(AppliedDelta {
            server_sequence: 3,
            base_revision: 0,
            new_revision: 1,
            value: scope,
        }),
    ]);
    let Some(PlayEvent::Pushed(pushed)) = link.poll() else {
        return Err("missing scope handoff".into());
    };
    assert!(pushed.scope_changed);
    assert_eq!(
        pushed.sounds,
        vec![crate::play::SoundCue {
            id: 0,
            source: PresentationSource::Global,
            ambient: true,
            place: crate::play::SoundPlace::Here,
        }]
    );
    Ok(())
}

#[test]
fn queued_cyclopedia_intent_drains_after_activity_scope_handoff() -> Result<(), Error> {
    use oteryn_client_ui::cyclopedia_character::Intent;

    let (link, mut commands, outbox) = play_channel();
    outbox.cyclopedia_character_initialize(true);
    link.blessings_request();
    let PlayCommand::Feature(blessings) = commands.try_recv()? else {
        return Err("expected the source Blessings request".into());
    };
    assert!(outbox.start_cyclopedia_exchange(&blessings).is_some());
    assert!(link.cyclopedia_character_request(Intent::SelectTab(
        oteryn_session::cyclopedia_character::CharacterTab::Offence,
    )));
    assert!(commands.try_recv().is_err());
    let mut id = [1; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    let mut session = id;
    session[15] = 2;
    let mut destination = Destination {
        scope: ActivityScopeSnapshot {
            handoff: id,
            source_session: id,
            session,
            scope: ActivityScope::Instance {
                world: id,
                instance: id,
            },
            scope_generation: 2,
            connection_generation: 1,
            lease_generation: 2,
            selection: vec![117, 199, 487],
            requires_ack: false,
        },
        events: vec![],
        cooldown_snapshot: oteryn_session::ActorCooldownUpdate {
            value: oteryn_session::ActorCooldowns {
                server_now_ms: 1,
                rtt_ms: None,
                entries: vec![],
            },
            received_at: std::time::Instant::now(),
            snapshot: true,
        },
        queries: Default::default(),
        served: Default::default(),
    };
    assert!(outbox.scope_publish(&mut destination));
    link.scope_presented(session);
    assert!(outbox.scope_needs_initialize());
    crate::play::session_initialize::initialize_scope(&destination, &outbox)?;
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::Feature(command) if command.payload == [8, 0, 0, 20]
    ));
    outbox.cyclopedia_character_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Rejected,
        payload: vec![],
    });

    link.blessings_request();
    assert!(
        matches!(commands.try_recv()?, PlayCommand::Feature(command) if command.payload == [6, 0, 0, 20])
    );
    assert!(link.cyclopedia_character_request(Intent::OwnVocation));
    assert!(commands.try_recv().is_err());
    outbox.cyclopedia_character_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Rejected,
        payload: vec![],
    });
    let reply = commands
        .try_recv()
        .map_err(|_| "destination did not send the queued lookup")?;
    assert!(matches!(reply, PlayCommand::Feature(command) if command.payload == [1, 0, 0, 20]));
    Ok(())
}

#[test]
fn reply_bound_lookup_survives_handoff_before_wire_dispatch() -> Result<(), Error> {
    use oteryn_client_ui::cyclopedia_character::Intent;
    let (link, commands, outbox) = play_channel();
    let receiver = Arc::new(Mutex::new(commands));
    outbox.scope_receiver(&receiver);
    outbox.cyclopedia_character_initialize(true);
    outbox.cyclopedia_character_extensions(true, false);
    link.blessings_request();
    assert!(matches!(
        outbox.scope_command(&receiver)?,
        PlayCommand::Feature(command) if command.payload == [6, 0, 0, 20]
    ));
    assert!(link.cyclopedia_character_request(Intent::OwnVocation));
    link.request(crate::input::StepDir::North);
    outbox.cyclopedia_character_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Rejected,
        payload: vec![],
    });
    assert!(
        link.fixture_step_command(outbox.scope_command(&receiver)?)
            .is_some()
    );
    let mut id = [1; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    let mut session = id;
    session[15] = 2;
    let mut destination = Destination {
        scope: ActivityScopeSnapshot {
            handoff: id,
            source_session: id,
            session,
            scope: ActivityScope::Instance {
                world: id,
                instance: id,
            },
            scope_generation: 2,
            connection_generation: 1,
            lease_generation: 2,
            selection: vec![117, 199, 487],
            requires_ack: false,
        },
        events: vec![],
        cooldown_snapshot: oteryn_session::ActorCooldownUpdate {
            value: oteryn_session::ActorCooldowns {
                server_now_ms: 1,
                rtt_ms: None,
                entries: vec![],
            },
            received_at: std::time::Instant::now(),
            snapshot: true,
        },
        queries: Default::default(),
        served: Default::default(),
    };
    assert!(outbox.scope_publish(&mut destination));
    link.scope_presented(session);
    assert!(outbox.scope_needs_initialize());
    crate::play::session_initialize::initialize_scope(&destination, &outbox)?;
    let command = outbox
        .scope_command(&receiver)
        .map_err(|_| "handoff discarded lookup awaiting wire dispatch")?;
    assert!(matches!(command, PlayCommand::Feature(command) if command.payload == [1, 0, 0, 20]));
    assert!(outbox.scope_command(&receiver).is_err());
    Ok(())
}

#[path = "cyclopedia_lifecycle.rs"]
pub mod cyclopedia_lifecycle;

#[cfg(bevy_shell)]
#[path = "paging_sweep.rs"]
pub mod paging_sweep;
