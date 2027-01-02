use super::super::super::super::capabilities::{OfferedCapability, SelectedCapabilities};
use super::super::super::super::world_spatial::ActorPosition;
use super::super::super::super::world_spatial::{
    SNAPSHOT_TYPE_WORLD_SPATIAL_V1, STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY, StepDirection,
    WorldSpatialObservation, encode_world_spatial,
};
use super::super::super::{
    AdmissionRefusal, AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAttempt,
    FreshAdmissionAuthority, IDLE_LIVENESS, SessionContinuity, StepOutcome, serve_admitted,
};
use super::*;
use crate::foundation::{
    ChannelId, CommandStatus, DomainSnapshot, ExactActorRef, GameSessionId, WorldId,
    encode_command_result, encode_single_chunk_snapshot, encode_state_delta,
};
use oteryn_protocol_oteryn::quest_log::{
    CAPABILITY_QUEST_LOG_V1, COMMAND_TYPE_QUEST_LOG_QUERY, DELTA_TYPE_QUEST_LOG_V1,
    SNAPSHOT_TYPE_QUEST_LOG_V1, STATE_DOMAIN_QUEST_LOG, encode_quest_log_query,
};
use oteryn_protocol_oteryn::world_object::{
    SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1, STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
};
use oteryn_protocol_oteryn::{ClientCommandValue, encode_client_command};
use std::cell::RefCell;
use std::error::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

type TestResult = Result<(), Box<dyn Error>>;

const fn uuid_v7(tag: u8) -> [u8; 16] {
    let mut bytes = [tag; 16];
    bytes[6] = 0x70 | (tag & 0x0f);
    bytes[8] = 0x80 | (tag & 0x3f);
    bytes
}

const OFFERED: &[OfferedCapability] = &[
    OfferedCapability {
        id: CAPABILITY_QUEST_LOG_V1,
        requires: &[],
    },
    OfferedCapability {
        id: oteryn_protocol_oteryn::zones_nologout::CAPABILITY_ZONES_NOLOGOUT_V1,
        requires: &[],
    },
    OfferedCapability {
        id: oteryn_protocol_oteryn::character_info::CAPABILITY_CHARACTER_INFO_V1,
        requires: &[],
    },
    OfferedCapability {
        id: 451,
        requires: &[],
    },
    OfferedCapability {
        id: 577,
        requires: &[16],
    },
];

/// The Channel owner as the quest log sees it: one copy at version 1, the copy a receipt
/// commits after the first read (version 2), and the reads made.
struct QuestAuthority {
    facts: RefCell<Option<Facts>>,
    version: RefCell<u64>,
    receipt: RefCell<Option<Facts>>,
    settled: RefCell<Option<tokio::sync::oneshot::Sender<()>>>,
    reads: RefCell<Vec<Option<u64>>>,
    map_marks: Vec<oteryn_protocol_oteryn::quest_log::QuestMapMark>,
    content: QuestLogLines,
    premium: bool,
    saved: RefCell<Vec<QuestTrackerEntry>>,
    training_commands: RefCell<Vec<u32>>,
}

impl QuestAuthority {
    fn new(facts: Option<Facts>) -> Self {
        Self {
            facts: RefCell::new(facts),
            version: RefCell::new(1),
            receipt: RefCell::new(None),
            settled: RefCell::new(None),
            reads: RefCell::new(Vec::new()),
            map_marks: Vec::new(),
            content: content(),
            premium: false,
            saved: RefCell::default(),
            training_commands: RefCell::default(),
        }
    }
}

fn observation() -> WorldSpatialObservation {
    WorldSpatialObservation {
        content_generation: [0x5c; 32],
        actor_position: ActorPosition {
            x: 10,
            y: 10,
            floor: 7,
        },
    }
}

