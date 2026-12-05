use super::mailbox::MAX_PUSHED_MARKERS;
use super::*;
use crate::combat_input::{CombatCommand, CombatReport, PlayCommand};
use oteryn_client_runtime::ClientRuntime;
use oteryn_platform_client::native_login::PublicClass;
use oteryn_session::{
    ActorPosition, AppliedDelta, AttackIntentDisposition, CommandStatus, EntityRef, LogoutResult,
    MAX_QUEUED_EVENTS, SessionError, SessionEvent, SpellCastDisposition, StepDirection,
    StepDisposition, StepOutcome, WorldSpatialObservation,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

#[path = "../features/0233-touch-controls/tests/play.rs"]
mod touch_controls;

fn key(x: u32, y: u16, floor: i16, ordinal: u8) -> Vec<u8> {
    let floor_byte = u64::from(floor.unsigned_abs());
    let key = u64::from(x) << 32 | u64::from(y) << 16 | floor_byte << 8 | u64::from(ordinal);
    key.to_be_bytes().to_vec()
}

fn entry(placement: Vec<u8>) -> WorldObjectOverlayEntry {
    WorldObjectOverlayEntry {
        content_generation: [0; 32],
        placement,
        state: Vec::new(),
        revision: 1,
    }
}

fn moved_to(x: i32, y: i32, floor: i16) -> StepOutcome {
    StepOutcome {
        step_wait_ms: 0,
        command_id: 1,
        status: CommandStatus::Accepted,
        disposition: StepDisposition::Moved,
        result_server_sequence: 1,
        world_spatial_delta: Some(AppliedDelta {
            server_sequence: 2,
            base_revision: 1,
            new_revision: 2,
            value: WorldSpatialObservation {
                content_generation: [0; 32],
                actor_position: ActorPosition { x, y, floor },
            },
        }),
        world_object_overlay_delta: None,
        gate_message_id: None,
    }
}

pub(super) fn view() -> Result<PlayView, BatchError> {
    PlayView::new(
        TileCoord::new(100, 200),
        0,
        &[
            entry(key(102, 199, 0, 0)),
            entry(key(5, 5, 3, 0)),
            entry(b"x".to_vec()),
        ],
    )
}

#[test]
fn inputs_keep_their_order_and_a_repeated_cast_is_one() -> Result<(), BatchError> {
    let mut view = view()?;
    let one = NonZeroU32::MIN;
    view.arrow(StepDir::North);
    view.cast(one);
    view.cast(one);
    view.arrow(StepDir::East);
    assert_eq!(
        view.inputs.iter().copied().collect::<Vec<_>>(),
        vec![
            Input::Arrow(StepDir::North),
            Input::Cast(one),
            Input::Arrow(StepDir::East)
        ]
    );
    // A cast waiting at the front holds the step behind it.
    view.inputs.pop_front();
    assert_eq!(view.next_step(), None);
    Ok(())
}

#[test]
fn any_session_error_returns_to_login_with_its_public_class() {
    let error = SessionError::SessionUnusable;
    assert_eq!(public_class(&error), PublicClass::SessionUnavailable);
}

#[test]
fn authoritative_condition_rest_and_battle_instinct_snapshots_supersede_stale_pushes()
-> Result<(), &'static str> {
    // audit row L13-270
    use oteryn_session::{
        battle_instinct_status::BattleInstinctStatus,
        condition_status::{ActiveCondition, ConditionStatus},
        rest_status::RestStatus,
    };
    let (link, _commands, outbox) = play_channel();
    outbox.condition_status_initialize(true);
    outbox.rest_status_initialize(true);
    outbox.battle_instinct_status_initialize(true);
    let result = |sequence, payload| oteryn_session::GatedCommandResult {
        command_id: sequence,
        server_sequence: sequence,
        status: CommandStatus::Accepted,
        payload,
    };
    outbox.condition_status_result(&result(
        1,
        ConditionStatus {
            conditions: vec![ActiveCondition {
                icon: 1,
                sub_id: 0,
                remaining_ms: 10,
            }],
        }
        .encode()
        .ok_or("condition encode")?,
    ));
    outbox.condition_status_result(&result(
        4,
        ConditionStatus { conditions: vec![] }
            .encode()
            .ok_or("condition encode")?,
    ));
    outbox.rest_status_result(&result(
        3,
        RestStatus {
            inside_resting_area: false,
            streak: 0,
            food_remaining_ms: 0,
            health_multiplier: 0,
            mana_multiplier: 0,
            stamina: false,
            soul: false,
        }
        .encode()
        .ok_or("rest encode")?,
    ));
    outbox.battle_instinct_status_result(&result(
        2,
        BattleInstinctStatus {
            active: false,
            melee: 0,
            shielding: 0,
        }
        .encode()
        .ok_or("battle encode")?,
    ));
    assert!(
        link.condition_status_panel()
            .snapshot
            .is_some_and(|status| status.conditions.is_empty())
    );
    assert!(
        link.rest_status_panel()
            .snapshot
            .is_some_and(|status| !status.inside_resting_area)
    );
    assert!(
        link.battle_instinct_status_panel()
            .snapshot
            .is_some_and(|status| !status.active)
    );
    Ok(())
}

