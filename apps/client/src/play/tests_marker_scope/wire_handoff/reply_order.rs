use super::*;
use oteryn_client_runtime::{cyclopedia_map, quest_log};
use oteryn_client_ui::cyclopedia_map::Intent;
use wire::world_spatial as movement;

pub(super) fn quest_line() -> Result<Vec<u8>, Error> {
    quest_log::encode_quest_log(&quest_log::QuestLog {
        view: Some(quest_log::QuestLogView::Line(quest_log::QuestLine {
            quest_index: 1,
            completed: false,
            missions: vec![],
        })),
        ..quest_log::QuestLog::default()
    })
    .map_err(|error| format!("{error:?}").into())
}

async fn command(peer: &mut DuplexStream, kind: u32) -> Result<u64, Error> {
    let frame = read_frame(peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(command.command_type, kind);
    Ok(command.command_id)
}

async fn reply(
    peer: &mut DuplexStream,
    sequence: u64,
    command: u64,
    status: wire::CommandStatus,
    payload: &[u8],
) -> Result<(), Error> {
    write_frame(
        peer,
        &wire::encode_command_result(1, sequence, command, status, payload)?,
    )
    .await?;
    Ok(())
}

async fn position(
    peer: &mut DuplexStream,
    sequence: u64,
    revision: u64,
    x: i32,
) -> Result<(), Error> {
    write_frame(
        peer,
        &wire::encode_state_delta(1, sequence, 1, revision, revision + 1, 1, &spatial(x))?,
    )
    .await?;
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn quest_poll_keeps_newer_completion_after_buffered_line_delta() -> Result<(), Error> {
    scenario(async {
        let caps = &[quest_log::CAPABILITY_QUEST_LOG_V1];
        let (client, mut peer) = tokio::io::duplex(256 * 1024);
        let (session, joined) = tokio::join!(admit(client, caps), join(&mut peer, caps));
        joined?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        while !link.quest_panel().state.selected {
            tokio::task::yield_now().await;
        }
        link.quest_set_open(true);
        link.quest_tracker_tick(std::time::Instant::now() + Duration::from_secs(6));
        let frame = read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(
            quest_log::decode_quest_log_query(command.payload),
            Ok(quest_log::QuestLogQuery::ListOnly)
        );
        let line = quest_line()?;
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, 1, quest_log::STATE_DOMAIN_QUEST_LOG, 1, 2, 1, &line)?,
        )
        .await?;
        let completed = quest_log::QuestListEntry {
            quest_index: 1,
            completed: true,
        };
        let list = quest_log::encode_quest_log(&quest_log::QuestLog {
            view: Some(quest_log::QuestLogView::List(vec![completed])),
            ..quest_log::QuestLog::default()
        })
        .map_err(|error| format!("{error:?}"))?;
        reply(
            &mut peer,
            2,
            command.command_id,
            wire::CommandStatus::Accepted,
            &list,
        )
        .await?;
        while link.quest_panel().state.revision != Some(2) || lock(&link.mailbox).quest_pending {
            tokio::task::yield_now().await;
        }
        let panel = link.quest_panel();
        assert_eq!(panel.state.list, vec![completed]);
        assert!(matches!(
            panel.state.log.view,
            Some(quest_log::QuestLogView::Line(_))
        ));
        task.abort();
        Ok(())
    })
}

#[test]
fn speed_reply_uses_position_after_queued_manual_step() -> Result<(), Error> {
    speed_after_move(true)
}

#[test]
fn speed_reply_uses_server_driven_position_and_expires_on_later_move() -> Result<(), Error> {
    speed_after_move(false)
}

fn speed_after_move(manual: bool) -> Result<(), Error> {
    scenario(async move {
        let caps = &[cyclopedia_map::CAPABILITY_CYCLOPEDIA_MAP_V1];
        let (client, mut peer) = tokio::io::duplex(256 * 1024);
        let (session, joined) = tokio::join!(admit(client, caps), join(&mut peer, caps));
        joined?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        while {
            let initialized = !lock(&link.mailbox).scope_initialize;
            !initialized || !link.cyclopedia_map_panel().selected
        } {
            tokio::task::yield_now().await;
        }
        let step = if manual {
            link.request(crate::input::StepDir::East);
            Some(command(&mut peer, movement::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT).await?)
        } else {
            None
        };
        link.cyclopedia_map_request(Intent::Query);
        if let Some(step) = step {
            reply(
                &mut peer,
                1,
                step,
                wire::CommandStatus::Accepted,
                &movement::encode_step_result(movement::StepDisposition::Moved),
            )
            .await?;
            position(&mut peer, 2, 1, 101).await?;
        }
        let (kind, _) = cyclopedia_map::request(0, 0).map_err(|error| format!("{error:?}"))?;
        let progress = command(&mut peer, kind).await?;
        if !manual {
            position(&mut peer, 1, 1, 101).await?;
        }
        let sequence = if manual { 3 } else { 2 };
        reply(
            &mut peer,
            sequence,
            progress,
            wire::CommandStatus::Rejected,
            &[],
        )
        .await?;
        let speed = command(
            &mut peer,
            cyclopedia_map::COMMAND_TYPE_CYCLOPEDIA_SPEED_QUERY,
        )
        .await?;
        if !manual {
            position(&mut peer, sequence + 1, 2, 102).await?;
        }
        let sequence = sequence + if manual { 1 } else { 2 };
        reply(
            &mut peer,
            sequence,
            speed,
            wire::CommandStatus::Accepted,
            &147_u16.to_le_bytes(),
        )
        .await?;
        while link.cyclopedia_map_panel().speed_pending {
            tokio::task::yield_now().await;
        }
        assert_eq!(link.cyclopedia_map_panel().speed_bonus, Some(147));
        let revision = if manual { 2 } else { 3 };
        position(&mut peer, sequence + 1, revision, 103).await?;
        while link.cyclopedia_map_panel().speed_bonus.is_some() {
            tokio::task::yield_now().await;
        }
        task.abort();
        Ok(())
    })
}