impl FreshAdmissionAuthority for QuestAuthority {
    async fn admit(
        &self,
        _attempt: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(&self, _actor: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(observation())
    }

    async fn step(&self, _actor: ExactActorRef, _direction: StepDirection) -> StepOutcome {
        StepOutcome::rejected()
    }

    async fn training_activity(&self, _: AdmittedSession, kind: u32) -> Option<bool> {
        self.training_commands.borrow_mut().push(kind);
        Some(true)
    }

    async fn quest_tracker_is_premium(&self, _session: GameSessionId) -> bool {
        self.premium
    }

    async fn save_quest_tracker(
        &self,
        _admitted: AdmittedSession,
        _mission_tracking: bool,
        selection: Vec<QuestTrackerEntry>,
    ) -> Option<bool> {
        self.saved.replace(selection);
        Some(true)
    }

    async fn observe_quest_log(
        &self,
        _actor: ExactActorRef,
        _session: GameSessionId,
        since: Option<u64>,
    ) -> QuestLogObservation {
        self.reads.borrow_mut().push(since);
        let version = *self.version.borrow();
        let observation = match self.facts.borrow().clone() {
            None => QuestLogObservation::Unavailable,
            Some(_) if since == Some(version) => {
                if let Some(settled) = self.settled.borrow_mut().take() {
                    let _ = settled.send(());
                }
                QuestLogObservation::Unchanged
            }
            Some(facts) => {
                let mut source = source(facts, version);
                source.map_marks.clone_from(&self.map_marks);
                source.content = self.content.clone();
                QuestLogObservation::Changed(source)
            }
        };
        if let Some(next) = self.receipt.borrow_mut().take() {
            *self.facts.borrow_mut() = Some(next);
            *self.version.borrow_mut() += 1;
        }
        observation
    }
}

fn session(continuity: SessionContinuity) -> Result<AdmittedSession, Box<dyn Error>> {
    let world_id = WorldId::decode(&uuid_v7(0x33))?;
    let channel_id = ChannelId::decode(&uuid_v7(0x44))?;
    Ok(AdmittedSession {
        game_session_id: GameSessionId::decode(&uuid_v7(0x22))?,
        world_id,
        channel_id,
        runtime_actor: Some(ExactActorRef::transport_fixture(world_id, channel_id)),
        first_entry: FirstEntryOutcome::Positioned,
        controller: None,
        continuity,
        item_fence: None,
    })
}

fn selected(supported: &[u32]) -> SessionContinuity {
    SessionContinuity {
        selected_capabilities: SelectedCapabilities::select(OFFERED, supported).expect("select"),
        ..SessionContinuity::FRESH
    }
}

fn query(id: u64, query: &QuestLogQuery) -> Result<Vec<u8>, Box<dyn Error>> {
    Ok(encode_client_command(
        1,
        &ClientCommandValue {
            command_id: id,
            command_type: COMMAND_TYPE_QUEST_LOG_QUERY,
            payload: &encode_quest_log_query(query).map_err(|error| format!("{error:?}"))?,
        },
    )?)
}

fn result(sequence: u64, id: u64, status: CommandStatus) -> Vec<u8> {
    encode_command_result(1, sequence, id, status, &[]).expect("result")
}

fn delta(sequence: u64, to: u64, log: &QuestLog) -> Vec<u8> {
    encode_state_delta(
        1,
        sequence,
        STATE_DOMAIN_QUEST_LOG,
        to - 1,
        to,
        DELTA_TYPE_QUEST_LOG_V1,
        &oteryn_protocol_oteryn::quest_log::encode_quest_log(log).expect("log"),
    )
    .expect("delta")
}

/// The join snapshot: domain 1, then domain 16 when given.
fn snapshot(quest_log: Option<(u64, &QuestLog)>) -> Vec<Vec<u8>> {
    let spatial = encode_world_spatial(&observation());
    let payload = quest_log
        .map(|(_, log)| oteryn_protocol_oteryn::quest_log::encode_quest_log(log).expect("log"));
    let mut domains = vec![DomainSnapshot {
        domain_id: STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
        revision: 1,
        snapshot_type: SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
        payload: &spatial,
    }];
    // The registered overlay domain is always sent, empty at revision 0.
    domains.push(DomainSnapshot {
        domain_id: STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
        revision: 0,
        snapshot_type: SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
        payload: &[],
    });
    if let (Some((revision, _)), Some(payload)) = (quest_log, &payload) {
        domains.push(DomainSnapshot {
            domain_id: STATE_DOMAIN_QUEST_LOG,
            revision,
            snapshot_type: SNAPSHOT_TYPE_QUEST_LOG_V1,
            payload,
        });
    }
    encode_single_chunk_snapshot(1, 1, 0, &domains)
        .expect("snapshot")
        .into()
}

async fn serve(
    authority: &QuestAuthority,
    admitted: AdmittedSession,
    frames: &[Vec<u8>],
) -> Result<(ConnectionEnd, Vec<Vec<u8>>), Box<dyn Error>> {
    let (mut server, mut client): (DuplexStream, DuplexStream) = tokio::io::duplex(1 << 20);
    for frame in frames {
        let mut framed = (frame.len() as u32).to_be_bytes().to_vec();
        framed.extend_from_slice(frame);
        client.write_all(&framed).await?;
    }
    client.shutdown().await?;
    let end = serve_admitted(&mut server, admitted, authority, IDLE_LIVENESS).await;
    drop(server);
    Ok((end, read_frames(&mut client).await?))
}

async fn read_frames(client: &mut DuplexStream) -> Result<Vec<Vec<u8>>, Box<dyn Error>> {
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    let mut frames = Vec::new();
    let mut cursor = 0;
    while cursor < output.len() {
        let length = u32::from_be_bytes(output[cursor..cursor + 4].try_into()?) as usize;
        frames.push(output[cursor + 4..cursor + 4 + length].to_vec());
        cursor += 4 + length;
    }
    Ok(frames)
}

fn run(test: impl std::future::Future<Output = TestResult>) -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?
        .block_on(test)
}