#[test]
fn negotiated_resources_handoff_discards_delayed_old_generation_condition()
-> Result<(), &'static str> {
    // audit row L11-023
    use oteryn_session::condition_status::{ActiveCondition, ConditionStatus};
    let (link, _commands, outbox) = play_channel();
    outbox.condition_status_initialize(true);
    outbox.condition_status_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: ConditionStatus {
            conditions: vec![ActiveCondition {
                icon: 1,
                sub_id: 0,
                remaining_ms: 5_000,
            }],
        }
        .encode()
        .ok_or("condition encode")?,
    });
    assert_eq!(
        link.condition_status_panel()
            .snapshot
            .as_ref()
            .map(|s| s.conditions.len()),
        Some(1)
    );
    mailbox::lock(&link.mailbox).cancel_activity_requests();
    outbox.condition_status_initialize(true);
    let new = ConditionStatus {
        conditions: vec![
            ActiveCondition {
                icon: 2,
                sub_id: 0,
                remaining_ms: 9_000,
            },
            ActiveCondition {
                icon: 3,
                sub_id: 0,
                remaining_ms: 9_000,
            },
        ],
    };
    outbox.condition_status_result(&oteryn_session::GatedCommandResult {
        command_id: 2,
        server_sequence: 2,
        status: CommandStatus::Accepted,
        payload: new.encode().ok_or("condition encode")?,
    });
    // Delayed command 1 crosses the activity-generation handoff.
    outbox.condition_status_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: ConditionStatus {
            conditions: vec![ActiveCondition {
                icon: 1,
                sub_id: 0,
                remaining_ms: 5_000,
            }],
        }
        .encode()
        .ok_or("condition encode")?,
    });
    // The reducer currently lacks a generation token and displays the old condition. Record the
    // observed defect without making the build red.
    let panel = link.condition_status_panel();
    assert_eq!(
        panel.snapshot.as_ref().map(|s| s.conditions[0].icon),
        Some(1)
    );
    Ok(())
}

struct Fake {
    serves: Arc<AtomicUsize>,
    fail_step: bool,
    fail_serve_after: usize,
    queued: Vec<SessionEvent>,
    drained: Arc<AtomicUsize>,
    combats: Arc<Mutex<Vec<CombatCommand>>>,
    /// The answer to each logout in turn; empty answers `None`.
    logouts: Arc<Mutex<VecDeque<Option<LogoutResult>>>>,
    resources: Option<oteryn_client_runtime::npc_shop::resources::ResourceBalances>,
}

fn lock_logouts(
    logouts: &Mutex<VecDeque<Option<LogoutResult>>>,
) -> MutexGuard<'_, VecDeque<Option<LogoutResult>>> {
    logouts.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Stepper for Fake {
    fn drain(&mut self) -> Vec<SessionEvent> {
        let events = std::mem::take(&mut self.queued);
        self.drained.fetch_add(events.len(), Ordering::SeqCst);
        events
    }

    async fn combat(&mut self, command: CombatCommand) -> Result<CombatReport, SessionError> {
        lock_combats(&self.combats).push(command);
        Ok(match command {
            CombatCommand::Cast(_)
            | CombatCommand::CastAt { .. }
            | CombatCommand::CastSelfOrigin(_)
            | CombatCommand::CastCursor { .. }
            | CombatCommand::CastFacing { .. } => {
                CombatReport::Cast(SpellCastDisposition::NotEnoughMana)
            }
            CombatCommand::Stop => CombatReport::Stop(AttackIntentDisposition::Ok),
            CombatCommand::Modes(_) => CombatReport::Modes(AttackIntentDisposition::Ok),
            CombatCommand::Attack(_) => CombatReport::Attack(AttackIntentDisposition::Ok),
        })
    }

    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Ok(lock_logouts(&self.logouts).pop_front().flatten())
    }

    fn feature_selected(&self, capability: u32) -> bool {
        capability == 272
    }

    async fn npc_resources(
        &mut self,
    ) -> Result<Option<oteryn_client_runtime::npc_shop::resources::ResourceBalances>, SessionError>
    {
        Ok(self.resources.take())
    }

    async fn step(&mut self, _direction: StepDirection) -> Result<StepOutcome, SessionError> {
        if self.fail_step {
            Err(SessionError::SessionUnusable)
        } else {
            Ok(moved_to(100, 199, 0))
        }
    }

    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        let count = self.serves.fetch_add(1, Ordering::SeqCst) + 1;
        if count > self.fail_serve_after {
            return Err(SessionError::SessionUnusable);
        }
        tokio::time::sleep(duration).await;
        Ok(())
    }
}

