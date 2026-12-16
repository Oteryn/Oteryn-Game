use super::super::{
    Dependencies, bind_admitted_lease, boss_rewards_fixtures::privacy,
    house_transfer_fixtures::RecoverySource, questpc8_authored_programmes_fixtures::step,
};
use super::*;
use crate::durability::{fresh_admission::FreshAdmissionStore, starter_grant::StarterTemplate};
use crate::gameplay_transport::connection::{ControllerBinding, SessionContinuity};
use oteryn_protocol_oteryn::world_spatial::StepDirection;

pub(in super::super) const NAME: &str = "authored-qh-small-ruby";
pub(in super::super) const FIELD: Position = Position {
    x: 32437,
    y: 32174,
    floor: -15,
};
pub(in super::super) const START: Position = Position { y: 32177, ..FIELD };
const QUEST: &str = "oteryn:quest.authored.small_ruby_quest";
const TRACK: &str = "oteryn:quest-progress/authored/small-ruby/field";

pub(in super::super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    deps: &Dependencies,
    template: &StarterTemplate,
) -> TestResult {
    let map = owner.bundle_map().ok_or("Mintwallin map")?;
    let field = map
        .overlay
        .base()
        .tile(FIELD.x, FIELD.y, FIELD.floor)
        .ok_or("north fire field")?;
    assert_eq!(field.ids().len(), 2, "only ground and field remain");
    assert_eq!(
        map.facts
            .base_entry(tile(FIELD), 1, field.ids()[1])
            .ok_or("field facts")?
            .appearance_id,
        2123
    );
    claim(owner, admitted, h).await?;
    step(owner, admitted, 6, StepDirection::East).await?;

    // Admit a different account on this same channel with its own empty starter bag.
    let source = RecoverySource::start(h).await?;
    let (session, operation) =
        privacy::admit_peer_with_operation(h, &source.evidence, 1, false).await?;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let transport = current.current_transport().ok_or("guest transport")?;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("guest fence")?;
    assert_ne!(
        fence.character_id,
        admitted.item_fence.ok_or("first fence")?.character_id
    );
    let generation = owner.active_generation.ok_or("generation")?;
    h.root
        .initialize_admission_equipment(
            owner.character,
            &h.node,
            &fence,
            generation.identity().server_artifact_digest(),
            &operation,
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            owner.character,
            &h.node,
            &fence,
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(
                generation.native_gameplay().ok_or("native")?,
            ),
            template,
        )
        .await
        .map_err(debug)?;
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(actor, quest_world_callbacks_fixtures::local(START))
            .map_err(debug)?;
        actor
    };
    bind_admitted_lease(&owner.runtime, actor, fence).await?;
    let mut guest = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        item_fence: Some(fence),
        controller: Some(ControllerBinding {
            transport,
            account_id: id(121),
        }),
        continuity: SessionContinuity::FRESH,
        ..*admitted
    };
    owner.admit_progression_session(&mut guest).await;
    deps.initialize_player(owner, actor, session).await;
    owner.admit_quest_session(&guest).await;
    claim(owner, &mut guest, h).await?;
    assert_eq!(carried(h, admitted).await?, 1);
    assert_eq!(live(h, 3030).await?, 2);
    Ok(())
}

async fn claim(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    assert_eq!(carried(h, admitted).await?, 0);
    step(owner, admitted, 1, StepDirection::North).await?;
    step(owner, admitted, 2, StepDirection::North).await?;
    let field = target(owner, tile(FIELD))?;
    assert_eq!(
        use_target(owner, admitted, 3, &field).await?,
        UseDisposition::Committed
    );
    assert_eq!(carried(h, admitted).await?, 1);
    assert_eq!(
        use_target(owner, admitted, 4, &target(owner, tile(FIELD))?).await?,
        UseDisposition::Rejected
    );
    let session = admitted.game_session_id;
    owner
        .states
        .quest_sessions
        .lock()
        .map_err(debug)?
        .remove(&session);
    owner.refresh_quest_session(session, true).await;
    {
        let sessions = owner.states.quest_sessions.lock().map_err(debug)?;
        let copy = sessions
            .get(&session)
            .and_then(|entry| entry.copy.as_ref())
            .ok_or("reloaded quest")?;
        assert_eq!(copy.tracks().get(TRACK), Some(&1));
        assert!(
            copy.states()
                .get(QUEST)
                .is_some_and(|state| state.completed)
        );
    }
    assert_eq!(
        use_target(owner, admitted, 5, &target(owner, tile(FIELD))?).await?,
        UseDisposition::Rejected
    );
    assert_eq!(carried(h, admitted).await?, 1);
    Ok(())
}

async fn carried(h: &Harness, admitted: &AdmittedSession) -> TestResult<i64> {
    let character = admitted.item_fence.ok_or("character fence")?.character_id;
    Ok(sqlx::query_scalar(
        "SELECT coalesce(sum(i.quantity),0)::bigint FROM game_item_instances i
        JOIN game_item_container_entries e USING(item_instance_id)
        WHERE i.lifecycle=1 AND i.definition_production_key='oteryn:item.tibia.i3030'
        AND e.character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?)
}
