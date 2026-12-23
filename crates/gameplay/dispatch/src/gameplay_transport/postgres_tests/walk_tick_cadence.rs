//! Exercise target-move scheduling through the admitted connection and its wire command.
use super::TestResult;
use super::autowalk_fixtures::{at, read, send};
use super::fixture::debug;
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition, MovementPositionSnapshot,
};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession, FirstEntryOutcome, FreshAdmissionAttempt,
    FreshAdmissionAuthority, IDLE_LIVENESS, SessionContinuity, StepOutcome, serve_admitted,
};
use crate::gameplay_transport::{AutoWalkRoute, AutoWalkTarget};
use oteryn_protocol_oteryn::target_move::{
    COMMAND_TYPE_TARGET_MOVE_INTENT, TargetMoveIntent, encode_target_move_intent,
};
use oteryn_protocol_oteryn::world_spatial::{
    ActorPosition, StepDirection, StepDisposition, WorldSpatialObservation,
};
use oteryn_protocol_oteryn::world_spatial_entities::decode_world_spatial_entities_delta_with_item_handles;
use oteryn_protocol_oteryn::{MessageType, decode_state_delta, decode_wire_envelope};
use std::cell::{Cell, RefCell};
use std::time::Duration;
use tokio::time::Instant;

const STEP: Duration = Duration::from_millis(400);
const BEAT: Duration = Duration::from_millis(50);
const STEPS: u32 = 3;

struct WalkOwner {
    runtime: RefCell<ChannelRuntimeV1>,
    first_due: Cell<Option<Instant>>,
    starts: RefCell<Vec<Instant>>,
    commits: RefCell<Vec<Instant>>,
}

fn wire(at: MovementLocalPosition) -> ActorPosition {
    ActorPosition {
        x: at.x,
        y: at.y,
        floor: at.floor,
    }
}

fn observation(at: MovementLocalPosition) -> WorldSpatialObservation {
    WorldSpatialObservation {
        content_generation: [2; 32],
        actor_position: wire(at),
    }
}

impl FreshAdmissionAuthority for WalkOwner {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(&self, actor: ExactActorRef) -> Option<WorldSpatialObservation> {
        let at = self
            .runtime
            .borrow_mut()
            .borrow_movement_position()
            .read(actor)
            .ok()?;
        Some(observation(at.position()))
    }

    async fn item_walk_route(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        target: AutoWalkTarget,
    ) -> Result<Option<AutoWalkRoute>, ()> {
        assert!(matches!(target, AutoWalkTarget::Cell(goal) if goal == wire(at(4, 1))));
        let mut runtime = self.runtime.borrow_mut();
        runtime
            .player_control_facts(actor, session)
            .map_err(|_| ())?;
        let expected = runtime
            .borrow_movement_position()
            .read(actor)
            .map_err(|_| ())?;
        self.first_due.set(Some(Instant::now()));
        Ok(Some(AutoWalkRoute {
            expected,
            steps: [StepDirection::East; STEPS as usize].into(),
            follow: None,
            deferred: false,
        }))
    }

    async fn item_walk_valid(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        expected: MovementPositionSnapshot,
    ) -> bool {
        let mut runtime = self.runtime.borrow_mut();
        runtime.player_control_facts(actor, session).is_ok()
            && runtime.borrow_movement_position().read(actor) == Ok(expected)
    }

    async fn item_walk_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        expected: MovementPositionSnapshot,
        direction: StepDirection,
        _: Option<(ExactActorRef, MovementPositionSnapshot)>,
    ) -> (
        StepOutcome,
        Option<Duration>,
        Option<MovementPositionSnapshot>,
    ) {
        self.starts.borrow_mut().push(Instant::now());
        // Model the owner wait seen by S7, using virtual time and no runtime guard.
        tokio::time::sleep(Duration::from_millis(125)).await;
        let mut runtime = self.runtime.borrow_mut();
        assert!(runtime.player_control_facts(actor, session).is_ok());
        assert_eq!(direction, StepDirection::East);
        let from = expected.position();
        let to = at(from.x + 1, from.y);
        let Ok(current) = runtime.borrow_movement_position().commit_step(expected, to) else {
            return (StepOutcome::rejected(), None, None);
        };
        self.commits.borrow_mut().push(Instant::now());
        (
            StepOutcome {
                disposition: StepDisposition::Moved,
                moved_to: Some(observation(to)),
            },
            Some(STEP),
            Some(current),
        )
    }
}

