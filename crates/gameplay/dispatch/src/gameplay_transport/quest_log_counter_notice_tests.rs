use super::*;
use crate::domain::{CharacterId, CharacterRevision};
use crate::durability::{
    character_progression::ExperienceRewardOccurrence,
    quest_state::{CommittedQuestTransition, QuestCause, QuestStateCopy},
};
use crate::foundation::{ChannelId, CommandId, CommandRef, ExactActorRef, GameSessionId, WorldId};
use crate::gameplay_transport::{
    capabilities::{OfferedCapability, SelectedCapabilities},
    connection::{
        AdmissionRefusal, AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAttempt,
        FreshAdmissionAuthority, IDLE_LIVENESS, SessionContinuity, StepOutcome, serve_admitted,
    },
    tcp_tls::read_frame,
    world_spatial::{ActorPosition, StepDirection, WorldSpatialObservation},
};
use oteryn_gameplay_quests::quest::{
    QuestRefusal, QuestTrackChange,
    grizzly_adams::{self, GrizzlyAction, GrizzlyActor},
    loader::{LoweredQuestState, load_embedded_quest_state},
    log::{QuestLogState as CopyState, loader::load_embedded_quest_log},
};
use oteryn_protocol_oteryn::{
    MessageType, decode_state_delta, decode_wire_envelope,
    quest_log::CAPABILITY_QUEST_LOG_V1,
    zones_nologout::{
        CAPABILITY_ZONES_NOLOGOUT_V1, STATE_DOMAIN_SERVER_MESSAGES, ServerMessage,
        decode_server_message,
    },
};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    error::Error,
};
use tokio::io::AsyncWriteExt;

type TestResult = Result<(), Box<dyn Error>>;
type Tracks = BTreeMap<String, i64>;

const FIXTURE_UUID: [u8; 16] = [1, 1, 1, 1, 1, 1, 0x71, 1, 0x81, 1, 1, 1, 1, 1, 1, 1];

const HIVE_KILL: &str = "oteryn:quest-transition/native-kills/m31/hive_outpost/insectoid_worker";
const HIVE_PHASE: &str = "oteryn:quest-progress/world-change-journal/hive_outpost/phase";
const HIVE_ENABLED: &str = "oteryn:quest-progress/world-change-journal/hive_outpost/enabled";
const HIVE_KILLS: &str = "oteryn:quest-progress/world-change-journal/hive_outpost/kills";

struct CopyTracks(Tracks);

impl QuestLogFacts for CopyTracks {
    fn track_value(&self, track: &str) -> Option<i64> {
        self.0.get(track).copied()
    }

    fn quest_state(&self, _quest: &str) -> Option<CopyState<'_>> {
        None
    }
}

/// Replay the owner's before and after copies through the admitted connection.
struct KillReplay {
    before: QuestLogSource,
    after: QuestLogSource,
    pending_notice: Cell<bool>,
    settled: RefCell<Option<tokio::sync::oneshot::Sender<()>>>,
}

