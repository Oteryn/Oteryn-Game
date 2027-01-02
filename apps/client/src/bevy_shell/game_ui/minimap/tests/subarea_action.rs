//! The current subarea action of the minimap.
use super::*;

struct AreaPeer {
    pushes: Option<tokio::sync::mpsc::UnboundedReceiver<oteryn_session::SessionEvent>>,
    atlas_gate: Option<(
        std::sync::mpsc::Sender<()>,
        tokio::sync::oneshot::Receiver<()>,
    )>,
    ready: Option<std::sync::mpsc::Sender<()>>,
    replies: std::collections::VecDeque<(oteryn_session::CommandStatus, Vec<u8>)>,
}

impl crate::play::Stepper for AreaPeer {
    async fn feature_exchange(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
        _: Option<crate::play::feature_0195_weapon_proficiency::protocol::receipt::SubmissionStamp>,
        progress: &oteryn_session::ExchangeProgress,
    ) -> std::result::Result<oteryn_session::GatedCommandResult, oteryn_session::SessionError> {
        let reply = self.feature(command).await?;
        crate::play::fixture_feature_exchange(command, progress, reply)
    }

    fn feature_selected(&self, capability: u32) -> bool {
        matches!(capability, 57 | 93)
    }

    async fn feature(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
    ) -> Result<oteryn_session::GatedCommandResult, oteryn_session::SessionError> {
        use oteryn_client_runtime::cyclopedia_map::geometry as atlas;
        use oteryn_session::{CommandStatus, SessionError};
        let (status, payload) = match (command.capability, command.kind) {
            (93, 109) => {
                assert!(command.payload.is_empty());
                self.replies
                    .pop_front()
                    .ok_or(SessionError::SessionUnusable)?
            }
            (57, 72) => {
                if let Some((started, release)) = self.atlas_gate.take() {
                    started
                        .send(())
                        .map_err(|_| SessionError::SessionUnusable)?;
                    release.await.map_err(|_| SessionError::SessionUnusable)?;
                }
                let request = atlas::decode_request(&command.payload)
                    .map_err(|_| SessionError::SessionUnusable)?;
                assert_eq!(
                    (request.area, request.floor, request.after),
                    (23, atlas::AREA_LIST, 0)
                );
                let reply = atlas::Reply::Areas(atlas::AreaPage {
                    parent: 23,
                    after: 0,
                    next: None,
                    areas: vec![atlas::Area {
                        id: 109,
                        parent: 23,
                        name: "Nibelor".into(),
                    }],
                });
                (
                    CommandStatus::Accepted,
                    atlas::encode_reply(&reply).map_err(|_| SessionError::SessionUnusable)?,
                )
            }
            other => {
                return Err(oteryn_session::SessionError::CapabilityNotSelected {
                    capability: other.0,
                });
            }
        };
        Ok(oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 2,
            status,
            payload,
        })
    }

    async fn serve(
        &mut self,
        duration: std::time::Duration,
    ) -> Result<(), oteryn_session::SessionError> {
        if let Some(ready) = self.ready.take() {
            let _ = ready.send(());
        }
        tokio::time::sleep(duration).await;
        Ok(())
    }

    fn drain(&mut self) -> Vec<oteryn_session::SessionEvent> {
        let mut events = Vec::new();
        if let Some(pushes) = &mut self.pushes {
            while let Ok(event) = pushes.try_recv() {
                events.push(event);
            }
        }
        events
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

#[test]
fn current_subarea_minimap_action_sends_query_and_shows_reply() -> TestResult {
    use oteryn_session::CommandStatus::{
        Accepted, DuplicateOutcomeExpired, DuplicateReplay, Rejected,
    };
    use std::time::{Duration, Instant};
    let (link, commands, outbox) = play_channel();
    let mut app = fixture_with_link(link)?;
    // Check invalid-result text at the reducer boundary, where the panel can
    // still render it without keeping a malformed transport alive.
    let (invalid_link, mut invalid_commands, invalid_outbox) = play_channel();
    invalid_outbox.subarea_initialize(true);
    let mut invalid_app = fixture_with_link(invalid_link)?;
    invalid_app.update();
    activate(&mut invalid_app, "Current area")?;
    let invalid_query = invalid_outbox
        .fixture_feature_command(invalid_commands.try_recv()?)
        .ok_or("subarea query")?;
    assert!(invalid_outbox.settle_fixture_feature(
        |command| command == &invalid_query,
        &oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: Accepted,
            payload: vec![1],
        },
    ));
    wait_for_area_projection(
        &mut invalid_app,
        "The server returned an invalid subarea reply.",
    )?;

    let scenarios = [
        (Accepted, vec![1, 23, 0, 0, 0, 109, 0, 0, 0], "Nibelor"),
        (Accepted, vec![0; 9], "You are outside the mapped subareas."),
        (
            Rejected,
            vec![],
            "The server refused the area lookup in this session.",
        ),
        (
            Rejected,
            b"busy".to_vec(),
            "The server is busy. Try the area lookup again.",
        ),
        (
            DuplicateReplay,
            vec![],
            "The server replayed an earlier area lookup. Try again for the current area.",
        ),
        (
            DuplicateOutcomeExpired,
            vec![],
            "The earlier area lookup expired. Try again for the current area.",
        ),
    ];
    let (ready, started) = std::sync::mpsc::channel();
    let peer = AreaPeer {
        pushes: None,
        atlas_gate: None,
        ready: Some(ready),
        replies: scenarios
            .iter()
            .map(|(status, payload, _)| (*status, payload.clone()))
            .chain([(Accepted, vec![1])])
            .collect(),
    };
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    let task = runtime.spawn(crate::play::run_session(peer, commands, outbox))?;
    started.recv_timeout(Duration::from_secs(5))?;
    app.update();
    for (_, _, expected) in scenarios {
        activate(&mut app, "Current area")?;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            app.update();
            if app
                .world_mut()
                .query::<&Text>()
                .iter(app.world())
                .any(|text| text.0 == expected)
            {
                break;
            }
            assert!(Instant::now() < deadline, "missing area text: {expected}");
            std::thread::yield_now();
        }
    }
    activate(&mut app, "Current area")?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while !task.is_finished() {
        assert!(
            Instant::now() < deadline,
            "a malformed accepted area reply must end the session"
        );
        std::thread::yield_now();
    }
    Ok(())
}