async fn walk(
    authority: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    start: MovementLocalPosition,
    steps: u32,
) -> TestResult {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let peer = async move {
        while decode_wire_envelope(&read(&mut client).await?)?.message_type()
            != MessageType::SnapshotCommit
        {}
        let goal = wire(MovementLocalPosition {
            x: start.x + i32::try_from(steps)?,
            ..start
        });
        let payload = encode_target_move_intent(TargetMoveIntent::Walk(goal)).map_err(debug)?;
        send(&mut client, 1, COMMAND_TYPE_TARGET_MOVE_INTENT, &payload).await?;
        assert_eq!(
            super::autowalk_fixtures::result(&mut client, 1).await?,
            (vec![8, 1], 0)
        );
        for offset in 1..=i32::try_from(steps)? {
            loop {
                let frame = read(&mut client).await?;
                let envelope = decode_wire_envelope(&frame)?;
                if envelope.message_type() == MessageType::StateDelta {
                    let delta = decode_state_delta(envelope.payload())?;
                    if delta.domain_id == 1 {
                        let spatial =
                            decode_world_spatial_entities_delta_with_item_handles(delta.payload)
                                .map_err(debug)?;
                        assert_eq!(
                            spatial.actor_position,
                            wire(MovementLocalPosition {
                                x: start.x + offset,
                                ..start
                            })
                        );
                        break;
                    }
                }
            }
        }
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let served =
        async move { serve_admitted(&mut server, admitted, authority, IDLE_LIVENESS).await };
    let ((), _) = tokio::try_join!(peer, async { Ok(served.await) })?;
    Ok(())
}

async fn paused_walk() -> TestResult<WalkOwner> {
    let deps = super::Dependencies::new()?;
    let mut admitted = deps.admitted;
    let mut runtime = deps.runtime.into_inner();
    let actor = deps.actor;
    runtime
        .initialize_pinned_test_position(actor, at(1, 1))
        .map_err(debug)?;
    let owner = WalkOwner {
        runtime: RefCell::new(runtime),
        first_due: Cell::new(None),
        starts: RefCell::default(),
        commits: RefCell::default(),
    };
    admitted.controller = None;
    admitted.runtime_actor = Some(actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity = SessionContinuity {
        selected_capabilities: SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[6, 13, 31, 64],
        )
        .ok_or("target move capabilities")?,
        ..SessionContinuity::FRESH
    };
    walk(&owner, admitted, at(1, 1), STEPS).await?;
    Ok(owner)
}

fn run_paused(check: fn(WalkOwner) -> TestResult) -> TestResult {
    let result = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let result: TestResult = (|| {
                let owner = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .start_paused(true)
                    .build()?
                    .block_on(paused_walk())?;
                check(owner)
            })();
            result.map_err(|error| error.to_string())
        })?
        .join();
    match result {
        Ok(result) => result.map_err(Into::into),
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

#[test]
fn walk_tick_starts_within_one_beat_of_due() -> TestResult {
    run_paused(|owner| {
        let first = owner.first_due.get().ok_or("walk never armed")?;
        let starts = owner.starts.into_inner();
        assert_eq!(starts.len(), STEPS as usize);
        for (index, started) in (0..STEPS).zip(starts) {
            let due = first + STEP * index;
            let late = started.saturating_duration_since(due);
            assert!(
                late <= BEAT,
                "step {} started {late:?} after due",
                index + 1
            );
        }
        Ok(())
    })
}

#[test]
fn walk_steps_commit_within_cadence() -> TestResult {
    run_paused(|owner| {
        let commits = owner.commits.into_inner();
        assert_eq!(commits.len(), STEPS as usize);
        for pair in commits.windows(2) {
            let gap = pair[1] - pair[0];
            assert!(
                gap <= STEP + BEAT,
                "commit gap {gap:?} exceeds {:?}",
                STEP + BEAT
            );
        }
        Ok(())
    })
}

#[test]
fn walk_reaches_destination_on_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| postgres_walk().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "PostgreSQL walk panicked")?
        .map_err(Into::into)
}

fn postgres_walk() -> TestResult {
    super::fixture::run(async |admin| {
        let h = super::Harness::create_with_admission_seed(admin, "walk_tick", true, false).await?;
        super::prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = super::fixture::fence(1)?.runtime_scope.world_id();
        let room = crate::content::qualify_native_entry_room(world).map_err(debug)?;
        let start = room.entry_start();
        let pin = super::ChannelContentPin::from_activation(
            world,
            1,
            room.compiled().server_digest(),
            room.compiled().client_digest(),
            room.frame_binding().digest(),
            room.map_revision_digest(),
            (start.x, start.y, start.floor),
        );
        let spells = crate::spell::cast::v1_spell_book().map_err(debug)?;
        let deps = super::Dependencies::with_content(pin, room, spells)?;
        let owner = deps.owner(&h, &authority);
        // A step refreshes the PvP locks, which needs the admitted Character lease.
        deps.bind_current_lease(&owner).await?;
        deps.initialize(&owner).await;
        let start = MovementLocalPosition {
            x: start.x,
            y: start.y,
            floor: start.floor,
        };
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[6, 13, 64])
                .ok_or("target move capabilities")?;
        walk(&owner, admitted, start, 1).await?;
        eprintln!("PostgreSQL walk committed and published the east step");
        drop(seal);
        h.cleanup().await
    })
}
