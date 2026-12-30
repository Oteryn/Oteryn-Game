//! Travel to Folda and the walks between distant rooms are prepared, as is a pick.
//! All three numbered keys come from the native chests, including the optional
//! storage-room key before the bag. No prior progress or Premium is supplied.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    classic_quest_native_fixtures::use_carried_key,
    fixture::{Harness, debug, id},
    quest_catalogue_chests_fixtures::cases,
    source_map_walk_fixtures::{Place, Walk, tile, walk},
};
use crate::map::{overlay::TilePos, view::placement_of};
use oteryn_gameplay_quests::quest::authored_bindings::Trigger;
use oteryn_gameplay_quests::quest::world_callbacks::{self, Callback, Position};
use oteryn_protocol_oteryn::{world_object::UseDisposition, world_spatial::StepDirection};
use std::{collections::BTreeMap, time::Instant};

fn pos(p: Position) -> TilePos {
    tile(p.x, p.y, p.floor)
}

#[test]
fn folda_all_three_keys_and_vault_rewards() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = walk(
        "folda_all_three_keys",
        Place {
            from: tile(32025, 31560, -10),
            to: tile(32210, 31690, -4),
            start: pos(super::alawars_vault_journey_fixtures::START),
        },
        |w| Box::pin(journey(w)),
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED folda_all_three_keys duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

type Inventory = BTreeMap<(String, i32), i64>;
async fn carried(w: &Walk<'_, '_, '_, '_>) -> TestResult<Inventory> {
    let rows: Vec<(String, i32, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key, coalesce(k.key_number,0), sum(i.quantity)::bigint
         FROM game_quest_callback_carried(encode($1,'hex')::uuid, encode($2,'hex')::uuid) c
         JOIN game_item_instances i ON i.item_instance_id=c.item AND i.lifecycle=1
         LEFT JOIN game_item_keys k USING (item_instance_id)
         GROUP BY i.definition_production_key, k.key_number",
    )
    .bind(id(41).as_slice())
    .bind(w.owner.world_id.as_bytes().as_slice())
    .fetch_all(&w.h.pool)
    .await?;
    Ok(rows.into_iter().map(|(key, n, q)| ((key, n), q)).collect())
}

fn add(items: &mut Inventory, item: u16, number: i32, count: i64) {
    *items
        .entry((format!("oteryn:item.tibia.i{item}"), number))
        .or_default() += count;
}

async fn take_vault_key(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
) -> TestResult {
    use crate::gameplay_transport::{
        connection::{FreshAdmissionAuthority, UseCommand},
        item_move::{LoopMove, LoopMoveResult, LoopTarget},
        item_view::ItemKey,
    };

    let key: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(k.item_instance_id)
         FROM game_quest_callback_carried(encode($1,'hex')::uuid, encode($2,'hex')::uuid) c
         JOIN game_item_keys k ON k.item_instance_id=c.item
         JOIN game_item_instances bag
           ON bag.item_instance_id=(c.location->>'parent_item_instance_id')::uuid
         WHERE c.kind='nested' AND k.key_number=4502
           AND bag.definition_production_key='oteryn:item.tibia.i2853'",
    )
    .bind(id(41).as_slice())
    .bind(owner.world_id.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "vault key fence")?
        .ok_or("vault key fence")?;
    assert_eq!(
        owner
            .move_loop_item(
                admitted.runtime_actor.ok_or("vault key actor")?,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: 90_002,
                    item_fence: Some(fence.item_fence()),
                },
                LoopMove {
                    item: ItemKey::Instance(key.try_into().map_err(|_| "vault key identity")?),
                    count: None,
                    target: LoopTarget::MainBackpack,
                    slot: None,
                },
            )
            .await,
        LoopMoveResult::Committed,
        "the key from Alawar's bag is reachable through normal inventory custody"
    );
    Ok(())
}

fn at(c: &Callback) -> TestResult<TilePos> {
    Ok(pos(c.selector.position.ok_or("source position")?))
}

