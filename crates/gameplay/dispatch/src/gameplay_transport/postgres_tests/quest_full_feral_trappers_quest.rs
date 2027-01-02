//! Complete all three hunts and pay for each outfit piece with weekly delivery points.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    creature_death_fixtures::death,
    fixture::{Harness, debug},
    full_world_support::world_scenario,
};
use crate::gameplay_transport::{
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    task_board::TaskBoardReply,
};
use oteryn_gameplay_quests::quest::task_board;
use oteryn_protocol_oteryn::task_board as wire;
use std::time::Instant;

#[test]
fn weekly_deliveries_to_full_outfit() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    // The board and kill counter have no location gate. Use the shared world entry.
    let result = super::scenario_thread::run_with_stack("feral-trappers", 256 << 20, || {
        world_scenario!(
            "feral_trappers",
            |h,
             _request,
             seal,
             authority,
             world_id,
             native,
             world,
             cells,
             room,
             pin,
             deps,
             actor,
             session,
             owner,
             fence,
             admitted| {
                let result = Box::pin(play(&mut owner, &mut admitted, &h)).await;
                drop(owner);
                drop(authority);
                drop(seal);
                h.cleanup().await?;
                result
            }
        )
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED feral-trappers duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn board(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    id: u64,
    action: u8,
    selection: u16,
) -> TestResult<wire::full::Reply> {
    let request = wire::full::encode_request(&wire::full::Request {
        action,
        selection,
        race: String::new(),
    })
    .map_err(debug)?;
    match owner
        .task_board_wire(*admitted, id, wire::COMMAND_TYPE_TASK_BOARD, &request)
        .await
    {
        TaskBoardReply::Payload(bytes) | TaskBoardReply::Delivered(bytes) => {
            wire::full::decode_reply(&bytes).map_err(debug)
        }
        other => Err(format!("board action {action}: {other:?}").into()),
    }
}

async fn track(h: &Harness, key: &str) -> TestResult<Option<i64>> {
    Ok(
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(key)
            .fetch_optional(&h.pool)
            .await?,
    )
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let binding: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/authored-bindings/qmech-m01c-feral-trappers.json"
    ))?;
    let quest = &binding["quests"][0];
    let key = quest["quest"].as_str().ok_or("quest key")?;
    let stages = quest["stages"].as_array().ok_or("hunting programme")?;
    let route = stages[1]["trigger"]["counter"]["gate"]
        .as_str()
        .ok_or("route")?;
    let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(std::sync::Arc::new(
        task_board::extend(lowered.catalogue()).map_err(debug)?,
    ));
    owner
        .refresh_quest_session(admitted.game_session_id, true)
        .await;
    assert!(sqlx::query_scalar::<_, bool>("SELECT game_world_reset_initialize(world_id,server_artifact_digest,'taskboard-test-map',
        server_artifact_digest,client_artifact_digest,frame_binding_digest,'TIBIA_SERVER_SAVE_BERLIN_06',1)
        FROM game_content_activations WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid
        ORDER BY activation_sequence DESC LIMIT 1")
        .bind(owner.world_id.as_bytes().as_slice()).bind(owner.channel_id.as_bytes().as_slice()).fetch_one(&h.pool).await?);
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[
            1,
            wire::CAPABILITY_TASK_BOARD_V1,
            wire::full::CAPABILITY_WEEKLY_RESULTS_V1,
        ],
    )
    .ok_or("board capabilities")?;

    let offers: Vec<_> = task_board::full::SHOP_OFFERS
        .into_iter()
        .filter(|offer| offer.name.starts_with("Feral Trapper ("))
        .collect();
    assert_eq!(offers.len(), 3);
    assert_eq!(
        offers.iter().map(|offer| offer.points).collect::<Vec<_>>(),
        [100_000, 35_000, 35_000]
    );

    let started = board(owner, admitted, 88000, 5, 0).await?;
    assert_eq!((started.refusal, started.points), (0, 0));
    assert!(started.weekly.started);
    assert_eq!(track(h, route).await?, Some(1));
    let early = board(owner, admitted, 88001, 16, offers[1].id).await?;
    assert_eq!((early.refusal, early.points), (8, 0));
    let mut state = early;
    let mut id = 88001;
    let mut weeks = 0_u32;
    for (part, offer) in offers.iter().enumerate() {
        assert_eq!(usize::from(offer.addon), part);
        let gate = part * 2 + 1;
        let counter = &stages[gate]["trigger"]["counter"];
        let kills = counter["track"].as_str().ok_or("kills")?;
        let creature = counter["creature"].as_str().ok_or("creature")?;
        let goal = counter["maximum"].as_i64().ok_or("goal")?;
        let start = i64::try_from(gate)?;
        assert_eq!(goal, 25);
        assert_eq!(track(h, route).await?, Some(start));
        assert_eq!(track(h, kills).await?, None);
        for n in 1..=goal {
            id += 1;
            death(owner, admitted, creature, id).await?;
            assert_eq!(track(h, kills).await?, Some(n));
            if n == goal {
                super::creature_death_fixtures::clear_hunting_ground(&h.pool).await?;
            }
            assert_eq!(track(h, route).await?, Some(start + i64::from(n == goal)));
        }
        // Hunt credit alone never pays the shop's price.
        id += 1;
        let refused = board(owner, admitted, id, 16, offer.id).await?;
        assert_eq!((refused.refusal, refused.points), (4, state.points));
        assert_eq!(track(h, route).await?, Some(start + 1));
        let price = u64::from(offer.points);
        while state.points < price {
            if !state.weekly.started {
                let balance = state.points;
                id += 1;
                state = board(owner, admitted, id, 5, 0).await?;
                assert_eq!((state.refusal, state.points), (0, balance));
                assert!(state.weekly.started);
            }
            state = deliver_week(owner, admitted, h, state, &mut id).await?;
            weeks += 1;
        }
        let before = state.points;
        id += 1;
        state = board(owner, admitted, id, 16, offer.id).await?;
        assert_eq!((state.refusal, state.points), (0, before - price));
        assert!(state.shop.iter().any(|row| row.index == offer.id
            && row.bought
            && row.price == offer.points
            && row.primary == u32::from(offer.appearance_or_item)
            && row.addon == offer.addon));
        let after = [3, 5, 8][part];
        assert_eq!(track(h, route).await?, Some(after));
        let completed: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_character_quest_states WHERE quest_key=$1 AND completed_character_revision IS NOT NULL)",
        ).bind(key).fetch_one(&h.pool).await?;
        assert_eq!(completed, part == 2);
        id += 1;
        let replay = board(owner, admitted, id, 16, offer.id).await?;
        assert_eq!((replay.refusal, replay.points), (7, state.points));
        assert_eq!(track(h, route).await?, Some(after));
        let grants: Vec<String> = sqlx::query_scalar("SELECT r.unlock_key FROM game_account_appearance_unlock_receipts r
            JOIN game_account_appearance_unlocks u USING(account_id, unlock_key, grant_occurrence_id)
            WHERE r.source_kind='task_board' ORDER BY r.unlock_key LIMIT 4")
            .fetch_all(&h.pool).await?;
        assert_eq!(
            grants,
            offers[..=part]
                .iter()
                .map(|o| format!("oteryn:taskboard/shop/offer-{}", o.id))
                .collect::<Vec<_>>()
        );
        let awards: i64 = sqlx::query_scalar("SELECT count(*) FROM game_account_achievement_grant_requests WHERE achievement_key='oteryn:achievement/feral_trapper'")
            .fetch_one(&h.pool).await?;
        assert_eq!(awards, i64::from(part == 2));
        eprintln!(
            "week {weeks}: {} purchased for {price}, achievement grants={awards}",
            offer.name
        );
    }
    Ok(())
}

