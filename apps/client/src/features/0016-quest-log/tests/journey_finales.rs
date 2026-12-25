use super::*;
use oteryn_client_runtime::quest_log::{
    CAPABILITY_QUEST_LOG_V1, QuestLine, QuestLogQuery, QuestMission, SNAPSHOT_TYPE_QUEST_LOG_V1,
    STATE_DOMAIN_QUEST_LOG, decode_quest_log, decode_quest_log_query,
};
use oteryn_client_ui::quest_log::{panel_text, quest_row_query};
use oteryn_session::{
    CommandStatus, GatedCommandResult,
    server_info::{Query, Reply},
};

#[test]
fn beset_stones_journal_replaces_the_map_clue_with_the_fairy_treasure() -> Result<(), String> {
    open_finale(
        "Threatened Dreams Quest",
        "Beset Stones",
        "You assembled the Old Map. It tells you to search for a stone sun mosaic in the very south of Thais.",
        "You discovered the fairy treasure hidden beneath the stones of the sun mosaic: a Butterfly Ring, 5 Rainbow Quartz and 5 Ancient Coins.",
        false,
    )
}

#[test]
fn draccoon_journal_shows_the_heralds_access_after_the_bullwreck_report() -> Result<(), String> {
    open_finale(
        "20 Years a Cook Quest",
        "The Draccoon’s assignment",
        "Redirect the Bulltaur invasion with the Teleport Controller and report to the Draccoon.",
        "You are the Draccoon’s herald. You can enter the Bulltaur Lair and Nimmersatt’s Breeding Ground.",
        true,
    )
}

#[test]
fn shards_journal_confirms_the_skewered_fish_and_amatis_echo_after_reporting() -> Result<(), String>
{
    open_finale(
        "Shards of a Broken Moon",
        "A Danger Averted",
        "Tell Nilavarna in Marapur that the moonsilver is sealed.",
        "Nilavarna awarded you a Skewered Fish and Amati’s Echo.",
        true,
    )
}

#[test]
fn timira_journal_shows_nilavarnas_lily_after_the_report() -> Result<(), String> {
    open_finale(
        "Within the Tides Quest",
        "Timira the Many-Headed",
        "Timira has returned to her senses. Tell Nilavarna what happened.",
        "Nilavarna thanked you for saving Timira and gave you a Colourful Water Lily.",
        false,
    )
}

#[test]
fn wedding_journal_confirms_kusumas_defeat_and_keeps_the_lotus_brooch_clue() -> Result<(), String> {
    open_finale(
        "Within the Tides Quest",
        "Star-Crossed Lovers",
        "Both wedding omens have been returned. Find Kusuma in the mountain cave and bring back the Gemmed Lotus Brooch.",
        "You defeated Kusuma, and Candra and Nihaka can marry. Keep the Gemmed Lotus Brooch for the temple.",
        false,
    )
}

#[test]
fn sanctum_journal_shows_the_north_passage_after_maior_falls() -> Result<(), String> {
    open_finale(
        "Make Believe",
        "Breach the Inner Sanctum",
        "Knights and monks charge the shield by defeating guardians. Sorcerers, druids and paladins charge the fire. Once both are full, stand together on each of the three energy floors to expose Maior Domus.",
        "Maior Domus fell. The north passage leads into the inner sanctum.",
        false,
    )
}

#[test]
fn mammoth_journal_replaces_the_search_with_the_report_to_sven() -> Result<(), String> {
    open_finale(
        "The Ice Islands Quest",
        "Barbarian Test 3: The Mammoth Pushing",
        "Find a mammoth north-west of Svargrond and knock it over.",
        "Talk to Sven about the mammoth pushing.",
        false,
    )
}

fn open_finale(
    title: &str,
    mission: &str,
    before: &str,
    after: &str,
    quest_completed: bool,
) -> Result<(), String> {
    let quest_index = 7;
    let mission_index = 1;
    let (link, mut commands, outbox) = play_channel();
    let encode = |log: &QuestLog| encode_quest_log(log).map_err(|error| format!("{error:?}"));
    let list = QuestLog {
        map_marks: Vec::new(),
        view: Some(QuestLogView::List(vec![QuestListEntry {
            quest_index,
            completed: false,
        }])),
        tracked: Vec::new(),
    };
    let snapshot = GatedSnapshot {
        domain_id: STATE_DOMAIN_QUEST_LOG,
        snapshot_type: SNAPSHOT_TYPE_QUEST_LOG_V1,
        revision: 1,
        payload: encode(&list)?,
    };
    outbox.quest_initialize(
        QuestState::from_snapshot(&[CAPABILITY_QUEST_LOG_V1], Some(&snapshot))
            .map_err(|error| format!("{error:?}"))?,
    );
    outbox.server_info_initialize(true);
    let title_command = outbox
        .server_info_quest_observation_command()
        .ok_or("quest title request")?;
    assert_eq!(Query::decode(&title_command.payload), Some(Query::Quests));
    outbox.server_info_result(
        &Query::Quests,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: Reply::Quests(vec![(quest_index, title.into())])
                .encode()
                .ok_or("quest title reply")?,
        },
    );
    link.quest_set_open(true);
    assert!(panel_text(&link.quest_panel()).contains(title));

    let query =
        quest_row_query(&link.quest_panel(), &[quest_index], 0).ok_or("native quest row")?;
    link.quest_request(&query);
    let Ok(PlayCommand::QuestLog(payload)) = commands.try_recv() else {
        return Err("native quest request missing".into());
    };
    assert_eq!(
        decode_quest_log_query(&payload),
        Ok(QuestLogQuery::Quest { quest_index })
    );
    outbox.quest_result(&GatedCommandResult {
        command_id: 2,
        status: CommandStatus::Accepted,
        server_sequence: 2,
        payload: Vec::new(),
    });

    for (revision, done, description) in [(2, false, before), (3, true, after)] {
        let log = QuestLog {
            map_marks: Vec::new(),
            view: Some(QuestLogView::Line(QuestLine {
                quest_index,
                completed: done && quest_completed,
                missions: vec![QuestMission {
                    mission_index,
                    name: mission.into(),
                    text: description.into(),
                    done,
                }],
            })),
            tracked: Vec::new(),
        };
        let payload = encode(&log)?;
        outbox.push(vec![SessionEvent::QuestLog(AppliedDelta {
            server_sequence: revision + 1,
            base_revision: revision - 1,
            new_revision: revision,
            value: decode_quest_log(&payload).map_err(|error| format!("{error:?}"))?,
        })]);
        let panel = link.quest_panel();
        let text = panel_text(&panel);
        assert!(text.contains(description), "{text}");
        assert_eq!(text.contains(&format!("{mission} (completed)")), done);
        assert_eq!(
            text.contains(&format!("{title} (completed)")),
            done && quest_completed
        );
        if done {
            assert!(!text.contains(before), "{text}");
        }
    }
    Ok(())
}