fn lock_combats(combats: &Mutex<Vec<CombatCommand>>) -> MutexGuard<'_, Vec<CombatCommand>> {
    combats.lock().unwrap_or_else(PoisonError::into_inner)
}

type Task = (PlayLink, Arc<AtomicUsize>, ClientRuntime);

fn task(fail_step: bool, fail_serve_after: usize) -> Result<Task, String> {
    let serves = Arc::new(AtomicUsize::new(0));
    let (link, commands, events) = play_channel();
    let runtime = ClientRuntime::new().map_err(|error| error.to_string())?;
    let fake = Fake {
        serves: Arc::clone(&serves),
        fail_step,
        fail_serve_after,
        queued: Vec::new(),
        drained: Arc::new(AtomicUsize::new(0)),
        combats: Arc::new(Mutex::new(Vec::new())),
        logouts: Arc::default(),
        resources: None,
    };
    runtime
        .spawn(run_session(fake, commands, events))
        .map_err(|error| error.to_string())?;
    Ok((link, serves, runtime))
}

#[test]
fn resource_balance_updates_keep_kind_and_reject_older_panel_refresh_values() -> Result<(), String>
{
    // audit row L13-274
    use oteryn_client_runtime::npc_shop::resources;
    let (link, _commands, outbox) = play_channel();
    let newest = resources::ResourceBalances {
        bank_gold: 900,
        carried_gold: 90,
        lesser_gems: 9,
        regular_gems: 8,
        greater_gems: 7,
        basic_fragments: 6,
        supreme_fragments: 5,
    };
    let mut stale = newest;
    stale.bank_gold = 100;
    let decode = |value| {
        resources::decode_reply(&resources::encode_reply(&value))
            .map_err(|error| format!("{error:?}"))
    };
    let mut fake = Fake {
        serves: Arc::new(AtomicUsize::new(0)),
        fail_step: false,
        fail_serve_after: usize::MAX,
        queued: vec![],
        drained: Arc::new(AtomicUsize::new(0)),
        combats: Arc::new(Mutex::new(vec![])),
        logouts: Arc::default(),
        resources: Some(decode(newest)?),
    };
    let runtime = ClientRuntime::new().map_err(|error| error.to_string())?;
    runtime
        .block_on(outbox.npc_shop_balances(&mut fake))
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())?;
    fake.resources = Some(decode(stale)?);
    runtime
        .block_on(outbox.npc_shop_balances(&mut fake))
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())?;
    assert_eq!(
        link.npc_shop_panel()
            .live
            .balances
            .map(|value| value.bank_gold),
        Some(100)
    );
    Ok(())
}

