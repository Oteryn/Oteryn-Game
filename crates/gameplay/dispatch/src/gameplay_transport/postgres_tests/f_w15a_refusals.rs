use super::fixture::{Harness, debug};
use super::nx4_npc_presence_fixtures::with_harness;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    LivenessPolicy, serve_admitted,
};
use crate::gameplay_transport::quest_log::{QUEST_LOG_REFRESH, QuestLogLines, QuestLogState};
use oteryn_gameplay_quests::quest::{loader, log};
use oteryn_protocol_oteryn::quest_log::{
    CAPABILITY_QUEST_LOG_V1, CAPABILITY_QUEST_MISSION_TRACKING_V1, COMMAND_TYPE_QUEST_LOG_QUERY,
    COMMAND_TYPE_QUEST_MISSION_TRACK, QuestLog, QuestLogQuery, STATE_DOMAIN_QUEST_LOG,
    TrackedMission, decode_quest_log, encode_quest_log_query, encode_quest_mission_track,
};
use oteryn_protocol_oteryn::zones_nologout::{
    CAPABILITY_ZONES_NOLOGOUT_V1, STATE_DOMAIN_SERVER_MESSAGES, ServerMessage,
    decode_server_message,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_snapshot_chunk,
    decode_state_delta, decode_wire_envelope, encode_client_command,
};

#[derive(Clone, Copy, Debug)]
enum Refusal {
    Rate,
    Malformed,
    Unlisted,
    Unloaded,
    MissingListOnlyObservation,
    InvalidPair,
    DuplicatePair,
    FreeQuota,
    PremiumQuota,
}

macro_rules! refusal_test {
    ($name:ident, $case:ident) => {
        #[test]
        fn $name() -> TestResult {
            run_case(stringify!($name), Case::Refusal(Refusal::$case))
        }
    };
}

refusal_test!(
    third_quest_query_in_one_second_does_not_clear_tracking,
    Rate
);
refusal_test!(malformed_quest_query_preserves_tracking, Malformed);
refusal_test!(unlisted_quest_query_preserves_tracking, Unlisted);
refusal_test!(
    quest_query_with_unloaded_copy_returns_empty_rejection,
    Unloaded
);
refusal_test!(
    list_only_with_missing_observation_returns_empty_rejection,
    MissingListOnlyObservation
);
refusal_test!(invisible_mission_pair_preserves_tracking, InvalidPair);
refusal_test!(
    duplicate_mission_pair_payload_preserves_tracking,
    DuplicatePair
);
refusal_test!(
    free_tracker_accepts_ten_missions_and_rejects_eleven,
    FreeQuota
);

refusal_test!(
    premium_tracker_accepts_twenty_five_missions_and_rejects_twenty_six,
    PremiumQuota
);

#[derive(Clone, Copy)]
enum Case {
    Refusal(Refusal),
    Journal,
    RecoverTracking,
    StaleGeneration,
}

#[test]
fn spirit_hunters_progress_and_tracking_match_the_reference_on_the_client() -> TestResult {
    run_case(
        "spirit_hunters_progress_and_tracking_match_the_reference_on_the_client",
        Case::Journal,
    )
}

#[test]
fn resume_after_lost_tracking_ack_retains_one_set_and_replays_the_receipt() -> TestResult {
    run_case(
        "resume_after_lost_tracking_ack_retains_one_set_and_replays_the_receipt",
        Case::RecoverTracking,
    )
}

#[test]
fn old_generation_track_cannot_clear_the_resumed_tracker() -> TestResult {
    run_case(
        "old_generation_track_cannot_clear_the_resumed_tracker",
        Case::StaleGeneration,
    )
}

fn run_case(name: &'static str, case: Case) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            with_harness("f_w15a_refusals", true, async |harness| {
                scenario(harness, case).await?;
                println!("POSTGRES_CASE_COMPLETED {name}");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "W15a refusal scenario panicked")?
        .map_err(Into::into)
}

impl Refusal {
    fn allowed_count(self) -> u32 {
        // Crystal 201189f8 data/libs/functions/quests.lua:89–91.
        match self {
            Self::FreeQuota => 10,
            Self::PremiumQuota => 25,
            _ => 1,
        }
    }

    fn loaded(self) -> bool {
        !matches!(self, Self::Unloaded | Self::MissingListOnlyObservation)
    }
}

