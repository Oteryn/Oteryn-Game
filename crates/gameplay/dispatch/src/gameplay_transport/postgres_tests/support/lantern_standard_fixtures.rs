use super::fixture::{Harness, debug};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::quest_log::{
    QuestLogContinuity, QuestLogObservation, QuestLogState,
};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::quest_log::{
    COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
    encode_quest_log_query,
};
use oteryn_protocol_oteryn::world_spatial::StepDirection::{East, North, South, West};

pub(super) const NAME: &str = "authored-lantern-standard/inspect";
pub(super) const START: Position = Position {
    x: 32558,
    y: 32489,
    floor: -7,
};
pub(super) const CONTACT: Position = Position { x: 32559, ..START };
pub(super) const INSPECTION: Position = Position {
    x: 32555,
    y: 32490,
    ..START
};
const NPC: &str = "oteryn:npc.zella_fenwick";
const TITLE: &str = "The Lantern Standard";
const TRACK: &str = "oteryn:quest-progress/lantern-standard/stage";
const QUEST: &str = "oteryn:quest.authored.lantern_standard";

async fn stage(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COALESCE((SELECT value FROM game_character_quest_tracks WHERE track_key=$1),0)",
    )
    .bind(TRACK)
    .fetch_one(&h.pool)
    .await?)
}

async fn journal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    completed: bool,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("Lantern Standard player")?;
    let QuestLogObservation::Changed(source) = owner
        .observe_quest_log(actor, admitted.game_session_id, None)
        .await
    else {
        return Err("Lantern Standard journal unavailable".into());
    };
    let (quest_index, _) = source
        .titles()
        .into_iter()
        .find(|(_, title)| title == TITLE)
        .ok_or("Lantern Standard missing from journal")?;
    let mut continuity = QuestLogContinuity::FRESH;
    let mut view = QuestLogState::default();
    let line = view
        .query(
            &mut continuity,
            &QuestLogQuery::Quest { quest_index },
            QuestLogObservation::Changed(source),
        )
        .ok_or("Lantern Standard journal query rejected")?
        .map_err(debug)?;
    let Some(QuestLogView::Line(line)) = decode_quest_log(&line.payload).map_err(debug)?.view
    else {
        return Err("Lantern Standard mission payload unavailable".into());
    };
    assert_eq!(line.completed, completed);
    let [mission] = line.missions.as_slice() else {
        return Err("Lantern Standard must have one journal mission".into());
    };
    assert_eq!(mission.name, "Clear the signal yard");
    assert_eq!(mission.done, completed);
    if completed {
        assert_eq!(
            mission.text,
            "Zella signed the signal book for the next watch."
        );
    }
    let query = encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?;
    let command = admitted.continuity.next_command_id;
    let reply = super::quest_world_callbacks_fixtures::wire(
        owner,
        admitted,
        command,
        COMMAND_TYPE_QUEST_LOG_QUERY,
        query,
    )
    .await?;
    let log = decode_quest_log(&reply).map_err(debug)?;
    let Some(QuestLogView::List(entries)) = log.view else {
        return Err("Lantern Standard list payload unavailable".into());
    };
    let entry = entries
        .iter()
        .find(|row| row.quest_index == quest_index)
        .ok_or("Lantern Standard missing from list reply")?;
    assert_eq!(entry.completed, completed);
    Ok(())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::desert_earned_route_fixtures::step;
    use super::qh_authored_cases_fixtures::framed_talk;

    super::qd_world_fixtures::select_talk_capabilities(owner, admitted, &[3, 6, 16, 25])?;
    let (bytes, pin) = super::qc_pinned_world::artifact()?;
    let bundle = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    assert_eq!(
        bundle.digest,
        super::qc_pinned_world::boot_pins(&pin)?.bundle.digest
    );
    let row = bundle
        .npcs
        .npcs
        .iter()
        .find(|row| row.key == NPC)
        .ok_or("published World pin must include Zella Fenwick")?;
    let [placement] = row.placements.as_slice() else {
        return Err("Zella must have one published yard position".into());
    };
    assert_eq!(
        (placement.x, placement.y, placement.floor),
        (CONTACT.x, CONTACT.y, CONTACT.floor)
    );
    let [npc] =
        super::classic_quests_fixtures::install_published(owner, admitted, [NPC], &bundle.npcs)
            .await?;
    drop(bytes);

    // Reaching the real tile before accepting the quest must not start it.
    for direction in [South, West, West, West, East, East, East, North] {
        step(owner, admitted, direction).await?;
    }
    assert_eq!(stage(h).await?, 0);
    framed_talk(
        owner,
        admitted,
        npc,
        "lantern",
        NpcIntentDisposition::Ok,
        None,
    )
    .await?;
    assert_eq!(stage(h).await?, 1);
    journal(owner, admitted, false).await?;

    for direction in [South, West, West] {
        step(owner, admitted, direction).await?;
    }
    assert_eq!(stage(h).await?, 1, "the adjacent tile gives no credit");
    step(owner, admitted, West).await?;
    assert_eq!(stage(h).await?, 2);
    for direction in [East, West, East, East, East, North] {
        step(owner, admitted, direction).await?;
    }
    assert_eq!(stage(h).await?, 2);

    let report = admitted.continuity.next_command_id + 1;
    framed_talk(
        owner,
        admitted,
        npc,
        "report",
        NpcIntentDisposition::Ok,
        Some("I'll sign the signal book. The next watch can raise the lantern standard safely."),
    )
    .await?;
    assert_eq!(stage(h).await?, 3);
    journal(owner, admitted, true).await?;

    // Retry the accepted command on the NPC owner, then reopen the wire stream
    // with the character's journal reconstructed from durable state.
    super::qengine_rewards_fixtures::talk_outcome(owner, admitted, npc, report, "report").await?;
    let session = admitted.game_session_id;
    owner
        .states
        .quest_sessions
        .lock()
        .map_err(debug)?
        .remove(&session);
    owner.states.npc_conversations.forget(session);
    owner.admit_quest_session(admitted).await;
    journal(owner, admitted, true).await?;
    assert_eq!(stage(h).await?, 3);

    let receipts: Vec<(String, i64)> = sqlx::query_as(
        "SELECT transition_key,count(*) FROM game_character_quest_receipts
         WHERE quest_key=$1 GROUP BY transition_key ORDER BY transition_key",
    )
    .bind(QUEST)
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        receipts,
        [
            (
                "oteryn:quest-callback/authored-lantern-standard/inspect".into(),
                1
            ),
            ("oteryn:quest-reward/lantern-standard/assign".into(), 1),
            ("oteryn:quest-reward/lantern-standard/report".into(), 1),
        ],
    );
    eprintln!("LANTERN_STANDARD_PINNED_JOURNEY_PG_EXECUTED");
    Ok(())
}