#[test]
fn current_subarea_minimap_hides_the_query_when_the_world_does_not_offer_it() -> TestResult {
    let (link, mut commands, _) = play_channel();
    let mut app = fixture_with_link(link)?;
    assert_eq!(
        app.world_mut()
            .query::<(&Name, &Node)>()
            .iter(app.world())
            .find_map(
                |(name, node)| (name.as_str() == "Minimap current area").then_some(node.display)
            ),
        Some(Display::None),
    );
    activate(&mut app, "Current area")?;
    assert!(matches!(
        commands.try_recv(),
        Err(tokio::sync::mpsc::error::TryRecvError::Empty)
    ));
    Ok(())
}

#[test]
fn current_subarea_minimap_discards_atlas_result_and_clears_completed_lookup_on_move() -> TestResult
{
    use oteryn_session::{
        ActorPosition, AppliedDelta, CommandStatus::Accepted, SessionEvent, WorldSpatialObservation,
    };
    use std::time::Duration;

    let (link, commands, outbox) = play_channel();
    let mut app = fixture_with_link(link)?;
    let (ready, started) = std::sync::mpsc::channel();
    let (atlas_started, atlas_entered) = std::sync::mpsc::channel();
    let (release, gate) = tokio::sync::oneshot::channel();
    let (push, pushes) = tokio::sync::mpsc::unbounded_channel();
    let spatial = |sequence, x| {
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
    };
    push.send(spatial(1, 100))?;
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    let task = runtime.spawn(crate::play::run_session(
        AreaPeer {
            ready: Some(ready),
            pushes: Some(pushes),
            atlas_gate: Some((atlas_started, gate)),
            replies: [
                (Accepted, vec![1, 23, 0, 0, 0, 109, 0, 0, 0]),
                (Accepted, vec![0; 9]),
            ]
            .into(),
        },
        commands,
        outbox,
    ))?;
    started.recv_timeout(Duration::from_secs(5))?;
    app.update();
    activate(&mut app, "Current area")?;
    atlas_entered.recv_timeout(Duration::from_secs(5))?;
    push.send(spatial(2, 101))?;
    release.send(()).map_err(|()| "atlas request ended")?;
    wait_for_area_projection(&mut app, "")?;
    activate(&mut app, "Current area")?;
    wait_for_area_projection(&mut app, "You are outside the mapped subareas.")?;
    push.send(spatial(3, 100))?;
    wait_for_area_projection(&mut app, "")?;
    task.abort();
    Ok(())
}

fn wait_for_area_projection(app: &mut App, expected: &str) -> TestResult {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        app.update();
        let world = app.world_mut();
        let mut query = world.query_filtered::<&Text, With<super::super::subarea::AreaText>>();
        let text = &query.single(world)?.0;
        assert_ne!(text, "Nibelor");
        if text == expected {
            return Ok(());
        }
        assert!(
            std::time::Instant::now() < deadline,
            "expected {expected:?}, got {text:?}"
        );
        std::thread::yield_now();
    }
}
