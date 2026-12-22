//! Disposable character preparation through the node control socket.
//! Seeded rows use the disposable node's root-only control socket and then
//! re-admit to read the durable state through the ordinary player path.
use super::*;

pub(super) fn declare_seeded(row: &str, prerequisites: &str, reason: &str) {
    evidence(&format!(
        "row={row} mode=seeded prerequisites={prerequisites} reason={reason:?}"
    ));
}

pub(super) struct Seeded {
    pub(super) profile: &'static str,
    pub(super) reason: &'static str,
}

pub(super) struct DedicatedCharacter {
    accounts: [String; 1],
    characters: [[u8; 16]; 1],
}

impl DedicatedCharacter {
    pub(super) fn replace_slot(
        &self,
        scope: &SeamClients<'_>,
        index: usize,
    ) -> TestResult<(Vec<String>, Vec<[u8; 16]>)> {
        let mut accounts = scope.accounts.to_vec();
        let mut characters = scope.characters.to_vec();
        *accounts
            .get_mut(index)
            .ok_or("preparation account slot absent")? = self.accounts[0].clone();
        *characters
            .get_mut(index)
            .ok_or("preparation character slot absent")? = self.characters[0];
        Ok((accounts, characters))
    }

    pub(super) fn clients<'a>(&'a self, scope: &SeamClients<'a>) -> SeamClients<'a> {
        SeamClients {
            accounts: &self.accounts,
            characters: &self.characters,
            ..*scope
        }
    }
}

pub(super) async fn dedicated_character(
    scope: &SeamClients<'_>,
    account_env: &str,
) -> TestResult<DedicatedCharacter> {
    dedicated_named_character(scope, account_env, None).await
}

pub(super) async fn dedicated_named_character(
    scope: &SeamClients<'_>,
    account_env: &str,
    name: Option<&str>,
) -> TestResult<DedicatedCharacter> {
    let account = required(account_env)?;
    let account_id = crate::node::uuid_bytes(&account).ok_or("invalid preparation account")?;
    if scope
        .accounts
        .iter()
        .any(|existing| crate::node::uuid_bytes(existing) == Some(account_id))
    {
        return Err("preparation account overlaps a shared fixture".into());
    }
    let mut database = sqlx::PgConnection::connect(scope.url).await?;
    let rows: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(character_id) FROM game_character_roots
         WHERE account_id=$1::uuid AND world_id=encode($2,'hex')::uuid
           AND ($3::text IS NULL OR name=$3) LIMIT 2",
    )
    .bind(&account)
    .bind(scope.world.as_slice())
    .bind(name)
    .fetch_all(&mut database)
    .await?;
    database.close().await?;
    let [row] = rows.as_slice() else {
        return Err("preparation account must have exactly one character in this world".into());
    };
    Ok(DedicatedCharacter {
        accounts: [account],
        characters: [row.as_slice().try_into()?],
    })
}

pub(super) async fn grant_item(
    client: &oteryn_dev_client::DevClientSession,
    id: u32,
    count: u32,
) -> TestResult {
    grant_items(client, &[(id, count)]).await
}

pub(super) async fn grant_items(
    client: &oteryn_dev_client::DevClientSession,
    items: &[(u32, u32)],
) -> TestResult {
    let mut items = items.to_vec();
    items.sort_unstable_by_key(|&(id, _)| id);
    let selections = items
        .into_iter()
        .map(|(id, count)| format!("{id}:{count}"))
        .collect::<Vec<_>>()
        .join(",");
    request_fixture_control(
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        "--items",
        selections,
    )
    .await
    .map_err(|error| {
        // The shard log redaction drops every line containing "grant", the verdict line
        // included, so the failure carries only the node client's last stderr line.
        let last = error.rsplit(" | ").find(|line| !line.trim().is_empty());
        format!("backpack fixture items: {}", last.unwrap_or(&error))
    })?;
    Ok(())
}

