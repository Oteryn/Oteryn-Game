//! Isle of Evil: ordinary native deaths and the plain Use authority on separate ground corpses.
use super::fixture::Harness;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_quests::quest::{
    isle_of_evil::{PREFIX, QUEST},
    reward_callbacks, world_callbacks::Position,
};
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, UseTarget};

pub(super) const NAME: &str = "qengine-rewards-isle-of-evil";
const CLAIM_FACTS: &str = "SELECT jsonb_build_object( 'item',(SELECT to_jsonb(i) FROM game_item_instances i WHERE i.item_instance_id=encode($1,'hex')::uuid), 'mint',(SELECT jsonb_build_array(m.loot_purpose_key,m.draw_ordinal,m.loot_table_family,m.loot_table_production_key,m.materialized_at,m.death_scope_kind,m.death_scope_ownership_generation::text) FROM game_item_mint_receipts m WHERE m.item_instance_id=encode($1,'hex')::uuid), 'race',(SELECT to_jsonb(p) FROM game_corpse_source_races p WHERE p.item_instance_id=encode($1,'hex')::uuid), 'now',floor(extract(epoch FROM clock_timestamp())*1000)::bigint, 'deadline',game_corpse_retirement_deadline(encode($1,'hex')::uuid), 'schedules',(SELECT jsonb_agg(jsonb_build_array(s.source_stage,s.expires_at_unix_ms)) FROM game_spell_field_temporal_schedules s WHERE s.item_instance_id=encode($1,'hex')::uuid), 'tile',(SELECT jsonb_agg(jsonb_build_array(i.definition_production_key,g.stack_ordinal::text,g.runtime_scope_ownership_generation::text,g.map_revision,g.content_revision,encode(g.native_room_placement_context,'hex'))) FROM game_item_ground_locations b JOIN game_item_ground_locations g ON g.world_id=b.world_id AND g.spatial_position=b.spatial_position JOIN game_item_instances i ON i.item_instance_id=g.item_instance_id WHERE b.item_instance_id=encode($1,'hex')::uuid), 'tracks',(SELECT jsonb_object_agg(t.track_key,t.value) FROM game_character_quest_tracks t WHERE t.quest_key=$2), 'backpack',(SELECT jsonb_agg(e.n) FROM (SELECT count(*) n FROM game_item_container_entries GROUP BY parent_item_instance_id) e))";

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
    let actor = admitted.runtime_actor.ok_or("claimant actor")?;
    let fence = owner.current_quest_fence(admitted.game_session_id).await
        .map_err(|()| "quest fence")?.ok_or("quest fence")?;
    let mission = format!("{PREFIX}mission07");
    // A seeded track has no receipt, so the track guard must be off; the root moves to 2 first.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    sqlx::query(include_str!(
        "../../../../../../../apps/game-server/tests/support/advanced_character_fixture.sql"
    ))
    .bind(fence.character_id.as_bytes().as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) SELECT character_id,$2,$3,1,character_revision FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(fence.character_id.as_bytes().as_slice()).bind(&mission).bind(QUEST)
        .execute(&mut *tx).await?;
    tx.commit().await?;
    // The seed wrote behind the live session's quest state; read it again.
    owner
        .refresh_quest_session(admitted.game_session_id, true)
        .await;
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
        // These bodies hold no items, so the map shows the Ground item itself.
        let body = owner.active_generation.and_then(|generation| generation.native_gameplay())
            .ok_or("native generation")?.reward_table().row(race)
            .map_err(super::fixture::debug)?.corpse_item.clone().ok_or("race corpse")?;
        let corpse: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(i.item_instance_id) FROM game_item_mint_receipts r JOIN game_item_instances i USING(item_instance_id) JOIN game_item_ground_locations g USING(item_instance_id) WHERE r.loot_purpose_key='CORPSE_MATERIALIZATION' AND i.definition_production_key=$1")
            .bind(&body.production_key).fetch_one(&h.pool).await?;
        let corpse: [u8; 16] = corpse.try_into().map_err(|_| "corpse id")?;
        let item_fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "corpse fence")?
            .ok_or("corpse fence")?
            .item_fence();
        let ground = owner
            .root
            .read_ground_action_source(owner.character, item_fence, corpse)
            .await?
            .ok_or("fresh corpse on the Ground")?;
        // A death corpse stores the runtime floor; `corpse_action_cell` reads that
        // convention, `position()` reads the loop-custody (map floor) one.
        let map_digest = owner
            .runtime
            .lock()
            .await
            .content_pin()
            .map_revision_digest();
        let cell = ground
            .corpse_action_cell(&map_digest)
            .map_err(super::fixture::debug)?;
        let tile = super::quest_world_callbacks_fixtures::local(at);
        assert_eq!(
            (cell.x, cell.y, cell.z),
            (tile.x, tile.y, i32::from(tile.floor)),
            "fresh corpse on its death tile"
        );
        let intent = UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::MIN),
            use_with: None,
            use_with_map_item: None,
            use_with_position: None,
        };
        for (offset, expected) in [(1, UseDisposition::Committed), (2, UseDisposition::Rejected)] {
            let item_fence = owner.current_quest_fence(admitted.game_session_id).await
                .map_err(|()| "current claim fence")?.map(|fence| fence.item_fence());
            let result = owner.use_map_item(actor, *admitted, UseCommand {
                game_session_id: admitted.game_session_id, command_id: command_id + offset, item_fence,
            }, ItemKey::Instance(corpse), intent.clone()).await
                .map_err(|()| "direct corpse use")?.ok_or("bound corpse callback")?;
            if result.disposition != expected {
                // A refused claim names no reason; print what each refusal reads.
                let (dead, idle) = {
                    let runtime = owner.runtime.lock().await;
                    let states = owner.states.spell_states.lock().await;
                    (states.is_dead(actor), states.spell_idle(&runtime, actor, admitted.game_session_id))
                };
                let facts: serde_json::Value = sqlx::query_scalar(CLAIM_FACTS)
                    .bind(corpse.as_slice()).bind(QUEST).fetch_one(&h.pool).await?;
                return Err(format!(
                    "{} claim {offset}: {:?} instead of {expected:?}; dead={dead} idle={idle} ground={ground:?} facts={facts}",
                    callback.key, result.disposition,
                ).into());
            }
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
