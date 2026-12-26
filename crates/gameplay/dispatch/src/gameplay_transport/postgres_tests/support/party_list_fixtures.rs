use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use crate::bestiary_postgres_harness::{TestResult, debug};

use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{AdmittedSession, FirstEntryOutcome, SessionContinuity},
    party_command::SessionPartyView,
};

use oteryn_protocol_oteryn::party::*;

pub(super) async fn check(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    players: &[(
        crate::foundation::ExactActorRef,
        crate::foundation::GameSessionId,
    )],
    mut continuity: SessionContinuity,
) -> TestResult {
    let (actor, session) = players[0];
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("party list fence")?;
    continuity.connection_generation = fence.connection_generation.get();
    continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[6, CAPABILITY_PARTY_V1, CAPABILITY_PARTY_LIST_V1],
    )
    .ok_or("party list selection")?;
    let mut admitted = AdmittedSession {
        game_session_id: session,
        world_id: owner.world_id,
        channel_id: owner.channel_id,
        runtime_actor: Some(actor),
        first_entry: FirstEntryOutcome::Positioned,
        controller: None,
        continuity,
        item_fence: Some(fence.item_fence()),
    };
    let summon = {
        let mut runtime = owner.runtime.lock().await;
        owner
            .active_generation
            .ok_or("generation")?
            .native_gameplay()
            .ok_or("native")?
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let mut at = runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        at.x += 3;
        at.y += 1;
        let prepared = runtime
            .prepare_companion_spawn(
                actor,
                session,
                "oteryn:creature.rat",
                at,
                None,
                None,
                1,
                0,
                true,
            )
            .map_err(debug)?;
        runtime.install_companion_spawn(prepared).map_err(debug)?
    };
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states
            .get_mut(&runtime, actor, session)
            .ok_or("player vitals")?;
        let mana = state.vitals().mana;
        state.restore_saved_vitals(1, mana);
    }
    let mut view = SessionPartyView::default();
    let results = super::party_membership_fixtures::roundtrip(
        owner,
        &mut admitted,
        &[super::party_membership_fixtures::Step::Query],
    )
    .await?;
    let result = results.first().ok_or("party list result")?;
    assert_eq!(result.disposition, PartyDisposition::Ok);
    assert_eq!(result.members.len(), 3);
    let rows: Vec<_> = result.members.iter().flat_map(|m| &m.list).collect();
    assert_eq!(rows.len(), 4);
    assert!(
        rows.iter()
            .any(|row| row.entity.identity == actor.placement_identity()
                && row.health_percent == Some(1))
    );
    assert_eq!(
        rows.iter()
            .filter(|row| row.summon && row.name == "Rat")
            .count(),
        1
    );
    assert_eq!(
        rows.iter()
            .filter(|row| row.health_percent.is_some())
            .count(),
        3
    );
    assert_eq!(
        rows.iter()
            .filter(|row| row.distance > 30
                && row.health_percent.is_none()
                && row.mana_percent.is_none()
                && row.skull.is_none())
            .count(),
        1
    );
    assert!(
        rows.iter()
            .filter(|row| row.distance <= 30 && !row.summon)
            .all(|row| row.mana_percent.is_some())
    );
    only_the_two_lowest_companions(owner, &mut admitted, summon).await?;
    {
        let mut runtime = owner.runtime.lock().await;
        let snapshot = runtime.companion_snapshot(summon).map_err(debug)?;
        runtime
            .despawn_companion(actor, session, &snapshot)
            .map_err(debug)?;
        let mut position = runtime.read_actor_position(players[1].0).map_err(debug)?;
        for _ in 0..29 {
            let mut next = position.position();
            next.x += 1;
            position = runtime
                .borrow_movement_position()
                .commit_cardinal(position, next)
                .map_err(debug)?;
        }
    }
    let boundary = super::party_membership_fixtures::roundtrip(
        owner,
        &mut admitted,
        &[super::party_membership_fixtures::Step::Query],
    )
    .await?;
    let boundary = boundary.first().ok_or("boundary result")?;
    assert_eq!(boundary.members.iter().flat_map(|m| &m.list).count(), 3);
    assert!(
        boundary
            .members
            .iter()
            .flat_map(|m| &m.list)
            .any(|row| row.distance == 30
                && row.health_percent.is_some()
                && row.mana_percent.is_some())
    );
    {
        let mut runtime = owner.runtime.lock().await;
        let position = runtime.read_actor_position(players[1].0).map_err(debug)?;
        let mut next = position.position();
        next.x += 1;
        runtime
            .borrow_movement_position()
            .commit_cardinal(position, next)
            .map_err(debug)?;
    }
    let outside = super::party_membership_fixtures::roundtrip(
        owner,
        &mut admitted,
        &[super::party_membership_fixtures::Step::Query],
    )
    .await?;
    assert!(
        outside
            .first()
            .ok_or("outside result")?
            .members
            .iter()
            .flat_map(|m| &m.list)
            .any(|row| row.distance == 31
                && row.health_percent.is_none()
                && row.mana_percent.is_none()
                && row.skull.is_none())
    );
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[6, CAPABILITY_PARTY_V1])
            .ok_or("legacy selection")?;
    let legacy = owner
        .party_wire_command(admitted, 502, COMMAND_TYPE_PARTY_QUERY, &[], &mut view)
        .await
        .ok_or("legacy query")?;
    assert!(
        decode_party_result(&legacy)
            .map_err(debug)?
            .members
            .iter()
            .all(|member| member.list.is_empty())
    );
    admitted
        .item_fence
        .as_mut()
        .ok_or("fence")?
        .character_lease_generation = 0;
    let stale = owner
        .party_wire_command(admitted, 503, COMMAND_TYPE_PARTY_QUERY, &[], &mut view)
        .await
        .ok_or("stale response")?;
    assert_eq!(
        decode_party_result(&stale).map_err(debug)?.disposition,
        PartyDisposition::Rejected
    );
    Ok(())
}

