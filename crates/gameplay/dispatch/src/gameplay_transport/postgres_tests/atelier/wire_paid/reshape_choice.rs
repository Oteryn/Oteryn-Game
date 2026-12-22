use super::*;
use wire::v2;

const _: () = assert!(v2::COMMAND_TYPE_RESOLVE_RESHAPE == 6475);

#[test]
fn antidup_reshape_choice() -> TestResult {
    check(Case::ReshapeChoice)
}

async fn current(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult<(v2::AtelierReply, Option<v2::ReshapeOffer>)> {
    v2::decode_choice_reply(
        &send_atelier(owner, admitted, v2::COMMAND_TYPE_ATELIER_V2_QUERY, &[]).await?,
    )
    .map_err(debug)
}

async fn balances(h: &Harness) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT
          (SELECT balance FROM game_account_bank_balances WHERE account_id=encode($1,'hex')::uuid
            AND world_id=encode($2,'hex')::uuid)
            + coalesce(sum(i.quantity * CASE i.definition_production_key
              WHEN 'oteryn:item.tibia.i3031' THEN 1 WHEN 'oteryn:item.tibia.i3035' THEN 100
              WHEN 'oteryn:item.tibia.i3043' THEN 10000 ELSE 0 END),0)::bigint,
          coalesce(sum(i.quantity) FILTER (WHERE i.definition_production_key='oteryn:item.tibia.i46625'),0)::bigint
         FROM game_item_instances i JOIN game_item_container_entries e USING (item_instance_id)
         WHERE e.character_id=encode($3,'hex')::uuid AND i.lifecycle=1",
    )
    .bind(id(40).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice())
    .fetch_one(&h.pool).await?)
}

const OTHER_CHARACTER: u8 = 45;

async fn seed_peer_reshape(h: &Harness, template: [u8; 16], occurrence: [u8; 16]) -> TestResult {
    let mut tx = h.pool.begin().await?;
    // Seed peer custody from the real 6214 payment. Both offer inserts run their
    // constraints, and the subsequent live request must independently pay again.
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let peer = id(OTHER_CHARACTER);
    let inserted = sqlx::query(
        "INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,
             profile_revision,ruleset_revision,content_revision,starter_template_revision,name,sex,creation_vocation)
         SELECT encode($1,'hex')::uuid,account_id,world_id,lifecycle,character_revision,
             profile_revision,ruleset_revision,content_revision,starter_template_revision,'Fixture Reshaper',sex,creation_vocation
         FROM game_character_roots WHERE character_id=encode($2,'hex')::uuid",
    )
    .bind(peer.as_slice())
    .bind(id(41).as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(inserted.rows_affected(), 1);
    let fee: String = sqlx::query_scalar(
        "INSERT INTO game_item_fee_burns
         SELECT (jsonb_populate_record(NULL::game_item_fee_burns,to_jsonb(f)||jsonb_build_object(
           'transaction_id',game_character_uuid_v7(),'event_id',game_character_uuid_v7(),
           'character_id',encode($1,'hex')::uuid,'cause_occurrence_id',encode($2,'hex')::uuid,
           'created_xact_id',pg_current_xact_id()))).*
         FROM game_item_fee_burns f WHERE character_id=encode($3,'hex')::uuid
           AND cause_kind=483 AND cause_occurrence_id=encode($4,'hex')::uuid RETURNING transaction_id::text",
    )
    .bind(peer.as_slice())
    .bind(occurrence.as_slice())
    .bind(id(41).as_slice())
    .bind(template.as_slice())
    .fetch_one(&mut *tx)
    .await?;
    let receipt = sqlx::query(
        "INSERT INTO game_character_atelier_receipts(character_id,occurrence,request_sha256,before_revision,
             after_revision,outcome_json,kind,original_character_revision,committed_character_revision,
             level_before,level_after,experience_before,experience_after,profile_revision,ruleset_revision,
             content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision,
             fee_transaction_id)
         SELECT encode($1,'hex')::uuid,encode($4,'hex')::uuid,request_sha256,before_revision,
             after_revision,outcome_json,kind,original_character_revision,committed_character_revision,
             level_before,level_after,experience_before,experience_after,profile_revision,ruleset_revision,
             content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision,$5::uuid
         FROM game_character_atelier_receipts WHERE character_id=encode($2,'hex')::uuid AND occurrence=encode($3,'hex')::uuid",
    )
    .bind(peer.as_slice())
    .bind(id(41).as_slice())
    .bind(template.as_slice())
    .bind(occurrence.as_slice())
    .bind(fee)
    .execute(&mut *tx)
    .await?;
    assert_eq!(receipt.rows_affected(), 1);
    sqlx::query("SET LOCAL session_replication_role=origin")
        .execute(&mut *tx)
        .await?;
    let inserted = sqlx::query(
        "INSERT INTO game_atelier_reshape_offers(offer_id,character_id,gem_id,position,current_modifier,
             drawn_modifier,gem_snapshot,vessel_slot)
         SELECT encode($4,'hex')::uuid,encode($1,'hex')::uuid,gem_id,position,current_modifier,drawn_modifier,gem_snapshot,vessel_slot
         FROM game_atelier_reshape_offers WHERE character_id=encode($2,'hex')::uuid AND offer_id=encode($3,'hex')::uuid",
    )
    .bind(peer.as_slice())
    .bind(id(41).as_slice())
    .bind(template.as_slice())
    .bind(occurrence.as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(inserted.rows_affected(), 1);
    tx.commit().await?;
    assert_eq!(pending_characters(h, occurrence).await?, [peer]);
    Ok(())
}