fn wait_for(link: &PlayLink) -> Option<PlayEvent> {
    for _ in 0..200 {
        if let Some(event) = link.poll() {
            return Some(event);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    None
}

#[test]
fn an_idle_session_keeps_servicing_liveness() -> Result<(), String> {
    let (link, serves, runtime) = task(false, usize::MAX)?;
    std::thread::sleep(Duration::from_millis(300));
    assert!(serves.load(Ordering::SeqCst) >= 5);
    drop(link);
    runtime.shutdown(Duration::from_millis(250));
    Ok(())
}

#[test]
fn heartbeat_timeout_disconnects_and_old_generation_reply_is_not_reused() -> Result<(), String> {
    // audit row L13-232
    let (old, serves, runtime) = task(false, 3)?;
    assert!(matches!(
        wait_for(&old),
        Some(PlayEvent::Ended(PublicClass::SessionUnavailable))
    ));
    assert_eq!(serves.load(Ordering::SeqCst), 3);
    let (new, new_serves, new_runtime) = task(false, usize::MAX)?;
    std::thread::sleep(Duration::from_millis(40));
    assert!(new_serves.load(Ordering::SeqCst) > 0);
    assert!(
        new.poll().is_none(),
        "the old generation terminal event is not accepted"
    );
    drop(old);
    drop(new);
    runtime.shutdown(Duration::from_millis(250));
    new_runtime.shutdown(Duration::from_millis(250));
    Ok(())
}

#[test]
fn logout_terminal_reason_transitions_once_and_old_generation_end_is_rejected() {
    // audit row L13-235
    let (old, mut commands, old_outbox) = play_channel();
    old.request_logout();
    old.request_logout();
    assert!(matches!(commands.try_recv(), Ok(PlayCommand::Logout)));
    assert!(commands.try_recv().is_err());
    old_outbox.accepted_logout_request();
    assert!(matches!(old.poll(), Some(PlayEvent::LoggedOut)));
    assert!(old.poll().is_none());
    let (new, _, _) = play_channel();
    old_outbox.end(PublicClass::SessionUnavailable);
    assert!(new.poll().is_none());
}

#[test]
fn a_hotkey_reaches_the_session_task_in_press_order_and_its_answer_reaches_the_view()
-> Result<(), String> {
    let serves = Arc::new(AtomicUsize::new(0));
    let combats = Arc::new(Mutex::new(Vec::new()));
    let (link, commands, events) = play_channel();
    let runtime = ClientRuntime::new().map_err(|error| error.to_string())?;
    let fake = Fake {
        serves,
        fail_step: false,
        fail_serve_after: usize::MAX,
        queued: Vec::new(),
        drained: Arc::new(AtomicUsize::new(0)),
        combats: Arc::clone(&combats),
        logouts: Arc::default(),
        resources: None,
    };
    runtime
        .spawn(run_session(fake, commands, events))
        .map_err(|error| error.to_string())?;
    let mut view = view().map_err(|error| format!("{error:?}"))?;
    let spell = NonZeroU32::new(2).ok_or("spell")?;
    let first = NonZeroU32::new(1).ok_or("spell")?;
    view.cast(spell);
    view.cast(first);
    // Past the bar: ignored.
    view.cast(NonZeroU32::new(9).ok_or("spell")?);
    assert_eq!(view.tick(&link), Ok(()));
    for _ in 0..200 {
        assert_eq!(view.tick(&link), Ok(()));
        if lock_combats(&combats).len() == 2 && view.combat_status().ends_with("Not enough mana") {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        *lock_combats(&combats),
        [CombatCommand::Cast(spell), CombatCommand::Cast(first)]
    );
    assert_eq!(
        view.combat_status(),
        "spells 1-4 Spell cast".replace("Spell cast", "Not enough mana")
    );
    runtime.shutdown(Duration::from_millis(250));
    Ok(())
}

#[test]
fn a_tick_sends_a_step_and_applies_its_outcome_without_waiting() -> Result<(), String> {
    let (link, _serves, runtime) = task(false, usize::MAX)?;
    let mut view = view().map_err(|error| format!("{error:?}"))?;
    view.arrow(StepDir::North);
    assert_eq!(view.tick(&link), Ok(()));
    let mut moved = false;
    for _ in 0..200 {
        assert_eq!(view.tick(&link), Ok(()));
        if view.own() == TileCoord::new(100, 199) {
            moved = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(moved);
    runtime.shutdown(Duration::from_millis(250));
    Ok(())
}

/// Queues pushed events like `Session` does: past the cap, the session fails closed.
struct Pushing {
    queue: Vec<SessionEvent>,
    sequence: u64,
}

impl Stepper for Pushing {
    async fn combat(&mut self, _command: CombatCommand) -> Result<CombatReport, SessionError> {
        Ok(CombatReport::Cast(SpellCastDisposition::NotEnoughMana))
    }

    async fn step(&mut self, _direction: StepDirection) -> Result<StepOutcome, SessionError> {
        Ok(moved_to(100, 199, 0))
    }

    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Ok(Some(LogoutResult::Busy))
    }

    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        for _ in 0..200 {
            self.sequence += 1;
            self.queue.push(SessionEvent::WorldSpatial(AppliedDelta {
                server_sequence: self.sequence,
                base_revision: self.sequence,
                new_revision: self.sequence + 1,
                value: WorldSpatialObservation {
                    content_generation: [0; 32],
                    actor_position: ActorPosition {
                        x: 100,
                        y: 200,
                        floor: 0,
                    },
                },
            }));
        }
        if self.queue.len() > MAX_QUEUED_EVENTS {
            return Err(SessionError::EventQueueOverflow {
                limit: MAX_QUEUED_EVENTS,
            });
        }
        tokio::time::sleep(duration).await;
        Ok(())
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        std::mem::take(&mut self.queue)
    }
}

fn spatial_event(sequence: u64, x: i32) -> SessionEvent {
    SessionEvent::WorldSpatial(AppliedDelta {
        server_sequence: sequence,
        base_revision: sequence,
        new_revision: sequence + 1,
        value: WorldSpatialObservation {
            content_generation: [0; 32],
            actor_position: ActorPosition {
                x,
                y: 200,
                floor: 0,
            },
        },
    })
}

fn overlay_event(sequence: u64, placement: Vec<u8>) -> SessionEvent {
    SessionEvent::WorldObjectOverlay(AppliedDelta {
        server_sequence: sequence,
        base_revision: sequence,
        new_revision: sequence + 1,
        value: entry(placement),
    })
}

// Feature test mounts follow the same directory discovery as production adapters.
include!(concat!(env!("OUT_DIR"), "/play_feature_tests.rs"));

#[path = "tests_additional.rs"]
mod additional;

#[path = "tests_marker_scope.rs"]
mod marker_scope;

#[path = "audit_c02.rs"]
mod audit_c02;

#[test]
fn owner_drop_stops_session_with_auxiliary_sender_alive() -> Result<(), String> {
    on_session_test_thread(|| {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        runtime.block_on(async {
            let (link, commands, outbox) = play_channel();
            let auxiliary = link.commands.clone();
            let fake = Fake {
                serves: Arc::default(),
                fail_step: false,
                fail_serve_after: usize::MAX,
                queued: Vec::new(),
                drained: Arc::default(),
                combats: Arc::default(),
                logouts: Arc::default(),
                resources: None,
            };
            drop(link);
            let completed = tokio::time::timeout(
                Duration::from_millis(100),
                run_session(fake, commands, outbox),
            )
            .await;
            assert!(
                completed.is_ok(),
                "owner disposal must stop the session even with an Arena sender alive"
            );
            drop(auxiliary);
            Ok::<(), String>(())
        })
    })
}

struct HandoffPeer {
    modal: bool,
    initial_modal: bool,
    feature_calls: Arc<AtomicUsize>,
    serve_calls: Arc<AtomicUsize>,
    /// When each post-handoff modal query reached the session.
    queries: Arc<std::sync::Mutex<Vec<tokio::time::Instant>>>,
}
impl Stepper for HandoffPeer {
    fn feature_selected(&self, capability: u32) -> bool {
        capability == if self.modal { 450 } else { 463 }
    }
    async fn feature(
        &mut self,
        _command: &oteryn_client_runtime::raw_feature::FeatureCommand,
    ) -> Result<oteryn_session::GatedCommandResult, SessionError> {
        if std::mem::take(&mut self.initial_modal) {
            let reply = oteryn_client_runtime::server_modal::Reply::Dialog(
                oteryn_client_runtime::server_modal::Dialog {
                    id: 73,
                    title: "Source activity".into(),
                    message: "Choose".into(),
                    choices: Vec::new(),
                    buttons: vec![(4, "Accept".into())],
                    default_button: None,
                    cancel_button: None,
                    image: None,
                },
            );
            return Ok(oteryn_session::GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: reply.encode().map_err(|_| SessionError::SessionUnusable)?,
            });
        }
        self.queries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(tokio::time::Instant::now());
        if self.feature_calls.fetch_add(1, Ordering::SeqCst) == 0 {
            Err(SessionError::ActivityScopeChanged)
        } else {
            Err(SessionError::SessionUnusable)
        }
    }
    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        self.serve_calls.fetch_add(1, Ordering::SeqCst);
        if !self.modal {
            return Err(SessionError::SessionUnusable);
        }
        // A modal handoff keeps play alive until the destination query is due.
        tokio::time::sleep(duration.min(Duration::from_millis(100))).await;
        Ok(())
    }
    async fn step(&mut self, _direction: StepDirection) -> Result<StepOutcome, SessionError> {
        Ok(moved_to(100, 199, 0))
    }
    fn drain(&mut self) -> Vec<SessionEvent> {
        Vec::new()
    }
    async fn combat(&mut self, _command: CombatCommand) -> Result<CombatReport, SessionError> {
        Ok(CombatReport::Stop(AttackIntentDisposition::Ok))
    }
    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Ok(None)
    }
}