async fn scenario(harness: &Harness, case: Case) -> TestResult {
    let premium_case = matches!(case, Case::Refusal(Refusal::PremiumQuota));
    use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
    let recovery_source = if matches!(case, Case::RecoverTracking | Case::StaleGeneration) {
        let source = RecoverySource::start(harness).await?;
        prepare_owned_session(harness).await?;
        Some(source)
    } else {
        prepare_current_session(harness).await?;
        None
    };
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let dependencies = Dependencies::new()?;
    let premium = if premium_case {
        use crate::gameplay_transport::spell_premium_coordinator::{
            SpellPremiumCoordinator, purchase_fixture,
        };

        let (consumer, clock, activation, _) = purchase_fixture::current(super::id(40));
        harness
            .root
            .latch_premium_activation(
                &activation.activation_id,
                activation.switch_over_us,
                activation.switch_over_us + 60_000_000,
            )
            .await
            .map_err(debug)?;
        Some(SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(harness.root.clone()),
        ))
    } else {
        None
    };
    let mut owner = dependencies.owner(harness, &authority);
    if let Some(source) = &recovery_source {
        owner.evidence = &source.evidence;
    }
    let lowered = loader::load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = std::sync::Arc::new(lowered.catalogue().clone());
    let mut loaded = log::loader::load_embedded_quest_log(&lowered)?;
    let journal = match case {
        Case::Refusal(_) | Case::RecoverTracking | Case::StaleGeneration => {
            "oteryn:quest.a_father_s_burden_quest"
        }
        Case::Journal => "oteryn:quest.spirithunters_quest",
    };
    let quest_index = u32::try_from(
        loaded
            .content
            .active()
            .quests()
            .iter()
            .position(|quest| quest.key == journal)
            .ok_or("active quest journal")?,
    )?;
    if let Case::Refusal(refusal @ (Refusal::FreeQuota | Refusal::PremiumQuota)) = case {
        // Every pair must be visible, so removing the quota gate cannot
        // still reject the request for an unrelated invalid mission.
        let mut quest = loaded.content.active().quests()[usize::try_from(quest_index)?].clone();
        let mission = quest
            .missions
            .first()
            .ok_or("Birthday Presents mission")?
            .clone();
        quest.missions = vec![mission; usize::try_from(refusal.allowed_count() + 1)?];
        let mut quests = loaded.content.active().quests().to_vec();
        quests[usize::try_from(quest_index)?] = quest;
        loaded.content = log::QuestLogContent::new(
            log::QuestLogCatalogue::new(&catalogue, quests).map_err(debug)?,
            vec![],
        );
    }
    owner.quest_log_content = Some(QuestLogLines::new(loaded.content).ok_or("journal bounds")?);
    owner.quest_catalogue = Some(std::sync::Arc::clone(&catalogue));
    dependencies.initialize(&owner).await;
    owner
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(dependencies.actor)
        .map_err(debug)?;

    let mut admitted = dependencies.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    // The fixture starts after admission. Mission tracking is offered by the
    // bundle capability set, even though this fixture uses a tiny native room.
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[
            CAPABILITY_QUEST_LOG_V1,
            CAPABILITY_QUEST_MISSION_TRACKING_V1,
            CAPABILITY_ZONES_NOLOGOUT_V1,
        ],
    )
    .ok_or("journal and mission tracking capability selection")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_QUEST_MISSION_TRACKING_V1)
    );
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(harness.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?
            .0;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);

    if let Some(premium) = &premium {
        owner.premium_coordinator = Some(premium);
        owner.admit_premium(super::id(40), admitted.game_session_id);
    }
    assert_eq!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current(),
        premium_case,
    );
    if !matches!(case, Case::Refusal(refusal) if !refusal.loaded()) {
        owner.admit_quest_session(&admitted).await;
        if !matches!(case, Case::Journal) {
            for (command, key) in [
                (1, super::quest_runtime_fixture::TRANSITION),
                (
                    2,
                    "oteryn:quest-transition/quest/u8_6/afathers_burden/status/npc_2",
                ),
            ] {
                let outcome = commit_progress(&owner, admitted, command, key).await?;
                assert!(
                    matches!(outcome, QuestTransitionOutcome::Committed(_)),
                    "{outcome:?}"
                );
            }
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
        }
    }
    let result = match case {
        Case::Refusal(refusal) => exercise(&owner, admitted, quest_index, refusal).await,
        Case::Journal => journal_stages(&owner, admitted, quest_index).await,
        Case::RecoverTracking | Case::StaleGeneration => {
            recover_tracking(
                &owner,
                admitted,
                quest_index,
                matches!(case, Case::StaleGeneration),
            )
            .await
        }
    };

    drop(owner);
    drop(authority);
    drop(seal);
    drop(recovery_source);
    result
}