async fn pending_characters(h: &Harness, offer: [u8; 16]) -> TestResult<Vec<[u8; 16]>> {
    let ids: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(character_id) FROM game_atelier_reshape_offers
         WHERE offer_id=encode($1,'hex')::uuid AND NOT resolved ORDER BY character_id",
    )
    .bind(offer.as_slice())
    .fetch_all(&h.pool)
    .await?;
    ids.into_iter()
        .map(|id| id.try_into().map_err(|_| "invalid Character identity".into()))
        .collect()
}

// The staging 6214 writer burns the carried material before calling the shared fee owner.
async fn staging_reshape_payment(
    tx: &mut crate::durability::item_mint_audit::Type2Transaction<'_>,
    fence: &crate::durability::character_progression::CurrentCharacterGameplayFence,
    mutation: &AtelierMutation,
    occurrence: [u8; 16],
    coins: crate::durability::item_fee_burn::FeeChangeFacts,
    content_digest: [u8; 32],
) -> TestResult {
    use crate::durability::character_authority::{SERVER_BUILD_ID, uuid_text};
    use crate::durability::item_fee_burn::{
        FeeBurnCause, FeeBurnOutcome, FeeBurnRequest, burn_fee_in_transaction,
    };
    use serde_json::{Value, json};

    let character = fence.character_id.as_bytes().as_slice();
    let world = fence.runtime_scope.world_id();
    let (transaction, event, now): (String, String, i64) = sqlx::query_as(
        "SELECT game_character_uuid_v7()::text,game_character_uuid_v7()::text,(extract(epoch FROM clock_timestamp())*1000)::bigint",
    )
    .fetch_one(&mut ***tx)
    .await?;
    // The paid fixture has a main-bag stack of basic fragments. Take a fresh
    // inventory snapshot so the same-transaction custody guards verify the burn.
    let (parent, input): (String, Value) = sqlx::query_as(
        "SELECT e.parent_item_instance_id::text,
          jsonb_build_object('item',i.item_instance_id::text,'ordinal',e.placement_ordinal::text,
           'parent',e.parent_item_instance_id::text,'location','main','slot',0,'before',to_jsonb(i),'count',1)
         FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id,world_id)
         WHERE e.character_id=encode($1,'hex')::uuid AND e.world_id=encode($2,'hex')::uuid
          AND i.definition_production_key='oteryn:item.tibia.i46625' AND i.lifecycle=1
         ORDER BY e.placement_ordinal LIMIT 1 FOR UPDATE OF i,e",
    )
    .bind(character)
    .bind(world.as_bytes().as_slice())
    .fetch_one(&mut ***tx)
    .await?;
    let before = &input["before"];
    let remaining = before["quantity"].as_u64().ok_or("carried fragment quantity")?
        .checked_sub(1).ok_or("empty fragment stack")?;
    let proof = json!({
        "character": character,
        "occurrence": occurrence,
        "mutation": mutation,
        "character_lease_generation": fence.character_lease_generation,
        "scope_ownership_generation": fence.scope_ownership_generation.get(),
        "content_digest": content_digest,
        "parent": parent,
        "stash": null,
        "outputs": [],
        "inputs": [{
            "item": input["item"], "ordinal": input["ordinal"], "parent": input["parent"],
            "location": input["location"], "slot": input["slot"], "count": input["count"],
            "before": {
                "family": before["definition_family"], "key": before["definition_production_key"],
                "revision": before["definition_revision_ref"], "quantity": before["quantity"],
                "state_revision": before["state_revision"],
            },
            "quantity_after": remaining,
        }],
    });

    sqlx::query("INSERT INTO game_atelier_item_records(transaction_id,event_id,character_id,world_id,occurrence,cause,parent_item_instance_id,inputs,outputs,occurred_at,envelope_sha256,stash_input,equipment_before) VALUES($1::uuid,$2::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,encode($5,'hex')::uuid,$6,$7::uuid,$8,$9,$10,sha256($11),$12,$13)")
        .bind(&transaction).bind(&event).bind(character).bind(world.as_bytes().as_slice())
        .bind(occurrence.as_slice()).bind("RESHAPE").bind(parent).bind(json!([input]))
        .bind(json!([])).bind(now).bind(None::<&[u8]>).bind(None::<&Value>).bind(None::<&Value>)
        .execute(&mut ***tx).await?;
    assert_eq!(sqlx::query("UPDATE game_item_instances SET quantity=quantity-($1->>'count')::bigint,lifecycle=CASE WHEN quantity=($1->>'count')::bigint THEN 2 ELSE 1 END,last_transaction_id=$2::uuid WHERE item_instance_id=($1->>'item')::uuid")
        .bind(&input).bind(&transaction).execute(&mut ***tx).await?.rows_affected(), 1);
    for statement in ["DELETE FROM game_item_container_entries WHERE item_instance_id=($1->>'item')::uuid AND ($1->'before'->>'quantity')::bigint=($1->>'count')::bigint", "DELETE FROM game_item_nested_entries WHERE item_instance_id=($1->>'item')::uuid AND ($1->'before'->>'quantity')::bigint=($1->>'count')::bigint", "DELETE FROM game_character_equipment_slots WHERE item_instance_id=($1->>'item')::uuid AND ($1->'before'->>'quantity')::bigint=($1->>'count')::bigint"] {
        sqlx::query(statement).bind(&input).execute(&mut ***tx).await?;
    }
    let outcome = burn_fee_in_transaction(tx, fence, &FeeBurnRequest {
        cause: FeeBurnCause::GemReshape { occurrence, proof: serde_json::to_vec(&proof)? },
        fee_gold_units: 125_000,
        transaction_id: uuid_text(&transaction)?,
        event_id: uuid_text(&event)?,
        occurred_at_unix_ms: now,
        server_build_id: SERVER_BUILD_ID.into(),
        change: coins,
    }).await.map_err(debug)?;
    assert!(matches!(outcome, FeeBurnOutcome::Burned(_)));
    Ok(())
}