async fn deliver_week(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    mut state: wire::full::Reply,
    id: &mut u64,
) -> TestResult<wire::full::Reply> {
    let catalogue = owner
        .shared_task_board_catalogue()
        .ok_or("board catalogue")?;
    let balance = state.points;
    assert_eq!(state.weekly.deliveries.len(), 6);
    for index in 0..state.weekly.deliveries.len() {
        let delivery = &state.weekly.deliveries[index];
        let item = catalogue
            .items
            .get(&u16::try_from(delivery.item)?)
            .ok_or("delivery item")?;
        supply(h, item, delivery.required).await?;
        *id += 1;
        state = board(owner, admitted, *id, 6, u16::try_from(index)?).await?;
        assert_eq!((state.refusal, state.points), (0, balance), "{}", item.key);
        assert!(state.weekly.deliveries[index].delivered);
    }
    let pending = state.weekly.pending_points;
    // Six deliveries at 75 HTP each, doubled for the weekly streak (Fandom, Task Board).
    assert_eq!(pending, 6 * 75 * 2);
    // Advance the world calendar as in task_board/scenarios.rs. Query settles the week.
    let mut tx = h.pool.begin().await?;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
        SELECT e.world_id,e.reset_epoch+1,e.target_digest,e.map_revision,e.server_digest,e.client_digest,e.frame_digest,e.calendar,e.calendar_revision,e.activated_at+interval '7 days',to_char(game_server_save_day(e.activated_at+interval '7 days'),'YYYY-MM')
        FROM game_world_reset_active a JOIN game_world_reset_epochs e USING(world_id,reset_epoch) WHERE a.world_id=encode($1,'hex')::uuid")
        .bind(owner.world_id.as_bytes().as_slice()).execute(&mut *tx).await?;
    sqlx::query("UPDATE game_world_reset_active SET reset_epoch=reset_epoch+1 WHERE world_id=encode($1,'hex')::uuid")
        .bind(owner.world_id.as_bytes().as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    *id += 1;
    let reset = board(owner, admitted, *id, 4, 0).await?;
    assert_eq!((reset.refusal, reset.points), (0, balance + pending));
    assert_eq!(reset.period, state.period + 7);
    assert_eq!(reset.soulseals, state.soulseals + 6);
    assert!(!reset.weekly.started);
    Ok(reset)
}

// Bought elsewhere. Only the assigned items enter the character's starter backpack.
async fn supply(
    h: &Harness,
    item: &crate::durability::task_board::TaskBoardItem,
    required: u32,
) -> TestResult {
    let stack = if item.stackable { 100 } else { 1 };
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let placed = sqlx::query("WITH bag AS (
        SELECT character_id, world_id, item_instance_id FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid
    ), items AS (
        INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
        SELECT game_character_uuid_v7(),world_id,'Item',$2,$3,least($4-n,$5),1,game_character_uuid_v7()
        FROM bag, generate_series(0,$4::int-1,$5::int) n RETURNING item_instance_id
    )
    INSERT INTO game_item_container_entries(character_id,world_id,parent_item_instance_id,item_instance_id,placement_ordinal,placed_transaction_id)
    SELECT bag.character_id,bag.world_id,bag.item_instance_id,items.item_instance_id,
        (SELECT coalesce(max(placement_ordinal),0) FROM game_item_container_entries WHERE parent_item_instance_id=bag.item_instance_id) + row_number() OVER (),game_character_uuid_v7()
    FROM bag,items")
        .bind(super::fixture::id(41).as_slice()).bind(&item.key).bind(&item.revision)
        .bind(i32::try_from(required)?).bind(stack).execute(&mut *tx).await?;
    assert_eq!(
        placed.rows_affected(),
        u64::from(required.div_ceil(u32::try_from(stack)?))
    );
    tx.commit().await?;
    Ok(())
}
