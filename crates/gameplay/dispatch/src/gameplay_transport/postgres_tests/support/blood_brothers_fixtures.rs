//! Blood Brothers world and wire drivers shared by the quest callback scenario.
use super::{
    TestResult,
    fixture::{Harness, debug},
    quest_world_callbacks_fixtures::{input_item, local, wire, world_cells},
};
use crate::{
    durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest},
    foundation::{CommandId, CommandRef},
    gameplay_transport::{
        ComposedFreshAdmission,
        connection::{AdmittedSession, FreshAdmissionAuthority},
    },
    map::{boot::BundleWorld, view::MapFacts},
};
use oteryn_gameplay_quests::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue, QuestTransition,
    world_callbacks::{Callback, EncounterDeployment, Offering, Position, Trigger},
};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};
use std::{num::NonZeroU64, sync::Arc};

pub(super) fn world(callback: &Callback, trigger: Position) -> TestResult<BundleWorld> {
    let native = callback.selector.native.as_ref().ok_or("native selector")?;
    let encounter = callback.effects.encounter.as_ref().ok_or("encounter")?;
    let mut cells: Vec<_> = encounter
        .monsters
        .iter()
        .map(|monster| monster.position)
        .collect();
    if let Some(EncounterDeployment::Area { destination, .. }) =
        callback.effects.encounter_deployment
    {
        cells.push(destination);
    }
    let mut appearances: Vec<_> = callback.effects.transform.into_iter().collect();
    let mut objects = Vec::new();
    if let Some(target) = &callback.effects.target_transform {
        objects.push((target.position, target.from));
        appearances.push(target.to);
    }
    world_cells(
        callback,
        trigger,
        native.appearance,
        native.ordinal,
        &objects,
        &appearances,
        None,
        &cells,
    )
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    callback: &Callback,
    trigger: Position,
) -> TestResult {
    let canonical = owner.quest_catalogue.as_ref().ok_or("catalogue")?;
    let tracks = callback
        .storage
        .iter()
        .map(|guard| {
            canonical
                .track(&guard.track)
                .cloned()
                .ok_or("callback track")
        })
        .collect::<Result<Vec<_>, _>>()?;
    let seed = "oteryn:quest-transition/test/blood-brothers-ready";
    let catalogue = Arc::new(
        QuestStateCatalogue::new(
            canonical.content_revision(),
            tracks,
            vec![
                QuestTransition {
                    key: seed.into(),
                    quest: callback.quest.clone(),
                    effects: callback
                        .storage
                        .iter()
                        .map(|guard| QuestEffect {
                            track: guard.track.clone(),
                            from: QuestComparison::Any,
                            effect: QuestEffectKind::Set(guard.minimum),
                        })
                        .collect(),
                    completes: false,
                    experience: None,
                    world_change: None,
                },
                canonical
                    .transition(&callback.key)
                    .cloned()
                    .ok_or("real callback transition")?,
            ],
        )
        .map_err(debug)?,
    );
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("current fence")?;
    owner.quest_catalogue = Some(Arc::clone(&catalogue));
    let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
    let result = slot
        .commit_quest_transition(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            QuestTransitionRequest {
                transition_key: seed.into(),
                cause: QuestCause::Command(CommandRef::new(
                    admitted.game_session_id,
                    CommandId::new(900).map_err(debug)?,
                )),
            },
            catalogue,
        )
        .await
        .map_err(debug)?;
    drop(slot);
    assert!(matches!(result, QuestTransitionOutcome::Committed(_)));
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native content")?;
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    let map = owner.bundle_map().ok_or("bundle map")?;
    let actor = admitted.runtime_actor.ok_or("player")?;
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 11, 15, 18],
        )
        .ok_or("use and map capabilities")?;
    let expected = if callback.trigger == Trigger::Use {
        let encounter = callback.effects.encounter.as_ref().ok_or("encounter")?;
        let native = owner
            .active_generation
            .and_then(|g| g.native_gameplay())
            .ok_or("native content")?;
        let tool = callback.item_on_target.as_ref().ok_or("tool")?;
        let handle = native
            .item_index()
            .and_then(|index| index.definition_ref("Item", &tool.item, "definition-r1"))
            .ok_or("native selected tool")?;
        input_item(
            owner,
            fence.item_fence(),
            &Offering {
                position: Position {
                    x: trigger.x - 1,
                    ..trigger
                },
                item: tool.item.clone(),
                count: tool.count,
            },
            1,
            true,
        )
        .await?;
        let selector = callback.selector.native.as_ref().ok_or("native selector")?;
        let key = oteryn_world_bundle::bundle::placement_key(
            trigger.floor,
            trigger.x,
            trigger.y,
            selector.ordinal,
        )
        .ok_or("placement identity")?;
        let mut placement = map.overlay.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(NonZeroU64::new(3).ok_or("tool handle")?),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
                placement,
                expected_revision: map.facts.object_revision(key),
            })),
            use_with_position: None,
        })
        .map_err(debug)?;
        let command = admitted.continuity.next_command_id;
        let (next, result, _) =
            super::item_craft_fixtures::exchange(owner, *admitted, command, &payload, Some(handle))
                .await?;
        *admitted = next;
        assert_eq!(result, UseDisposition::Committed);
        let (next, result, _) =
            super::item_craft_fixtures::exchange(owner, *admitted, command, &payload, Some(handle))
                .await?;
        *admitted = next;
        assert_eq!(result, UseDisposition::Committed);
        let runtime = owner.runtime.lock().await;
        let census = runtime.positioned_melee_census().map_err(debug)?;
        for monster in &encounter.monsters {
            assert!(census.iter().any(|(_, snapshot, session)| {
                session.is_none() && snapshot.position() == local(monster.position)
            }));
        }
        assert_ne!(map.facts.object_revision(key), 0);
        let Some(EncounterDeployment::Area { destination, .. }) =
            callback.effects.encounter_deployment
        else {
            return Err("area deployment".into());
        };
        assert_eq!(
            runtime
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            local(destination)
        );
        1
    } else {
        let remote = callback
            .effects
            .target_transform
            .as_ref()
            .ok_or("remote statue")?;
        let key = oteryn_world_bundle::bundle::placement_key(
            remote.position.floor,
            remote.position.x,
            remote.position.y,
            1,
        )
        .ok_or("statue identity")?;
        let step = oteryn_protocol_oteryn::world_spatial::encode_step_intent(
            oteryn_protocol_oteryn::world_spatial::StepDirection::East,
        );
        let command = admitted.continuity.next_command_id;
        wire(owner, admitted, command, 1, step).await?;
        assert_eq!(map.facts.object_revision(key), 0);
        let runtime = owner.runtime.lock().await;
        assert!(
            runtime
                .positioned_melee_census()
                .map_err(debug)?
                .iter()
                .all(|(_, _, session)| session.is_some())
        );
        0
    };
    let (debits, receipts): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_quest_callback_consumptions WHERE transition_key=$1), \
                (SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1)",
    )
    .bind(&callback.key)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!((debits, receipts), (expected, expected));
    Ok(())
}
