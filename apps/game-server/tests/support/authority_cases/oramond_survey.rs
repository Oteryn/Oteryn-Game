//! The production world writer retains a survey and consumes its exact placed probe.
use super::engitem_reward_text::{Weights, command};
use crate::bestiary_postgres_harness as f;
use crate::durability::{
    content_activation::ContentActivationRequest,
    item_loop_move::ITEM_LOOP_DROP_REF_PREFIX,
    quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest, grizzly::NoGrizzlyPremium},
    quest_world_callback::{QuestWorldContext, QuestWorldToolContext, SurveyUse},
    reward_claim_mint::QuestRewardAdmission,
    spell_owner_commit::SpellLanePermit,
};
use oteryn_gameplay_quests::quest::world_callbacks::{
    self, Position, survey::{SurveyRole, encode},
};
use oteryn_protocol_oteryn::world_object::{UseIntent, UseTarget, encode_item_use_intent};
use std::{num::NonZeroU64, sync::Arc};

#[test]
fn oramond_survey_reuses_calibration_and_burns_only_the_selected_ground_probe() -> f::TestResult {
    let Some(admin) = f::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            f::runtime().map_err(f::debug)?.block_on(async {
                let h = f::Harness::create(admin, "oramond_survey", true).await?;
                let result = exercise(&h).await;
                h.cleanup().await?;
                result
            }).map_err(f::debug)
        })?
        .join().map_err(|_| "Oramond survey thread failed")??;
    Ok(())
}

