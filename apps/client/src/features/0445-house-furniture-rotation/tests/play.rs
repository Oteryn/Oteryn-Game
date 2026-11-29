use oteryn_client_runtime::raw_feature::{
    CommandStatus, GatedCommandResult, house_rotation as wire,
};
use oteryn_client_ui::house_furniture_rotation::{Intent, Panel};
#[test]
fn native_rotation_decodes_named_catalogue_and_discards_stale_revision()
-> Result<(), Box<dyn std::error::Error>> {
    let mut panel = Panel {
        selected: true,
        ..Default::default()
    };
    let query = crate::play::feature_0445_house_furniture_rotation::protocol::command(
        &panel,
        Intent::Refresh,
    )?;
    assert_eq!((query.capability, query.kind), (445, 730));
    assert!(oteryn_client_ui::house_furniture_rotation::request(
        &mut panel,
        query.payload.clone()
    ));
    let catalogue = wire::Catalogue {
        page: 0,
        more: false,
        entries: vec![wire::Entry {
            label: "Wooden cupboard".into(),
            target: wire::Target::Item {
                item: [1; 16],
                expected_revision: 8,
            },
        }],
    };
    let result = GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: wire::Reply::Catalogue(catalogue.clone())
            .encode()
            .ok_or("encode")?,
    };
    crate::play::feature_0445_house_furniture_rotation::protocol::apply(
        &mut panel, &query, &result,
    );
    assert!(
        oteryn_client_ui::house_furniture_rotation::panel_text(&panel)
            .contains("Wooden cupboard — Rotate")
    );
    panel.choice = "1".into();
    let rotate = crate::play::feature_0445_house_furniture_rotation::protocol::command(
        &panel,
        Intent::Rotate,
    )?;
    assert_eq!(wire::Request::decode(&rotate.payload), catalogue.rotate(0));
    assert!(oteryn_client_ui::house_furniture_rotation::request(
        &mut panel,
        rotate.payload.clone()
    ));
    let result = GatedCommandResult {
        payload: wire::Reply::Applied(wire::UseDisposition::Committed)
            .encode()
            .ok_or("encode")?,
        ..result
    };
    crate::play::feature_0445_house_furniture_rotation::protocol::apply(
        &mut panel, &rotate, &result,
    );
    assert!(panel.catalogue.is_none());
    assert!(
        crate::play::feature_0445_house_furniture_rotation::protocol::command(
            &panel,
            Intent::Rotate
        )
        .is_err()
    );
    let query = crate::play::feature_0445_house_furniture_rotation::protocol::command(
        &panel,
        Intent::Refresh,
    )?;
    assert!(oteryn_client_ui::house_furniture_rotation::request(
        &mut panel,
        query.payload.clone()
    ));
    let malformed = GatedCommandResult {
        payload: vec![0, 0],
        ..result
    };
    crate::play::feature_0445_house_furniture_rotation::protocol::apply(
        &mut panel, &query, &malformed,
    );
    assert!(!panel.pending);
    assert!(panel.catalogue.is_none());
    assert!(panel.feedback.contains("Invalid furniture response"));
    Ok(())
}

mod g07_capture {
    use crate::combat_input::{CombatCommand, CombatReport};
    use crate::play::{FeatureForm, PlayEvent, Stepper, play_channel, run_session};
    use oteryn_client_runtime::raw_feature::{FeatureCommand, house_rotation};
    use oteryn_session::test_support::wire;
    use oteryn_session::{
        GatedCommandResult, LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome,
    };
    use serde::Deserialize;
    use std::collections::VecDeque;
    use std::time::Duration;

    type Error = Box<dyn std::error::Error + Send + Sync>;

    #[derive(Deserialize)]
    struct Capture {
        run: String,
        session: [u8; 16],
        first_command: u64,
        first_sequence: u64,
        admission_frames: Vec<Vec<u8>>,
        chair_handle: u64,
        after_ref: u32,
        map_content: [u8; 32],
        map_bundle: [u8; 32],
        map_epoch: u64,
        map_origin: [i32; 3],
        map_first_floor: i16,
        before_map_revision: u64,
        frames: Vec<Vec<u8>>,
    }

    struct Replay {
        replies: VecDeque<(Vec<u8>, GatedCommandResult)>,
        transfer: Option<(Vec<u8>, GatedCommandResult)>,
        selected: Vec<u32>,
        map_event: Option<SessionEvent>,
        events: Vec<SessionEvent>,
    }