async fn staging_immediate_reshape(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    target: [u8; 16],
    replay_seed: u8,
) -> TestResult {
    use crate::durability::item_loop_move::ItemLoopContent;
    use crate::durability::item_mint_audit::Type2Transaction;
    use crate::gameplay_transport::{charm_progression, item_ref_admission::NativeItemWeights};
    use oteryn_gameplay_progression::{atelier::reshape, wheel::base_vocation};
    use oteryn_simulation_determinism::{
        DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
    };
    use sha2::{Digest, Sha256};

    let character = id(41);
    let occurrence = id(replay_seed);
    let mut outcome = stored(h).await?;
    let before = outcome.revision;
    let position = 1;
    let data = WheelGemData::embedded().map_err(debug)?;
    let vocation = base_vocation(&outcome.vocation).ok_or("reshape vocation")?;
    let gem = outcome
        .gems
        .get_mut(&u128::from_be_bytes(target))
        .ok_or("staging reshape target")?;
    assert!(!gem.locked);
    let choices = reshape::choices(&data.gems()["vocations"][vocation], &gem.mods, position)
        .ok_or("staging reshape choices")?;
    assert!(!choices.is_empty());
    let mut hash = Sha256::new();
    hash.update(b"oteryn:atelier:request:v1");
    hash.update(character);
    hash.update(before.to_be_bytes());
    let mutation = AtelierMutation::Reshape {
        gem: target,
        position,
    };
    hash.update(serde_json::to_vec(&mutation)?);

    let fence = owner.current_quest_fence_durable(admitted.game_session_id).await?
        .ok_or("staging reshape fence")?;
    let backpack = owner.root.read_character_backpack(owner.character, fence.character_id).await?;
    let native = owner.active_generation
        .and_then(crate::content::ActiveGeneration::native_gameplay).ok_or("native item content")?;
    let content = NativeItemWeights(native).for_admission(owner);
    let coins = {
        let runtime = owner.runtime.lock().await;
        charm_progression::fee_change(
            owner,
            &runtime,
            backpack.as_ref(),
            [id(replay_seed + 1), id(replay_seed + 2)],
        )
            .ok_or("staging reshape coin facts")?
    };

    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime").execute(&mut *tx).await?;
    let mut tx = Type2Transaction::open(tx).await?;
    let original: String = sqlx::query_scalar(
        "SELECT character_revision::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid FOR UPDATE",
    )
    .bind(character.as_slice())
    .fetch_one(&mut **tx)
    .await?;
    assert_eq!(original, fence.expected_character_revision.get().to_string());
    // Reproduce the fresh staging draw for the target and its new occurrence.
    let secret: Vec<u8> =
        sqlx::query_scalar("SELECT secret FROM game_atelier_decision_root WHERE singleton=true")
            .fetch_one(&mut **tx)
            .await?;
    assert_eq!(secret.len(), 32);
    let mut draw_root = Sha256::new();
    draw_root.update(secret);
    draw_root.update(b"gem_reshape");
    draw_root.update(character);
    draw_root.update(data.revision().as_bytes());
    let draw = deterministic_decision_u64(
        &GameplayDecisionRoot::from_bytes(draw_root.finalize().into()),
        DecisionOccurrenceId::from_bytes(occurrence),
        "gem_reshape",
        u64::from(position),
    )
    .map_err(debug)?;
    gem.mods[usize::from(position - 1)] = choices[usize::try_from(draw % choices.len() as u64)?];
    outcome.revision += 1;
    let committed = (original.parse::<u64>()? + 1).to_string();
    staging_reshape_payment(&mut tx, &fence, &mutation, occurrence, coins, content.loop_content_digest()).await?;
    let json = serde_json::to_value(&outcome)?;
    // Exact receipt statement from the staging 6214 writer at 5551f5bc.
    let written = sqlx::query("INSERT INTO game_character_atelier_receipts(character_id,occurrence,request_sha256,before_revision,after_revision,outcome_json,kind,original_character_revision,committed_character_revision,level_before,level_after,experience_before,experience_after,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision) SELECT character_id,encode($2,'hex')::uuid,$3,$4,$5,$6,$7,$8::text::numeric,$9::text::numeric,level,level,total_experience,total_experience,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
        .bind(character.as_slice()).bind(occurrence.as_slice()).bind(hash.finalize().to_vec())
        .bind(i64::try_from(before)?).bind(i64::try_from(outcome.revision)?)
        .bind(&json).bind("RESHAPE").bind(&original).bind(&committed)
        .execute(&mut **tx).await?;
    assert_eq!(written.rows_affected(), 1);
    for statement in [
        "UPDATE game_character_roots SET character_revision=$2::text::numeric WHERE character_id=encode($1,'hex')::uuid AND character_revision=$3::text::numeric",
        "UPDATE game_character_progression_state SET character_revision=$2::text::numeric WHERE character_id=encode($1,'hex')::uuid AND character_revision=$3::text::numeric",
    ] {
        assert_eq!(sqlx::query(statement).bind(character.as_slice()).bind(&committed).bind(&original)
            .execute(&mut **tx).await?.rows_affected(), 1);
    }
    let written = sqlx::query(
        "INSERT INTO game_character_atelier_state(character_id,atelier_revision,gold,fragments_basic,fragments_supreme,state_json) VALUES(encode($1,'hex')::uuid,$2,0,0,0,$3) ON CONFLICT(character_id) DO UPDATE SET atelier_revision=excluded.atelier_revision,state_json=excluded.state_json",
    ).bind(character.as_slice()).bind(i64::try_from(outcome.revision)?).bind(json)
        .execute(&mut **tx).await?;
    assert_eq!(written.rows_affected(), 1);
    let error = tx
        .into_inner()
        .commit()
        .await
        .expect_err("the parent transaction must be refused at commit");
    let database = error.as_database_error().ok_or("expected a database refusal")?;
    assert_eq!(database.code().as_deref(), Some("23514"));
    assert_eq!(
        database.message(),
        "Atelier character has a pending reshape offer"
    );
    let receipt_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_character_atelier_receipts
         WHERE character_id=encode($1,'hex')::uuid AND occurrence=encode($2,'hex')::uuid)",
    )
    .bind(character.as_slice())
    .bind(occurrence.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert!(!receipt_exists);
    Ok(())
}

