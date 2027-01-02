//! The stage of one quest case: a clean character with declared progress and items beside the
//! object, the action of a real session, and what the server stored. A36 and A37 share it.
use super::*;
use creature_sweep::clear_creatures;
use full_row_m08::Object;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::{
    world_map::MapOrigin,
    world_object::{MapUseTarget, UseIntent, UseTarget, encode_item_use_intent},
};

/// One progress value that the fixture writes before the case.
pub(in super::super) struct Progress {
    pub(in super::super) quest: String,
    pub(in super::super) track: String,
    pub(in super::super) value: i64,
}

pub(in super::super) struct Scene<'a, 'b> {
    pub(in super::super) clients: &'a SeamClients<'b>,
    pub(in super::super) world: &'static BundleWorld,
    pub(in super::super) row: &'static str,
}

/// What the character owns in the database and in its bags.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in super::super) struct Holdings {
    pub(in super::super) tracks: BTreeMap<String, i64>,
    pub(in super::super) items: BTreeMap<u32, u64>,
    pub(in super::super) experience: i64,
    /// Outfits and mounts that a quest unlocked for the account.
    pub(in super::super) looks: i64,
}

pub(in super::super) fn load(clients: &SeamClients<'_>) -> TestResult<&'static BundleWorld> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )
}

/// The object of a Crystal map position in the served world: its item id, and its action and
/// unique id where the served world has them.
pub(in super::super) fn find(
    world: &BundleWorld,
    at: TilePos,
    [id, action, unique]: [u16; 3],
) -> TestResult<Object> {
    let cell = world
        .base()
        .tile(at.x, at.y, at.floor)
        .ok_or_else(|| format!("expected a served tile at {at:?}, seen none"))?;
    let stack: Vec<(u8, u16)> = (0..=u8::MAX)
        .filter_map(|ordinal| cell.appearance(ordinal).map(|id| (ordinal, id)))
        .collect();
    let rank = |ordinal: u8| {
        let named = crate::map::view::placement_key(at, ordinal)
            .and_then(|key| world.facts().action_at(key))
            .is_some_and(|seen| action != 0 && seen == action);
        let single = cell
            .unique(ordinal)
            .is_some_and(|seen| unique != 0 && seen.unique == unique);
        u8::from(named) + u8::from(single)
    };
    stack
        .iter()
        .filter(|entry| entry.1 == id)
        .max_by_key(|entry| (rank(entry.0), std::cmp::Reverse(entry.0)))
        .map(|&(ordinal, appearance)| Object {
            at,
            ordinal,
            appearance,
        })
        .ok_or_else(|| {
            format!("expected item {id} at {at:?}, the served tile has {stack:?}").into()
        })
}

fn beside(at: TilePos, target: TilePos, step: bool) -> bool {
    let (dx, dy) = (at.x.abs_diff(target.x), at.y.abs_diff(target.y));
    at.floor == target.floor && if step { dx + dy == 1 } else { dx.max(dy) == 1 }
}

fn safe(world: &BundleWorld, at: TilePos) -> bool {
    full_row_a19::plain(world, at)
        && world.facts().house_id(at).is_none()
        && world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|tile| tile.walkable() && !tile.no_logout())
}

/// Where the character logs in: next to the object, or else the nearest tile with a way to it.
pub(in super::super) fn approach(
    world: &BundleWorld,
    target: TilePos,
    step: bool,
) -> TestResult<TilePos> {
    character_prep::nearby_start(world, target, |at| {
        safe(world, at) && beside(at, target, step)
    })
    .or_else(|| {
        character_prep::nearby_start(world, target, |at| {
            safe(world, at) && route(world, at, |goal| beside(goal, target, step)).is_some()
        })
    })
    .ok_or_else(|| format!("PREREQUISITE no tile to log in on with a way to {target:?}").into())
}

/// The item ids that this client sees on one tile, ground first.
pub(in super::super) fn shown(client: &mut DevClientSession, at: TilePos) -> Option<Vec<u16>> {
    client
        .session_mut()
        .world_map_snapshot()?
        .tiles
        .iter()
        .find(|cell| tile(cell.position).ok() == Some(at))
        .map(|cell| cell.items.iter().map(|item| item.appearance_id).collect())
}

