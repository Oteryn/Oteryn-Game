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
        Race,
        Move,
        Lock,
    }
    for (attempt, case) in [
        (171, Case::Take),
        (173, Case::Race),
        (175, Case::Move),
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
            } else {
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
            assert_eq!(
                send_atelier(owner, admitted, v2::COMMAND_TYPE_RESOLVE_RESHAPE, &take).await?,
                [1]
            );
            assert_eq!(current(owner, admitted).await?.1, Some(offer));
            assert_eq!(
                send_atelier(owner, admitted, v2::COMMAND_TYPE_RESOLVE_RESHAPE, &keep).await?,
                [0]
            );
            false
        } else if matches!(case, Case::Race) {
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