    impl Replay {
        fn read(capture: Capture) -> Result<Self, Error> {
            assert_eq!(capture.run, std::env::var("G07_RUN_ID")?);
            let mut sequence = capture.first_sequence;
            let mut command_id = capture.first_command;
            let [first, ..] = capture.frames.as_slice() else {
                return Err("G07 capture is empty".into());
            };
            let generation = wire::decode_wire_envelope(first)?.connection_generation();
            let mut transfer_request = None;
            let mut transfer_result = None;
            let mut transfer = None;
            for bytes in &capture.admission_frames {
                let frame = wire::decode_wire_envelope(bytes)?;
                match frame.message_type() {
                    wire::MessageType::ClientCommand => {
                        let command = frame.client_command(frame.connection_generation())?;
                        assert_eq!(
                            command.command_type,
                            wire::house_transfer::COMMAND_TYPE_HOUSE_TRANSFER
                        );
                        let intent =
                            wire::house_transfer::decode_house_transfer_intent(command.payload)
                                .map_err(|error| {
                                    format!("invalid G07 transfer intent: {error:?}")
                                })?;
                        assert!(!intent.exit);
                        assert_eq!(intent.house, "oteryn:content.house.upper_swamp_lane_4");
                        assert!(
                            transfer_request
                                .replace((command.command_id, command.payload.to_vec()))
                                .is_none()
                        );
                    }
                    wire::MessageType::StateDelta => {
                        return Err("unreplayed state delta before G07 transfer reply".into());
                    }
                    wire::MessageType::CommandResult => {
                        let reply = wire::decode_command_result(frame.payload())?;
                        assert_eq!(
                            Some(reply.command_id),
                            transfer_request.as_ref().map(|(id, _)| *id)
                        );
                        assert_eq!(reply.status, wire::CommandStatus::Accepted);
                        let ack = oteryn_session::property_services::house_transfer::decode_house_transfer_ack(reply.payload).map_err(|error| format!("invalid G07 house transfer: {error:?}"))?;
                        assert!(transfer.replace(ack).is_none());
                        transfer_result = Some(GatedCommandResult {
                            command_id: reply.command_id,
                            server_sequence: frame.server_sequence(),
                            status: reply.status,
                            payload: reply.payload.to_vec(),
                        });
                    }
                    _ => return Err("unexpected house transfer envelope".into()),
                }
            }
            let transfer = transfer.ok_or("G07 live house transfer missing")?;
            assert_eq!(transfer.session, capture.session);
            assert_eq!(transfer.connection_generation, generation);
            assert!(
                transfer
                    .selection
                    .contains(&house_rotation::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1)
            );
            let header = wire::world_map::MapViewHeader {
                content_generation: capture.map_content,
                bundle_digest: capture.map_bundle,
                reset_epoch: capture.map_epoch,
                origin: wire::world_spatial::ActorPosition {
                    x: capture.map_origin[0],
                    y: capture.map_origin[1],
                    floor: capture.map_origin[2].try_into()?,
                },
                first_visible_floor: capture.map_first_floor,
            };
            let mut map_event = None;
            let mut pending = None;
            let mut replies = VecDeque::new();
            for bytes in &capture.frames {
                let frame = wire::decode_wire_envelope(bytes)?;
                assert_eq!(frame.connection_generation(), generation);
                if frame.message_type() == wire::MessageType::ClientCommand {
                    let command = frame.client_command(generation)?;
                    if let Some(session) = frame.client_command_session_id()? {
                        assert_eq!(session, capture.session);
                    }
                    assert_eq!(command.command_id, command_id);
                    if replies.len() == 2 {
                        assert!(
                            map_event.is_some(),
                            "rotation map update must precede the next query"
                        );
                    }
                    assert_eq!(command.command_type, house_rotation::COMMAND);
                    assert!(pending.replace(command.payload.to_vec()).is_none());
                    continue;
                }
                sequence = sequence.checked_add(1).ok_or("G07 sequence overflow")?;
                assert_eq!(frame.server_sequence(), sequence);
                if frame.message_type() == wire::MessageType::StateDelta {
                    assert_eq!(replies.len(), 2);
                    assert!(pending.is_none() && map_event.is_none());
                    let state = wire::decode_state_delta(frame.payload())?;
                    use wire::world_map::*;
                    assert_eq!(state.domain_id, STATE_DOMAIN_WORLD_MAP_VIEW);
                    assert_eq!(state.delta_type, DELTA_TYPE_WORLD_MAP_VIEW_DELTA_V1);
                    assert_eq!(state.base_revision, capture.before_map_revision);
                    assert_eq!(
                        capture.before_map_revision.checked_add(1),
                        Some(state.new_revision)
                    );
                    let map = decode_world_map_delta(&header, state.payload)
                        .map_err(|error| format!("G07 invalid live map delta: {error:?}"))?;
                    let [tile] = map.tiles.as_slice() else {
                        return Err("G07 expected exactly one changed house tile".into());
                    };
                    assert_eq!(
                        (tile.position.x, tile.position.y, tile.position.floor),
                        (32359, 32253, 7)
                    );
                    assert!(!tile.more && map.cleared.is_empty());
                    let handle = MapOrigin::Handle(capture.chair_handle.try_into()?);
                    let matches = tile
                        .items
                        .iter()
                        .filter(|item| item.origin == handle)
                        .collect::<Vec<_>>();
                    let [chair] = matches.as_slice() else {
                        return Err("G07 live map delta lost or duplicated the chair handle".into());
                    };
                    assert_eq!(
                        chair.definition,
                        MapDefinition::Item(capture.after_ref.try_into()?)
                    );
                    assert_eq!((chair.appearance_id, chair.count), (2361, 1));
                    assert!(tile.items.iter().all(|item| item.appearance_id != 2360));
                    map_event = Some(SessionEvent::WorldMap(oteryn_session::AppliedDelta {
                        server_sequence: sequence,
                        base_revision: state.base_revision,
                        new_revision: state.new_revision,
                        value: map,
                    }));
                    continue;
                }
                assert_eq!(frame.message_type(), wire::MessageType::CommandResult);
                let reply = wire::decode_command_result(frame.payload())?;
                assert_eq!(reply.command_id, command_id);
                assert_eq!(reply.status, wire::CommandStatus::Accepted);
                assert_eq!(reply.error_code, 0);
                replies.push_back((
                    pending.take().ok_or("G07 unsolicited reply")?,
                    GatedCommandResult {
                        command_id,
                        server_sequence: sequence,
                        status: reply.status,
                        payload: reply.payload.to_vec(),
                    },
                ));
                command_id = command_id.checked_add(1).ok_or("G07 command overflow")?;
            }
            assert!(pending.is_none());
            assert_eq!(replies.len(), 3);
            assert!(map_event.is_some());
            let (_, request) = transfer_request.ok_or("G07 missing transfer request")?;
            let result = transfer_result.ok_or("G07 missing transfer result")?;
            Ok(Self {
                replies,
                transfer: Some((request, result)),
                selected: transfer.selection,
                map_event,
                events: Vec::new(),
            })
        }
    }

