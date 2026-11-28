//! W18 actual native House item-owner regression cases, sharing the admitted fixture.
use super::*;

pub(super) async fn scenario(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
    case: Case,
    body: &[u8],
    before: &Value,
) -> TestResult {
    let (source_id, after_id) = match case {
        Case::Decoration(source, after) => (source, if after == 0 { source } else { after }),
        Case::CarpetTile { .. } => (22736, 22737),
        Case::NativeNoop(source) => (source, source),
        _ => return Err("not a decoration case".into()),
    };
    if source_id == 2976 {
        return birdcage(owner, h, admitted, before, after_id == 2975, body).await;
    }
    if matches!(source_id, 2963 | 2964) {
        return harp(owner, h, admitted, before, body).await;
    }
    let before_key = before["definition_production_key"]
        .as_str()
        .ok_or("source key")?;
    let after_key = format!("oteryn:item.tibia.i{after_id}");
    let after_key = after_key.as_str();
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native decoration")?;
    use super::scenario::{custody, item, receipts};
    let context = {
        let runtime = owner.runtime.lock().await;
        crate::durability::consume_transform::HouseActionContext::from_native_owner(
            &runtime,
            admitted.runtime_actor.ok_or("House actor")?,
            admitted.game_session_id,
            admitted.item_fence.ok_or("House fence")?,
        )
        .map_err(debug)?
    };
    let rotation = matches!(case, Case::NativeNoop(_)) || matches!(source_id, 2358 | 34278);
    let context = if rotation {
        context.with_rotation(1)
    } else {
        context
    };
    let intent = if rotation {
        let mut bytes = oteryn_protocol_oteryn::house_rotation::COMMAND
            .to_be_bytes()
            .to_vec();
        bytes.extend(
            oteryn_protocol_oteryn::house_rotation::Request::Rotate(
                oteryn_protocol_oteryn::house_rotation::Target::Item {
                    item: id(71),
                    expected_revision: 1,
                },
            )
            .encode()
            .ok_or("rotation intent")?,
        );
        bytes
    } else {
        body.to_vec()
    };
    let request = crate::durability::consume_transform::ConsumeTransformRequest {
        command: crate::foundation::CommandRef::new(
            admitted.game_session_id,
            crate::foundation::CommandId::new(1).map_err(debug)?,
        ),
        source: id(71),
        target: None,
        intent,
    };
    let old_custody = custody(h).await?;
    let vanity = "oteryn:achievement/vanity";
    if source_id == 2603 {
        super::super::achievement_granters::seed_progress(h, vanity, 299).await?;
    }
    let result = owner
        .root
        .consume_transform_in_house(owner.holder, context.clone(), request.clone(), native)
        .await?;
    if let Case::CarpetTile { other, removed } = case {
        if !removed {
            assert_eq!(result.disposition, UseDisposition::NotPossible);
            assert!(!result.fresh);
            assert_eq!(item(h).await?, *before);
            assert_eq!(custody(h).await?, old_custody);
            assert_eq!(receipts(h).await?, 0);
        } else {
            assert_eq!(result.disposition, UseDisposition::Committed);
            assert!(result.fresh);
            assert_eq!(result.effects["house_remove"], true);
            let retired = item(h).await?;
            assert_eq!(retired["quantity"], 0);
            assert_eq!(retired["lifecycle"], 2);
            assert_eq!(retired["state_revision"], 2);
            assert_eq!(
                retired["minted_transaction_id"],
                before["minted_transaction_id"]
            );
            assert!(
                custody(h)
                    .await?
                    .as_object()
                    .ok_or("retired custody")?
                    .values()
                    .all(Value::is_null)
            );
            assert_eq!(receipts(h).await?, 1);
            let replay = owner
                .root
                .consume_transform_in_house(owner.holder, context, request, native)
                .await?;
            assert_eq!(replay.disposition, UseDisposition::Committed);
            assert!(!replay.fresh);
            assert_eq!(item(h).await?, retired);
            assert_eq!(receipts(h).await?, 1);
        }
        let kept: Value = sqlx::query_scalar("SELECT to_jsonb(i) FROM game_item_instances i WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(id(72).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(
            kept["definition_production_key"],
            format!("oteryn:item.tibia.i{other}")
        );
        assert_eq!(kept["lifecycle"], 1);
        assert_eq!(kept["quantity"], 1);
        assert_eq!(kept["state_revision"], 1);
        eprintln!(
            "W18 POSTGRES_CASE_COMPLETED carpet_removed={removed} exact_tile_source_and_other_item_retained"
        );
        return Ok(());
    }
    assert_eq!(
        result.disposition,
        UseDisposition::Committed,
        "actual House USE owner must execute source decoration"
    );
    if matches!(case, Case::NativeNoop(_)) {
        assert!(!result.fresh);
        assert!(result.recipe.is_none());
        assert_eq!(
            item(h).await?,
            *before,
            "source engine returns the original item without a revision/lineage change"
        );
        assert_eq!(custody(h).await?, old_custody);
        assert_eq!(receipts(h).await?, 0);
        let again = owner
            .root
            .consume_transform_in_house(owner.holder, context, request, native)
            .await?;
        assert_eq!(again.disposition, UseDisposition::Committed);
        assert_eq!(item(h).await?, *before);
        assert_eq!(receipts(h).await?, 0);
        eprintln!(
            "W18 POSTGRES_CASE_COMPLETED source={source_id} original_item_noop_no_synthetic_identity"
        );
        return Ok(());
    }
    assert!(result.fresh);
    let expected_after = after_key;
    assert_eq!(item(h).await?["definition_production_key"], expected_after);
    let expected_revision = if before_key == expected_after { 1 } else { 2 };
    assert_eq!(item(h).await?["state_revision"], expected_revision);
    assert_eq!(custody(h).await?, old_custody);
    assert_eq!(result.effects["source_item_id"], source_id);
    let mut expected_receipts = 1;
    if matches!(source_id, 2959 | 23691) {
        let expected_effect = if source_id == 2959 { 24 } else { 175 };
        assert_eq!(result.effects["cues"][0]["effect_id"], expected_effect);
        assert_eq!(
            item(h).await?,
            *before,
            "presentation does not transform the item"
        );
    }
    if source_id == 2603 {
        assert!(
            result.effects["speech"]
                .as_str()
                .is_some_and(|text| !text.is_empty())
        );
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_house_decoration_cooldowns WHERE character_id=encode($1,'hex')::uuid")
                .bind(id(41).as_slice()).fetch_one(&h.pool).await?, 1);
        let cooldown_before: i64 = sqlx::query_scalar("SELECT until_ms FROM game_house_decoration_cooldowns WHERE character_id=encode($1,'hex')::uuid AND cooldown_key='wall-mirror'")
                .bind(id(41).as_slice()).fetch_one(&h.pool).await?;
        let mut second = request.clone();
        second.command = crate::foundation::CommandRef::new(
            admitted.game_session_id,
            crate::foundation::CommandId::new(2).map_err(debug)?,
        );
        let exhausted = owner
            .root
            .consume_transform_in_house(owner.holder, context.clone(), second, native)
            .await?;
        assert_eq!(exhausted.disposition, UseDisposition::Committed);
        assert!(exhausted.fresh);
        assert_eq!(
            exhausted.effects["speech"],
            "Don't be so vain about your appearance."
        );
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT until_ms FROM game_house_decoration_cooldowns WHERE character_id=encode($1,'hex')::uuid AND cooldown_key='wall-mirror'")
                .bind(id(41).as_slice()).fetch_one(&h.pool).await?, cooldown_before, "exhausted use never extends the source cooldown");
        assert_eq!(item(h).await?, *before);
        assert_eq!(exhausted.effects["achievement_progress"], serde_json::json!([]));
        expected_receipts = 2;
    }
    let replay = owner
        .root
        .consume_transform_in_house(owner.holder, context, request, native)
        .await?;
    assert_eq!(replay.disposition, UseDisposition::Committed);
    assert!(!replay.fresh);
    assert_eq!(replay.effects, result.effects);
    assert_eq!(receipts(h).await?, expected_receipts);
    if source_id == 2603 {
        super::super::achievement_granters::assert_progress(
            h,
            vanity,
            300,
            true,
            "oteryn:item-use",
        )
        .await?;
    }
    assert_eq!(item(h).await?["state_revision"], expected_revision);
    eprintln!(
        "W18 POSTGRES_CASE_COMPLETED source={source_id} native_owner_custody_cooldown_replay"
    );
    Ok(())
}

