//! Exercise ordinary native deaths and the plain Use authority on separate ground corpses.
use super::fixture::Harness;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_quests::quest::{
    isle_of_evil::{PREFIX, QUEST},
    reward_callbacks,
    world_callbacks::Position,
};
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, UseTarget};

pub(super) const NAME: &str = "qengine-rewards-isle-of-evil";

pub(super) fn cells(entry: Position) -> [Position; 6] {
    let x = entry.x - 1;
    let y = entry.y;
    // Adjacent fixture cells keep six corpses simultaneously reachable.
    [
        Position {
            x: x - 1,
            y: y - 1,
            ..entry
        },
        Position {
            x,
            y: y - 1,
            ..entry
        },
        Position {
            x: x + 1,
            y: y - 1,
            ..entry
        },
        Position {
            x: x - 1,
            y: y + 1,
            ..entry
        },
        Position {
            x,
            y: y + 1,
            ..entry
        },
        Position {
            x: x + 1,
            y: y + 1,
            ..entry
        },
    ]
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    entry: Position,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("claimant actor")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence")?;
    let mission = format!("{PREFIX}mission07");
    sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) SELECT character_id,$2,$3,1,character_revision FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(fence.character_id.as_bytes().as_slice()).bind(&mission).bind(QUEST)
        .execute(&h.pool).await?;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    let callbacks = reward_callbacks::load()?;
    let claims: Vec<_> = callbacks
        .iter()
        .filter(|callback| {
            callback.quest == QUEST
                && callback.direct_corpse_use()
                && !callback.key.ends_with("-last")
        })
        .collect();
    assert_eq!(claims.len(), cells(entry).len());
    for (index, (callback, at)) in claims.into_iter().zip(cells(entry)).enumerate() {
        let race = callback.creature_target.as_deref().ok_or("native race")?;
        let command_id = 20_000 + u64::try_from(index)? * 10;
        super::questpc7_goblin_fixtures::stalker_death(owner, admitted, race, at, command_id)
            .await?;
        let corpse = owner
            .runtime
            .lock()
            .await
            .visible_corpses()
            .into_iter()
            .find(|corpse| corpse.position == super::quest_world_callbacks_fixtures::local(at))
            .ok_or("fresh corpse on its death tile")?;
        let intent = UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::MIN),
            use_with: None,
            use_with_map_item: None,
            use_with_position: None,
        };
        for (offset, expected) in [
            (1, UseDisposition::Committed),
            (2, UseDisposition::Rejected),
        ] {
            let item_fence = owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(|()| "current claim fence")?
                .map(|fence| fence.item_fence());
            let result = owner
                .use_map_item(
                    actor,
                    UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id: command_id + offset,
                        item_fence,
                    },
                    ItemKey::Entity(corpse.identity),
                    intent.clone(),
                )
                .await
                .map_err(|()| "direct corpse use")?
                .ok_or("bound corpse callback")?;
            assert_eq!(result.disposition, expected);
        }
        let current: i64 = sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2")
            .bind(fence.character_id.as_bytes().as_slice()).bind(&mission).fetch_one(&h.pool).await?;
        assert_eq!(
            current,
            if index + 1 == cells(entry).len() {
                2
            } else {
                1
            }
        );
    }
    let mints: i64 = sqlx::query_scalar("SELECT count(*) FROM game_quest_reward_sources WHERE character_id=encode($1,'hex')::uuid AND plan->'fresh_corpse'='true' AND mint_transaction_id IS NOT NULL")
        .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(usize::try_from(mints)?, cells(entry).len());
    Ok(())
}