async fn exercise(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    father_index: u32,
    refusal: Refusal,
) -> TestResult {
    let query = |value| encode_quest_log_query(&value).map_err(debug);
    let track = |pairs: &[TrackedMission]| encode_quest_mission_track(pairs).map_err(debug);
    let mut commands = Vec::new();
    let pinned_count = refusal.allowed_count();
    let pairs = |count| {
        (0..count)
            .map(|mission_index| TrackedMission {
                quest_index: father_index,
                mission_index,
            })
            .collect::<Vec<_>>()
    };
    if refusal.loaded() {
        commands.push((
            COMMAND_TYPE_QUEST_MISSION_TRACK,
            track(&pairs(pinned_count))?,
        ));
    }
    if matches!(refusal, Refusal::Rate) {
        commands.push((COMMAND_TYPE_QUEST_LOG_QUERY, query(QuestLogQuery::List)?));
    }
    let rejected = match refusal {
        Refusal::Rate => (COMMAND_TYPE_QUEST_MISSION_TRACK, track(&[])?),
        Refusal::Malformed => (COMMAND_TYPE_QUEST_LOG_QUERY, vec![0xff]),
        Refusal::Unlisted => (
            COMMAND_TYPE_QUEST_LOG_QUERY,
            query(QuestLogQuery::Quest { quest_index: 0 })?,
        ),
        Refusal::Unloaded => (COMMAND_TYPE_QUEST_LOG_QUERY, query(QuestLogQuery::List)?),
        Refusal::MissingListOnlyObservation => (
            COMMAND_TYPE_QUEST_LOG_QUERY,
            query(QuestLogQuery::ListOnly)?,
        ),
        Refusal::InvalidPair => (
            COMMAND_TYPE_QUEST_MISSION_TRACK,
            track(&[TrackedMission {
                quest_index: father_index,
                mission_index: u32::MAX,
            }])?,
        ),
        Refusal::DuplicatePair => {
            let mut payload = track(&pairs(1))?;
            payload.extend_from_within(..);
            (COMMAND_TYPE_QUEST_MISSION_TRACK, payload)
        }
        Refusal::FreeQuota => (COMMAND_TYPE_QUEST_MISSION_TRACK, track(&pairs(11))?),
        Refusal::PremiumQuota => {
            // The client encoder enforces the wire ceiling. Assemble valid pair
            // messages to exercise the server decoder at one over that ceiling.
            let mut payload = track(&pairs(25))?;
            payload.extend(track(&[TrackedMission {
                quest_index: father_index,
                mission_index: 25,
            }])?);
            (COMMAND_TYPE_QUEST_MISSION_TRACK, payload)
        }
    };
    commands.push(rejected);
    // Keep Tokio's clock frozen across all three routed commands, including any
    // PostgreSQL I/O. A runnable watchdog prevents Tokio from auto-advancing.
    struct ResumeClock;
    impl Drop for ResumeClock {
        fn drop(&mut self) {
            tokio::time::resume();
        }
    }
    tokio::time::pause();
    let clock = ResumeClock;
    let started = std::time::Instant::now();
    let result = tokio::select! {
        result = exchange(owner, admitted, &commands) => result,
        () = async {
            while started.elapsed() < std::time::Duration::from_secs(30) {
                tokio::task::yield_now().await;
            }
        } => Err("quest refusal exchange stalled".into()),
    };
    drop(clock);
    let (end, output) = result?;
    let ConnectionEnd::AdmittedThenDisconnected(mut ended) = end else {
        return Err(format!("{refusal:?}: unexpected connection end {end:?}").into());
    };
    let mut expected = Vec::new();
    for index in 0..commands.len() {
        let command_id = u64::try_from(index)? + 1;
        let status = if index + 1 == commands.len() {
            CommandStatus::Rejected
        } else {
            CommandStatus::Accepted
        };
        expected.push((command_id, status, Vec::new()));
    }
    let wire = journal_wire(&output).await?;
    let mut trackers = wire
        .deltas
        .into_iter()
        .map(|delta| delta.value.tracked)
        .collect::<Vec<_>>();
    assert_eq!(wire.replies, expected, "{refusal:?}");
    assert_eq!(trackers.len(), commands.len() - 1, "{refusal:?}");
    // Check the carried tracker too, in case a refusal silently changed
    // continuity without publishing a delta to this connection.
    assert_eq!(
        ended.continuity.quest_log.revision,
        u64::try_from(commands.len())?
    );
    let observation = owner
        .observe_quest_log(
            ended.runtime_actor.ok_or("positioned actor")?,
            ended.game_session_id,
            None,
        )
        .await;
    let (_, snapshot) =
        QuestLogState::snapshot(&mut ended.continuity.quest_log, observation, false, true)
            .map_err(debug)?;
    trackers.push(decode_quest_log(&snapshot.payload).map_err(debug)?.tracked);

    for tracked in trackers {
        let expected = pairs(if refusal.loaded() { pinned_count } else { 0 });
        assert_eq!(tracked.len(), expected.len(), "{refusal:?}");
        for (line, pair) in tracked.iter().zip(expected) {
            assert_eq!(line.quest_index, pair.quest_index);
            assert_eq!(line.missions.len(), 1);
            assert_eq!(line.missions[0].mission_index, pair.mission_index);
        }
    }
    Ok(())
}

