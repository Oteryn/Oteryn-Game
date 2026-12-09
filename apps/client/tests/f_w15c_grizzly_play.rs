//! Grizzly domain replies through the production Session and native play panels.
use std::time::Duration;

use oteryn_client::play::{PlayLink, play_channel, run_session};
use oteryn_client_ui::quest_log::panel_text;
use oteryn_protocol_oteryn::{
    CommandStatus, DomainSnapshot, ServerAcceptedValue, decode_server_accepted,
    decode_snapshot_begin, decode_snapshot_chunk, decode_wire_envelope, encode_command_result,
    encode_server_accepted, encode_single_chunk_snapshot, encode_state_delta,
    npc_service::{self, NpcConversation, NpcConversationState},
    quest_log::{self, QuestLine, QuestLog, QuestLogView, QuestMission},
    world_spatial_entities::EntityRef,
};
use oteryn_session::{Admission, CharacterId, Session, read_frame, write_frame};
use tokio::io::{AsyncReadExt, DuplexStream};

type Error = Box<dyn std::error::Error + Send + Sync>;
const CAPABILITIES: [u32; 2] = [3, 16];
const NPC: EntityRef = EntityRef {
    identity: [9; 16],
    generation: 2,
};
const QUEST: u32 = 1;
const MISSION: u32 = 1;
const MISSION_NAME: &str = "Paw and Fur: Crocodiles";
const ACCEPTED: &str = "Happy hunting! Return here when your task is complete.";
const REWARDED: &str =
    "You have completed Crocodiles. Your rewards are recorded; ask about bosses and new tasks.";
const REFUSED: &str = "That task is outside your level range.";
const ACTIVE: &str = "Hunted Crocodiles: 0/300. Return to Grizzly Adams when the hunt is complete.";
const REPORTED: &str = "You reported this hunt and received its rewards.";

async fn startup(peer: &mut DuplexStream) -> Result<(u64, u64), Error> {
    let base: serde_json::Value = serde_json::from_str(include_str!(
        "../src/features/0016-quest-log/tests/wire-recorded.json"
    ))?;
    let frames: Vec<Vec<u8>> = serde_json::from_value(base["startup"].clone())?;
    let accepted = decode_server_accepted(decode_wire_envelope(&frames[0])?.payload())?;
    let generation = accepted.connection_generation;
    let begin = decode_snapshot_begin(decode_wire_envelope(&frames[1])?.payload())?;
    let ready_sequence = begin.target_server_sequence;
    write_frame(
        peer,
        &encode_server_accepted(&ServerAcceptedValue {
            game_session_id: accepted.game_session_id,
            world_id: accepted.world_id,
            channel_id: accepted.channel_id,
            connection_generation: generation,
            current_server_sequence: accepted.current_server_sequence,
            next_command_id: accepted.next_command_id,
            schema_revision: accepted.schema_revision,
            selected_capabilities: &CAPABILITIES,
        })?,
    )
    .await?;
    let (snapshot, mut domains) =
        decode_snapshot_chunk(decode_wire_envelope(&frames[2])?.payload())?;
    let conversation = npc_service::encode_npc_conversation(&NpcConversation::default())
        .map_err(|error| format!("{error:?}"))?;
    let window = npc_service::encode_npc_trade_window(&Default::default())
        .map_err(|error| format!("{error:?}"))?;
    domains.extend([
        DomainSnapshot {
            domain_id: npc_service::STATE_DOMAIN_NPC_CONVERSATION,
            revision: 0,
            snapshot_type: npc_service::SNAPSHOT_TYPE_NPC_CONVERSATION_V1,
            payload: &conversation,
        },
        DomainSnapshot {
            domain_id: npc_service::STATE_DOMAIN_NPC_TRADE_WINDOW,
            revision: 0,
            snapshot_type: npc_service::SNAPSHOT_TYPE_NPC_TRADE_WINDOW_V1,
            payload: &window,
        },
    ]);
    domains.sort_by_key(|domain| domain.domain_id);
    for frame in encode_single_chunk_snapshot(generation, snapshot, ready_sequence, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok((generation, ready_sequence))
}

async fn replay(mut peer: DuplexStream) -> Result<(), Error> {
    read_frame(&mut peer).await?;
    let (generation, mut sequence) = startup(&mut peer).await?;
    for (index, (text, line, journal)) in [
        ("yes", ACCEPTED, Some(ACTIVE)),
        ("tasks", REWARDED, Some(REPORTED)),
        ("ice golems", REFUSED, None),
    ]
    .into_iter()
    .enumerate()
    {
        let revision = u64::try_from(index)?;
        let raw = read_frame(&mut peer).await?;
        let command = decode_wire_envelope(&raw)?.client_command(generation)?;
        let intent = npc_service::decode_npc_talk_intent(command.payload)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(
            command.command_type,
            npc_service::COMMAND_TYPE_NPC_TALK_INTENT
        );
        assert_eq!(intent.npc_actor, NPC);
        assert_eq!(intent.text, text);
        sequence += 1;
        write_frame(
            &mut peer,
            &encode_command_result(
                generation,
                sequence,
                command.command_id,
                CommandStatus::Accepted,
                &npc_service::encode_npc_intent_result(npc_service::NpcIntentDisposition::Ok),
            )?,
        )
        .await?;
        let payload = npc_service::encode_npc_conversation(&NpcConversation {
            open: Some((NPC, NpcConversationState::Open)),
            lines: vec![line.into()],
        })
        .map_err(|error| format!("{error:?}"))?;
        sequence += 1;
        write_frame(
            &mut peer,
            &encode_state_delta(
                generation,
                sequence,
                npc_service::STATE_DOMAIN_NPC_CONVERSATION,
                revision,
                revision + 1,
                npc_service::DELTA_TYPE_NPC_CONVERSATION_V1,
                &payload,
            )?,
        )
        .await?;
        if let Some(description) = journal {
            let payload = quest_log::encode_quest_log(&QuestLog {
                view: Some(QuestLogView::Line(QuestLine {
                    quest_index: QUEST,
                    completed: false,
                    missions: vec![QuestMission {
                        mission_index: MISSION,
                        name: MISSION_NAME.into(),
                        text: description.into(),
                        done: false,
                    }],
                })),
                ..QuestLog::default()
            })
            .map_err(|error| format!("{error:?}"))?;
            sequence += 1;
            write_frame(
                &mut peer,
                &encode_state_delta(
                    generation,
                    sequence,
                    16,
                    revision,
                    revision + 1,
                    1,
                    &payload,
                )?,
            )
            .await?;
        }
    }
    let mut byte = [0];
    assert_eq!(peer.read(&mut byte).await?, 0);
    Ok(())
}

async fn wait_for(link: &PlayLink, expected: &str, journal_revision: u64) -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let dialogue = link.npc_dialogue_panel();
            if dialogue.lines == [expected]
                && link.quest_panel().state.revision == Some(journal_revision)
            {
                assert_eq!(dialogue.target, Some(NPC));
                assert!(link.npc_dialogue_is_visible());
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| {
        format!(
            "expected {expected:?} at journal revision {journal_revision}, saw {:?} and {:?}",
            link.npc_dialogue_panel(),
            link.quest_panel().state.revision
        )
    })?;
    Ok(())
}

