use super::*;
use crate::play::{Outbox, play_channel};
use oteryn_client_runtime::quest_log::{QuestLine, QuestLog, QuestLogView, QuestState};
use oteryn_session::{CommandStatus, GatedCommandResult};
use tokio::sync::mpsc::UnboundedReceiver;

fn opened() -> (PlayLink, UnboundedReceiver<PlayCommand>, Outbox) {
    let (link, commands, outbox) = play_channel();
    outbox.quest_initialize(QuestState {
        selected: true,
        log: QuestLog {
            view: Some(QuestLogView::Line(QuestLine {
                quest_index: 1,
                completed: false,
                missions: vec![],
            })),
            ..QuestLog::default()
        },
        ..QuestState::default()
    });
    link.quest_set_open(true);
    (link, commands, outbox)
}

fn acknowledge(outbox: &Outbox) {
    outbox.quest_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Rejected,
        payload: vec![],
    });
}

#[test]
fn delayed_foreground_reply_defers_quest_poll() {
    let (link, mut commands, outbox) = opened();
    let started = Instant::now() - Duration::from_millis(250);
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox
            .quest
            .tracker
            .defer_list_poll(started - Duration::from_secs(5));
        assert!(PlayLink::enqueue_quest_request(
            &link.commands,
            &mut mailbox,
            &QuestLogQuery::ListOnly,
            started
        ));
    }
    assert!(matches!(commands.try_recv(), Ok(PlayCommand::QuestLog(_))));
    acknowledge(&outbox);
    link.quest_tracker_tick(started + QUERY_WINDOW);
    assert!(
        commands.try_recv().is_err(),
        "background work spent a foreground rate slot"
    );
    link.quest_tracker_tick(Instant::now() + QUERY_WINDOW);
    assert!(matches!(commands.try_recv(), Ok(PlayCommand::QuestLog(_))));
}

#[test]
fn delayed_poll_reply_reserves_only_one_foreground_quest_slot() {
    let (link, mut commands, outbox) = opened();
    let started = Instant::now() - Duration::from_millis(1_200);
    lock(&link.mailbox)
        .quest
        .tracker
        .defer_list_poll(started - Duration::from_secs(5));
    link.quest_tracker_tick(started);
    assert!(matches!(commands.try_recv(), Ok(PlayCommand::QuestLog(_))));
    acknowledge(&outbox);
    {
        let mut mailbox = lock(&link.mailbox);
        assert!(PlayLink::enqueue_quest_request(
            &link.commands,
            &mut mailbox,
            &QuestLogQuery::List,
            Instant::now(),
        ));
    }
    assert!(matches!(commands.try_recv(), Ok(PlayCommand::QuestLog(_))));
    acknowledge(&outbox);
    let mut mailbox = lock(&link.mailbox);
    mailbox.quest.state.mission_tracking = true;
    assert!(
        !link.enqueue_mission_tracking(&mut mailbox, vec![]),
        "a delayed poll must leave room for just one foreground action"
    );
    assert!(commands.try_recv().is_err());
}