impl FreshAdmissionAuthority for KillReplay {
    async fn admit(
        &self,
        _attempt: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(&self, _actor: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(WorldSpatialObservation {
            content_generation: [1; 32],
            actor_position: ActorPosition {
                x: 10,
                y: 10,
                floor: 7,
            },
        })
    }

    async fn step(&self, _actor: ExactActorRef, _direction: StepDirection) -> StepOutcome {
        StepOutcome::rejected()
    }

    async fn server_messages_changed(&self, _admitted: AdmittedSession) {
        if !self.pending_notice.get() {
            std::future::pending::<()>().await;
        }
    }

    fn take_server_notice(
        &self,
        _admitted: AdmittedSession,
    ) -> Option<oteryn_protocol_oteryn::zones_nologout::ServerNotification> {
        self.pending_notice
            .replace(false)
            .then(|| ServerMessage::Advance("Your questlog has been updated.".into()).into())
    }

    async fn observe_quest_log(
        &self,
        _actor: ExactActorRef,
        _session: GameSessionId,
        since: Option<u64>,
    ) -> QuestLogObservation {
        match since {
            None => QuestLogObservation::Changed(self.before.clone()),
            Some(1) => QuestLogObservation::Changed(self.after.clone()),
            _ => {
                assert_eq!(since, Some(self.after.version));
                if let Some(settled) = self.settled.borrow_mut().take() {
                    let _ = settled.send(());
                }
                QuestLogObservation::Unchanged
            }
        }
    }
}

fn with_changes(mut tracks: Tracks, changes: Vec<QuestTrackChange>) -> Tracks {
    tracks.extend(
        changes
            .into_iter()
            .map(|change| (change.track, change.after)),
    );
    tracks
}

fn admitted(tracked: u32) -> Result<AdmittedSession, Box<dyn Error>> {
    let world_id = WorldId::decode(&FIXTURE_UUID)?;
    let channel_id = ChannelId::decode(&FIXTURE_UUID)?;
    let capabilities = [CAPABILITY_QUEST_LOG_V1, CAPABILITY_ZONES_NOLOGOUT_V1];
    let offered = capabilities.map(|id| OfferedCapability { id, requires: &[] });
    Ok(AdmittedSession {
        game_session_id: GameSessionId::decode(&FIXTURE_UUID)?,
        world_id,
        channel_id,
        runtime_actor: Some(ExactActorRef::transport_fixture(world_id, channel_id)),
        first_entry: FirstEntryOutcome::Positioned,
        controller: None,
        continuity: SessionContinuity {
            selected_capabilities: SelectedCapabilities::select(&offered, &capabilities)
                .ok_or("quest log capabilities")?,
            quest_log: QuestLogContinuity {
                tracked: TrackedQuests::new(&[tracked]).ok_or("tracked quest")?,
                ..QuestLogContinuity::FRESH
            },
            ..SessionContinuity::FRESH
        },
        item_fence: None,
    })
}

fn check_notice<F: QuestLogFacts + Send + Sync + 'static>(
    lowered: &LoweredQuestState,
    quest: &str,
    transition: &str,
    before: F,
    after: F,
    changes: Vec<QuestTrackChange>,
    notices: usize,
) -> TestResult {
    let content = load_embedded_quest_log(lowered)?.content;
    let index = content
        .active()
        .quests()
        .iter()
        .position(|entry| entry.key == quest)
        .ok_or("missing quest journal")?;
    let admitted = admitted(u32::try_from(index)?)?;
    let content = QuestLogLines::new(content).ok_or("journal line bounds")?;
    let receipt = CommittedQuestTransition {
        character_id: CharacterId::from_bytes(FIXTURE_UUID)?,
        cause: QuestCause::CreatureDeath(ExperienceRewardOccurrence::from_bytes(FIXTURE_UUID)?),
        transition_key: transition.into(),
        quest_key: quest.into(),
        original_character_revision: CharacterRevision::new(1)?,
        committed_character_revision: CharacterRevision::new(2)?,
        pinned_content_revision: lowered.catalogue().content_revision().into(),
        definition_hash: lowered
            .catalogue()
            .definition_hash(quest)
            .ok_or("quest hash")?,
        completes: false,
        changes,
        participants: Vec::new(),
        experience: None,
    };
    let pending_notice =
        content.qualifies_progress(&receipt, Some(lowered.catalogue()), Some(&before));
    let source = move |copy, version| QuestLogSource {
        content: content.clone(),
        copy: Arc::new(copy),
        version,
        map_marks: Vec::new(),
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let result: TestResult = try_connection(
                admitted,
                source(before, 1),
                source(after, 2),
                pending_notice,
                notices,
            );
            result.map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "quest kill notice assertion failed")??;
    Ok(())
}

fn try_connection(
    admitted: AdmittedSession,
    before: QuestLogSource,
    after: QuestLogSource,
    pending_notice: bool,
    notices: usize,
) -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?
        .block_on(async {
            let (settled, observed) = tokio::sync::oneshot::channel();
            let authority = KillReplay {
                before,
                after,
                pending_notice: Cell::new(pending_notice),
                settled: RefCell::new(Some(settled)),
            };
            let (mut server, mut client) = tokio::io::duplex(1 << 16);
            let serving = async {
                let end = serve_admitted(&mut server, admitted, &authority, IDLE_LIVENESS).await;
                drop(server);
                end
            };
            let capture = async {
                observed.await?;
                client.shutdown().await?;
                let mut messages = Vec::new();
                loop {
                    let frame = match read_frame(&mut client).await {
                        Ok(frame) => frame,
                        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                        Err(error) => return Err(error.into()),
                    };
                    let envelope = decode_wire_envelope(&frame)?;
                    if envelope.message_type() == MessageType::StateDelta {
                        let delta = decode_state_delta(envelope.payload())?;
                        if delta.domain_id == STATE_DOMAIN_SERVER_MESSAGES {
                            messages.push(
                                decode_server_message(delta.payload)
                                    .map_err(|error| format!("{error:?}"))?,
                            );
                        }
                    }
                }
                Ok::<_, Box<dyn Error>>(messages)
            };
            let (end, messages) = tokio::time::timeout(IDLE_LIVENESS.interval, async {
                tokio::join!(serving, capture)
            })
            .await?;
            assert_eq!(
                messages?,
                vec![ServerMessage::Advance("Your questlog has been updated.".into()); notices]
            );
            let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
                return Err(format!("unexpected end {end:?}").into());
            };
            assert_eq!(
                ended.continuity.server_message_revision,
                u64::try_from(notices)?
            );
            Ok(())
        })
}

#[test]
fn quest_log_counter_notice_hive_outpost() -> TestResult {
    let lowered = load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
    let catalogue = lowered.catalogue();
    let kill = catalogue
        .transition(HIVE_KILL)
        .ok_or("Insectoid Worker kill")?;
    let before = Tracks::from([(HIVE_PHASE.into(), 1), (HIVE_ENABLED.into(), 1)]);
    let changes = catalogue
        .evaluate(kill, &before, 0)
        .map_err(|error| format!("{error:?}"))?;
    assert!(
        changes
            .iter()
            .any(|change| change.track == HIVE_KILLS && change.before == 0 && change.after == 1)
    );
    let after = with_changes(before.clone(), changes.clone());
    check_notice(
        &lowered,
        &kill.quest,
        &kill.key,
        CopyTracks(before),
        CopyTracks(after),
        changes,
        1,
    )
}