fn ended(end: ConnectionEnd) -> Result<SessionContinuity, Box<dyn Error>> {
    match end {
        ConnectionEnd::AdmittedThenDisconnected(admitted) => Ok(admitted.continuity),
        other => Err(format!("unexpected end {other:?}").into()),
    }
}

fn listed() -> Facts {
    Facts::with(&[(RATS_START, 1), (RATS_STAGE, 1)])
}

fn list_view() -> QuestLog {
    QuestLog {
        map_marks: Vec::new(),
        view: Some(QuestLogView::List(vec![QuestListEntry {
            quest_index: RATS_INDEX,
            completed: false,
        }])),
        tracked: Vec::new(),
    }
}

#[test]
fn mission_tracker_dispatch_confirms_visible_pairs_and_preserves_them_on_reconnect() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                let authority = QuestAuthority::new(Some(listed()));
                let command = |id, mission| {
                    encode_client_command(
                        1,
                        &ClientCommandValue {
                            command_id: id,
                            command_type: 6318,
                            payload: &[10, 4, 8, 0, 16, mission],
                        },
                    )
                };
                let (end, frames) = serve(
                    &authority,
                    session(selected(&[16, 577]))?,
                    &[command(1, 0)?, command(2, 1)?],
                )
                .await?;
                let expected = QuestLog {
                    tracked: vec![rats_line("Hunt the rats.", false)],
                    ..QuestLog::default()
                };
                let mut payload =
                    oteryn_protocol_oteryn::quest_log::encode_quest_log(&expected)
                        .map_err(|error| format!("{error:?}"))?;
                payload[0] = 0x2a;
                assert!(frames.contains(&result(1, 1, CommandStatus::Accepted)));
                assert!(frames.contains(&encode_state_delta(1, 2, 16, 1, 2, 1, &payload)?));
                assert!(frames.contains(&result(3, 2, CommandStatus::Rejected)));

                let (_, rejoined) = serve(&authority, session(ended(end)?)?, &[]).await?;
                assert!(
                    rejoined
                        .iter()
                        .any(|frame| frame.windows(payload.len()).any(|part| part == payload))
                );
                let (_, legacy) =
                    serve(&authority, session(selected(&[16]))?, &[command(1, 0)?]).await?;
                assert!(legacy.contains(&result(1, 1, CommandStatus::Rejected)));
                let mut authority = QuestAuthority::new(Some(listed()));
                let missions = (0..26)
                    .map(|index| {
                        mission(&format!("Rats {index}"), RATS_STAGE, 1, 2, "Hunt the rats.")
                    })
                    .collect();
                let catalogue = QuestLogCatalogue::new(
                    &state_catalogue(),
                    vec![quest(RATS, RATS_START, missions)],
                )
                .map_err(|error| format!("{error:?}"))?;
                authority.content = QuestLogLines::new(QuestLogContent::new(catalogue, vec![]))
                    .ok_or("mission lines")?;
                let track = |id, count| {
                    let payload = (0..count)
                        .flat_map(|index| [10, 4, 8, 0, 16, index])
                        .collect::<Vec<_>>();
                    encode_client_command(
                        1,
                        &ClientCommandValue {
                            command_id: id,
                            command_type: 6318,
                            payload: &payload,
                        },
                    )
                };
                let capped = |id: u64, cap: u8| {
                    encode_command_result(
                        1,
                        id,
                        id,
                        CommandStatus::Rejected,
                        &oteryn_protocol_oteryn::quest_log::QuestMissionTrackRefusal::TrackingCapReached {
                            cap: u32::from(cap),
                        }
                        .encode(),
                    )
                };
                for (premium, limit) in [(false, 5), (true, 20)] {
                    authority.premium = premium;
                    let (end, frames) = serve(
                        &authority,
                        session(selected(&[16, 577]))?,
                        &[track(1, limit + 1)?, track(2, limit)?],
                    )
                    .await?;
                    assert!(frames.contains(&capped(1, limit)?));
                    assert!(frames.contains(&result(2, 2, CommandStatus::Accepted)));
                    let continuity = ended(end)?;
                    assert_eq!(continuity.quest_log.missions.len, usize::from(limit));
                    assert_eq!(authority.saved.borrow().len(), usize::from(limit));
                    if premium {
                        let saved = serde_json::to_value(&*authority.saved.borrow())?;
                        authority.premium = false;
                        let mut resumed = session(selected(&[16, 577]))?;
                        resumed.continuity.quest_log.missions = continuity.quest_log.missions;
                        let (end, frames) =
                            serve(&authority, resumed, &[track(1, limit)?]).await?;
                        assert!(frames.contains(&capped(1, 5)?));
                        assert_eq!(ended(end)?.quest_log.missions.len, usize::from(limit));
                        assert_eq!(serde_json::to_value(&*authority.saved.borrow())?, saved);
                    }
                }
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "mission tracker test panicked")??;
    Ok(())
}

