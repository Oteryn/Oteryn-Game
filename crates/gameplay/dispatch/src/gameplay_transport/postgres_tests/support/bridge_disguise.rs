use super::fixture::debug;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};

pub(super) async fn activate(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    let definition = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .and_then(|index| index.definition_ref("Item", "oteryn:item.tibia.i7865", "definition-r1"))
        .ok_or("kit definition")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(definition),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    owner.clock_origin -= std::time::Duration::from_secs(2);
    let command = admitted.continuity.next_command_id;
    let (next, outcome, actual) =
        super::item_craft_fixtures::exchange(owner, *admitted, command, &payload, Some(definition))
            .await?;
    assert_eq!(outcome, UseDisposition::Committed);
    let (next, replay, _) =
        super::item_craft_fixtures::exchange(owner, next, command, &actual, None).await?;
    assert_eq!(replay, outcome);
    *admitted = next;
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let state = states
        .get(
            &runtime,
            admitted.runtime_actor.ok_or("actor")?,
            admitted.game_session_id,
        )
        .ok_or("spell state")?;
    let now = owner.owner_now().get();
    assert_eq!(state.conditions.outfit_at(now), Some(66));
    assert_eq!(state.conditions.outfit_at(now + 300_000_000), None);
    Ok(())
}
