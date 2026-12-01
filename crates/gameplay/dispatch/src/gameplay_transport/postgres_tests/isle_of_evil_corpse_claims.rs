//! Exercise ordinary native deaths and wire USE on separate ground corpses.
use super::fixture::Harness;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_gameplay_quests::quest::{
    isle_of_evil::{PREFIX, QUEST},
    reward_callbacks, world_callbacks::{self, Position},
};
use oteryn_protocol_oteryn::world_object::{UseDisposition, decode_use_result};

pub(super) const NAME: &str = "qengine-rewards-isle-of-evil";

#[test]
fn isle_of_evil_native_corpse_use_claims_once_and_advances_on_sixth() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(NAME, || {
        let entry = world_callbacks::load()?.into_iter()
            .find(|callback| callback.key.ends_with("/isle-of-evil-upper-teleport"))
            .and_then(|callback| callback.selector.position).ok_or("upper island entry")?;
        super::quest_world_callbacks_fixtures::scenario(NAME, entry, false)
    })
}

pub(super) fn cells(entry: Position) -> [Position; 6] {
    let x = entry.x - 1;
    let y = entry.y;
    // Adjacent fixture cells keep six corpses simultaneously reachable.
    [
        Position { x: x - 1, y: y - 1, ..entry },
        Position { x, y: y - 1, ..entry },
        Position { x: x + 1, y: y - 1, ..entry },
        Position { x: x - 1, y: y + 1, ..entry },
        Position { x, y: y + 1, ..entry },
        Position { x: x + 1, y: y + 1, ..entry },
    ]
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    entry: Position,
) -> TestResult {
    let fence = owner.current_quest_fence(admitted.game_session_id).await
        .map_err(|()| "quest fence")?.ok_or("quest fence")?;
    let mission = format!("{PREFIX}mission07");
    sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) SELECT character_id,$2,$3,1,character_revision FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(fence.character_id.as_bytes().as_slice()).bind(&mission).bind(QUEST)
        .execute(&h.pool).await?;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    let callbacks = reward_callbacks::load()?;
    let claims: Vec<_> = callbacks.iter().filter(|callback| {
        callback.quest == QUEST && callback.direct_corpse_use() && !callback.key.ends_with("-last")
    }).collect();
    assert_eq!(claims.len(), cells(entry).len());
    for (index, (callback, at)) in claims.into_iter().zip(cells(entry)).enumerate() {
        let race = callback.creature_target.as_deref().ok_or("native race")?;
        let command_id = 20_000 + u64::try_from(index)? * 10;
        super::questpc7_goblin_fixtures::stalker_death(owner, admitted, race, at, command_id).await?;
        let corpse = owner.runtime.lock().await.visible_corpses().into_iter()
            .find(|corpse| corpse.position == super::quest_world_callbacks_fixtures::local(at))
            .ok_or("fresh corpse on its death tile")?;
        if index == 0 {
            let coin = super::fixture::id(126);
            let mut transaction = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *transaction).await?;
            sqlx::raw_sql(sqlx::AssertSqlSafe(crate::durability::item_fee_burn::test_support::item(
                126, "oteryn:item.tibia.i3031", "definition-r1", 1,
            ))).execute(&mut *transaction).await?;
            sqlx::query("INSERT INTO game_item_corpse_container_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id)
                SELECT encode($1,'hex')::uuid,world_id,item_instance_id,
                    (SELECT coalesce(max(placement_ordinal),0)+1 FROM game_item_corpse_container_entries WHERE parent_item_instance_id=i.item_instance_id),
                    encode($1,'hex')::uuid
                FROM game_item_instances i WHERE item_instance_id=encode($2,'hex')::uuid")
                .bind(coin.as_slice()).bind(corpse.item.item_instance_id.as_slice())
                .execute(&mut *transaction).await?;
            transaction.commit().await?;
        }
        for action in ["claim quest evidence", "open ordinary corpse loot"] {
            let id = admitted.continuity.next_command_id;
            let (result, _) = super::quest_world_callbacks_fixtures::wire_corpse_use(
                owner, admitted, id, corpse.identity,
            ).await?;
            assert_eq!(decode_use_result(&result).map_err(super::fixture::debug)?, UseDisposition::Committed, "{action}");
        }
        let current: i64 = sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2")
            .bind(fence.character_id.as_bytes().as_slice()).bind(&mission).fetch_one(&h.pool).await?;
        assert_eq!(current, if index + 1 == cells(entry).len() { 2 } else { 1 });
    }
    let mints: i64 = sqlx::query_scalar("SELECT count(*) FROM game_quest_reward_sources WHERE character_id=encode($1,'hex')::uuid AND plan->'fresh_corpse'='true' AND mint_transaction_id IS NOT NULL")
        .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(usize::try_from(mints)?, cells(entry).len());
    Ok(())
}