#[test]
fn tracker_background_commands_skip_exercise_preflight() -> TestResult {
    use oteryn_protocol_oteryn::character_info::{
        CAPABILITY_CHARACTER_INFO_V1, COMMAND_TYPE_CHARACTER_INFO,
    };
    use oteryn_protocol_oteryn::quest_log::{
        CAPABILITY_QUEST_MISSION_TRACKING_V1, COMMAND_TYPE_QUEST_MISSION_TRACK,
    };

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                let authority = QuestAuthority::new(Some(listed()));
                let command = |command_id, command_type, payload| {
                    encode_client_command(
                        1,
                        &ClientCommandValue {
                            command_id,
                            command_type,
                            payload,
                        },
                    )
                };
                let requests = [
                    query(1, &QuestLogQuery::ListOnly)?,
                    command(2, COMMAND_TYPE_QUEST_MISSION_TRACK, &[])?,
                    command(3, COMMAND_TYPE_CHARACTER_INFO, &[5])?,
                    command(4, COMMAND_TYPE_CHARACTER_INFO, &[3, 0])?,
                ];
                let selection = SelectedCapabilities::select(
                    OFFERED,
                    &[
                        CAPABILITY_QUEST_LOG_V1,
                        CAPABILITY_CHARACTER_INFO_V1,
                        CAPABILITY_QUEST_MISSION_TRACKING_V1,
                    ],
                )
                .ok_or("fixture selection")?;
                let continuity = SessionContinuity {
                    selected_capabilities: selection,
                    ..SessionContinuity::FRESH
                };
                let (end, _) = serve(&authority, session(continuity)?, &requests).await?;
                ended(end)?;
                assert_eq!(
                    *authority.training_commands.borrow(),
                    [COMMAND_TYPE_CHARACTER_INFO]
                );
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "quest tracker preflight test thread")??;
    Ok(())
}

