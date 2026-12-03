use super::desert_earned_route_fixtures::{step, use_id};
use super::fixture::{Harness, debug};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::quest_log::{
    QuestLogContinuity, QuestLogObservation, QuestLogState,
};
use crate::map::view::MapFacts;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::quest_log::{
    CAPABILITY_QUEST_LOG_V1, COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView,
    decode_quest_log, encode_quest_log_query,
};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use oteryn_protocol_oteryn::world_spatial::StepDirection::{North, South};

pub(super) const NAME: &str = "courtyard-sightline-notice";
pub(super) const NOTICE: Position = Position {
    x: 32708,
    y: 31307,
    floor: -7,
};
pub(super) const START: Position = Position { y: 31309, ..NOTICE };
pub(super) const DIAL: Position = Position { y: 31310, ..NOTICE };
const QUEST: &str = "oteryn:quest.authored.courtyard_sightline";
const TRACK: &str = "oteryn:quest-progress/courtyard-sightline/stage";

async fn stage(h: &Harness) -> TestResult<Option<i64>> {
    Ok(
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(TRACK)
            .fetch_optional(&h.pool)
            .await?,
    )
}

async fn journal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    done: bool,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("courtyard actor")?;
    let QuestLogObservation::Changed(source) = owner
        .observe_quest_log(actor, admitted.game_session_id, None)
        .await
    else {
        return Err("courtyard quest journal unavailable".into());
    };
    let (quest_index, _) = source
        .titles()
        .into_iter()
        .find(|(_, title)| title == "A Line in the Paving")
        .ok_or("courtyard journal title")?;
    let mut continuity = QuestLogContinuity::FRESH;
    let line = QuestLogState::default()
        .query(
            &mut continuity,
            &QuestLogQuery::Quest { quest_index },
            QuestLogObservation::Changed(source),
        )
        .ok_or("courtyard journal query")?
        .map_err(debug)?;
    let Some(QuestLogView::Line(line)) = decode_quest_log(&line.payload).map_err(debug)?.view
    else {
        return Err("courtyard quest line".into());
    };
    let [mission] = line.missions.as_slice() else {
        return Err("courtyard mission count".into());
    };
    assert_eq!(mission.name, "Read the mason's marks");
    assert_eq!((mission.done, line.completed), (done, done));
    assert!(mission.text.contains(if done {
        "second notch"
    } else {
        "northeast corner"
    }));

    let command = admitted.continuity.next_command_id;
    let body = super::quest_world_callbacks_fixtures::wire(
        owner,
        admitted,
        command,
        COMMAND_TYPE_QUEST_LOG_QUERY,
        encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?,
    )
    .await?;
    let Some(QuestLogView::List(entries)) = decode_quest_log(&body).map_err(debug)?.view else {
        return Err("courtyard quest list".into());
    };
    assert_eq!(
        entries
            .iter()
            .find(|row| row.quest_index == quest_index)
            .map(|row| row.completed),
        Some(done)
    );
    Ok(())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    super::qd_world_fixtures::select_talk_capabilities(
        owner,
        admitted,
        &[CAPABILITY_QUEST_LOG_V1],
    )?;
    let target = {
        let map = owner.bundle_map().ok_or("courtyard map")?;
        let key = oteryn_world_bundle::bundle::placement_key(DIAL.floor, DIAL.x, DIAL.y, 1)
            .ok_or("sundial northeast corner")?;
        let catalogue = owner
            .quest_catalogue
            .as_ref()
            .ok_or("courtyard catalogue")?;
        let callback =
            oteryn_gameplay_quests::quest::world_callbacks::resolved_callbacks(catalogue)?
                .iter()
                .find(|callback| {
                    callback.key == "oteryn:quest-callback/authored-courtyard-sightline-inspect"
                })
                .ok_or("courtyard inspect callback")?;
        // The pinned sundial is a bare palette entry. Match it through the same
        // native selector that qualifies the USE command.
        assert!(crate::gameplay_transport::quest_callbacks::matches(
            map, callback, key
        ));
        let mut placement = map.overlay.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        WorldObjectTarget {
            placement,
            expected_revision: map.facts.object_revision(key),
        }
    };

    let first = admitted.continuity.next_command_id;
    assert_eq!(
        use_id(owner, admitted, first, &target).await?,
        UseDisposition::Rejected
    );
    assert_eq!(stage(h).await?, None);
    step(owner, admitted, North).await?;
    assert_eq!(stage(h).await?, None);
    step(owner, admitted, North).await?;
    assert_eq!(stage(h).await?, Some(1));
    journal(owner, admitted, false).await?;
    step(owner, admitted, South).await?;
    step(owner, admitted, South).await?;
    let inspect = admitted.continuity.next_command_id;
    assert_eq!(
        use_id(owner, admitted, inspect, &target).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        use_id(owner, admitted, inspect, &target).await?,
        UseDisposition::Committed
    );

    let session = admitted.game_session_id;
    owner
        .states
        .quest_sessions
        .lock()
        .map_err(debug)?
        .remove(&session);
    owner.admit_quest_session(admitted).await;
    journal(owner, admitted, true).await?;
    assert_eq!(stage(h).await?, Some(2));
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
                "oteryn:quest-callback/authored-courtyard-sightline-inspect".into(),
                1
            ),
            (
                "oteryn:quest-callback/authored-courtyard-sightline-notice".into(),
                1
            ),
        ]
    );
    eprintln!("COURTYARD_SIGHTLINE_PINNED_JOURNEY_PG_EXECUTED");
    Ok(())
}
