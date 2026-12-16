use super::fixture::{Harness, debug, id};
use super::quest_world_callbacks_fixtures::wire;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::gameplay_transport::connection::{
    ControllerBinding, FirstEntryOutcome, LogoutReply, SessionContinuity,
};
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::logout::LogoutResult;
use oteryn_protocol_oteryn::quest_log::{
    COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
    encode_quest_log_query,
};
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

pub(super) async fn admit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    request: &crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1,
) -> TestResult<AdmissionPosition> {
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    let (entry, fence, position) = Box::pin(owner.initialize_first_entry(
        request,
        session,
        admitted.controller.ok_or("controller")?.transport,
        actor,
    ))
    .await;
    assert_eq!(entry, FirstEntryOutcome::Positioned);
    admitted.first_entry = entry;
    admitted.item_fence = Some(fence.ok_or("admission item fence")?);
    let position = position.ok_or("admission position")?;
    let current = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "admission quest fence")?
        .ok_or("admission quest fence absent")?;
    assert!(owner.track_restored(session, actor, &position, current));
    owner.admit_progression_session(admitted).await;
    owner.admit_quest_session(admitted).await;
    Ok(position)
}

pub(super) async fn assert_hidden_journal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    quest_index: Option<usize>,
) -> TestResult {
    wait_for_journal_query(admitted).await?;
    let cmd = admitted.continuity.next_command_id;
    let reply = wire(
        owner,
        admitted,
        cmd,
        COMMAND_TYPE_QUEST_LOG_QUERY,
        encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?,
    )
    .await?;
    let Some(QuestLogView::List(entries)) = decode_quest_log(&reply).map_err(debug)?.view else {
        return Err("expected quest list".into());
    };
    assert!(
        entries
            .iter()
            .all(|entry| Some(entry.quest_index as usize) != quest_index)
    );
    Ok(())
}

pub(super) fn object(
    world: &crate::map::boot::BundleWorld,
    at: TilePos,
    appearance: u16,
    unique: Option<u16>,
) -> TestResult<WorldObjectTarget> {
    let tile = world
        .base()
        .tile(at.x, at.y, at.floor)
        .ok_or("source object tile")?;
    let ordinal = super::qc_pinned_world::ordinal(tile, appearance, unique)?;
    let key = oteryn_world_bundle::bundle::placement_key(at.floor, at.x, at.y, ordinal)
        .ok_or("source placement key")?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: 0,
    })
}

pub(super) async fn reconnect(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult<crate::foundation::ExactActorRef> {
    let original_session = admitted.game_session_id;
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let original = store.current_session(original_session).await?;
    assert_eq!(
        owner.logout_session(*admitted).await,
        LogoutReply::Result(LogoutResult::Accepted)
    );

    let (session, request) = super::full_world_support::relogin_request(h).await?;
    assert_ne!(session, original_session);
    let current = store.current_session(session).await?;
    assert_eq!(
        current.current_character_lease().generation(),
        original.current_character_lease().generation() + 1
    );
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        runtime.commit_fresh_session(reserved).map_err(debug)?
    };
    *admitted = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        controller: Some(ControllerBinding {
            transport: current.current_transport().ok_or("successor transport")?,
            account_id: id(40),
        }),
        continuity: SessionContinuity {
            connection_generation: current.current_connection_generation().get(),
            selected_capabilities: admitted.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        item_fence: None,
        ..*admitted
    };
    assert!(matches!(
        admit(owner, admitted, &request).await?,
        AdmissionPosition::Stored(_)
    ));
    Ok(actor)
}

pub(super) async fn wait_for_journal_query(admitted: &AdmittedSession) -> TestResult {
    use crate::gameplay_transport::quest_log::QUEST_LOG_QUERY_WINDOW;
    tokio::time::timeout(QUEST_LOG_QUERY_WINDOW * 2, async {
        let mut poll = tokio::time::interval(std::time::Duration::from_millis(10));
        loop {
            poll.tick().await;
            let mut queries = admitted.continuity.quest_log.queries;
            if queries.admit(tokio::time::Instant::now()) {
                return;
            }
        }
    })
    .await?;
    Ok(())
}