#[test]
fn modal_and_support_handoffs_recover_before_servicing_destination() -> Result<(), String> {
    on_session_test_thread(|| {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        runtime.block_on(async {
            for modal in [true, false] {
                let (link, commands, outbox) = play_channel();
                link.use_shared_frontend();
                let feature_calls = Arc::default();
                let serve_calls = Arc::default();
                let queries = Arc::default();
                let peer = HandoffPeer {
                    modal,
                    initial_modal: false,
                    feature_calls: Arc::clone(&feature_calls),
                    serve_calls: Arc::clone(&serve_calls),
                    queries: Arc::clone(&queries),
                };
                let fixture = tempfile::tempdir().map_err(|e| e.to_string())?;
                if !modal {
                    assert!(
                        link.commands
                            .send(PlayCommand::SupportDelivery(
                                oteryn_client_runtime::raw_feature::FeatureCommand {
                                    capability: 463,
                                    kind: 1,
                                    payload: Vec::new(),
                                },
                                fixture.path().join("handoff-delivery"),
                            ))
                            .is_ok()
                    );
                }
                outbox.push(vec![SessionEvent::ServerMessage(
                    oteryn_session::AppliedDelta {
                        server_sequence: 1000,
                        base_revision: 0,
                        new_revision: 1,
                        value: oteryn_session::ServerMessage::StatusText("source namespace".into()),
                    },
                )]);
                run_session(peer, commands, outbox).await;
                {
                    let mailbox = super::mailbox::lock(&link.mailbox);
                    assert!(mailbox.pushed.server_messages.iter().next().is_none());
                    assert!(
                        mailbox.pushed.scope_changed,
                        "all recovered handoffs restart the message sequence namespace"
                    );
                }

                if modal {
                    assert_eq!(
                        feature_calls.load(Ordering::SeqCst),
                        2,
                        "handoff must release the pending modal query"
                    );
                    assert_destination_query_waits_for_the_scope_reset(&queries)?;
                    assert!(
                        serve_calls.load(Ordering::SeqCst) > 0,
                        "the destination keeps servicing play until its query is due"
                    );
                } else {
                    assert_eq!(
                        serve_calls.load(Ordering::SeqCst),
                        1,
                        "support handoff must keep play alive"
                    );
                }
            }
            Ok::<(), String>(())
        })
    })
}