#[test]
fn grizzly_acceptance_reward_and_refusal_update_conversation_and_journal() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                let (client, server) = tokio::io::duplex(64 * 1024);
                let peer = tokio::spawn(replay(server));
                let session = Session::admit(
                    client,
                    Admission {
                        appearance_items: None,
                        schema_revision: 1,
                        character_id: CharacterId::decode(&[
                            1, 0x93, 0x4f, 0x10, 0x7c, 0, 0x70, 4, 0x80, 0x5b, 0x3b, 0x11, 0x22,
                            0x33, 0x44, 4,
                        ])?,
                        admission_material: b"quest-ui-fixture",
                        client_build_id: "quest-ui-test",
                        supported_capabilities: &CAPABILITIES,
                        deadline: Duration::from_secs(3),
                    },
                )
                .await?;
                let (link, commands, outbox) = play_channel();
                let task = tokio::spawn(run_session(session, commands, outbox));
                tokio::time::timeout(Duration::from_secs(3), async {
                    while !link.npc_dialogue_panel().selected {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                assert!(link.npc_dialogue_submit(NPC, "yes"));
                wait_for(&link, ACCEPTED, 1).await?;
                assert!(link.quest_select_mission(QUEST, MISSION));
                let journal = panel_text(&link.quest_panel());
                assert!(
                    journal.lines().any(|line| line == MISSION_NAME),
                    "{journal}"
                );
                assert!(journal.lines().any(|line| line == ACTIVE), "{journal}");

                assert!(link.npc_dialogue_submit(NPC, "tasks"));
                wait_for(&link, REWARDED, 2).await?;
                let journal = panel_text(&link.quest_panel());
                // The first report records a reward. The mission stays repeatable
                // until its source journal track reaches the final stage.
                assert!(
                    journal.lines().any(|line| line == MISSION_NAME),
                    "{journal}"
                );
                assert!(journal.lines().any(|line| line == REPORTED), "{journal}");

                assert!(link.npc_dialogue_submit(NPC, "ice golems"));
                wait_for(&link, REFUSED, 2).await?;
                assert_eq!(panel_text(&link.quest_panel()), journal);
                drop(link);
                tokio::time::timeout(Duration::from_secs(3), task).await??;
                tokio::time::timeout(Duration::from_secs(3), peer).await???;
                Ok::<(), Error>(())
            })??;
            Ok::<(), Error>(())
        })?
        .join()
        .map_err(|_| "Grizzly play thread panicked")?
}