async fn relog_with_pending_offer(
    h: &Harness,
    owner: &mut crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    offer: v2::ReshapeOffer,
) -> TestResult {
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::gameplay_transport::connection::{
        ControllerBinding, LogoutReply, SessionContinuity,
    };
    use oteryn_protocol_oteryn::logout::LogoutResult;

    let old = admitted.item_fence.ok_or("old admission fence")?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(120))
        .ok_or("logout clock")?;
    assert_eq!(
        owner.logout_session(*admitted).await,
        LogoutReply::Result(LogoutResult::Accepted)
    );
    let (session, request) = super::super::super::full_world_support::relogin_request(h).await?;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let transport = current.current_transport().ok_or("successor transport")?;
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        runtime.commit_fresh_session(reservation).map_err(debug)?
    };
    owner.admit_premium(id(40), session);
    let (first_entry, _, _) =
        Box::pin(owner.initialize_first_entry(&request, session, transport, actor)).await;
    assert!(matches!(
        first_entry,
        FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
    ));
    owner.admit_wheel_session(session).await;

    let fence = owner
        .current_quest_fence_durable(session)
        .await?
        .ok_or("successor gameplay fence")?;
    assert_ne!(fence.game_session_id, old.game_session_id);
    assert!(fence.character_lease_generation > old.character_lease_generation);
    *admitted = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        first_entry,
        controller: Some(ControllerBinding {
            transport,
            account_id: id(40),
        }),
        item_fence: Some(fence.item_fence()),
        continuity: SessionContinuity {
            connection_generation: fence.connection_generation.get(),
            selected_capabilities: admitted.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        ..*admitted
    };

    // Hold the new session and revision constant so the retired lease generation
    // is the only stale fact. Call the writer directly to reach its durable fence.
    let state = stored(h).await?;
    let result = h
        .root
        .commit_character_atelier(
            owner.character,
            owner.holder,
            crate::durability::character_progression::CurrentCharacterGameplayFence {
                character_lease_generation: old.character_lease_generation,
                ..fence
            },
            AtelierRequest {
                occurrence: offer.id,
                expected_atelier_revision: 0,
                mutation: AtelierMutation::ResolveReshape { take: false },
                resources: None,
            },
            Arc::clone(owner.wheel_ruleset.as_ref().ok_or("Wheel ruleset")?),
            owner.premium_coordinator.ok_or("Premium coordinator")?,
        )
        .await;
    assert!(
        matches!(result, Err(CharacterProgressionError::AuthorityRejected)),
        "{result:?}"
    );
    assert_eq!(stored(h).await?, state);
    Ok(())
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &mut crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::atelier::AtelierWireReply;
    use oteryn_protocol_oteryn::CommandStatus;

    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(v2::CAPABILITY_GEM_RESHAPE_CHOICE)
    );
    let (initial, _) = current(owner, admitted).await?;
    let gem = initial
        .gems
        .iter()
        .find(|gem| gem.quality == 1)
        .ok_or("Regular gem")?
        .id;
    let other_gem = initial
        .gems
        .iter()
        .find(|candidate| candidate.id != gem && candidate.quality == 1 && !candidate.locked)
        .ok_or("second unlocked Regular gem")?
        .id;
    let data = WheelGemData::embedded().map_err(debug)?;
    let mut points = [0; 36];
    for (i, slot) in data.wheel()["topology"]
        .as_array()
        .ok_or("Wheel topology")?
        .iter()
        .enumerate()
    {
        if slot["domain"] == "green" {
            points[i] = u16::try_from(slot["capacity"].as_u64().ok_or("capacity")?)?;
        }
    }
    points[20] = 50;
    points[21] = 50;
    let save = wheel_wire::encode_wheel_request(&wheel_wire::WheelAllocationRequest {
        action: 1,
        occurrence: id(170),
        expected_revision: initial.wheel_revision,
        points,
        vessels: None,
    })
    .map_err(debug)?;
    advance_ex_action(owner)?;
    let saved = send_atelier(
        owner,
        admitted,
        wheel_wire::COMMAND_TYPE_WHEEL_ALLOCATION,
        &save,
    )
    .await?;
    assert!(
        !wheel_wire::decode_wheel_reply(&saved)
            .map_err(debug)?
            .refused
    );

    #[derive(Clone, Copy)]
    enum Case {
        Take,
        SharedOccurrenceRace,
        StagingTake,
        StagingKeepAfterRelog,
        Move,
        Lock,
    }
    const FIRST_PAID: u8 = 171;
    for (attempt, case) in [
        (FIRST_PAID, Case::Take),
        (173, Case::SharedOccurrenceRace),
        (175, Case::Move),
        (181, Case::StagingTake),
        (186, Case::StagingKeepAfterRelog),
        (178, Case::Lock),
    ] {
        let (before, pending) = current(owner, admitted).await?;
        assert!(pending.is_none());
        let original = before
            .gems
            .iter()
            .find(|view| view.id == gem)
            .ok_or("gem before")?;
        let old = balances(h).await?;
        let reshape = v2::ReshapeRequest {
            occurrence: id(attempt),
            expected_revision: before.revision,
            gem,
            position: 1,
        };
        if matches!(case, Case::SharedOccurrenceRace) {
            seed_peer_reshape(h, id(FIRST_PAID), reshape.occurrence).await?;
        }
        let payload = v2::encode_reshape(&reshape).map_err(debug)?;
        advance_ex_action(owner)?;
        let paid = send_atelier(
            owner,
            admitted,
            v2::COMMAND_TYPE_ATELIER_V2_RESHAPE,
            &payload,
        )
        .await?;
        let (paid_view, offer) = v2::decode_choice_reply(&paid).map_err(debug)?;
        let offer = offer.ok_or("paid offer")?;
        assert_eq!(offer.current, original.modifiers[0]);
        assert_ne!(offer.draw, offer.current);
        assert_eq!(paid_view.gems, before.gems);
        assert_eq!(
            send_atelier(
                owner,
                admitted,
                v2::COMMAND_TYPE_ATELIER_V2_RESHAPE,
                &payload
            )
            .await?,
            paid
        );
        let charged = balances(h).await?;
        assert_eq!(charged, (old.0 - 125_000, old.1 - 1));
        assert_eq!(offer.id, reshape.occurrence);
        if matches!(case, Case::StagingTake | Case::StagingKeepAfterRelog) {
            let paid_state = stored(h).await?;
            let replay_seeds = if matches!(case, Case::StagingTake) {
                [191, 183]
            } else {
                [194, 188]
            };
            for (target, replay_seed) in [other_gem, offer.gem].into_iter().zip(replay_seeds) {
                staging_immediate_reshape(h, owner, admitted, target, replay_seed).await?;
                assert_eq!(balances(h).await?, charged);
                assert_eq!(stored(h).await?, paid_state);
            }
        }
        if matches!(case, Case::SharedOccurrenceRace) {
            assert_eq!(pending_characters(h, offer.id).await?, [id(41), id(OTHER_CHARACTER)]);
        }

        // send_atelier opens a fresh native transport for every request. A live 6210
        // on that transport recovers the durable pending offer without the paid receipt.
        let (live, recovered) = current(owner, admitted).await?;
        assert_eq!(recovered, Some(offer));
        advance_ex_action(owner)?;
        let fresh = v2::encode_reshape(&v2::ReshapeRequest {
            occurrence: id(attempt + 1),
            expected_revision: live.revision,
            ..reshape
        })
        .map_err(debug)?;
        let blocked =
            send_atelier(owner, admitted, v2::COMMAND_TYPE_ATELIER_V2_RESHAPE, &fresh).await?;
        assert!(v2::decode_choice_reply(&blocked).map_err(debug)?.0.refused);
        assert_eq!(balances(h).await?, charged);

        let take = v2::encode_resolve(v2::ResolveReshape {
            offer: offer.id,
            take: true,
        });
        let keep = v2::encode_resolve(v2::ResolveReshape {
            offer: offer.id,
            take: false,
        });
        let mut stale = *admitted;
        let mut fence = stale.item_fence.ok_or("current fence")?;
        fence.connection_generation =
            crate::foundation::ConnectionGeneration::new(fence.connection_generation.get() + 1)
                .map_err(debug)?;
        stale.item_fence = Some(fence);
        stale.continuity.connection_generation = fence.connection_generation.get();
        assert!(matches!(
            owner
                .atelier_wire(stale, v2::COMMAND_TYPE_RESOLVE_RESHAPE, &take)
                .await,
            AtelierWireReply::Rejected
        ));

        let took = if matches!(case, Case::Move | Case::Lock) {
            advance_ex_action(owner)?;
            if matches!(case, Case::Move) {
                let moved = send_atelier(
                    owner,
                    admitted,
                    v2::COMMAND_TYPE_ATELIER_V2_REPLACE_VESSEL,
                    &v2::encode_replace_vessel(&v2::ReplaceVesselRequest {
                        occurrence: id(177),
                        expected_wheel_revision: live.wheel_revision,
                        slot: 1,
                        gem: Some(gem),
                    })
                    .map_err(debug)?,
                )
                .await?;
                let moved = v2::decode_reply(&moved).map_err(debug)?;
                assert!(!moved.refused);
                assert_eq!(
                    moved
                        .gems
                        .iter()
                        .find(|view| view.id == gem)
                        .and_then(|view| view.slot),
                    Some(1)
                );
            } else if matches!(case, Case::Lock) {
                let payload = v2::encode_set_lock(&wire::SetLockRequest {
                    occurrence: id(180),
                    expected_revision: live.revision,
                    gem,
                    locked: true,
                })
                .map_err(debug)?;
                let locked = send_atelier(
                    owner,
                    admitted,
                    v2::COMMAND_TYPE_ATELIER_V2_SET_LOCK,
                    &payload,
                )
                .await?;
                let locked = v2::decode_reply(&locked).map_err(debug)?;
                assert!(!locked.refused);
                assert!(
                    locked
                        .gems
                        .iter()
                        .find(|view| view.id == gem)
                        .ok_or("locked gem")?
                        .locked
                );
            }
            let before_take = stored(h).await?;
            assert_eq!(
                send_atelier(owner, admitted, v2::COMMAND_TYPE_RESOLVE_RESHAPE, &take).await?,
                [1]
            );
            assert_eq!(stored(h).await?, before_take);
            assert_eq!(balances(h).await?, charged);
            assert_eq!(current(owner, admitted).await?.1, Some(offer));
            assert_eq!(
                send_atelier(owner, admitted, v2::COMMAND_TYPE_RESOLVE_RESHAPE, &keep).await?,
                [0]
            );
            assert_eq!(stored(h).await?.gems, before_take.gems);
            false
        } else if matches!(case, Case::StagingKeepAfterRelog) {
            relog_with_pending_offer(h, owner, admitted, offer).await?;
            assert_eq!(current(owner, admitted).await?.1, Some(offer));
            assert_eq!(
                send_atelier(owner, admitted, v2::COMMAND_TYPE_RESOLVE_RESHAPE, &keep).await?,
                [0]
            );
            false
        } else if matches!(case, Case::SharedOccurrenceRace) {
            // The winner reloads its projection after it frees the spell lane, so the
            // other choice can meet a busy holder before its write. Repeat that refusal
            // inside the command window, as the command router does.
            let fence = *admitted;
            let resolve = async |choice: &[u8]| {
                let retry =
                    crate::gameplay_transport::AdmissionRetryBudget::for_command(owner.root);
                loop {
                    let reply = owner
                        .atelier_wire(fence, v2::COMMAND_TYPE_RESOLVE_RESHAPE, choice)
                        .await;
                    if !matches!(reply, AtelierWireReply::Unavailable)
                        || !retry
                            .retries_unavailable(
                                crate::gameplay_transport::connection::AdmissionRefusal::Unavailable,
                            )
                            .await
                    {
                        break reply;
                    }
                }
            };
            let (take_reply, keep_reply) = tokio::join!(resolve(&take), resolve(&keep));
            match (take_reply, keep_reply) {
                (AtelierWireReply::Payload(bytes), AtelierWireReply::Rejected) if bytes == [0] => {
                    true
                }
                (AtelierWireReply::Rejected, AtelierWireReply::Payload(bytes)) if bytes == [0] => {
                    false
                }
                other => return Err(format!("expected one winning receipt, got {other:?}").into()),
            }
        } else {
            assert_eq!(
                send_atelier(owner, admitted, v2::COMMAND_TYPE_RESOLVE_RESHAPE, &take).await?,
                [0]
            );
            true
        };
        let (winning, losing) = if took { (&take, &keep) } else { (&keep, &take) };
        assert_eq!(
            send_atelier(owner, admitted, v2::COMMAND_TYPE_RESOLVE_RESHAPE, winning).await?,
            [0]
        );
        assert_eq!(
            send_atelier_status(owner, admitted, v2::COMMAND_TYPE_RESOLVE_RESHAPE, losing)
                .await?
                .0,
            CommandStatus::Rejected
        );
        let (after, pending) = current(owner, admitted).await?;
        assert_eq!(pending, None);
        if matches!(case, Case::SharedOccurrenceRace) {
            assert_eq!(pending_characters(h, offer.id).await?, [id(OTHER_CHARACTER)]);
        }
        let receipt = send_atelier(
            owner,
            admitted,
            v2::COMMAND_TYPE_ATELIER_V2_RESHAPE,
            &payload,
        )
        .await?;
        let (receipt, resolved_offer) = v2::decode_choice_reply(&receipt).map_err(debug)?;
        assert!(!receipt.refused);
        assert_eq!(resolved_offer, None);
        let mut expected = original.modifiers.clone();
        if took {
            expected[0] = offer.draw;
        }
        assert_eq!(
            after
                .gems
                .iter()
                .find(|view| view.id == gem)
                .ok_or("gem after")?
                .modifiers,
            expected
        );
        assert_eq!(balances(h).await?, charged);
    }
    Ok(())
}
