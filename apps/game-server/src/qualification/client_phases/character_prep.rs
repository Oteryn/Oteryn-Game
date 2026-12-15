//! Disposable character preparation for node-boot qualification.
use super::*;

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

fn npc_fixture_tile(world: &BundleWorld, npc: &oteryn_world_bundle::npc::Npc) -> Option<TilePos> {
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
