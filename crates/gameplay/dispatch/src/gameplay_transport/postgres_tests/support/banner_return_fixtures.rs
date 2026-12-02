//! Qualification only. No production registration while key acquisition is unresolved.
use super::fixture::{Harness, debug};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::quest_log::{
    QuestLogContinuity, QuestLogLines, QuestLogObservation, QuestLogState,
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::quest_log::{QuestLogQuery, QuestLogView, decode_quest_log};

use oteryn_gameplay_quests::quest::QuestTrack;
use oteryn_gameplay_quests::quest::log::{
    JournalText, QuestJournal, QuestLogCatalogue, QuestLogContent, QuestLogKind, QuestLogMission,
    QuestLogQuest,
};
use oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;

const STAG: &str =
    "oteryn:quest-progress/crystalserver/quest/u15_20/the_order_of_the_stag/questline";
const STAG_QUEST: &str = "oteryn:quest.the_order_of_the_stag_quest";
const QUEST: &str = "oteryn:quest.banner_s_return_quest";
const TRACK: &str = "oteryn:quest-progress/banner-return/opening";
const TITLE: &str = "Banner’s Return";
const MISSION: &str = "Onfroi's account";

fn install_qualification(owner: &mut ComposedFreshAdmission<'_, '_, '_>, npc: &str) -> TestResult {
    let source = owner.quest_catalogue.as_ref().ok_or("quest catalogue")?;
    let stag_hash = source
        .definition_hash(STAG_QUEST)
        .ok_or("Stag definition")?;
    assert!(source.definition_hash(QUEST).is_none());
    let callback: RewardCallback = serde_json::from_value(json!({
        "key": "oteryn:quest-reward/banner-return/qualification-opening",
        "quest": QUEST, "npc": npc, "keywords": ["yes"],
        "topic": 1421, "next_topic": 0,
        "requires": [{"track": STAG, "minimum": 13, "maximum": 13}],
        "storage": [{"track": TRACK, "minimum": 0, "maximum": 0, "set": 1}],
        "take": [], "give": null, "outfit": null, "achievement": null,
        "repeatable": false, "clear_topic_on_refusal": true,
        "reply": ["I've made a note of our conversation. The arrangements for the next step are still pending."],
        "failure_reply": ["There is no new briefing to record right now."],
        "sources": ["https://github.com/Oteryn/Oteryn-Game/issues/3631#issuecomment-7344176380"]
    }))?;
    let catalogue = source.with_fixture_reward_callback(
        QuestTrack {
            key: TRACK.into(),
            quest: QUEST.into(),
            initial: 0,
            min: 0,
            max: 1,
        },
        callback,
    )?;
    assert_eq!(catalogue.definition_hash(STAG_QUEST), Some(stag_hash));

    let offers = [
        ("banner", 0, 1419, "Do you have time to hear what I know?"),
        ("yes", 1419, 1420, "There is a {letter} worth asking about."),
        (
            "letter",
            1420,
            1421,
            "Shall I record our conversation in your journal?",
        ),
    ]
    .into_iter()
    .map(|(keyword, topic, next_topic, reply)| {
        json!({
            "npc": npc, "keywords": [keyword], "topic": topic, "next_topic": next_topic,
            "storage": [], "reply": [reply]
        })
    })
    .collect::<Vec<_>>();
    owner
        .states
        .npc_conversations
        .fixture_reward_offers(&json!({"schema": 1, "offers": offers}).to_string())?;

    let journal = QuestLogCatalogue::new(
        &catalogue,
        vec![QuestLogQuest {
            key: QUEST.into(),
            title: TITLE.into(),
            kind: QuestLogKind::Storyline,
            shown_in_quest_log: true,
            start: Some((TRACK.into(), 1)),
            hide_when_completed: false,
            missions: vec![QuestLogMission {
                name: MISSION.into(),
                track: TRACK.into(),
                start_value: 1,
                end_value: 2,
                journal: QuestJournal::PerStage(BTreeMap::from([(
                    1,
                    JournalText::Text(
                        "You heard Onfroi's account. The next step is still pending.".into(),
                    ),
                )])),
            }],
        }],
    )
    .map_err(debug)?;
    owner.quest_log_content = Some(
        QuestLogLines::new(QuestLogContent::new(journal, Vec::new())).ok_or("journal bounds")?,
    );
    owner.quest_catalogue = Some(Arc::new(catalogue));
    Ok(())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    case: &str,
) -> TestResult {
    use super::qengine_outfit_stories_fixtures::seed_quest_prerequisites;
    use super::qengine_rewards_fixtures::talk;

    let key = match case {
        "banner-return-day" => "oteryn:npc.onfroi_day",
        "banner-return-night" => "oteryn:npc.onfroi_night",
        _ => return Err("unknown Bounac briefing case".into()),
    };
    install_qualification(owner, key)?;
    super::qd_world_fixtures::select_talk_capabilities(owner, admitted, &[3, 6, 16, 25])?;
    let [npc] = super::classic_quests_fixtures::install(owner, admitted, [key]).await?;
    let session = admitted.game_session_id;
    let actor = admitted.runtime_actor.ok_or("admitted actor")?;
    owner.admit_quest_session(admitted).await;

    seed_quest_prerequisites(h, owner, admitted, &[(STAG.into(), 12)], 179).await?;
    owner.refresh_quest_session(session, false).await;
    let live_items: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_item_instances WHERE lifecycle = 1")
            .fetch_one(&h.pool)
            .await?;
    for (command, text) in (7200..).zip(["hi", "banner", "yes", "letter", "yes", "bye"]) {
        talk(owner, admitted, npc, command, text).await?;
    }
    let before = owner.observe_quest_log(actor, session, None).await;
    let QuestLogObservation::Changed(source) = before else {
        return Err("journal source unavailable before acceptance".into());
    };
    assert!(!source.titles().iter().any(|(_, title)| title == TITLE));

    seed_quest_prerequisites(h, owner, admitted, &[(STAG.into(), 13)], 180).await?;
    owner.refresh_quest_session(session, false).await;
    for (command, text) in (7210..).zip(["hi", "banner", "yes", "letter"]) {
        talk(owner, admitted, npc, command, text).await?;
    }
    let QuestLogObservation::Changed(preconfirm) =
        owner.observe_quest_log(actor, session, None).await
    else {
        return Err("journal source unavailable at confirmation".into());
    };
    assert!(!preconfirm.titles().iter().any(|(_, title)| title == TITLE));
    assert_eq!(
        talk(owner, admitted, npc, 7214, "yes").await?,
        NpcIntentDisposition::Ok
    );
    talk(owner, admitted, npc, 7214, "yes").await?;
    for (command, text) in (7220..).zip(["banner", "yes", "letter", "yes"]) {
        talk(owner, admitted, npc, command, text).await?;
    }

    owner.refresh_quest_session(session, false).await;
    let QuestLogObservation::Changed(source) = owner.observe_quest_log(actor, session, None).await
    else {
        return Err("journal source unavailable after reload".into());
    };
    let (quest_index, _) = source
        .titles()
        .into_iter()
        .find(|(_, title)| title == TITLE)
        .ok_or("briefing absent from the quest journal")?;
    let mut continuity = QuestLogContinuity::FRESH;
    let mut journal = QuestLogState::default();
    let line = journal
        .query(
            &mut continuity,
            &QuestLogQuery::Quest { quest_index },
            QuestLogObservation::Changed(source),
        )
        .ok_or("briefing quest line rejected")?
        .map_err(debug)?;
    let view = decode_quest_log(&line.payload).map_err(debug)?.view;
    assert!(matches!(
        view,
        Some(QuestLogView::Line(line)) if !line.completed && line.missions.len() == 1
            && line.missions[0].name == MISSION
    ));

    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts
         WHERE transition_key = 'oteryn:quest-reward/banner-return/qualification-opening'",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        receipts, 1,
        "only the accepted briefing may write a receipt"
    );
    let after_items: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_item_instances WHERE lifecycle = 1")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(after_items, live_items, "the held follow-up grants no item");
    eprintln!("BANNER_RETURN_JOURNAL_PG_EXECUTED {case}");
    Ok(())
}