async fn exercise(h: &f::Harness) -> f::TestResult {
    let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(f::debug)?;
    let catalogue = Arc::new(lowered.catalogue().clone());
    let callbacks = world_callbacks::load_for(&catalogue)?;
    let find = |role| callbacks.iter().find(|callback| {
        callback.effects.survey.as_ref().is_some_and(|tool| tool.role == role)
    }).ok_or("survey callback");
    let detector = find(SurveyRole::Detector)?;
    let probe = find(SurveyRole::Probe)?;
    let calibration = detector.effects.survey.as_ref().ok_or("detector")?;
    let deployment = probe.effects.survey.as_ref().ok_or("probe")?;
    let mission = probe.storage.iter().find(|storage| storage.track != deployment.target_track)
        .ok_or("mission")?;
    let (controller, pin) = oteryn_gameplay_content::content::native_gameplay::test_support::activated_with_loot_tables(
        f::scope()?.world_id(), None,
    );
    sqlx::query("INSERT INTO game_control_scope_grants(control_role,world_id,channel_id,operation) VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(f::id(f::WORLD).as_slice()).bind(f::id(f::CHANNEL).as_slice())
        .execute(&h.pool).await?;
    let native = controller.active().and_then(|g| g.native_gameplay()).ok_or("native")?;
    let weights = Weights(native);
    let digest = pin.identity().server_artifact_digest();
    let placement_context = pin.frame_binding().digest();
    assert!(h.root.record_content_activation(&ContentActivationRequest {
        world_id: f::scope()?.world_id(),
        channel_id: crate::foundation::ChannelId::decode(&f::id(f::CHANNEL)).map_err(f::debug)?,
        activation_sequence: 1,
        previous_sequence: None,
        server_artifact_digest: digest,
        client_artifact_digest: pin.identity().client_artifact_digest(),
        frame_binding_digest: placement_context,
    }).await.map_err(f::debug)?);
    let context = QuestWorldContext {
        map_revision: "survey-fixture-map".into(),
        content_revision: format!("sha256:{}", digest.iter().map(|byte| format!("{byte:02x}")).collect::<String>()),
        placement_context: placement_context.to_vec(),
        reset_epoch: 0,
        actor_placement: f::id(17),
        movement_revision: 1,
        party: Vec::new(),
    };
    let mut seed = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *seed).await?;
    // The detector writes the mission track again, so it needs a revision after the seeded one.
    // Character integrity wants the root, the progression row and one receipt per revision.
    let advanced = sqlx::query("WITH prior AS (UPDATE game_character_roots SET character_revision=2 WHERE character_id=encode($1,'hex')::uuid AND character_revision=1 RETURNING character_id,character_revision) UPDATE game_character_progression_state p SET character_revision=prior.character_revision FROM prior WHERE p.character_id=prior.character_id AND p.character_revision=1")
        .bind(f::id(f::CHARACTER).as_slice()).execute(&mut *seed).await?;
    assert_eq!(advanced.rows_affected(), 1);
    let receipt = sqlx::query("INSERT INTO game_character_quest_receipts(character_id,cause_kind,cause_id,cause_ordinal,transition_key,quest_key,request_binding,pinned_content_revision,definition_hash,completes,track_keys,values_before,values_after,original_character_revision,committed_character_revision,level_before,level_after,experience_before,experience_after,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision,committed_at) SELECT character_id,'command',encode($2,'hex')::uuid,1,'oteryn:test/oramond-seed',$3,sha256(uuid_send(character_id)),'content-1',sha256(uuid_send(character_id)),false,$4,$5,$6,1,2,level,level,total_experience,total_experience,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision,1 FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
        .bind(f::id(f::CHARACTER).as_slice()).bind(f::id(95).as_slice()).bind(&probe.quest)
        .bind([mission.track.as_str()].as_slice()).bind([0_i64].as_slice()).bind([mission.minimum].as_slice())
        .execute(&mut *seed).await?;
    assert_eq!(receipt.rows_affected(), 1);
    sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) VALUES(encode($1,'hex')::uuid,$2,$3,$4,2)")
        .bind(f::id(f::CHARACTER).as_slice()).bind(&mission.track).bind(&probe.quest).bind(mission.minimum)
        .execute(&mut *seed).await?;
    for (id, key) in [(91, "oteryn:item.tibia.i2854"), (92, &calibration.item), (93, &deployment.item), (94, &deployment.item)] {
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'definition-r1',1,1,game_character_uuid_v7())")
            .bind(f::id(id).as_slice()).bind(f::id(f::WORLD).as_slice()).bind(key).execute(&mut *seed).await?;
    }
    sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,game_character_uuid_v7())")
        .bind(f::id(f::CHARACTER).as_slice()).bind(f::id(91).as_slice()).bind(f::id(f::WORLD).as_slice()).execute(&mut *seed).await?;
    sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,game_character_uuid_v7())")
        .bind(f::id(f::CHARACTER).as_slice()).bind(f::id(91).as_slice()).bind(f::id(92).as_slice()).bind(f::id(f::WORLD).as_slice()).execute(&mut *seed).await?;
    seed.commit().await?;

    let seal = h.recovery.seal_current().map_err(f::debug)?;
    let authority = h.root.open_character_authority(&seal).await.map_err(f::debug)?;
    let lane = SpellLanePermit::of_fresh_scope(f::scope()?).await.map_err(f::debug)?;
    let intent = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    }).map_err(f::debug)?;
    let apply = |revision, id, key: &str, source, position| -> f::TestResult<_> {
        Ok(h.root.commit_character_world_callback_with_items_selected(
            &authority, &h.node, f::fence(revision)?,
            QuestTransitionRequest { transition_key: key.into(), cause: QuestCause::Use(command(id)?) },
            catalogue.clone(), &lane,
            QuestWorldToolContext::from(context.clone()).with_survey(SurveyUse {
                source: f::id(source), position, intent: intent.clone(),
            }),
            Some(native),
            (key == probe.key).then_some(QuestRewardAdmission {
                native,
                weights: &weights,
                selected_fish: None,
                actor_conditions: None,
                carried_use: None,
                creature_use: None,
                peer_use: None,
                fee_payment: None,
            }),
            &NoGrizzlyPremium,
        ))
    };

    let area = calibration.areas[0];
    assert!(matches!(apply(2, 1, &probe.key, 94, area.min)?.await.map_err(|error| format!("survey write 1: {error:?}"))?, QuestTransitionOutcome::Refused(_)));
    let QuestTransitionOutcome::Committed(first) = apply(2, 2, &detector.key, 92, area.min)?.await.map_err(|error| format!("survey write 2: {error:?}"))? else {
        return Err("detector must calibrate".into());
    };
    let value = first.changes.iter().find(|change| change.track == calibration.target_track).ok_or("survey target")?.after;
    let target = (0..area.size()).map(|index| area.position(index)).find(|position| encode(*position) == value).ok_or("target in the selected region")?;
    let QuestTransitionOutcome::Committed(second) = apply(3, 3, &detector.key, 92, calibration.areas[1].min)?.await.map_err(|error| format!("survey write 3: {error:?}"))? else {
        return Err("detector must keep the existing target".into());
    };
    assert!(second.changes.iter().any(|change| change.track == calibration.target_track && change.before == value && change.after == value));

    let spatial = crate::durability::map_item_mint_audit::map_item_spatial_position(target.x, target.y, target.floor);
    let mut seed = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *seed).await?;
    for (id, ordinal) in [(93, 1_i64), (94, 2)] {
        sqlx::query("INSERT INTO game_item_ground_locations(item_instance_id,world_id,scope_kind,channel_id,runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,content_revision,native_room_placement_context,stack_ordinal) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,encode($3,'hex')::uuid,1,$4,$5,$6,$7,$8,$9)")
            .bind(f::id(id).as_slice()).bind(f::id(f::WORLD).as_slice()).bind(f::id(f::CHANNEL).as_slice())
            .bind(&spatial).bind([ITEM_LOOP_DROP_REF_PREFIX, f::id(id).as_slice()].concat())
            .bind(&context.map_revision).bind(&context.content_revision).bind(&context.placement_context).bind(ordinal)
            .execute(&mut *seed).await?;
    }
    // Only the second probe was dropped by this character. Bare ground custody is
    // insufficient proof of deployment, even for the same item on the same tile.
    let dropped = sqlx::query(
        "WITH receipt AS (
            INSERT INTO game_item_loop_move_receipts(transaction_id,event_id,character_id,game_session_id,
                command_id,connection_generation,lease_generation,world_id,channel_id,scope_generation,
                content_digest,operation,line_count,intent,intent_sha256)
            VALUES(game_character_uuid_v7(),game_character_uuid_v7(),encode($1,'hex')::uuid,encode($2,'hex')::uuid,
                99,1,1,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,$5,4,1,$6,sha256($6))
            RETURNING transaction_id)
         UPDATE game_item_instances SET last_transaction_id=receipt.transaction_id FROM receipt
         WHERE item_instance_id=encode($7,'hex')::uuid",
    )
    .bind(f::id(f::CHARACTER).as_slice())
    .bind(f::id(f::SESSION).as_slice())
    .bind(f::id(f::WORLD).as_slice())
    .bind(f::id(f::CHANNEL).as_slice())
    .bind(digest.as_slice())
    .bind(spatial.as_slice())
    .bind(f::id(94).as_slice())
    .execute(&mut *seed).await?;
    assert_eq!(dropped.rows_affected(), 1);
    seed.commit().await?;
    assert!(matches!(apply(4, 8, &probe.key, 93, target)?.await.map_err(f::debug)?, QuestTransitionOutcome::Refused(_)));
    assert!(matches!(apply(4, 4, &probe.key, 94, Position { floor: target.floor - 1, ..target })?.await.map_err(|error| format!("survey write 4: {error:?}"))?, QuestTransitionOutcome::Refused(_)));
    assert!(matches!(apply(4, 5, &probe.key, 94, target)?.await.map_err(|error| format!("survey write 5: {error:?}"))?, QuestTransitionOutcome::Committed(_)));
    assert!(matches!(apply(4, 5, &probe.key, 94, target)?.await.map_err(|error| format!("survey write 6: {error:?}"))?, QuestTransitionOutcome::AlreadyCommitted(_)));
    assert_eq!(h.root.reconcile_quest_carried_use(&authority, f::fence(5)?.character_id, command(5)?, intent.clone()).await.map_err(f::debug)?, Some(true));
    assert!(matches!(apply(5, 6, &probe.key, 93, target)?.await.map_err(|error| format!("survey write 7: {error:?}"))?, QuestTransitionOutcome::Refused(_)));
    let burned: Vec<Vec<u8>> = sqlx::query_scalar("SELECT uuid_send(item_instance_id) FROM game_quest_callback_consumptions WHERE transition_key=$1")
        .bind(&probe.key).fetch_all(&h.pool).await?;
    assert_eq!(burned, vec![f::id(94).to_vec()]);
    Ok(())
}
