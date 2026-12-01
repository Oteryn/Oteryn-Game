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

// Start outside speaking range so the journey still has to walk to the real NPC.
fn npc_fixture_tile(world: &BundleWorld, npc: &oteryn_world_bundle::npc::Npc) -> Option<TilePos> {
    for p in &npc.placements {
        for dx in -4_i16..=4 {
            for dy in -4_i16..=4 {
                if dx.abs().max(dy.abs()) != 4 {
                    continue;
                }
                let Some((x, y)) = p.x.checked_add_signed(dx).zip(p.y.checked_add_signed(dy))
                else {
                    continue;
                };
                let at = TilePos {
                    x,
                    y,
                    floor: p.floor,
                };
                if world.enterable(at)
                    && route(world, at, |near| {
                        near.floor == p.floor
                            && (1..=3).contains(&near.x.abs_diff(p.x).max(near.y.abs_diff(p.y)))
                    })
                    .is_some()
                {
                    return Some(at);
                }
            }
        }
    }
    None
}

pub(super) struct PositionFixture {
    row: &'static str,
    index: usize,
    origin: Option<TilePos>,
}

impl PositionFixture {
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
        let origin = tile(client.world_spatial().actor_position)?;
        full_e2ef5::player_logout(&mut client).await?;
        drop(client);
        fixture.origin = Some(origin);
        place_released_character(clients, index, row, at, key).await?;
        let client = connect_character(clients, 0xd5, index).await?;
        if tile(client.world_spatial().actor_position)? != at {
            return Err(format!("{row} admission did not restore fixture tile {at:?}").into());
        }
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