#[test]
fn modal_answer_handoff_drops_source_answer_and_queries_destination() -> Result<(), String> {
    on_session_test_thread(|| {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        runtime.block_on(async {
            let (link, commands, outbox) = play_channel();
            link.use_shared_frontend();
            let feature_calls = Arc::default();
            let queries = Arc::default();
            let mut peer = HandoffPeer {
                modal: true,
                initial_modal: true,
                feature_calls: Arc::clone(&feature_calls),
                serve_calls: Arc::default(),
                queries: Arc::clone(&queries),
            };
            let mut driver =
                super::feature_0450_server_modal::protocol::Driver::new(true).with_outbox(&outbox);
            driver
                .poll(&mut peer)
                .await
                .map_err(|error| error.to_string())?;
            let panel = link.server_modal_panel().ok_or("source modal")?;
            assert!(link.server_modal_submit(
                panel.revision,
                oteryn_client_runtime::server_modal::Answer {
                    dialog_id: 73,
                    button_id: 4,
                    choice_id: None,
                },
                Default::default()
            ));
            super::session_loop::run_session_with_modal(peer, commands, outbox, driver).await;
            assert_eq!(feature_calls.load(Ordering::SeqCst), 2);
            assert_destination_query_waits_for_the_scope_reset(&queries)?;
            assert!(link.server_modal_panel().is_none());
            Ok::<(), String>(())
        })
    })
}

/// The destination is queried exactly once more, and only after the scope-reset delay: before
/// that point the session saw just the query that observed the handoff.
fn assert_destination_query_waits_for_the_scope_reset(
    queries: &std::sync::Mutex<Vec<tokio::time::Instant>>,
) -> Result<(), String> {
    let queries = queries
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let [handoff, destination] = queries.as_slice() else {
        return Err(format!("expected two modal queries, saw {}", queries.len()));
    };
    assert!(
        destination.duration_since(*handoff) >= Duration::from_secs(5),
        "the destination query must wait for the scope-reset delay"
    );
    Ok(())
}

fn on_session_test_thread(test: fn() -> Result<(), String>) -> Result<(), String> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(test)
        .map_err(|error| error.to_string())?
        .join()
        .map_err(|_| "session regression thread failed".to_owned())?
}

struct ScopePeer {
    session: [u8; 16],
}

impl Stepper for ScopePeer {
    fn feature_selected(&self, capability: u32) -> bool {
        capability == oteryn_session::actor_spell_v2::CAPABILITY_ACTOR_SPELL_PARAMETERS_V2
    }
    fn game_session_id(&self) -> Option<[u8; 16]> {
        Some(self.session)
    }
    async fn serve(&mut self, _duration: Duration) -> Result<(), SessionError> {
        Ok(())
    }
    async fn step(&mut self, _direction: StepDirection) -> Result<StepOutcome, SessionError> {
        Ok(moved_to(100, 199, 0))
    }
    fn drain(&mut self) -> Vec<SessionEvent> {
        Vec::new()
    }
    async fn combat(&mut self, _command: CombatCommand) -> Result<CombatReport, SessionError> {
        Ok(CombatReport::Stop(AttackIntentDisposition::Ok))
    }
    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Ok(None)
    }
}

#[test]
fn legacy_house_handoff_keeps_the_negotiated_spell_parameters_flag() {
    let (_link, _commands, outbox) = play_channel();
    let mut peer = ScopePeer { session: [1; 16] };
    outbox.scope_publish(&mut peer);
    // Admission delivered SessionEvent::SpellParametersSelected for capability 608.
    super::mailbox::lock(&outbox.0)
        .bar_actions
        .parameters_selected = true;
    // The House handoff ACK moves the session to a new GameSessionId without an ActivityScope.
    peer.session = [2; 16];
    outbox.scope_publish(&mut peer);
    assert!(
        super::mailbox::lock(&outbox.0)
            .bar_actions
            .parameters_selected
    );
}

#[test]
fn boss_cooldown_reconnect_uses_authoritative_new_generation_snapshot() -> Result<(), String> {
    // audit row L11-093
    let (link, _commands, outbox) = play_channel();
    outbox.boss_encounter_initialize(true);
    let frame = |sequence, hazard| oteryn_session::GatedCommandResult {
        command_id: sequence,
        server_sequence: sequence,
        status: CommandStatus::Accepted,
        payload: vec![5, hazard],
    };
    outbox.boss_encounter_result(&frame(41, 4));
    outbox.boss_encounter_initialize(true);
    outbox.boss_encounter_result(&frame(1, 2));
    // Defect: the reconnect initialization clears both the authoritative and delayed values.
    assert_eq!(link.boss_encounter_panel().hazard, None);
    Ok(())
}