#[test]
fn personal_markers_dispatch_requires_capability_451_for_snapshot_query_and_list_only() -> TestResult
{
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            run(async {
                for selected_marks in [false, true] {
                    let mut authority = QuestAuthority::new(Some(listed()));
                    authority
                        .map_marks
                        .push(oteryn_protocol_oteryn::quest_log::QuestMapMark {
                            x: 31948,
                            y: 31924,
                            floor: 7,
                            text: "Treasure".into(),
                        });
                    let supported = if selected_marks {
                        &[16, 451][..]
                    } else {
                        &[16][..]
                    };
                    let (end, frames) = serve(
                        &authority,
                        session(selected(supported))?,
                        &[
                            query(1, &QuestLogQuery::List)?,
                            query(2, &QuestLogQuery::ListOnly)?,
                        ],
                    )
                    .await?;
                    let marks = if selected_marks {
                        authority.map_marks.clone()
                    } else {
                        Vec::new()
                    };
                    let initial = QuestLog {
                        map_marks: marks.clone(),
                        ..QuestLog::default()
                    };
                    let listed = QuestLog {
                        map_marks: marks,
                        ..list_view()
                    };
                    let mut expected = snapshot(Some((1, &initial)));
                    expected.push(result(1, 1, CommandStatus::Accepted));
                    expected.push(delta(2, 2, &listed));
                    expected.push(encode_command_result(
                        1,
                        3,
                        2,
                        CommandStatus::Accepted,
                        &oteryn_protocol_oteryn::quest_log::encode_quest_log(&listed)
                            .map_err(|e| format!("{e:?}"))?,
                    )?);
                    assert_eq!(frames, expected);
                    assert_eq!(ended(end)?.quest_log.revision, 2);
                }
                Ok(())
            })
            .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "marker dispatch thread panicked")?
        .map_err(Into::into)
}

#[test]
fn tracker_mission_lookup_replies_without_changing_the_journal() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                let journal = query(1, &QuestLogQuery::List)?;
                // The command-22 oneof field 5 asks for the first unfinished mission.
                let request = encode_client_command(
                    1,
                    &ClientCommandValue {
                        command_id: 2,
                        command_type: COMMAND_TYPE_QUEST_LOG_QUERY,
                        payload: &[0x2a, 0],
                    },
                )?;
                let pair = oteryn_protocol_oteryn::quest_log::encode_quest_mission_track(&[
                    TrackedMission {
                        quest_index: RATS_INDEX,
                        mission_index: 0,
                    },
                ])
                .map_err(|error| format!("{error:?}"))?;
                let requests = [journal, request];
                for (caps, facts, status, payload) in [
                    (
                        &[16, 577][..],
                        listed(),
                        CommandStatus::Accepted,
                        pair.as_slice(),
                    ),
                    (
                        &[16, 577],
                        Facts::with(&[(RATS_START, 1)]),
                        CommandStatus::Accepted,
                        &[],
                    ),
                    (&[16], listed(), CommandStatus::Rejected, &[]),
                ] {
                    let authority = QuestAuthority::new(Some(facts));
                    let (end, frames) =
                        serve(&authority, session(selected(caps))?, &requests).await?;
                    let mut expected = snapshot(Some((1, &QuestLog::default())));
                    expected.push(result(1, 1, CommandStatus::Accepted));
                    expected.push(delta(2, 2, &list_view()));
                    expected.push(encode_command_result(1, 3, 2, status, payload)?);
                    assert_eq!(frames, expected);
                    assert_eq!(ended(end)?.quest_log.revision, 2);
                }
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "quest lookup wire test thread")?
        .map_err(Into::into)
}

#[test]
fn tracker_list_only_has_a_bounded_reply_and_no_domain_delta() -> TestResult {
    run(async {
        let authority = QuestAuthority::new(Some(listed()));
        let (end, frames) = serve(
            &authority,
            session(selected(&[16]))?,
            &[query(1, &QuestLogQuery::ListOnly)?],
        )
        .await?;
        let payload = oteryn_protocol_oteryn::quest_log::encode_quest_log(&list_view())
            .map_err(|e| format!("{e:?}"))?;
        assert!(
            payload.len() <= oteryn_protocol_oteryn::quest_log::MAX_QUEST_LOG_QUERY_RESULT_BYTES
        );
        let mut expected = snapshot(Some((1, &QuestLog::default())));
        expected.push(encode_command_result(
            1,
            1,
            1,
            CommandStatus::Accepted,
            &payload,
        )?);
        assert_eq!(frames, expected);
        assert_eq!(ended(end)?.quest_log.revision, 1);
        Ok(())
    })
}