async fn commit_progress(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command: u64,
    key: &str,
) -> TestResult<QuestTransitionOutcome> {
    let session = admitted.game_session_id;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("quest fence")?;
    owner
        .root
        .commit_character_quest_transition(
            owner.character,
            owner.holder,
            fence,
            QuestTransitionRequest {
                transition_key: key.into(),
                cause: QuestCause::Command(CommandRef::new(
                    session,
                    CommandId::new(command).map_err(debug)?,
                )),
            },
            std::sync::Arc::clone(owner.quest_catalogue.as_ref().ok_or("quest catalogue")?),
        )
        .await
        .map_err(debug)
}

async fn exchange(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    commands: &[(u32, Vec<u8>)],
) -> TestResult<(ConnectionEnd, Vec<u8>)> {
    let mut input = Vec::new();
    for (index, (command_type, payload)) in commands.iter().enumerate() {
        let command = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id: admitted.continuity.next_command_id + u64::try_from(index)?,
                command_type: *command_type,
                payload,
            },
        )
        .map_err(debug)?;
        input.extend(u32::try_from(command.len())?.to_be_bytes());
        input.extend(command);
    }
    exchange_input(owner, admitted, &input).await
}

async fn exchange_input(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    input: &[u8],
) -> TestResult<(ConnectionEnd, Vec<u8>)> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    client.write_all(input).await?;
    client.shutdown().await?;
    let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
    drop(server);
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    Ok((end, output))
}

struct JournalWire {
    snapshots: Vec<oteryn_session::GatedSnapshot>,
    deltas: Vec<oteryn_session::AppliedDelta<QuestLog>>,
    replies: Vec<(u64, CommandStatus, Vec<u8>)>,
    notices: Vec<ServerMessage>,
}

async fn journal_wire(mut reader: &[u8]) -> TestResult<JournalWire> {
    let mut wire = JournalWire {
        snapshots: Vec::new(),
        deltas: Vec::new(),
        replies: Vec::new(),
        notices: Vec::new(),
    };
    while !reader.is_empty() {
        let frame = crate::gameplay_transport::tcp_tls::read_frame(&mut reader).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            MessageType::SnapshotChunk => {
                let (_, domains) = decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
                wire.snapshots.extend(
                    domains
                        .into_iter()
                        .filter(|domain| domain.domain_id == STATE_DOMAIN_QUEST_LOG)
                        .map(|domain| oteryn_session::GatedSnapshot {
                            domain_id: domain.domain_id,
                            snapshot_type: domain.snapshot_type,
                            revision: domain.revision,
                            payload: domain.payload.to_vec(),
                        }),
                );
            }
            MessageType::StateDelta => {
                let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                if delta.domain_id == STATE_DOMAIN_QUEST_LOG {
                    wire.deltas.push(oteryn_session::AppliedDelta {
                        server_sequence: envelope.server_sequence(),
                        base_revision: delta.base_revision,
                        new_revision: delta.new_revision,
                        value: decode_quest_log(delta.payload).map_err(debug)?,
                    });
                } else if delta.domain_id == STATE_DOMAIN_SERVER_MESSAGES {
                    wire.notices
                        .push(decode_server_message(delta.payload).map_err(debug)?);
                }
            }
            MessageType::CommandResult => {
                let result = decode_command_result(envelope.payload()).map_err(debug)?;
                wire.replies
                    .push((result.command_id, result.status, result.payload.to_vec()));
            }
            _ => {}
        }
    }
    Ok(wire)
}