fn check_grizzly_apes_notice(claim_campaign: bool, notices: usize) -> TestResult {
    let lowered = load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
    let catalogue = lowered.catalogue();
    let quest = grizzly_adams::QUEST;
    let apes = grizzly_adams::task_by_name("Apes").ok_or("Apes hunt")?;
    let actor = GrizzlyActor {
        level: 6,
        premium: true,
        level_after_reward: None,
    };
    let plan = |tracks: &Tracks, action: &GrizzlyAction| {
        grizzly_adams::plan_action(tracks, actor, action)
            .map(|transition| transition.changes)
            .map_err(|error| format!("{error:?}"))
    };
    let campaign = "oteryn:quest-reward/chosen/hunting-campaign";
    let character_id = CharacterId::from_bytes(FIXTURE_UUID)?;
    let session = GameSessionId::decode(&FIXTURE_UUID)?;
    let definition_hash = catalogue
        .definition_hash(quest)
        .ok_or("Grizzly quest hash")?;
    let mut revision = 1;
    let mut apply = |copy: &mut QuestStateCopy, key: String, completes, changes| -> TestResult {
        let cause = if key.starts_with("oteryn:quest-transition/grizzly/kill-") {
            QuestCause::CreatureDeath(ExperienceRewardOccurrence::from_bytes(FIXTURE_UUID)?)
        } else {
            QuestCause::Command(CommandRef::new(session, CommandId::new(revision)?))
        };
        assert!(copy.apply(&CommittedQuestTransition {
            character_id,
            cause,
            transition_key: key,
            quest_key: quest.into(),
            original_character_revision: CharacterRevision::new(revision)?,
            committed_character_revision: CharacterRevision::new(revision + 1)?,
            pinned_content_revision: catalogue.content_revision().into(),
            definition_hash,
            completes,
            changes,
            participants: Vec::new(),
            experience: None,
        }));
        revision += 1;
        Ok(())
    };

    let mut before = QuestStateCopy::default();
    for action in [GrizzlyAction::Join, GrizzlyAction::StartTask(apes.id)] {
        let changes = plan(before.tracks(), &action)?;
        apply(&mut before, action.transition_key(), false, changes)?;
    }
    if claim_campaign {
        let reward = catalogue.transition(campaign).ok_or("campaign reward")?;
        assert!(reward.completes);
        // Start at the reward boundary with the Apes hunt still open.
        let mut ready = before.tracks().clone();
        ready.insert(grizzly_adams::campaign::PHASE.into(), 10);
        let changes = catalogue
            .evaluate(reward, &ready, 0)
            .map_err(|error| format!("{error:?}"))?;
        apply(&mut before, reward.key.clone(), reward.completes, changes)?;
    }

    let kill = GrizzlyAction::KillCreature {
        task_id: apes.id,
        creature: "kongra".into(),
        observed_revision: 1,
    };
    let changes = plan(before.tracks(), &kill)?;
    assert_eq!(
        changes
            .iter()
            .filter(|change| change.before == 0 && change.after == 1)
            .count(),
        2
    );
    let mut after = before.clone();
    apply(&mut after, kill.transition_key(), false, changes.clone())?;
    for copy in [&before, &after] {
        assert_eq!(
            copy.quest_state(quest)
                .ok_or("Grizzly quest state")?
                .completed,
            claim_campaign
        );
    }
    check_notice(
        &lowered,
        quest,
        &kill.transition_key(),
        before,
        after,
        changes,
        notices,
    )
}

#[test]
fn quest_log_counter_notice_ignores_grizzly_apes_tracker_update() -> TestResult {
    check_grizzly_apes_notice(false, 0)
}

#[test]
fn quest_log_counter_notice_ignores_apes_after_campaign_completion() -> TestResult {
    check_grizzly_apes_notice(true, 0)
}

#[test]
fn quest_log_counter_notice_ignores_capped_kill() -> TestResult {
    let lowered = load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
    let catalogue = lowered.catalogue();
    let kill = catalogue
        .transition(HIVE_KILL)
        .ok_or("Insectoid Worker kill")?;
    let cap = catalogue
        .track(HIVE_KILLS)
        .ok_or("Hive Outpost counter")?
        .max;
    let tracks = Tracks::from([
        (HIVE_PHASE.into(), 1),
        (HIVE_ENABLED.into(), 1),
        (HIVE_KILLS.into(), cap),
    ]);
    assert_eq!(
        catalogue.evaluate(kill, &tracks, 0),
        Err(QuestRefusal::StageMismatch)
    );
    check_notice(
        &lowered,
        &kill.quest,
        &kill.key,
        CopyTracks(tracks.clone()),
        CopyTracks(tracks),
        Vec::new(),
        0,
    )
}