/// With three live creatures of one master, the list shows the two with the lowest actor id, in
/// that order, under their master and under nobody else.
async fn only_the_two_lowest_companions(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    first: crate::foundation::ExactActorRef,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("party list actor")?;
    let session = admitted.game_session_id;
    let mut companions = vec![first];
    {
        let mut runtime = owner.runtime.lock().await;
        let mut at = runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        at.x += 3;
        at.y += 1;
        for _ in 0..2 {
            at.y += 1;
            let prepared = runtime
                .prepare_companion_spawn(
                    actor,
                    session,
                    "oteryn:creature.rat",
                    at,
                    None,
                    None,
                    1,
                    0,
                    true,
                )
                .map_err(debug)?;
            companions.push(runtime.install_companion_spawn(prepared).map_err(debug)?);
        }
    }
    let results = super::party_membership_fixtures::roundtrip(
        owner,
        admitted,
        &[super::party_membership_fixtures::Step::Query],
    )
    .await?;
    let result = results.first().ok_or("companion list result")?;
    companions.sort_unstable_by_key(|companion| companion.actor_local_id());
    let expected: Vec<_> = companions[..2]
        .iter()
        .map(|companion| {
            (
                companion.placement_identity(),
                companion.actor_local_generation(),
            )
        })
        .collect();
    for member in &result.members {
        let shown: Vec<_> = member
            .list
            .iter()
            .filter(|row| row.summon)
            .map(|row| (row.entity.identity, row.entity.generation))
            .collect();
        let master = member
            .list
            .iter()
            .any(|row| row.entity.identity == actor.placement_identity());
        assert_eq!(shown, if master { expected.clone() } else { Vec::new() });
    }
    let mut runtime = owner.runtime.lock().await;
    for companion in companions.into_iter().filter(|other| *other != first) {
        let snapshot = runtime.companion_snapshot(companion).map_err(debug)?;
        runtime
            .despawn_companion(actor, session, &snapshot)
            .map_err(debug)?;
    }
    Ok(())
}