async fn harp(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
    before: &Value,
    body: &[u8],
) -> TestResult {
    use crate::gameplay_transport::{connection::UseCommand, item_view::ItemKey};
    let intent = oteryn_protocol_oteryn::world_object::decode_use_intent_target(
        admitted.continuity.selected_capabilities.as_slice(), body,
    ).map_err(debug)?;
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: admitted.continuity.next_command_id,
        item_fence: admitted.item_fence,
    };
    let actor = admitted.runtime_actor.ok_or("House actor")?;
    let use_harp = |source| owner.use_event_item(actor, command, intent.clone(), source, true);
    for source in [Some(ItemKey::Instance(id(71))), None] {
        assert_eq!(
            use_harp(source).await.map_err(|()| "harp USE unavailable")?
                .ok_or("harp USE unhandled")?.disposition,
            UseDisposition::Committed
        );
    }
    let cues: Value = sqlx::query_scalar(
        "SELECT effects->'cues' FROM game_item_consume_transform_records",
    ).fetch_one(&h.pool).await?;
    assert_eq!(cues, serde_json::json!([{
        "effect_id":19,"binding":"canary.appearance:effect/sound_green"
    }]));
    assert_eq!(super::scenario::receipts(h).await?, 1);
    assert_eq!(super::scenario::item(h).await?, *before);
    Ok(())
}

