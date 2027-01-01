use super::*;
use crate::play::{Outbox, play_channel};
use oteryn_client_runtime::quest_log::{
    QuestLine, QuestListEntry, QuestLog, QuestLogView, QuestMission, QuestState,
};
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

/// The journal lists the quests 1 to 3.
fn listed(link: &PlayLink) {
    lock(&link.mailbox).quest.state.list = (1..=3)
        .map(|quest_index| QuestListEntry {
            quest_index,
            name: format!("Quest {quest_index}"),
            completed: false,
        })
        .collect();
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
        !link.enqueue_mission_tracking(&mut mailbox, vec![], std::time::Instant::now()),
        "a delayed poll must leave room for just one foreground action"
    );
    assert!(commands.try_recv().is_err());
}

/// The first click waits for the journal; the second one comes after the answer, before the
/// waiting one is sent. Together they change nothing.
#[test]
fn a_second_click_takes_back_the_tracking_that_still_waits() {
    let (link, mut commands, outbox) = opened();
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.quest.state.mission_tracking = true;
        mailbox.quest.state.log.view = Some(QuestLogView::Line(QuestLine {
            quest_index: 1,
            completed: false,
            missions: vec![QuestMission {
                mission_index: 2,
                name: "Mission".into(),
                text: String::new(),
                done: false,
            }],
        }));
        assert!(PlayLink::enqueue_quest_request(
            &link.commands,
            &mut mailbox,
            &QuestLogQuery::ListOnly,
            Instant::now(),
        ));
    }
    assert!(commands.try_recv().is_ok());
    assert!(link.quest_select_mission(1, 2));
    assert!(link.quest_toggle_displayed_tracking(Some(1), Some(2)));
    acknowledge(&outbox);
    assert!(link.quest_toggle_displayed_tracking(Some(1), Some(2)));
    link.quest_tracker_tick(Instant::now() + QUERY_WINDOW);
    let tracked = encode_quest_mission_track(&[TrackedMission {
        quest_index: 1,
        mission_index: 2,
    }]);
    while let Ok(command) = commands.try_recv() {
        assert!(
            !matches!((&command, &tracked), (PlayCommand::QuestLog(sent), Ok(track)) if sent == track),
            "the mission was tracked"
        );
    }
    assert!(lock(&link.mailbox).quest.wishes.is_empty());
}

/// The server takes two requests a second; the third quick click opens its quest afterwards.
#[test]
fn a_third_quick_journal_request_waits_instead_of_being_refused() {
    let (link, mut commands, outbox) = opened();
    listed(&link);
    for quest_index in [1, 2] {
        assert!(link.quest_request(&QuestLogQuery::Quest { quest_index }));
        assert!(matches!(commands.try_recv(), Ok(PlayCommand::QuestLog(_))));
        acknowledge(&outbox);
    }
    assert!(link.quest_request(&QuestLogQuery::Quest { quest_index: 3 }));
    assert!(commands.try_recv().is_err());
    assert_eq!(lock(&link.mailbox).quest.wished_quest, Some(3));
    let earlier = Instant::now().checked_sub(QUERY_WINDOW);
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.quest_last_reply = earlier;
        mailbox.quest_reply_before = earlier;
    }
    link.quest_tracker_tick(Instant::now());
    assert!(matches!(commands.try_recv(), Ok(PlayCommand::QuestLog(_))));
    assert_eq!(lock(&link.mailbox).quest.wished_quest, None);
}

/// The answer that confirms the new mission must not bring it back after "remove all".
#[test]
fn removing_all_quests_takes_the_mission_on_its_way_with_it() {
    let (link, _commands, _outbox) = opened();
    let pair = TrackedMission {
        quest_index: 1,
        mission_index: 2,
    };
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.quest.state.mission_tracking = true;
        mailbox.quest.pending_missions = Some(vec![pair]);
    }
    assert!(link.quest_clean_tracker(false));
    assert_eq!(
        lock(&link.mailbox).quest.wishes.get(&pair).copied(),
        Some(false)
    );
}

/// The list asked for by reopening the journal refreshes the rows under the quest chosen since.
#[test]
fn a_waiting_journal_list_does_not_close_the_quest_chosen_after_it()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = opened();
    listed(&link);
    assert!(link.quest_request(&QuestLogQuery::Quest { quest_index: 1 }));
    assert!(matches!(commands.try_recv(), Ok(PlayCommand::QuestLog(_))));
    PlayLink::read_quest_list(
        &mut lock(&link.mailbox),
        &link.commands,
        QuestLogQuery::List,
    );
    assert!(commands.try_recv().is_err(), "the list waits");
    acknowledge(&outbox);
    assert!(link.quest_request(&QuestLogQuery::Quest { quest_index: 2 }));
    assert!(matches!(commands.try_recv(), Ok(PlayCommand::QuestLog(_))));
    acknowledge(&outbox);
    let earlier = Instant::now().checked_sub(QUERY_WINDOW);
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.quest_last_reply = earlier;
        mailbox.quest_reply_before = earlier;
    }
    link.quest_tracker_tick(Instant::now());
    let PlayCommand::QuestLog(sent) = commands.try_recv()? else {
        return Err("quest request".into());
    };
    assert_eq!(
        oteryn_client_runtime::quest_log::decode_quest_log_query(&sent),
        Ok(QuestLogQuery::ListOnly)
    );
    Ok(())
}