fn pose(client: &mut DevClientSession, object: Object) -> Option<(u64, u16)> {
    client
        .session_mut()
        .world_map_snapshot()?
        .tiles
        .iter()
        .find(|cell| tile(cell.position).ok() == Some(object.at))?
        .items
        .iter()
        .find_map(|item| match item.origin {
            MapOrigin::BaseOrdinal {
                ordinal,
                object_revision,
            } if ordinal == object.ordinal => Some((object_revision, item.appearance_id)),
            _ => None,
        })
}

/// Waits until the object looks as on the map: an earlier case can have changed it for a time.
pub(in super::super) async fn await_object(
    client: &mut DevClientSession,
    object: Object,
) -> TestResult<u64> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(45);
    loop {
        let seen = pose(client, object);
        if let Some((revision, id)) = seen
            && id == object.appearance
        {
            return Ok(revision);
        }
        if tokio::time::Instant::now() >= deadline {
            let stack = shown(client, object.at);
            return Err(format!(
                "expected {object:?} in its map state within 45 s, seen {seen:?} on {stack:?}"
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(250)).await?;
    }
}

/// Uses the object, or a carried item with it. A refusal detail counts as a text of `seen`.
pub(in super::super) async fn use_object(
    client: &mut DevClientSession,
    world: &BundleWorld,
    object: Object,
    tool: u32,
    seen: &mut seen::Seen,
) -> TestResult<String> {
    let revision = await_object(client, object).await?;
    let target = full_row_m08::target(world, object, revision)?;
    let (target, use_with_map_item) = if tool == 0 {
        (UseTarget::WorldObject(target), None)
    } else {
        (
            UseTarget::Item(full_row_w19b::handle(client, tool)?),
            Some(MapUseTarget::Object(target)),
        )
    };
    let payload = encode_item_use_intent(&UseIntent {
        target,
        use_with: None,
        use_with_map_item,
        use_with_position: None,
    })
    .map_err(|error| format!("use intent {error:?}"))?;
    let answer = character_prep::use_payload_unless_busy(client, &payload).await?;
    if let Ok((_, Some(detail))) =
        oteryn_protocol_oteryn::refusal_detail::split_refusal_detail(&answer.payload)
    {
        seen.answered(detail.reference_message());
    }
    Ok(format!("{:?}", answer.status))
}

/// Steps from a neighbouring tile onto `to`.
pub(in super::super) async fn step_onto(
    client: &mut DevClientSession,
    to: TilePos,
) -> TestResult<String> {
    let from = tile(client.world_spatial().actor_position)?;
    let direction = if from.x < to.x {
        StepDirection::East
    } else if from.x > to.x {
        StepDirection::West
    } else if from.y < to.y {
        StepDirection::South
    } else {
        StepDirection::North
    };
    let answer = client.step_retrying(direction).await?;
    Ok(format!("{:?}", answer.disposition))
}

pub(in super::super) fn carried(client: &DevClientSession) -> TestResult<BTreeMap<u32, u64>> {
    let bags = client
        .inventory()
        .ok_or("expected an inventory, seen none")?;
    let mut counts = BTreeMap::new();
    for item in bags
        .entries
        .iter()
        .chain(bags.equipment.iter().map(|slot| &slot.item))
    {
        *counts.entry(item.item_definition_ref.get()).or_default() += u64::from(item.count.get());
    }
    Ok(counts)
}

impl Scene<'_, '_> {
    /// Gives the released character exactly this progress and empty bags.
    pub(in super::super) async fn reset(&self, index: usize, seeds: &[Progress]) -> TestResult {
        wait_character_released(self.clients, index).await?;
        let character = self.clients.characters[index].as_slice();
        let mut db = sqlx::PgConnection::connect(self.clients.url).await?;
        let mut tx = db.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        for statement in [
            "DELETE FROM game_character_quest_receipts WHERE character_id=encode($1,'hex')::uuid",
            "DELETE FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid",
            "DELETE FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid",
            "DELETE FROM game_reward_claims WHERE character_id=encode($1,'hex')::uuid",
            "DELETE FROM game_account_appearance_unlocks u USING game_account_appearance_unlock_receipts r
             WHERE u.grant_occurrence_id=r.grant_occurrence_id AND u.account_id=r.account_id
                 AND u.unlock_key=r.unlock_key AND r.source_kind='quest'
                 AND r.account_id=(SELECT account_id FROM game_character_roots
                     WHERE character_id=encode($1,'hex')::uuid)",
            "DELETE FROM game_account_appearance_unlock_receipts
             WHERE source_kind='quest' AND account_id=(SELECT account_id FROM game_character_roots
                 WHERE character_id=encode($1,'hex')::uuid)",
            "WITH cleared AS (
                DELETE FROM game_item_container_entries e USING game_item_instances i
                WHERE e.item_instance_id=i.item_instance_id
                    AND e.character_id=encode($1,'hex')::uuid
                RETURNING e.item_instance_id)
             DELETE FROM game_item_instances USING cleared
             WHERE game_item_instances.item_instance_id=cleared.item_instance_id",
        ] {
            sqlx::query(statement)
                .bind(character)
                .execute(&mut *tx)
                .await?;
        }
        for seed in seeds {
            quest_sweep::write_track(
                &mut tx,
                character,
                &quest_sweep::SeedRow {
                    quest: seed.quest.clone(),
                    track: seed.track.clone(),
                    value: seed.value,
                },
            )
            .await
            .map_err(|error| format!("PREREQUISITE progress {}: {error}", seed.track))?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Logs the character in at `start` with `items`. The stock needs a session of its own.
    pub(in super::super) async fn enter(
        &self,
        index: usize,
        start: TilePos,
        items: &[(u32, u32)],
    ) -> TestResult<DevClientSession> {
        let tag = 0xa0 + u8::try_from(index)?;
        if !items.is_empty() {
            let mut stock = connect_character(self.clients, tag, index).await?;
            let given = character_prep::grant_items(&stock, items).await;
            harness_support::seed_logout(&mut stock).await?;
            given.map_err(|error| format!("PREREQUISITE items {items:?}: {error}"))?;
        }
        character_prep::place_released_character(
            self.clients,
            index,
            self.row,
            start,
            "beside-the-quest-object",
        )
        .await?;
        connect_character(self.clients, tag, index).await
    }

    /// Walks the last part of the approach when the login tile is not next to the object.
    pub(in super::super) async fn come_beside(
        &self,
        client: &mut DevClientSession,
        target: TilePos,
        step: bool,
    ) -> TestResult<TilePos> {
        let from = tile(client.world_spatial().actor_position)?;
        if !beside(from, target, step) {
            let path = route(self.world, from, |at| beside(at, target, step))
                .ok_or_else(|| format!("PREREQUISITE no way from {from:?} to {target:?}"))?;
            walk(client, self.world, &path).await?;
        }
        let here = tile(client.world_spatial().actor_position)?;
        if !beside(here, target, step) {
            return Err(format!("PREREQUISITE expected beside {target:?}, seen {here:?}").into());
        }
        Ok(here)
    }

    /// Ends the session, also from a tile that allows no logout or next to a called creature.
    pub(in super::super) async fn leave(&self, client: &mut DevClientSession) -> TestResult {
        clear_creatures(client).await.ok();
        let allowed = |at: TilePos| {
            self.world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|tile| !tile.no_logout())
        };
        let at = tile(client.world_spatial().actor_position)?;
        if !allowed(at)
            && let Some(path) = route(self.world, at, allowed)
        {
            walk(client, self.world, &path).await?;
        }
        harness_support::seed_logout(client).await
    }

    pub(in super::super) async fn tracks(&self, index: usize) -> TestResult<BTreeMap<String, i64>> {
        let mut db = sqlx::PgConnection::connect(self.clients.url).await?;
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT track_key,value FROM game_character_quest_tracks
             WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(self.clients.characters[index].as_slice())
        .fetch_all(&mut db)
        .await?;
        Ok(rows.into_iter().collect())
    }

    pub(in super::super) async fn holdings(
        &self,
        client: &DevClientSession,
        index: usize,
    ) -> TestResult<Holdings> {
        let character = self.clients.characters[index].as_slice();
        let mut db = sqlx::PgConnection::connect(self.clients.url).await?;
        let experience: Option<i64> = sqlx::query_scalar(
            "SELECT total_experience::bigint FROM game_character_progression_state
             WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(character)
        .fetch_optional(&mut db)
        .await?;
        let looks: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_appearance_unlock_receipts
             WHERE source_kind='quest' AND account_id=(SELECT account_id FROM game_character_roots
                 WHERE character_id=encode($1,'hex')::uuid)",
        )
        .bind(character)
        .fetch_one(&mut db)
        .await?;
        Ok(Holdings {
            tracks: self.tracks(index).await?,
            items: carried(client)?,
            experience: experience.unwrap_or_default(),
            looks,
        })
    }
}