async fn birdcage(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
    before: &Value,
    dies: bool,
    body: &[u8],
) -> TestResult {
    use crate::gameplay_transport::{connection::UseCommand, item_view::ItemKey};
    use super::scenario::{custody, item, receipts};
    let intent = oteryn_protocol_oteryn::world_object::decode_use_intent_target(
        admitted.continuity.selected_capabilities.as_slice(),
        body,
    )
    .map_err(debug)?;
    let draw = |command, upper| {
        oteryn_gameplay_items::reward_bag::reward_bag_bounded_draw(
            *admitted.game_session_id.as_bytes(),
            command,
            id(71),
            0xd9,
            upper,
        )
    };
    // Require a draw that also succeeds at the old odds. The singing case then
    // fails on the old recipe instead of just relying on a statistically rare difference.
    let command_id = (1..=100_000)
        .find(|&command| draw(command, 100) == Some(0) && (draw(command, 1000) == Some(0)) == dies)
        .ok_or("deterministic birdcage draw")?;
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id,
        item_fence: admitted.item_fence,
    };
    let actor = admitted.runtime_actor.ok_or("House actor")?;
    let location = custody(h).await?;
    let use_cage = |source| owner.use_event_item(actor, command, intent.clone(), source, true);
    let disposition = use_cage(Some(ItemKey::Instance(id(71))))
        .await
        .map_err(|()| "birdcage USE unavailable")?
        .ok_or("birdcage USE unhandled")?
        .disposition;
    assert_eq!(disposition, UseDisposition::Committed);
    let stored = item(h).await?;
    if dies {
        assert_eq!(stored["definition_production_key"], "oteryn:item.tibia.i2975");
        assert_eq!(stored["state_revision"], 2);
        assert_eq!(stored["minted_transaction_id"], before["minted_transaction_id"]);
    } else {
        assert_eq!(stored, *before);
    }
    let cues: Value = sqlx::query_scalar(
        "SELECT effects->'cues' FROM game_item_consume_transform_records",
    )
    .fetch_one(&h.pool)
    .await?;
    if dies {
        assert_eq!(cues, serde_json::json!([]));
    } else {
        assert_eq!(cues[0]["effect_id"], 22);
        assert_eq!(cues.as_array().ok_or("birdcage cues")?.len(), 1);
    }
    assert_eq!(custody(h).await?, location);
    assert_eq!(receipts(h).await?, 1);
    assert_eq!(
        use_cage(None)
            .await
            .map_err(|()| "birdcage replay unavailable")?
            .ok_or("birdcage replay unhandled")?
            .disposition,
        UseDisposition::Committed
    );
    assert_eq!(item(h).await?, stored);
    assert_eq!(receipts(h).await?, 1);
    let awards: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/oops'), (SELECT count(*) FROM game_account_achievement_grant_requests g JOIN game_item_consume_transform_records r ON g.source_event_id=uuid_send(r.event_id) WHERE g.achievement_key='oteryn:achievement/oops' AND g.source_kind='oteryn:item-use')",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(awards, (i64::from(dies), i64::from(dies)));
    Ok(())
}