/// Put one of each container Item into the backpack of a logged-out character. The control
/// socket refuses containers (`RewardIsContainer`: its mint carries no weight lookup).
pub(super) async fn seed_released_containers(
    clients: &SeamClients<'_>,
    index: usize,
    ids: &[u32],
) -> TestResult {
    wait_character_released(clients, index).await?;
    let items = provisioning::item_index()?;
    let character = clients.characters[index].as_slice();
    let world = clients.world.as_slice();
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = database.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for id in ids {
        let key = format!("oteryn:item.tibia.i{id}");
        let revision = items.revision(&key).ok_or("seeded container absent")?;
        let inserted = sqlx::query(
            "WITH minted AS (
                INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,
                    definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
                SELECT uuidv7(),world_id,'Item',$3,$4,1,1,uuidv7()
                FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid
                    AND world_id=encode($2,'hex')::uuid
                RETURNING item_instance_id
            )
            INSERT INTO game_item_container_entries(character_id,world_id,parent_item_instance_id,
                item_instance_id,placement_ordinal,placed_transaction_id)
            SELECT s.character_id,s.world_id,s.item_instance_id,minted.item_instance_id,
                COALESCE((SELECT max(e.placement_ordinal) FROM game_item_container_entries e
                    WHERE e.parent_item_instance_id=s.item_instance_id),0)+1,uuidv7()
            FROM game_item_container_slots s CROSS JOIN minted
            WHERE s.character_id=encode($1,'hex')::uuid AND s.world_id=encode($2,'hex')::uuid",
        )
        .bind(character)
        .bind(world)
        .bind(&key)
        .bind(revision)
        .execute(&mut *tx)
        .await?;
        if inserted.rows_affected() != 1 {
            return Err("seeded container needs the character's backpack".into());
        }
    }
    tx.commit().await?;
    database.close().await?;
    Ok(())
}

/// Grant declared Items to the row character, then re-admit it so that the served snapshot
/// carries them.
pub(super) async fn connect_world_with_items(
    clients: &SeamClients<'_>,
    tag: u8,
    items: &[(u32, u32)],
) -> TestResult<oteryn_dev_client::DevClientSession> {
    let mut seed = connect_world(clients, tag).await?;
    grant_items(&seed, items).await?;
    harness_support::asserted_logout(&mut seed, clients.url).await?;
    drop(seed);
    connect_world(clients, tag).await
}

pub(super) async fn grant_premium(client: &oteryn_dev_client::DevClientSession) -> TestResult {
    request_fixture_control(
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        "--profile",
        "premium".to_owned(),
    )
    .await?;
    Ok(())
}

pub(super) async fn place_released_character(
    clients: &SeamClients<'_>,
    index: usize,
    row: &str,
    at: TilePos,
    purpose: &str,
) -> TestResult {
    wait_character_released(clients, index).await?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let updated = sqlx::query(
        "UPDATE game_character_last_positions
         SET tile_x=$1, tile_y=$2, tile_floor=$3, write_sequence=write_sequence+1
         WHERE character_id=encode($4,'hex')::uuid AND world_id=encode($5,'hex')::uuid",
    )
    .bind(i32::from(at.x))
    .bind(i32::from(at.y))
    .bind(-i16::from(at.floor))
    .bind(clients.characters[index].as_slice())
    .bind(clients.world.as_slice())
    .execute(&mut db)
    .await?;
    if updated.rows_affected() != 1 {
        return Err(
            format!("{row} fixture needs a saved position for the released character").into(),
        );
    }
    evidence(&format!(
        "FIXTURE_PLACEMENT row={row} purpose={purpose} tile={at:?}"
    ));
    Ok(())
}

fn nearby_start(
    world: &BundleWorld,
    target: TilePos,
    matches: impl Fn(TilePos) -> bool,
) -> Option<TilePos> {
    for radius in (1_i16..=4).rev() {
        for (dx, dy) in (-radius..=radius).flat_map(|dx| (-radius..=radius).map(move |dy| (dx, dy)))
        {
            if dx.abs().max(dy.abs()) != radius {
                continue;
            }
            let Some((x, y)) = target
                .x
                .checked_add_signed(dx)
                .zip(target.y.checked_add_signed(dy))
            else {
                continue;
            };
            let at = TilePos {
                x,
                y,
                floor: target.floor,
            };
            if world.enterable(at) && matches(at) {
                return Some(at);
            }
        }
    }
    None
}

// Start on a real, walkable tile with at least one STEP before the goal.
pub(super) fn placement_start(
    world: &BundleWorld,
    target: TilePos,
    goal: impl Fn(TilePos) -> bool,
) -> Option<TilePos> {
    nearby_start(world, target, |at| {
        !goal(at) && route(world, at, &goal).is_some()
    })
}

pub(super) fn interaction_start(
    world: &BundleWorld,
    target: TilePos,
    range: u16,
) -> Option<TilePos> {
    placement_start(world, target, |at| {
        at.floor == target.floor
            && (1..=range).contains(&at.x.abs_diff(target.x).max(at.y.abs_diff(target.y)))
    })
}