#[test]
fn domain_16_and_command_22_need_capability_16() -> TestResult {
    run(async {
        // Without capability 16: no domain 16, and command 22 is refused before any read.
        let authority = QuestAuthority::new(Some(listed()));
        let (end, frames) = serve(
            &authority,
            session(selected(&[]))?,
            &[query(1, &QuestLogQuery::List)?],
        )
        .await?;
        let mut expected = snapshot(None);
        expected.push(result(1, 1, CommandStatus::Rejected));
        assert_eq!(frames, expected);
        assert!(authority.reads.borrow().is_empty());
        assert_eq!(ended(end)?.quest_log, QuestLogContinuity::FRESH);

        // With it: the snapshot, then the list.
        let authority = QuestAuthority::new(Some(listed()));
        let (end, frames) = serve(
            &authority,
            session(selected(&[CAPABILITY_QUEST_LOG_V1]))?,
            &[query(1, &QuestLogQuery::List)?],
        )
        .await?;
        let mut expected = snapshot(Some((1, &QuestLog::default())));
        expected.push(result(1, 1, CommandStatus::Accepted));
        expected.push(delta(2, 2, &list_view()));
        assert_eq!(frames, expected);
        assert_eq!(*authority.reads.borrow(), [None, None]);
        assert_eq!(ended(end)?.quest_log.revision, 2);
        Ok(())
    })
}

#[test]
fn refused_queries_are_rejected_with_an_empty_payload_and_change_nothing() -> TestResult {
    run(async {
        // A copy that is not loaded: an empty snapshot, and every query is REJECTED.
        let authority = QuestAuthority::new(None);
        let (end, frames) = serve(
            &authority,
            session(selected(&[CAPABILITY_QUEST_LOG_V1]))?,
            &[query(1, &QuestLogQuery::List)?],
        )
        .await?;
        let mut expected = snapshot(Some((1, &QuestLog::default())));
        expected.push(result(1, 1, CommandStatus::Rejected));
        assert_eq!(frames, expected);
        assert_eq!(ended(end)?.quest_log.revision, 1);

        // A malformed query (an empty oneof) and an unlisted quest.
        let authority = QuestAuthority::new(Some(listed()));
        let empty = encode_client_command(
            1,
            &ClientCommandValue {
                command_id: 1,
                command_type: COMMAND_TYPE_QUEST_LOG_QUERY,
                payload: &[],
            },
        )?;
        let (end, frames) = serve(
            &authority,
            session(selected(&[CAPABILITY_QUEST_LOG_V1]))?,
            &[
                empty,
                query(
                    2,
                    &QuestLogQuery::Quest {
                        quest_index: TOMB_INDEX,
                    },
                )?,
            ],
        )
        .await?;
        let mut expected = snapshot(Some((1, &QuestLog::default())));
        expected.push(result(1, 1, CommandStatus::Rejected));
        expected.push(result(2, 2, CommandStatus::Rejected));
        assert_eq!(frames, expected);
        let continuity = ended(end)?;
        assert_eq!(continuity.quest_log.revision, 1);
        assert!(continuity.quest_log.tracked.as_slice().is_empty());
        Ok(())
    })
}

#[test]
fn a_third_query_in_one_second_is_rejected_also_after_a_reconnect() -> TestResult {
    run(async {
        let authority = QuestAuthority::new(Some(listed()));
        let track = QuestLogQuery::Track {
            quest_indexes: vec![RATS_INDEX],
        };
        let (end, frames) = serve(
            &authority,
            session(selected(&[CAPABILITY_QUEST_LOG_V1]))?,
            &[
                query(1, &QuestLogQuery::List)?,
                query(2, &track)?,
                query(3, &QuestLogQuery::List)?,
            ],
        )
        .await?;
        let tracked = QuestLog {
            map_marks: Vec::new(),
            view: list_view().view,
            tracked: vec![rats_line("Hunt the rats.", false)],
        };
        let mut expected = snapshot(Some((1, &QuestLog::default())));
        expected.push(result(1, 1, CommandStatus::Accepted));
        expected.push(delta(2, 2, &list_view()));
        expected.push(result(3, 2, CommandStatus::Accepted));
        expected.push(delta(4, 3, &tracked));
        expected.push(result(5, 3, CommandStatus::Rejected));
        assert_eq!(frames, expected);
        // The over-rate query never read the copy.
        assert_eq!(authority.reads.borrow().len(), 3);
        let lost = ended(end)?;

        // The reconnect carries the window, the revision and the tracked set; the view
        // closed, so the snapshot shows only the tracker.
        let resumed = SessionContinuity {
            connection_generation: 1,
            next_command_id: 1,
            server_sequence: 0,
            ..lost
        };
        let (end, frames) = serve(
            &authority,
            session(resumed)?,
            &[query(1, &QuestLogQuery::List)?],
        )
        .await?;
        let reconnect = QuestLog {
            map_marks: Vec::new(),
            view: None,
            tracked: tracked.tracked.clone(),
        };
        let mut expected = snapshot(Some((4, &reconnect)));
        expected.push(result(1, 1, CommandStatus::Rejected));
        assert_eq!(frames, expected);
        let continuity = ended(end)?;
        assert_eq!(continuity.quest_log.revision, 4);
        assert_eq!(continuity.quest_log.tracked.as_slice(), [RATS_INDEX]);
        Ok(())
    })
}