impl JournalWire {
    fn apply_to(
        &self,
        state: &mut oteryn_client_ui::quest_log::QuestState,
        admitted: AdmittedSession,
        count: u64,
    ) -> TestResult {
        assert_eq!(
            self.replies,
            (admitted.continuity.next_command_id..admitted.continuity.next_command_id + count)
                .map(|id| (id, CommandStatus::Accepted, Vec::new()))
                .collect::<Vec<_>>(),
        );
        assert_eq!(self.snapshots.len(), 1);
        assert_eq!(
            self.snapshots[0].revision,
            admitted.continuity.quest_log.revision + 1
        );
        assert_eq!(u64::try_from(self.deltas.len())?, count);
        *state = oteryn_client_ui::quest_log::QuestState::from_snapshot(
            admitted.continuity.selected_capabilities.as_slice(),
            self.snapshots.first(),
        )
        .map_err(debug)?;
        for delta in &self.deltas {
            state.apply(delta).map_err(debug)?;
        }
        Ok(())
    }
}

async fn journal_stages(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    quest_index: u32,
) -> TestResult {
    use oteryn_client_ui::quest_log::{
        QuestLine, QuestListEntry, QuestMission, QuestPanel, QuestRefusal,
    };
    use oteryn_protocol_oteryn::quest_log::QuestLogView;

    const STAGE: &str = "oteryn:quest-transition/quest/u8_7/spirit_hunters/mission01/";
    let query = |query| {
        encode_quest_log_query(&query)
            .map(|bytes| (COMMAND_TYPE_QUEST_LOG_QUERY, bytes))
            .map_err(debug)
    };
    let pair = TrackedMission {
        quest_index,
        mission_index: 2,
    };
    let mut panel = QuestPanel::default();
    let mut prior_delta = None;
    // Crystal 201189f8 data-global/lib/core/quests.lua:6158–6196.
    // At stage 4 both adjacent missions are visible and retain donor order.
    // The donor has no text entry for the second mission at stage 4. Domain 16
    // represents that missing entry as an empty string.
    let stages = [
        ("", &[][..]),
        (
            "npc_5",
            &[(0, "Method", "Use the item on the tombstones.", false)][..],
        ),
        (
            "npc_2",
            &[
                (1, "First Mission", "You got the ghost waste.", true),
                (2, "Second Mission", "", false),
            ][..],
        ),
        (
            "npc_4",
            &[(2, "Second Mission", "You got all the ghost scraps.", true)][..],
        ),
    ];
    for (step, (transition, missions)) in stages.into_iter().enumerate() {
        if !transition.is_empty() {
            let outcome = commit_progress(
                owner,
                admitted,
                u64::try_from(step)?,
                &format!("{STAGE}{transition}"),
            )
            .await?;
            assert!(
                matches!(outcome, QuestTransitionOutcome::Committed(_)),
                "{outcome:?}"
            );
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
        }
        let mut commands = vec![query(QuestLogQuery::List)?];
        if step != 0 {
            commands.push(query(QuestLogQuery::Quest { quest_index })?);
        }
        if step != 0 {
            // Advance the paused clock past the shared read/track window
            // between observations, with no wall-clock delay.
            tokio::time::pause();
            tokio::time::advance(std::time::Duration::from_secs(1)).await;
            tokio::time::resume();
        }
        let (end, output) = exchange(owner, admitted, &commands).await?;
        let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
            return Err(format!("Spirit Hunters stage {step}: {end:?}").into());
        };
        assert_eq!(
            ended.continuity.next_command_id,
            admitted.continuity.next_command_id + u64::try_from(commands.len())?
        );
        assert_eq!(
            ended.continuity.server_message_revision,
            admitted.continuity.server_message_revision
        );
        let wire = journal_wire(&output).await?;
        wire.apply_to(&mut panel.state, admitted, u64::try_from(commands.len())?)?;
        if step == 3 {
            prior_delta = wire.deltas.into_iter().last();
        }
        if step == 0 {
            assert!(
                !panel
                    .state
                    .list
                    .iter()
                    .any(|entry| entry.quest_index == quest_index)
            );
        } else {
            let completed = step == 3;
            assert!(panel.state.list.contains(&QuestListEntry {
                quest_index,
                completed
            }));
            let expected = QuestLine {
                quest_index,
                completed,
                missions: missions
                    .iter()
                    .map(|&(mission_index, name, text, done)| QuestMission {
                        mission_index,
                        name: name.into(),
                        text: text.into(),
                        done,
                    })
                    .collect(),
            };
            assert_eq!(panel.journal_line(), Some(&expected), "stage {step}");
        }
        admitted = ended;
    }

    // Request the same completed detail again, then pin its mission. Feed
    // the bytes from this server into the actual quest panel reducer.
    tokio::time::pause();
    tokio::time::advance(std::time::Duration::from_secs(1)).await;
    tokio::time::resume();
    let (end, output) = exchange(
        owner,
        admitted,
        &[
            query(QuestLogQuery::Quest { quest_index })?,
            (
                COMMAND_TYPE_QUEST_MISSION_TRACK,
                encode_quest_mission_track(&[pair]).map_err(debug)?,
            ),
        ],
    )
    .await?;
    let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
        return Err(format!("mission track connection: {end:?}").into());
    };
    journal_wire(&output)
        .await?
        .apply_to(&mut panel.state, admitted, 2)?;
    assert_eq!(
        panel.state.revision,
        Some(ended.continuity.quest_log.revision)
    );
    assert_eq!(panel.confirmed_missions().collect::<Vec<_>>(), [pair]);
    let Some(QuestLogView::Line(line)) = &panel.state.log.view else {
        return Err("server did not preserve selected detail while pinning".into());
    };
    assert_eq!(
        panel.state.log.tracked.as_slice(),
        std::slice::from_ref(line)
    );
    assert!(line.completed);
    assert_eq!(line.missions[0].text, "You got all the ghost scraps.");

    // The duplicate completion arrives after the replacement snapshot, while
    // the server is still serving updates and the done mission stays pinned.
    let pinned = panel.state.log.tracked.clone();
    let (end, output) = replay_after_snapshot(owner, ended, &format!("{STAGE}npc_4")).await?;
    let ConnectionEnd::AdmittedThenDisconnected(replayed) = end else {
        return Err(format!("completion replay connection: {end:?}").into());
    };
    let wire = journal_wire(&output).await?;
    wire.apply_to(&mut panel.state, ended, 0)?;
    assert!(
        wire.notices.is_empty(),
        "duplicate progress published another banner"
    );
    assert_eq!(
        replayed.continuity.server_message_revision,
        ended.continuity.server_message_revision
    );
    assert_eq!(panel.state.log.tracked, pinned);
    assert_eq!(
        panel.state.revision,
        Some(replayed.continuity.quest_log.revision)
    );

    let before = panel.state.clone();
    let completed = prior_delta.ok_or("recorded completion delta")?;
    assert_eq!(
        panel.state.apply(&completed),
        Err(QuestRefusal::RevisionMismatch)
    );
    assert_eq!(panel.state, before);
    Ok(())
}