    impl Stepper for Replay {
        fn feature_selected(&self, capability: u32) -> bool {
            self.selected.contains(&capability)
                && matches!(
                    capability,
                    house_rotation::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1
                        | wire::house_transfer::CAPABILITY_HOUSE_TRANSFER_V1
                )
        }

        async fn feature(
            &mut self,
            command: &FeatureCommand,
        ) -> Result<GatedCommandResult, SessionError> {
            if command.kind == wire::house_transfer::COMMAND_TYPE_HOUSE_TRANSFER {
                let (request, response) =
                    self.transfer.take().ok_or(SessionError::SessionUnusable)?;
                assert_eq!(
                    command.capability,
                    wire::house_transfer::CAPABILITY_HOUSE_TRANSFER_V1
                );
                assert_eq!(command.payload, request);
                return Ok(response);
            }
            assert!(self.transfer.is_none());
            let (request, response) = self
                .replies
                .pop_front()
                .ok_or(SessionError::SessionUnusable)?;
            assert_eq!(
                command.capability,
                house_rotation::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1
            );
            assert_eq!(command.kind, house_rotation::COMMAND);
            assert_eq!(command.payload, request);
            if matches!(
                house_rotation::Request::decode(&request),
                Some(house_rotation::Request::Rotate(_))
            ) {
                self.events
                    .push(self.map_event.take().ok_or(SessionError::SessionUnusable)?);
            }
            Ok(response)
        }

        async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
            Err(SessionError::SessionUnusable)
        }