async fn journey(w: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    use UseDisposition::{Committed, NothingToUse, Rejected};
    let fence = w
        .owner
        .current_quest_fence(w.admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("Folda character")?;
    super::full_world_support::publish_pvp_field_policy(w.h, fence.runtime_scope).await?;
    assert!(w.owner.track_restored(
        w.admitted.game_session_id,
        w.admitted.runtime_actor.ok_or("Folda actor")?,
        &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
        fence,
    ));
    // As in the original journey, prepare health for the trapped Senja corridor.
    super::questpc6_fibula_route_fixtures::level(w.owner, w.admitted, 150).await?;
    let catalogue = w.owner.quest_catalogue.clone().ok_or("quest catalogue")?;
    let callbacks = world_callbacks::resolved_callbacks(&catalogue)?;
    let find = |suffix: &str| {
        callbacks
            .iter()
            .find(|c| c.key.ends_with(suffix))
            .ok_or("Alawar callback")
    };
    let approach = find("alawars-vault-folda-approach")?;
    let route = catalogue
        .authored_bindings()
        .ok_or("authored bindings")?
        .quests
        .iter()
        .find(|q| q.quest == approach.quest)
        .ok_or("Folda route")?;
    let lock = |number| -> TestResult<Position> {
        let key = route
            .stages
            .iter()
            .find_map(|stage| match &stage.trigger {
                Trigger::DoorUse { usage } if usage.key_number == number => {
                    Some(usage.native_placement_key)
                }
                _ => None,
            })
            .ok_or("native key door")?;
        let (door, ordinal) = placement_of(key).ok_or("door placement")?;
        assert_eq!(ordinal, 1, "use_carried_key targets the first object");
        Ok(Position {
            x: door.x,
            y: door.y,
            floor: door.floor,
        })
    };
    let track = &approach.storage[0].track;
    let cache = find("alawars-vault-folda-cache")?;
    let shaft = find("alawars-vault-folda-shaft")?;
    let storage = find("alawars-vault-storage-room-key")?;
    let lever = find("alawars-vault-lever")?;
    let entrance = find("alawars-vault-entrance")?;
    let exit = find("alawars-vault-exit")?;
    let witness = find("m01b/alawar-s-vault/s1/entry")?;
    let chests = cases()?;
    let chest = |suffix: &str| -> TestResult<TilePos> {
        let (x, y, z) = chests
            .iter()
            .find(|c| c.claim.ends_with(suffix))
            .ok_or("Alawar chest")?
            .position;
        Ok(tile(x, y, z))
    };
    let pick = &shaft.item_on_target.as_ref().ok_or("pick")?.item;
    w.give(pick, at(approach)?).await?;
    let mut expected = carried(w).await?;
    assert_eq!(w.track(track).await?, None);
    // The cache is already within reach, but the approach has not fired.
    assert_eq!(w.use_object(at(cache)?, 2).await?, Rejected);
    assert_eq!(w.track(track).await?, None);
    assert_eq!(carried(w).await?, expected);
    w.step(StepDirection::West).await?;
    assert_eq!(w.track(track).await?, Some(1));
    assert_eq!(w.use_object(at(cache)?, 2).await?, Committed);
    add(&mut expected, 2970, 4503, 1);
    assert_eq!(carried(w).await?, expected);
    assert_eq!(w.track(track).await?, Some(2));
    resume_previous_save(w, &approach.quest).await?;
    assert_eq!(w.use_object(at(cache)?, 2).await?, Rejected);
    assert_eq!(carried(w).await?, expected);

    // Crystal item.lua:617 and door_key.lua:163-166 locate the native locks.
    let folda = lock(4503)?;
    w.stand(tile(folda.x + 1, folda.y, folda.floor)).await?;
    use_carried_key(w.owner, w.admitted, w.h, folda, 4503).await?;
    w.step(StepDirection::West).await?;
    assert!(w.is_at(pos(folda)).await?);
    assert_eq!(w.track(track).await?, Some(3));
    let fire = at(shaft)?;
    w.stand(tile(fire.x - 1, fire.y, fire.floor)).await?;
    assert_eq!(w.use_tool(pick, fire, 0).await?, Committed);
    assert!(w.is_at(pos(shaft.teleport.ok_or("shaft landing")?)).await?);
    assert_eq!(w.track(track).await?, Some(4));
    let side = at(storage)?;
    w.stand(tile(side.x - 1, side.y - 1, side.floor)).await?;
    assert_eq!(w.use_object(side, 1).await?, Committed);
    add(&mut expected, 2970, 4501, 1);
    assert_eq!(w.track(&storage.storage[0].track).await?, Some(1));
    assert_eq!(carried(w).await?, expected);
    assert_eq!(w.use_object(side, 1).await?, Rejected);
    assert_eq!(carried(w).await?, expected);
    assert_eq!(w.track(track).await?, Some(4));

    let bag = chest(".key.id4502")?;
    w.stand(tile(bag.x + 1, bag.y, bag.floor)).await?;
    assert_eq!(w.use_object(bag, 2).await?, Committed);
    for (item, number, count) in [
        (2853, 0, 1),
        (2970, 4502, 1),
        (3031, 0, 33),
        (3147, 0, 1),
        (3298, 0, 4),
        (3384, 0, 1),
    ] {
        add(&mut expected, item, number, count);
    }
    assert_eq!(carried(w).await?, expected);
    assert_eq!(w.track(track).await?, Some(5));
    take_vault_key(w.owner, w.admitted, w.h).await?;
    let vault = lock(4502)?;
    w.stand(tile(vault.x, vault.y + 1, vault.floor)).await?;
    use_carried_key(w.owner, w.admitted, w.h, vault, 4502).await?;
    w.step(StepDirection::North).await?;
    assert!(w.is_at(pos(vault)).await?);
    assert_eq!(w.track(track).await?, Some(6));
    let arrival = pos(entrance.teleport.ok_or("arrival")?);
    let castle = pos(exit.teleport.ok_or("castle")?);
    w.step(StepDirection::North).await?;
    assert!(w.is_at(arrival).await?);
    w.step(StepDirection::North).await?;
    assert!(w.is_at(castle).await?);
    let completed = async |w: &Walk<'_, '_, '_, '_>| -> TestResult<bool> {
        let character = crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?;
        let state = w
            .owner
            .root
            .read_character_quest_state(w.owner.character, character)
            .await
            .map_err(debug)?;
        Ok(state
            .states()
            .get(&approach.quest)
            .is_some_and(|q| q.completed))
    };
    assert!(!completed(w).await?, "return before the rewards");
    let handle = pos(lever
        .passages
        .iter()
        .find(|p| Some(p.appearance) == lever.selector.appearance)
        .ok_or("lever")?
        .position);
    w.stand(tile(handle.x + 1, handle.y + 1, handle.floor))
        .await?;
    assert_eq!(w.use_object(handle, 1).await?, Committed);
    assert_eq!(w.track(&lever.storage[0].track).await?, Some(1));
    let portal = at(witness)?;
    // Open both cellar doors and step through the gap left by the lever.
    let wall = at(find("alawars-vault-cross-open-magic-wall")?)?;
    w.stand(tile(wall.x, wall.y + 3, wall.floor)).await?;
    assert_eq!(
        w.use_object(tile(wall.x, wall.y + 2, wall.floor), 1)
            .await?,
        Committed
    );
    w.step(StepDirection::North).await?;
    w.step(StepDirection::North).await?;
    w.step(StepDirection::North).await?;
    assert!(w.is_at(wall).await?);
    assert_eq!(
        w.use_object(tile(wall.x, wall.y - 1, wall.floor), 1)
            .await?,
        Committed
    );
    w.step(StepDirection::North).await?;
    w.step(StepDirection::North).await?;
    assert!(w.is_at(tile(portal.x, portal.y + 1, portal.floor)).await?);
    w.step(StepDirection::North).await?;
    assert_eq!(w.track(&witness.storage[0].track).await?, Some(1));
    w.step(StepDirection::North).await?;
    assert!(w.is_at(arrival).await?);
    for (suffix, item, count, dx) in [
        (".alawars_vault1", 3026, 3, 1),
        (".alawars_vault2", 3301, 1, -1),
    ] {
        let target = chest(suffix)?;
        w.stand(tile(
            target.x.checked_add_signed(dx).ok_or("chest approach")?,
            target.y,
            target.floor,
        ))
        .await?;
        assert_eq!(w.use_object(target, 1).await?, Committed);
        add(&mut expected, item, 0, count);
        assert_eq!(carried(w).await?, expected);
        assert_eq!(w.use_object(target, 1).await?, NothingToUse);
        assert_eq!(carried(w).await?, expected);
    }
    assert!(!completed(w).await?);
    w.stand(arrival).await?;
    w.step(StepDirection::North).await?;
    assert!(w.is_at(castle).await?);
    assert!(completed(w).await?);
    assert_eq!(carried(w).await?, expected);
    Ok(())
}

async fn resume_previous_save(w: &Walk<'_, '_, '_, '_>, quest: &str) -> TestResult {
    let pins: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/published-pins/r4_published.json"
    ))?;
    let previous = pins["rows"]
        .as_array()
        .ok_or("published pins")?
        .iter()
        .find(|row| row["kind"] == "gameplay" && row["quest"] == quest)
        .and_then(|row| row["previous"][0].as_str())
        .ok_or("previous vault definition")?;
    // Represent the same unfinished Folda cache save under the published predecessor.
    // Leave earned progress, receipt identities, inventory and session generation intact.
    let mut save = w.h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *save)
        .await?;
    for statement in [
        "UPDATE game_character_quest_states SET definition_hash=decode($1,'hex')
         WHERE character_id=encode($2,'hex')::uuid AND quest_key=$3",
        "UPDATE game_character_quest_receipts SET definition_hash=decode($1,'hex')
         WHERE character_id=encode($2,'hex')::uuid AND quest_key=$3",
    ] {
        let changed = sqlx::query(statement)
            .bind(previous)
            .bind(id(41).as_slice())
            .bind(quest)
            .execute(&mut *save)
            .await?;
        assert!(changed.rows_affected() > 0);
    }
    save.commit().await?;
    let saved: String = sqlx::query_scalar(
        "SELECT encode(definition_hash, 'hex') FROM game_character_quest_states
         WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2",
    )
    .bind(id(41).as_slice())
    .bind(quest)
    .fetch_one(&w.h.pool)
    .await?;
    assert_eq!(saved, previous);
    w.owner
        .refresh_quest_session(w.admitted.game_session_id, false)
        .await;
    Ok(())
}