#[test]
fn quest_log_notice_respects_server_message_deadline_under_backpressure() -> TestResult {
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
        run(async {
            use oteryn_protocol_oteryn::{MessageType, decode_state_delta, decode_wire_envelope};
            tokio::time::pause();
            let authority = QuestAuthority::new(Some(listed()));
            *authority.receipt.borrow_mut() =
                Some(Facts::with(&[(RATS_START, 1), (RATS_STAGE, 2)]));
            let admitted = session(SessionContinuity {
                quest_log: QuestLogContinuity {
                    tracked: TrackedQuests::new(&[RATS_INDEX]).ok_or("tracked")?,
                    ..QuestLogContinuity::FRESH
                },
                ..selected(&[CAPABILITY_QUEST_LOG_V1, oteryn_protocol_oteryn::zones_nologout::CAPABILITY_ZONES_NOLOGOUT_V1])
            })?;
            let (mut server, mut client) = tokio::io::duplex(1);
            let serve = serve_admitted(&mut server, admitted, &authority, IDLE_LIVENESS);
            tokio::pin!(serve);
            let read_delta = async {
                loop {
                    let length = client.read_u32().await?;
                    let mut frame = vec![0; length as usize];
                    client.read_exact(&mut frame).await?;
                    let envelope = decode_wire_envelope(&frame)?;
                    if envelope.message_type() == MessageType::StateDelta {
                        let delta = decode_state_delta(envelope.payload())?;
                        assert_eq!(delta.domain_id, STATE_DOMAIN_QUEST_LOG);
                        return Ok::<_, Box<dyn Error>>(());
                    }
                }
            };
            tokio::select! {
                result = read_delta => result?,
                end = &mut serve => return Err(format!("ended before quest delta: {end:?}").into()),
            }
            // Leave the peer open and stop reading. The notice cannot fit in the stream.
            let end = tokio::time::timeout(
                IDLE_LIVENESS.interval + std::time::Duration::from_millis(1),
                &mut serve,
            )
            .await?;
            let ConnectionEnd::AdmittedThenControlLost(admitted) = end else {
                return Err(format!("unexpected end: {end:?}").into());
            };
            assert_eq!(admitted.continuity.server_message_revision, 0);
            Ok(())
        })
        .map_err(|error| error.to_string())
    })?.join().map_err(|_| "quest notice test panicked")??;
    Ok(())
}

