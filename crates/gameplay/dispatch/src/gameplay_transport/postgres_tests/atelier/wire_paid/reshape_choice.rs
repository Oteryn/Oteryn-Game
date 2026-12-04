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

async fn staging_immediate_reshape(h: &Harness, offer: v2::ReshapeOffer) -> TestResult {
    use sha2::{Digest, Sha256};

    let character = id(41);
    let occurrence = id(183);
    let mut outcome = stored(h).await?;
    let before = outcome.revision;
    let gem = outcome
        .gems
        .get_mut(&u128::from_be_bytes(offer.gem))
        .ok_or("pending gem")?;
    let position = usize::from(offer.position - 1);
    assert_eq!(gem.mods[position], offer.current);
    gem.mods[position] = offer.draw;
    outcome.revision += 1;
    let mut hash = Sha256::new();
    hash.update(b"oteryn:atelier:request:v1");
    hash.update(character);
    hash.update(before.to_be_bytes());
    hash.update(serde_json::to_vec(&AtelierMutation::Reshape {
        gem: offer.gem,
        position: offer.position,
    })?);

    let mut tx = h.pool.begin().await?;
    let original: String = sqlx::query_scalar(
        "SELECT character_revision::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid FOR UPDATE",
    )
    .bind(character.as_slice())
    .fetch_one(&mut *tx)
    .await?;
    let committed = (original.parse::<u64>()? + 1).to_string();
    // Reuse the real paid command's custody evidence as fixture input. Keep the
    // receipt binding, state, and commit-time guards active for the staging write.
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    let fee: String = sqlx::query_scalar(
        "INSERT INTO game_item_fee_burns
         SELECT (jsonb_populate_record(NULL::game_item_fee_burns,to_jsonb(f)||jsonb_build_object(
           'transaction_id',game_character_uuid_v7(),'event_id',game_character_uuid_v7(),
           'cause_occurrence_id',encode($2,'hex')::uuid,'committed_character_revision',$4::text::numeric,
           'created_xact_id',pg_current_xact_id()))).*
         FROM game_item_fee_burns f WHERE f.character_id=encode($1,'hex')::uuid
           AND f.cause_kind=483 AND f.cause_occurrence_id=encode($3,'hex')::uuid
         RETURNING transaction_id::text",
    ).bind(character.as_slice()).bind(occurrence.as_slice()).bind(offer.id.as_slice())
        .bind(&committed).fetch_one(&mut *tx).await?;
    let materials = sqlx::query(
        "INSERT INTO game_atelier_item_records
         SELECT (jsonb_populate_record(NULL::game_atelier_item_records,to_jsonb(r)||jsonb_build_object(
           'transaction_id',$4::uuid,'event_id',f.event_id,'occurrence',encode($2,'hex')::uuid,
           'created_xact_id',pg_current_xact_id()))).*
         FROM game_atelier_item_records r CROSS JOIN game_item_fee_burns f
         WHERE r.character_id=encode($1,'hex')::uuid AND r.occurrence=encode($3,'hex')::uuid
           AND f.transaction_id=$4::uuid",
    ).bind(character.as_slice()).bind(occurrence.as_slice()).bind(offer.id.as_slice())
        .bind(fee).execute(&mut *tx).await?;
    assert_eq!(materials.rows_affected(), 1);
    sqlx::query("SET LOCAL session_replication_role=origin").execute(&mut *tx).await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime").execute(&mut *tx).await?;
    let json = serde_json::to_value(&outcome)?;
    // Exact receipt statement from the staging 6214 writer at 5551f5bc.
    let written = sqlx::query("INSERT INTO game_character_atelier_receipts(character_id,occurrence,request_sha256,before_revision,after_revision,outcome_json,kind,original_character_revision,committed_character_revision,level_before,level_after,experience_before,experience_after,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision) SELECT character_id,encode($2,'hex')::uuid,$3,$4,$5,$6,$7,$8::text::numeric,$9::text::numeric,level,level,total_experience,total_experience,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
        .bind(character.as_slice()).bind(occurrence.as_slice()).bind(hash.finalize().to_vec())
        .bind(i64::try_from(before)?).bind(i64::try_from(outcome.revision)?)
        .bind(&json).bind("RESHAPE").bind(original).bind(&committed)
        .execute(&mut *tx).await?;
    assert_eq!(written.rows_affected(), 1);
    for statement in [
        "UPDATE game_character_roots SET character_revision=$2::text::numeric WHERE character_id=encode($1,'hex')::uuid",
        "UPDATE game_character_progression_state SET character_revision=$2::text::numeric WHERE character_id=encode($1,'hex')::uuid",
    ] {
        assert_eq!(sqlx::query(statement).bind(character.as_slice()).bind(&committed)
            .execute(&mut *tx).await?.rows_affected(), 1);
    }
    let written = sqlx::query(
        "UPDATE game_character_atelier_state SET atelier_revision=$2,state_json=$3
         WHERE character_id=encode($1,'hex')::uuid",
    ).bind(character.as_slice()).bind(i64::try_from(outcome.revision)?).bind(json)
        .execute(&mut *tx).await?;
    assert_eq!(written.rows_affected(), 1);
    tx.commit().await?;
    assert_eq!(stored(h).await?, outcome);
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
        StagingReshape,
        Move,
        Lock,
    }
    const FIRST_PAID: u8 = 171;
    for (attempt, case) in [
        (FIRST_PAID, Case::Take),
        (173, Case::SharedOccurrenceRace),
        (175, Case::Move),
        (181, Case::StagingReshape),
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
        if matches!(case, Case::StagingReshape) {
            staging_immediate_reshape(h, offer).await?;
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

        let took = if matches!(case, Case::Move | Case::Lock | Case::StagingReshape) {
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
        } else if matches!(case, Case::SharedOccurrenceRace) {
            let (take_reply, keep_reply) = tokio::join!(
                owner.atelier_wire(*admitted, v2::COMMAND_TYPE_RESOLVE_RESHAPE, &take),
                owner.atelier_wire(*admitted, v2::COMMAND_TYPE_RESOLVE_RESHAPE, &keep),
            );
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
        if took || matches!(case, Case::StagingReshape) {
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