pub(super) fn npc_fixture_tile(
    world: &BundleWorld,
    npc: &oteryn_world_bundle::npc::Npc,
) -> Option<TilePos> {
    npc.placements.iter().find_map(|p| {
        interaction_start(
            world,
            TilePos {
                x: p.x,
                y: p.y,
                floor: p.floor,
            },
            3,
        )
    })
}

pub(super) struct PositionFixture {
    row: &'static str,
    index: usize,
    origin: Option<TilePos>,
}

impl PositionFixture {
    pub(super) async fn relocate(
        &mut self,
        clients: &SeamClients<'_>,
        client: &mut oteryn_dev_client::DevClientSession,
        at: TilePos,
        purpose: &str,
    ) -> TestResult {
        let origin = tile(client.world_spatial().actor_position)?;
        full_e2ef5::player_logout(client).await?;
        self.origin.get_or_insert(origin);
        place_released_character(clients, self.index, self.row, at, purpose).await?;
        *client = connect_character(clients, 0xd5, self.index).await?;
        if tile(client.world_spatial().actor_position)? != at {
            return Err(
                format!("{} admission did not restore fixture tile {at:?}", self.row).into(),
            );
        }
        Ok(())
    }

    async fn restore(&mut self, clients: &SeamClients<'_>) -> TestResult {
        if let Some(at) = self.origin {
            place_released_character(clients, self.index, self.row, at, "restore-start").await?;
            self.origin = None;
        }
        Ok(())
    }
}

/// Reuse the saved-position fixture for journeys that need a distant production NPC.
pub(super) async fn from_npc_fixture<T>(
    clients: &SeamClients<'_>,
    fixture: &mut PositionFixture,
    key: &str,
    budget: Duration,
    run: impl AsyncFnOnce(oteryn_dev_client::DevClientSession) -> TestResult<T>,
) -> TestResult<T> {
    let row = fixture.row;
    let index = fixture.index;
    let outcome = verdict::indexed_timeout(budget, async {
        let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
        let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
        let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
        let world = load_world(
            bytes,
            &pin,
            WorldId::decode(&clients.world)?,
            ChannelId::decode(&clients.channel)?,
        )?;
        let npc = metadata
            .npcs
            .npcs
            .iter()
            .find(|npc| npc.key == key)
            .ok_or_else(|| format!("{row} fixture NPC {key} missing from compiled bundle"))?;
        let at = npc_fixture_tile(world, npc).ok_or_else(|| {
            format!("{row} fixture has no walkable start outside speech range of {key}")
        })?;
        let mut client = connect_character(clients, 0xd5, index).await?;
        fixture.relocate(clients, &mut client, at, key).await?;
        run(client).await
    })
    .await;
    fixture.restore(clients).await?;
    outcome?
}

/// Keep the restored position outside the watchdog's cancellation boundary.
pub(super) async fn indexed_with_position_restore(
    row: &'static str,
    clients: &SeamClients<'_>,
    index: usize,
    run: impl AsyncFnOnce(&mut PositionFixture),
) -> TestResult {
    let mut fixture = PositionFixture {
        row,
        index,
        origin: None,
    };
    verdict::indexed(row, async {
        run(&mut fixture).await;
        release_row_characters(clients).await
    })
    .await;
    fixture.restore(clients).await
}

pub(super) fn spawn_start(
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    key: &str,
    eligible: impl Fn(TilePos) -> bool,
) -> Option<TilePos> {
    let creature = spawns.creatures.iter().position(|entry| entry.key == key)?;
    spawns
        .sources
        .iter()
        .flat_map(|source| {
            source
                .points
                .iter()
                .filter(|point| point.creature as usize == creature)
                .map(|point| TilePos {
                    x: point.x,
                    y: point.y,
                    floor: source.floor,
                })
        })
        .filter(|spawn| eligible(*spawn))
        .find_map(|spawn| {
            character_prep::placement_start(world, spawn, |at| {
                at.floor == spawn.floor
                    && at.x.abs_diff(spawn.x).max(at.y.abs_diff(spawn.y)) == 1
                    && world
                        .base()
                        .tile(at.x, at.y, at.floor)
                        .is_some_and(|tile| !tile.protection_zone())
            })
        })
}

pub(super) fn item_id(key: &str) -> TestResult<u32> {
    Ok(key
        .strip_prefix("oteryn:item.tibia.i")
        .ok_or("seeded item has no numeric Tibia id")?
        .parse()?)
}
