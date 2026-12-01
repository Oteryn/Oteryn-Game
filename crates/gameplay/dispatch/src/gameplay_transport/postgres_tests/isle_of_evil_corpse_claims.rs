//! Exercise ordinary native deaths and the plain Use authority on separate ground corpses.
use super::fixture::Harness;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_quests::quest::{
    isle_of_evil::{PREFIX, QUEST},
    reward_callbacks, world_callbacks::{self, Position},
};
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, UseTarget};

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
    let actor = admitted.runtime_actor.ok_or("claimant actor")?;
    let fence = owner.current_quest_fence(admitted.game_session_id).await
        .map_err(|()| "quest fence")?.ok_or("quest fence")?;
    let mission = format!("{PREFIX}mission07");
    if owner.root.read_character_backpack(owner.character, fence.character_id).await?.is_none() {
        super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    }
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
        if index == 0 {
            // Import the mission's starting state at the revision created by
            // the real death. Subsequent progression uses the journal writer.
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) SELECT character_id,$2,$3,1,character_revision FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
                .bind(fence.character_id.as_bytes().as_slice()).bind(&mission).bind(QUEST)
                .execute(&mut *tx).await?;
            tx.commit().await?;
            owner.refresh_quest_session(admitted.game_session_id, false).await;
        }
        let corpse: sqlx::types::Uuid = sqlx::query_scalar(
            "SELECT g.item_instance_id FROM game_item_ground_locations g
             JOIN game_corpse_source_races r USING(item_instance_id)
             WHERE r.race_key=$1 AND g.spatial_position=int4send($2)||int4send($3)||int2send($4)",
        ).bind(race).bind(i32::from(at.x)).bind(i32::from(at.y))
         .bind(-i16::from(at.floor)).fetch_one(&h.pool).await?;
        let intent = UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::MIN),
            use_with: None,
            use_with_map_item: None,
            use_with_position: None,
        };
        let mut delivery = if index == 0 {
            Some(super::fathers_burden_fixtures::hold_corpse_use(owner, admitted)?)
        } else {
            None
        };
        for (offset, expected) in [(1, UseDisposition::Committed), (2, UseDisposition::Rejected)] {
            let item_fence = owner.current_quest_fence(admitted.game_session_id).await
                .map_err(|()| "current claim fence")?.map(|fence| fence.item_fence());
            let result = owner.use_map_item(actor, UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: if delivery.is_some() { admitted.continuity.next_command_id } else { command_id + offset },
                item_fence,
            }, ItemKey::Instance(*corpse.as_bytes()), intent.clone()).await
                .map_err(|()| "direct corpse use")?.ok_or("bound corpse callback")?;
            assert_eq!(result.disposition, expected);
            if let Some(delivery) = delivery.take() {
                delivery.recover(owner, admitted).await?;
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