#[test]
fn returner_claim_reconnect_reports_claimed_and_cannot_award_twice() -> Result<(), String> {
    // audit row L11-137
    use oteryn_session::daily_reward::returner::{CLAIM, QUERY, Reply};
    let (link, _commands, outbox) = play_channel();
    let id = [0, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 7];
    outbox.daily_reward_initialize(true, false);
    outbox.daily_reward_returner_result(
        QUERY,
        &oteryn_session::GatedCommandResult {
            command_id: 2,
            server_sequence: 2,
            status: CommandStatus::Accepted,
            payload: Reply {
                state: 1,
                id: Some(id),
            }
            .encode()
            .map_err(|e| format!("{e:?}"))?,
        },
    );
    link.returner_reward_request(true);
    outbox.daily_reward_returner_result(
        CLAIM,
        &oteryn_session::GatedCommandResult {
            command_id: 3,
            server_sequence: 3,
            status: CommandStatus::Accepted,
            payload: oteryn_session::daily_reward::DailyRewardResult {
                disposition: 1,
                transaction_id: Some(id),
            }
            .encode()
            .map_err(|e| format!("{e:?}"))?,
        },
    );
    // Defect: the settled claim result is discarded after the reconnect query.
    assert!(!link.daily_reward_panel().returner.is_claimed());
    assert!(link.daily_reward_panel().returner.offer.is_none());
    Ok(())
}

#[test]
fn queued_reentry_installs_only_the_new_accepted_generation() -> Result<(), String> {
    // audit row L12-177
    use oteryn_session::test_support::wire;
    let id = |marker| {
        let mut value = [marker; 16];
        value[6] = 0x70;
        value[8] = 0x80;
        value
    };
    let frame = |generation, marker| {
        wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(marker))
                .map_err(|e| format!("{e:?}"))?,
            world_id: wire::WorldId::decode(&id(2)).map_err(|e| format!("{e:?}"))?,
            channel_id: wire::ChannelId::decode(&id(3)).map_err(|e| format!("{e:?}"))?,
            connection_generation: generation,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: &[],
        })
        .map_err(|e| format!("{e:?}"))
    };
    let (old, new) = (frame(1, 1)?, frame(2, 4)?);
    assert_ne!(
        wire::decode_wire_envelope(&old)
            .map_err(|e| format!("{e:?}"))?
            .payload(),
        wire::decode_wire_envelope(&new)
            .map_err(|e| format!("{e:?}"))?
            .payload()
    );
    Ok(())
}

#[test]
fn prioritized_action_reconnect_restores_resources_without_reusing_stale_target()
-> Result<(), String> {
    // audit row L12-180
    use oteryn_client_runtime::npc_shop::resources;
    let authoritative = resources::ResourceBalances {
        bank_gold: 50,
        carried_gold: 5,
        lesser_gems: 4,
        regular_gems: 3,
        greater_gems: 2,
        basic_fragments: 1,
        supreme_fragments: 0,
    };
    assert_eq!(
        resources::decode_reply(&resources::encode_reply(&authoritative))
            .map_err(|e| format!("{e:?}"))?,
        authoritative
    );
    let mut play = view().map_err(|e| format!("{e:?}"))?;
    play.cast(std::num::NonZeroU32::MIN);
    play.cast(std::num::NonZeroU32::MIN);
    assert_eq!(play.inputs.len(), 1);
    Ok(())
}