async fn replay_after_snapshot(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    completion: &str,
) -> TestResult<(ConnectionEnd, Vec<u8>)> {
    use crate::gameplay_transport::tcp_tls::read_frame;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let policy = LivenessPolicy {
            interval: 2 * QUEST_LOG_REFRESH,
            ..IDLE_LIVENESS
        };
        let end = serve_admitted(&mut server, admitted, owner, policy).await;
        drop(server);
        end
    };
    let driving = async {
        let mut output = Vec::new();
        for boundary in [MessageType::SnapshotCommit, MessageType::LivenessProbe] {
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                output.extend(u32::try_from(frame.len())?.to_be_bytes());
                output.extend(&frame);
                if envelope.message_type() == boundary {
                    break;
                }
            }
            if boundary == MessageType::SnapshotCommit {
                let replay = commit_progress(owner, admitted, 3, completion).await?;
                assert!(
                    matches!(replay, QuestTransitionOutcome::AlreadyCommitted(_)),
                    "{replay:?}"
                );
                owner
                    .refresh_quest_session(admitted.game_session_id, false)
                    .await;
            }
        }
        client.shutdown().await?;
        client.read_to_end(&mut output).await?;
        Ok::<_, Box<dyn std::error::Error>>(output)
    };
    let (end, output) = tokio::time::timeout(3 * IDLE_LIVENESS.interval, async {
        tokio::join!(serving, driving)
    })
    .await?;
    Ok((end, output?))
}

