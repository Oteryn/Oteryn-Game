//! Fenced Sea Serpent outcomes shared by the mounted PostgreSQL cases.
use super::fixture::{Harness, debug, id};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};
use crate::durability::quest_world_callback::{QuestWorldContext, WorldCallbackGate};
use crate::foundation::{CommandId, CommandRef};
use oteryn_gameplay_quests::quest::{sea_serpent, world_callbacks::Callback};
use oteryn_gameplay_world::map::view::MapFacts;
use oteryn_protocol_oteryn::world_object::{self, UseDisposition, WorldObjectTarget};

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    callback: &Callback,
) -> TestResult {
    let catalogue = owner.quest_catalogue.clone().ok_or("quest catalogue")?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("spell lane")?;
    let context = {
        let runtime = owner.runtime.lock().await;
        QuestWorldContext {
            map_revision: crate::map::overlay::map_revision(
                owner.bundle_map().ok_or("map")?.overlay.base(),
            ),
            content_revision: format!(
                "sha256:{}",
                runtime
                    .content_pin()
                    .server_artifact_digest()
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>(),
            ),
            placement_context: runtime.content_pin().frame_binding_digest().to_vec(),
            reset_epoch: owner.reset_epoch,
            actor_placement: actor.placement_identity(),
            movement_revision: runtime
                .read_actor_position(actor)
                .map_err(debug)?
                .revision(),
            party: Vec::new(),
        }
    };
    if callback.is_read_only() {
        let callbacks = oteryn_gameplay_quests::quest::world_callbacks::load_for(&catalogue)?;
        let dives: Vec<_> = callbacks
            .iter()
            .filter(|c| c.quest == sea_serpent::QUEST && c.head_equipment().is_some())
            .collect();
        assert_eq!(dives.len(), 2);
        let check = |fence, dive: &Callback| {
            let key = dive.key.clone();
            let catalogue = catalogue.clone();
            let context = context.clone();
            let permit = &permit;
            async move {
                owner
                    .root
                    .check_character_world_callback_gate(
                        owner.character,
                        owner.holder,
                        fence,
                        &key,
                        catalogue,
                        permit,
                        context,
                        owner
                            .active_generation
                            .and_then(|generation| generation.native_gameplay()),
                    )
                    .await
            }
        };
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("fence")?;
        for dive in &dives {
            assert_eq!(check(fence, dive).await?, WorldCallbackGate::StateRefused);
        }
        super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
            h,
            owner,
            admitted,
            &[(sea_serpent::TRACKS[4].into(), 1)],
            125,
        )
        .await?;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("fence")?;
        let helmet = callback
            .head_equipment()
            .and_then(|head| head.items.first())
            .ok_or("accepted head item")?;
        let item = id(112);
        // Fixture custody only; the real callback reads the current root and slot.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'definition-r1',1,1,encode($1,'hex')::uuid)")
            .bind(item.as_slice()).bind(admitted.world_id.as_bytes().as_slice()).bind(helmet)
            .execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,5,encode($3,'hex')::uuid,encode($3,'hex')::uuid)")
            .bind(fence.character_id.as_bytes().as_slice()).bind(admitted.world_id.as_bytes().as_slice()).bind(item.as_slice())
            .execute(&mut *tx).await?;
        tx.commit().await?;
        for dive in &dives {
            assert_eq!(
                check(fence, dive).await?,
                WorldCallbackGate::HeadEquipmentRefused
            );
        }
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE game_character_equipment_slots SET slot=1 WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(item.as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        for dive in &dives {
            assert_eq!(check(fence, dive).await?, WorldCallbackGate::Allowed);
        }
    } else {
        super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
            h,
            owner,
            admitted,
            &[
                (sea_serpent::TRACKS[0].into(), 1),
                (sea_serpent::TRACKS[1].into(), 1),
            ],
            125,
        )
        .await?;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("fence")?;
        let command = admitted.continuity.next_command_id;
        let request = QuestTransitionRequest {
            transition_key: callback.key.clone(),
            cause: QuestCause::Use(CommandRef::new(
                session,
                CommandId::new(command).map_err(debug)?,
            )),
        };
        let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
        let mut stale = fence;
        stale.character_lease_generation += 1;
        assert!(matches!(
            slot.commit_world_callback(
                owner.root,
                owner.character,
                owner.holder,
                stale,
                request.clone(),
                catalogue.clone(),
                &permit,
                context.clone(),
                None
            )
            .await,
            Err(CharacterProgressionError::AuthorityRejected),
        ));
        drop(slot);
        drop(permit);
        // The seed bypasses the owner, so the session still holds the tracks it was admitted with.
        owner
            .refresh_quest_session(admitted.game_session_id, false)
            .await;

        let map = owner.bundle_map().ok_or("map")?;
        let source = callback
            .selector
            .native
            .as_ref()
            .ok_or("telescope source")?;
        let at = source.position;
        let key = oteryn_world_bundle::bundle::placement_key(at.floor, at.x, at.y, source.ordinal)
            .ok_or("telescope placement")?;
        let mut placement = map.overlay.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        let payload = world_object::encode_use_intent(&WorldObjectTarget {
            placement,
            expected_revision: map.facts.object_revision(key),
        })
        .map_err(debug)?;
        owner
            .states
            .chat
            .admit(session, "Lookout", owner.owner_now());
        let result = super::quest_world_callbacks_fixtures::wire(
            owner,
            admitted,
            command,
            2,
            payload.clone(),
        )
        .await?;
        assert_eq!(
            world_object::decode_use_result(&result).map_err(debug)?,
            UseDisposition::Committed
        );
        let feedback = owner.states.chat.drain(session);
        let permit = owner
            .optional_spell_lane_permit()
            .await
            .ok_or("spell lane")?;
        let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
        let replay = slot
            .commit_world_callback(
                owner.root,
                owner.character,
                owner.holder,
                fence,
                request,
                catalogue,
                &permit,
                context,
                None,
            )
            .await?;
        let QuestTransitionOutcome::AlreadyCommitted(receipt) = replay else {
            return Err(
                format!("telescope use did not write a replayable receipt: {replay:?}").into(),
            );
        };
        let expected = callback
            .committed_message(&receipt.changes)
            .ok_or("telescope feedback")?;
        assert!(feedback.iter().any(|line| matches!(line, oteryn_protocol_oteryn::chat::ChatLine::Private { text, .. } if text == expected)));
        drop(slot);
        drop(permit);
        let stored = owner
            .root
            .read_character_quest_state(owner.character, fence.character_id)
            .await?;
        for change in &receipt.changes {
            assert_eq!(stored.tracks().get(&change.track), Some(&change.after));
        }
        assert!(
            receipt
                .changes
                .iter()
                .any(|change| change.track == sea_serpent::TRACKS[5])
        );
        assert_eq!(
            super::quest_world_callbacks_fixtures::wire(owner, admitted, command, 2, payload)
                .await?,
            result
        );
        assert!(owner.states.chat.drain(session).is_empty());
        let replayed = owner
            .root
            .read_character_quest_state(owner.character, fence.character_id)
            .await?;
        assert_eq!(replayed.tracks(), stored.tracks());
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1",
        )
        .bind(&callback.key)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(count, 1);
    }
    Ok(())
}