#[test]
fn quest_log_update_notice_once_per_frame() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                use oteryn_protocol_oteryn::zones_nologout::{
                    CAPABILITY_ZONES_NOLOGOUT_V1, STATE_DOMAIN_SERVER_MESSAGES, ServerMessage,
                    decode_server_message,
                };
                use oteryn_protocol_oteryn::{
                    MessageType, decode_state_delta, decode_wire_envelope,
                };

                for (tomb, completed, notices, tracked) in [
                    (1, 1, 1, &[RATS_INDEX, TOMB_INDEX][..]),
                    (3, 2, 1, &[RATS_INDEX, TOMB_INDEX][..]),
                    (1, 0, 0, &[RATS_INDEX, TOMB_INDEX][..]),
                    (1, 0, 1, &[][..]),
                ] {
                    let before = Facts::with(&[(RATS_START, 1), (RATS_STAGE, 1), (TOMB_START, 1)]);
                    let mut committed = before.clone();
                    committed.tracks.insert(TOMB_START.into(), tomb);
                    if completed != 0 || tracked.is_empty() {
                        committed.tracks.insert(RATS_STAGE.into(), 2);
                    } else {
                        committed.tracks.insert(RATS_START.into(), 2);
                    }
                    let authority = QuestAuthority::new(Some(before));
                    *authority.receipt.borrow_mut() = Some(committed);
                    let (settled, observed) = tokio::sync::oneshot::channel();
                    *authority.settled.borrow_mut() = Some(settled);
                    let continuity = SessionContinuity {
                        quest_log: QuestLogContinuity {
                            tracked: TrackedQuests::new(tracked).ok_or("tracked")?,
                            ..QuestLogContinuity::FRESH
                        },
                        ..selected(&[CAPABILITY_QUEST_LOG_V1, CAPABILITY_ZONES_NOLOGOUT_V1])
                    };
                    let (mut server, mut client) = tokio::io::duplex(1 << 16);
                    let admitted = session(continuity)?;
                    let exchange = async {
                        let end =
                            serve_admitted(&mut server, admitted, &authority, IDLE_LIVENESS).await;
                        drop(server);
                        end
                    };
                    let capture = async {
                        observed.await?;
                        client.shutdown().await?;
                        read_frames(&mut client).await
                    };
                    let (end, frames) = tokio::time::timeout(IDLE_LIVENESS.interval, async {
                        tokio::join!(exchange, capture)
                    })
                    .await?;
                    let mut observed_notices = Vec::new();
                    let mut done = 0;
                    for frame in frames? {
                        let envelope = decode_wire_envelope(&frame)?;
                        if envelope.message_type() != MessageType::StateDelta {
                            continue;
                        }
                        let delta = decode_state_delta(envelope.payload())?;
                        match delta.domain_id {
                            STATE_DOMAIN_SERVER_MESSAGES => observed_notices.push(
                                decode_server_message(delta.payload)
                                    .map_err(|error| format!("{error:?}"))?,
                            ),
                            STATE_DOMAIN_QUEST_LOG => {
                                done += decode_quest_log(delta.payload)
                                    .map_err(|error| format!("{error:?}"))?
                                    .tracked
                                    .iter()
                                    .flat_map(|line| &line.missions)
                                    .filter(|mission| mission.done)
                                    .count();
                            }
                            _ => continue,
                        }
                    }
                    assert_eq!(done, completed);
                    assert_eq!(
                        observed_notices,
                        vec![
                            ServerMessage::Advance("Your questlog has been updated.".into());
                            notices
                        ]
                    );
                    assert_eq!(ended(end)?.server_message_revision, u64::try_from(notices)?);
                }
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "quest log notice test panicked")??;
    Ok(())
}

#[test]
fn a_committed_receipt_that_changes_the_tracker_sends_a_delta() -> TestResult {
    run(async {
        let authority = QuestAuthority::new(Some(listed()));
        let continuity = SessionContinuity {
            quest_log: QuestLogContinuity {
                tracked: TrackedQuests::new(&[RATS_INDEX]).ok_or("tracked")?,
                ..QuestLogContinuity::FRESH
            },
            ..selected(&[CAPABILITY_QUEST_LOG_V1])
        };
        let before = QuestLog {
            map_marks: Vec::new(),
            view: None,
            tracked: vec![rats_line("Hunt the rats.", false)],
        };
        let after = QuestLog {
            map_marks: Vec::new(),
            view: None,
            tracked: vec![rats_line("Hunt the rats.", true)],
        };
        let mut expected = snapshot(Some((1, &before)));
        expected.push(delta(1, 2, &after));
        let (mut server, mut client): (DuplexStream, DuplexStream) = tokio::io::duplex(1 << 16);
        let wanted = expected.len();
        let read = async move {
            let mut frames = Vec::new();
            while frames.len() < wanted {
                let mut length = [0_u8; 4];
                client.read_exact(&mut length).await?;
                let mut frame = vec![0_u8; u32::from_be_bytes(length) as usize];
                client.read_exact(&mut frame).await?;
                frames.push(frame);
            }
            drop(client);
            Ok::<_, std::io::Error>(frames)
        };
        // The snapshot reads version 1 at stage 1; a receipt then commits version 2, which
        // completes the mission before the first refresh.
        *authority.receipt.borrow_mut() = Some(Facts::with(&[(RATS_START, 1), (RATS_STAGE, 2)]));
        let reader = tokio::spawn(read);
        let end =
            serve_admitted(&mut server, session(continuity)?, &authority, IDLE_LIVENESS).await;
        assert_eq!(reader.await??, expected);
        assert_eq!(ended(end)?.quest_log.revision, 2);
        // The refresh named the version it had projected.
        assert_eq!(authority.reads.borrow()[..2], [None, Some(1)]);
        Ok(())
    })
}