pub(super) async fn carpet_wire(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
    (before_ref, after_ref): (std::num::NonZeroU32, std::num::NonZeroU32),
    body: &[u8],
    expected: CarpetResult,
) -> TestResult {
    use super::scenario::{custody, item, receipts};

    let read_neighbor = || async {
        sqlx::query_scalar::<_, Value>(
            "SELECT to_jsonb(i) FROM game_item_instances i WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(id(72).as_slice())
        .fetch_one(&h.pool)
        .await
    };
    let neighbor = read_neighbor().await?;
    let before = item(h).await?;
    let original_custody = custody(h).await?;
    let command_id = admitted.continuity.next_command_id;
    let commits = expected != CarpetResult::Refused;
    let (admitted, disposition, wire, deltas) = exchange(
        owner,
        admitted,
        command_id,
        body,
        HouseExchange {
            current: Some(before_ref),
            after: (expected == CarpetResult::Folded).then_some(after_ref),
            nested: None,
            foreign_after_snapshot: None,
        },
    )
    .await?;
    assert_eq!(
        disposition,
        if commits {
            UseDisposition::Committed
        } else {
            UseDisposition::NotPossible
        }
    );
    assert_eq!(deltas, usize::from(commits));
    assert_eq!(read_neighbor().await?, neighbor);
    assert_eq!(receipts(h).await?, i64::from(commits));
    let stored = item(h).await?;
    match expected {
        CarpetResult::Refused => {
            assert_eq!(stored, before);
            assert_eq!(custody(h).await?, original_custody);
            return Ok(());
        }
        CarpetResult::Folded => {
            assert_eq!(
                stored["definition_production_key"],
                "oteryn:item.tibia.i22737"
            );
            assert_eq!(custody(h).await?, original_custody);
        }
        CarpetResult::Removed => {
            assert_eq!(stored["quantity"], 0);
            assert_eq!(stored["lifecycle"], 2);
            assert_eq!(
                stored["definition_production_key"],
                before["definition_production_key"]
            );
            assert!(
                custody(h)
                    .await?
                    .as_object()
                    .ok_or("retired custody")?
                    .values()
                    .all(Value::is_null)
            );
        }
    }
    assert_eq!(stored["state_revision"], 2);
    assert_eq!(stored["minted_transaction_id"], before["minted_transaction_id"]);
    let committed_custody = custody(h).await?;
    assert_carpet_replay(owner, h, admitted, command_id, &wire).await?;
    assert_eq!(item(h).await?, stored);
    assert_eq!(custody(h).await?, committed_custody);
    assert_eq!(receipts(h).await?, 1);
    assert_eq!(read_neighbor().await?, neighbor);
    Ok(())
}

async fn assert_carpet_replay(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
    command_id: u64,
    wire: &[u8],
) -> TestResult {
    use crate::gameplay_transport::connection::{UseCommand, UseOutcome};

    // A rebuilt handle directory can no longer resolve the original wire handle.
    // An unrelated base-map maintenance lock must not prevent reading its receipt.
    let mut maintenance = h.pool.begin().await?;
    sqlx::query("LOCK TABLE game_house_base_materializations IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *maintenance)
        .await?;
    let intent = oteryn_protocol_oteryn::world_object::decode_use_intent_target(
        admitted.continuity.selected_capabilities.as_slice(),
        wire,
    )
    .map_err(debug)?;
    let actor = admitted.runtime_actor.ok_or("House guest")?;
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id,
        item_fence: admitted.item_fence,
    };
    let replay = || owner.use_event_item(actor, command, intent.clone(), None, true);
    let result = tokio::time::timeout(std::time::Duration::from_secs(5), replay()).await;
    maintenance.rollback().await?;
    let disposition = |outcome: Result<Option<UseOutcome>, ()>| {
        outcome
            .map_err(|()| "House USE unavailable")?
            .map(|outcome| outcome.disposition)
            .ok_or("House USE must return a disposition")
    };
    assert_eq!(disposition(result?)?, UseDisposition::Committed);

    let mut exit = vec![8, 2, 18, u8::try_from(HOUSE.len())?];
    exit.extend_from_slice(HOUSE.as_bytes());
    let (outside, _) = owner
        .transfer_house(admitted, admitted.continuity.next_command_id, &exit)
        .await
        .ok_or("guest House exit outcome")?;
    assert!(outside.is_some(), "guest must cross the real House boundary");
    assert_eq!(disposition(replay().await)?, UseDisposition::StaleState);
    Ok(())
}

pub(super) async fn carpet_wire(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
    (before_ref, after_ref): (std::num::NonZeroU32, std::num::NonZeroU32),
    body: &[u8],
    expected: CarpetResult,
) -> TestResult {
    use super::scenario::{custody, item, receipts};

    let read_neighbor = || async {
        sqlx::query_scalar::<_, Value>(
            "SELECT to_jsonb(i) FROM game_item_instances i WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(id(72).as_slice())
        .fetch_one(&h.pool)
        .await
    };
    let neighbor = read_neighbor().await?;
    let before = item(h).await?;
    let original_custody = custody(h).await?;
    let command_id = admitted.continuity.next_command_id;
    let commits = expected != CarpetResult::Refused;
    let (admitted, disposition, wire, deltas) = exchange(
        owner,
        admitted,
        command_id,
        body,
        HouseExchange {
            current: Some(before_ref),
            after: (expected == CarpetResult::Folded).then_some(after_ref),
            nested: None,
            foreign_after_snapshot: None,
        },
    )
    .await?;
    assert_eq!(
        disposition,
        if commits {
            UseDisposition::Committed
        } else {
            UseDisposition::NotPossible
        }
    );
    assert_eq!(deltas, usize::from(commits));
    assert_eq!(read_neighbor().await?, neighbor);
    assert_eq!(receipts(h).await?, i64::from(commits));
    let stored = item(h).await?;
    match expected {
        CarpetResult::Refused => {
            assert_eq!(stored, before);
            assert_eq!(custody(h).await?, original_custody);
            return Ok(());
        }
        CarpetResult::Folded => {
            assert_eq!(
                stored["definition_production_key"],
                "oteryn:item.tibia.i22737"
            );
            assert_eq!(custody(h).await?, original_custody);
        }
        CarpetResult::Removed => {
            assert_eq!(stored["quantity"], 0);
            assert_eq!(stored["lifecycle"], 2);
            assert_eq!(
                stored["definition_production_key"],
                before["definition_production_key"]
            );
            assert!(
                custody(h)
                    .await?
                    .as_object()
                    .ok_or("retired custody")?
                    .values()
                    .all(Value::is_null)
            );
        }
    }
    assert_eq!(stored["state_revision"], 2);
    assert_eq!(stored["minted_transaction_id"], before["minted_transaction_id"]);
    let committed_custody = custody(h).await?;
    assert_carpet_replay(owner, h, admitted, command_id, &wire).await?;
    assert_eq!(item(h).await?, stored);
    assert_eq!(custody(h).await?, committed_custody);
    assert_eq!(receipts(h).await?, 1);
    assert_eq!(read_neighbor().await?, neighbor);
    Ok(())
}

async fn assert_carpet_replay(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
    command_id: u64,
    wire: &[u8],
) -> TestResult {
    use crate::gameplay_transport::connection::{UseCommand, UseOutcome};

    // A rebuilt handle directory can no longer resolve the original wire handle.
    // An unrelated base-map maintenance lock must not prevent reading its receipt.
    let mut maintenance = h.pool.begin().await?;
    sqlx::query("LOCK TABLE game_house_base_materializations IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *maintenance)
        .await?;
    let intent = oteryn_protocol_oteryn::world_object::decode_use_intent_target(
        admitted.continuity.selected_capabilities.as_slice(),
        wire,
    )
    .map_err(debug)?;
    let actor = admitted.runtime_actor.ok_or("House guest")?;
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id,
        item_fence: admitted.item_fence,
    };
    let replay = || owner.use_event_item(actor, command, intent.clone(), None, true);
    let result = tokio::time::timeout(std::time::Duration::from_secs(5), replay()).await;
    maintenance.rollback().await?;
    let disposition = |outcome: Result<Option<UseOutcome>, ()>| {
        outcome
            .map_err(|()| "House USE unavailable")?
            .map(|outcome| outcome.disposition)
            .ok_or("House USE must return a disposition")
    };
    assert_eq!(disposition(result?)?, UseDisposition::Committed);

    let mut exit = vec![8, 2, 18, u8::try_from(HOUSE.len())?];
    exit.extend_from_slice(HOUSE.as_bytes());
    let (outside, _) = owner
        .transfer_house(admitted, admitted.continuity.next_command_id, &exit)
        .await
        .ok_or("guest House exit outcome")?;
    assert!(outside.is_some(), "guest must cross the real House boundary");
    assert_eq!(disposition(replay().await)?, UseDisposition::StaleState);
    Ok(())
}