async fn recover_tracking(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    quest_index: u32,
    send_stale_generation: bool,
) -> TestResult {
    use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
    use crate::gameplay_transport::connection::ControlLossResult;
    use oteryn_protocol_oteryn::FoundationProtocolError;

    let pair = TrackedMission {
        quest_index,
        mission_index: 0,
    };
    let payload = encode_quest_mission_track(&[pair]).map_err(debug)?;
    // The capture acts as a transport that lost the result. Only the
    // replacement client's snapshot and replay are delivered to the client.
    let (end, lost_frames) = exchange(
        owner,
        admitted,
        &[(COMMAND_TYPE_QUEST_MISSION_TRACK, payload.clone())],
    )
    .await?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("original tracking socket: {end:?}").into());
    };
    let original_id = admitted.continuity.next_command_id;
    let lost_wire = journal_wire(&lost_frames).await?;
    assert_eq!(
        lost_wire.replies,
        [(original_id, CommandStatus::Accepted, Vec::new())]
    );
    assert_eq!(lost_wire.deltas.len(), 1);
    let tracked = &lost_wire.deltas[0].value.tracked;
    assert_eq!(tracked.len(), 1);
    assert_eq!(tracked[0].quest_index, quest_index);
    assert_eq!(tracked[0].missions.len(), 1);
    assert_eq!(tracked[0].missions[0].mission_index, pair.mission_index);

    assert_eq!(
        owner
            .lose_control_for_cause(lost, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded,
    );
    let token = RecoverySource::token(81)?;
    let resumed = resume_same_session(
        owner,
        lost.game_session_id,
        &token,
        81,
        lost.continuity.selected_capabilities.as_slice(),
    )
    .await?;
    assert_eq!(resumed.game_session_id, lost.game_session_id);
    assert_eq!(
        resumed.continuity.connection_generation,
        admitted.continuity.connection_generation + 1
    );
    assert_eq!(resumed.continuity.next_command_id, original_id + 1);

    let (generation, command_id, payload) = if send_stale_generation {
        (
            admitted.continuity.connection_generation,
            resumed.continuity.next_command_id,
            Vec::new(),
        )
    } else {
        (
            resumed.continuity.connection_generation,
            original_id,
            payload,
        )
    };
    let command = encode_client_command(
        generation,
        &ClientCommandValue {
            command_id,
            command_type: COMMAND_TYPE_QUEST_MISSION_TRACK,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    let mut input = u32::try_from(command.len())?.to_be_bytes().to_vec();
    input.extend(command);
    let (end, output) = exchange_input(owner, resumed, &input).await?;
    let wire = journal_wire(&output).await?;
    let ended = if send_stale_generation {
        let ConnectionEnd::AdmittedThenClosed(
            ended,
            FoundationProtocolError::StaleConnectionGeneration,
        ) = end
        else {
            return Err(format!("old-generation Track did not close stale: {end:?}").into());
        };
        assert!(wire.replies.is_empty());
        ended
    } else {
        let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
            return Err(format!("replacement tracking socket: {end:?}").into());
        };
        assert_eq!(
            wire.replies,
            [(original_id, CommandStatus::DuplicateReplay, Vec::new())]
        );
        ended
    };
    assert_eq!(ended.continuity.next_command_id, original_id + 1);
    assert_eq!(
        ended.continuity.quest_log.revision,
        lost.continuity.quest_log.revision + 1
    );
    assert!(
        wire.deltas.is_empty(),
        "neither stale bytes nor a replay may republish tracking"
    );
    assert_eq!(wire.snapshots.len(), 1);
    assert_eq!(
        wire.snapshots[0].revision,
        ended.continuity.quest_log.revision
    );
    let snapshot = decode_quest_log(&wire.snapshots[0].payload).map_err(debug)?;
    assert_eq!(snapshot.tracked, *tracked);
    assert!(snapshot.view.is_none());
    Ok(())
}