        async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
            Err(SessionError::SessionUnusable)
        }

        async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
            Err(SessionError::SessionUnusable)
        }

        async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
            tokio::time::sleep(duration).await;
            Ok(())
        }

        fn drain(&mut self) -> Vec<SessionEvent> {
            std::mem::take(&mut self.events)
        }
    }

    #[tokio::test]
    #[ignore = "requires the fresh live capture from run_g07.sh"]
    async fn g07_client_replays_live_furniture_rotation() -> Result<(), Error> {
        let (Some(path), Some(_)) = (
            std::env::var_os("G07_CAPTURE"),
            std::env::var_os("G07_RUN_ID"),
        ) else {
            return Err("G07 live replay requires its capture and run ID".into());
        };
        let input = std::fs::read(path)?;
        let replay = Replay::read(serde_json::from_slice(&input)?)?;
        let (link, commands, outbox) = play_channel();
        let form = FeatureForm::all()
            .iter()
            .copied()
            .find(|form| form.title(&link) == "Rotate house furniture")
            .ok_or("native G07 form is absent")?;
        let worker = tokio::spawn(run_session(replay, commands, outbox));
        tokio::time::timeout(Duration::from_secs(5), async {
            while !link.house_rotation_panel().selected {
                tokio::task::yield_now().await;
            }
            let transfer_form = FeatureForm::all()
                .iter()
                .copied()
                .find(|form| form.title(&link) == "House transfer")
                .ok_or("native G07 transfer form missing")?;
            link.house_transfer_open();
            link.feature_form_submit(
                transfer_form,
                0,
                vec!["oteryn:content.house.upper_swamp_lane_4".into()],
            );
            while link.feature_form_view(transfer_form).pending {
                tokio::task::yield_now().await;
            }
            let transfer = link.house_transfer_panel();
            assert_eq!(transfer.feedback, "Transfer committed");
            assert!(
                transfer.summary.starts_with(
                    "oteryn:content.house.upper_swamp_lane_4 at 32360,32253,7; scope "
                )
            );
            use oteryn_input_actions::{
                ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent,
            };
            assert!(
                link.house_rotation_input(&[NormalizedInputEvent::Key {
                    code: KeyCode::new(9).map_err(|error| format!("{error:?}"))?,
                    state: ButtonState::Pressed,
                    modifiers: Modifiers::one(Modifier::Control)
                        .with(Modifier::Alt)
                        .with(Modifier::Shift),
                    repeat: false,
                }])
            );
            while link.feature_form_view(form).pending {
                tokio::task::yield_now().await;
            }
            let panel = link.house_rotation_panel();
            let before = panel.catalogue.ok_or("native G07 catalogue absent")?;
            let chairs = before
                .entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.label.eq_ignore_ascii_case("Wooden Chair"))
                .collect::<Vec<_>>();
            let [(index, chair)] = chairs.as_slice() else {
                return Err("native G07 form must show exactly one Wooden Chair".into());
            };
            let choice = index + 1;
            let rendered = link.feature_form_view(form);
            assert!(rendered.open);
            assert!(
                rendered
                    .text
                    .lines()
                    .any(|line| { line == format!("{choice}. {} — Rotate", chair.label) })
            );
            link.feature_form_submit(form, 3, vec![choice.to_string()]);
            while link.feature_form_view(form).pending {
                tokio::task::yield_now().await;
            }
            let rotated = link.feature_form_view(form);
            assert_eq!(
                rotated.text,
                "Rotate house furniture\r\nFurniture rotated. Refresh the list"
            );
            assert!(link.house_rotation_panel().catalogue.is_none());
            loop {
                if let Some(PlayEvent::Pushed(pushed)) = link.poll()
                    && let Some(map) = pushed.map
                {
                    let Some(tile) = map
                        .tiles
                        .iter()
                        .find(|tile| tile.position.x == 32359 && tile.position.y == 32253)
                    else {
                        return Err("native house map missed the chair tile".into());
                    };
                    assert_eq!(
                        tile.items
                            .iter()
                            .filter(|item| item.appearance_id == 2361)
                            .count(),
                        1
                    );
                    assert!(tile.items.iter().all(|item| item.appearance_id != 2360));
                    break;
                }
                tokio::task::yield_now().await;
            }

            link.feature_form_submit(form, 0, Vec::new());
            while link.feature_form_view(form).pending {
                tokio::task::yield_now().await;
            }
            let after = link
                .house_rotation_panel()
                .catalogue
                .ok_or("rotated catalogue absent")?;
            let mut expected = before.clone();
            let Some(entry) = expected.entries.get_mut(*index) else {
                return Err("captured chair index missing".into());
            };
            let house_rotation::Target::Item {
                expected_revision, ..
            } = &mut entry.target
            else {
                return Err("native G07 chair must be a durable item".into());
            };
            *expected_revision = expected_revision
                .checked_add(1)
                .ok_or("G07 chair revision overflow")?;
            assert_eq!(after, expected);
            assert_eq!(link.feature_form_view(form).text, rendered.text);
            Ok::<(), Error>(())
        })
        .await??;
        drop(link);
        worker.await?;
        eprintln!("G07_CLIENT_REPLAY_APPLIED");
        Ok(())
    }
}