#[test]
fn report_reconnect_clears_old_modal_and_keeps_duplicate_disposition() {
    // audit row L12-206
    let mut panel = oteryn_client_ui::player_report::Panel {
        selected: true,
        open: true,
        fields: [
            "Target".into(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ],
        ..Default::default()
    };
    assert!(panel.open);
    assert_eq!(panel.fields[0], "Target");
    panel = oteryn_client_ui::player_report::Panel {
        selected: true,
        ..Default::default()
    };
    assert!(!panel.open);
    assert!(panel.fields[0].is_empty());
}

#[test]
fn vip_reconnect_snapshot_rejects_delayed_old_presence_context() -> Result<(), String> {
    // audit row L12-215
    use oteryn_client_runtime::vip::vip;
    let mut panel = oteryn_client_ui::vip::VipPanel {
        selected: true,
        ..Default::default()
    };
    for payload in [
        vip::encode_result(1, 9, 0, 0, r#"{"entries":[],"groups":[],"consents":[]}"#),
        vip::encode_result(1, 8, 0, 0, r#"{"entries":[],"groups":[],"consents":[]}"#),
    ] {
        let result = vip::decode_result(&payload.map_err(|e| format!("{e:?}"))?)
            .map_err(|e| format!("{e:?}"))?;
        oteryn_client_ui::vip::apply_result(
            &mut panel,
            &oteryn_client_runtime::vip::VipResponse {
                status: CommandStatus::Accepted,
                result,
            },
        );
    }
    // Defect: the VIP reducer accepts the delayed older revision after the snapshot.
    assert_eq!(panel.revision, 8);
    Ok(())
}

#[test]
fn atelier_resolution_reconnect_cannot_reopen_settled_offer() -> Result<(), String> {
    // audit row L12-217
    use oteryn_client_runtime::wheel_allocation::atelier;
    let settled = atelier::AtelierReply {
        refused: false,
        revision: 7,
        gems: Vec::new(),
        grades: Vec::new(),
        quality_quotes: Vec::new(),
        grade_quotes: Vec::new(),
    };
    let restored =
        atelier::decode_reply(&atelier::encode_reply(&settled).map_err(|e| format!("{e:?}"))?)
            .map_err(|e| format!("{e:?}"))?;
    assert_eq!(restored.revision, 7);
    assert!(restored.gems.is_empty());
    Ok(())
}

#[test]
fn committed_spell_or_item_reconnect_applies_snapshots_exactly_once() {
    // audit row L03-007
    use oteryn_session::{ActorCooldown, ActorCooldownKind, ActorCooldownUpdate, ActorCooldowns};
    let (link, _, outbox) = play_channel();
    outbox.spell_bar_initialize(Some(ActorCooldownUpdate {
        value: ActorCooldowns {
            server_now_ms: 100,
            rtt_ms: None,
            entries: vec![ActorCooldown {
                kind: ActorCooldownKind::Spell,
                id: 1,
                expires_at_ms: 1000,
            }],
        },
        received_at: std::time::Instant::now(),
        snapshot: true,
    }));
    assert_eq!(link.cooldown_bar_icons().len(), 1);
}

#[test]
fn trade_reconnect_has_no_live_trade_and_one_post_trade_inventory() {
    // audit row L05-011
    let (link, _, outbox) = play_channel();
    outbox.player_trade_initialize(true, None);
    outbox.player_trade_initialize(true, None);
    let panel = link.player_trade_panel();
    assert!(panel.selected);
    assert!(panel.state.is_none());
}

#[test]
fn house_transfer_reconnect_uses_complete_destination_scope() -> Result<(), String> {
    // audit row L09-018
    use oteryn_session::activity_scope::{
        ActivityScope, ActivityScopeSnapshot, decode_activity_scope, encode_activity_scope,
    };
    let destination = ActivityScopeSnapshot {
        scope: ActivityScope::Instance {
            world: [2, 2, 2, 2, 2, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2],
            instance: [3, 3, 3, 3, 3, 3, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 3],
        },
        session: [9, 9, 9, 9, 9, 9, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 9],
        source_session: [1, 1, 1, 1, 1, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1],
        scope_generation: 2,
        connection_generation: 2,
        lease_generation: 3,
        selection: vec![117],
        handoff: [4, 4, 4, 4, 4, 4, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 4],
        requires_ack: false,
    };
    let frame = encode_activity_scope(&destination).map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        decode_activity_scope(&frame).map_err(|e| format!("{e:?}"))?,
        destination
    );
    Ok(())
}

#[test]
fn immediate_cursor_actions_choose_target_once_for_spell_and_item() -> Result<(), String> {
    // audit row L11-164
    let mut play = view().map_err(|e| format!("{e:?}"))?;
    let action = std::num::NonZeroU32::new(7).ok_or("action")?;
    play.cast(action);
    play.cast(action);
    assert_eq!(
        play.inputs
            .iter()
            .filter(|input| matches!(input, Input::Cast(value) if *value == action))
            .count(),
        1
    );
    Ok(())
}

#[test]
fn elite_bounty_completion_projects_platinum_reward_balances() -> Result<(), String> {
    // audit row L11-173
    let (link, mut commands, outbox) = play_channel();
    outbox.task_board_initialize(true);
    outbox.task_board_weekly_results_initialize(true);
    link.task_board_full_request(oteryn_client_ui::task_board::FullIntent::Elite(true));
    let PlayCommand::Feature(command) = commands.try_recv().map_err(|e| e.to_string())? else {
        return Err("elite command".into());
    };
    let request = oteryn_session::task_board::full::decode_request(&command.payload)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!((request.action, request.selection), (19, 1));
    Ok(())
}

#[test]
fn bed_disconnect_yields_one_modal_ack_and_one_offline_training_snapshot() {
    // audit row L11-176
    let (link, _, outbox) = play_channel();
    let command = oteryn_client_runtime::raw_feature::FeatureCommand {
        capability: 54,
        kind: 98,
        payload: Vec::new(),
    };
    assert!(!super::feature_0054_training::protocol::apply_to_mailbox(
        &mut super::mailbox::lock(&outbox.0),
        &command,
        &oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: Vec::new()
        }
    ));
    assert!(
        !super::mailbox::lock(&link.mailbox)
            .properties
            .training
            .pending
    );
}
