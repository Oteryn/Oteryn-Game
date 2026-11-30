//! Disposable character preparation through the node control socket.
//! Seeded rows use the disposable node's root-only control socket and then
//! re-admit to read the durable state through the ordinary player path.
use super::*;

/// Fixture placement for an explicitly released character in the disposable world.
pub(super) async fn place_released_character(
    clients: &SeamClients<'_>,
    index: usize,
    at: TilePos,
) -> TestResult<bool> {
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
    Ok(updated.rows_affected() == 1)
}

pub(super) fn declare_seeded(row: &str, prerequisites: &str, reason: &str) {
    evidence(&format!(
        "row={row} mode=seeded prerequisites={prerequisites} reason={reason:?}"
    ));
}

pub(super) struct Seeded {
    pub(super) profile: &'static str,
    pub(super) reason: &'static str,
}

impl Seeded {
    pub(super) async fn connect(
        &self,
        clients: &SeamClients<'_>,
        tag: u8,
        index: usize,
    ) -> TestResult<oteryn_dev_client::DevClientSession> {
        self.connect_at(clients, tag, index, "NODE_BOOT_CONTROL_SOCKET")
            .await
    }

    pub(super) async fn connect_at(
        &self,
        clients: &SeamClients<'_>,
        tag: u8,
        index: usize,
        socket_env: &str,
    ) -> TestResult<oteryn_dev_client::DevClientSession> {
        evidence(&format!(
            "character_preparation mode=Seeded profile={} reason={:?}",
            self.profile, self.reason
        ));
        let mut client = connect_character(clients, tag, index).await?;
        let session = client.join_snapshot().game_session_id;
        request_fixture_control_at(
            socket_env,
            uuid_text(session.as_bytes()),
            "--profile",
            self.profile.to_owned(),
        )
        .await
        .map_err(|error| format!("character preparation {} refused: {error}", self.profile))?;
        if let Some((dx, dy)) = match self.profile {
            "f5-c17a" => Some((-1, -1)),
            "f5-c17c" => Some((0, -1)),
            "f5-c13" => Some((1, -1)),
            "f5-c18a" => Some((-1, 1)),
            "f5-c17d" => Some((1, 1)),
            _ => None,
        } {
            let world = full_e2ef7::qualification_world(clients)?;
            let from = tile(client.world_spatial().actor_position)?;
            let basis = spatial_basis::current(&mut client)?;
            let path = route(world, from, |at| {
                at.floor == TOWN.floor
                    && at.x.abs_diff(TOWN.x).max(at.y.abs_diff(TOWN.y)) <= 12
                    && at.x.abs_diff(TOWN.x).max(at.y.abs_diff(TOWN.y)) >= 4
                    && (i32::from(at.x) - i32::from(TOWN.x)).signum() == dx
                    && (i32::from(at.y) - i32::from(TOWN.y)).signum() == dy
                    && world
                        .base()
                        .tile(at.x, at.y, at.floor)
                        .is_some_and(|tile| tile.protection_zone())
                    && client.world_entities().is_some_and(|view| {
                        view.iter()
                            .all(|actor| actor.position != basis.position(at))
                    })
            });
            if let Some(path) = path {
                walk(&mut client, world, &path).await?;
            } else {
                evidence(&format!(
                    "character_preparation profile={} no reachable protected staging tile from={from:?}",
                    self.profile
                ));
            }
        }
        let (result, detail, _, _) = logout_retrying_busy(&mut client).await?;
        if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
            return Err(format!("character preparation logout refused: {detail}").into());
        }
        drop(client);
        let fresh = connect_character(clients, tag, index).await?;
        if fresh.join_snapshot().game_session_id == session {
            return Err("character preparation reused its original session".into());
        }
        Ok(fresh)
    }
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
    request_fixture_control(
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        "--profile",
        format!("item-{id}-{count}"),
    )
    .await
    .map_err(|error| format!("backpack grant for item {id} x{count}: {error}"))?;
    Ok(())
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

pub(super) fn item_id(key: &str) -> TestResult<u32> {
    Ok(key
        .strip_prefix("oteryn:item.tibia.i")
        .ok_or("seeded item has no numeric Tibia id")?
        .parse()?)
}

pub(super) async fn reload(
    client: &mut oteryn_dev_client::DevClientSession,
    clients: &SeamClients<'_>,
) -> TestResult {
    let session = client.join_snapshot().game_session_id;
    let (result, detail, _, _) = logout_retrying_busy(client).await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("inventory preparation logout refused: {detail}").into());
    }
    *client = connect_character(clients, 0x70, 1).await?;
    if client.join_snapshot().game_session_id == session {
        return Err("inventory preparation reused its original session".into());
    }
    Ok(())
}

async fn unequip_w01b_hands(client: &mut oteryn_dev_client::DevClientSession) -> TestResult {
    use oteryn_dev_client::{ItemMoveDestination, ItemMoveIntent, SessionEvent};
    use oteryn_protocol_oteryn::item_view::{EquipmentSlot, ItemMoveOutcome};

    for slot in [EquipmentSlot::RightHand, EquipmentSlot::LeftHand] {
        let inventory = client.inventory().ok_or("W01b starter inventory absent")?;
        let Some(item) = inventory.equipment.iter().find(|entry| entry.slot == slot) else {
            continue;
        };
        let source = item.item.handle;
        client.take_events();
        let reply = client
            .move_item(&ItemMoveIntent {
                source,
                destination: ItemMoveDestination::MainBackpack,
            })
            .await?;
        if reply.status != CommandStatus::Accepted || reply.outcome != ItemMoveOutcome::Moved {
            return Err(format!("W01b {slot:?} unequip refused: {reply:?}").into());
        }
        tokio::time::timeout(Duration::from_secs(6), async {
            loop {
                if client.take_events().into_iter().any(|event| {
                    matches!(event, SessionEvent::Inventory(delta)
                        if delta.server_sequence > reply.result_server_sequence
                            && delta.value.equipment.iter().all(|entry| entry.slot != slot)
                            && delta.value.entries.iter().any(|entry| entry.handle == source))
                }) {
                    return TestResult::Ok(());
                }
                client.service_liveness(Duration::from_millis(100)).await?;
            }
        })
        .await
        .map_err(|_| format!("W01b {slot:?} unequip inventory delta missing"))??;
    }
    Ok(())
}

pub(super) async fn w01b_rat_hunter(
    row: &str,
    clients: &SeamClients<'_>,
    tag: u8,
) -> TestResult<oteryn_dev_client::DevClientSession> {
    use oteryn_protocol_oteryn::{
        attack::{AttackIntentDisposition, ChaseMode, FightModes},
        cyclopedia_character,
    };

    const LEVEL: u32 = 50;
    const VOCATION: &str = "sorcerer";
    declare_seeded(
        row,
        "sorcerer-level-50",
        "unarmed combat that clears Rat mitigation without skipping the damage delta",
    );
    let mut staging = connect_character(clients, tag, 0).await?;
    let session = staging.join_snapshot().game_session_id;
    request_fixture_control(
        uuid_text(session.as_bytes()),
        "--profile",
        "w01b-rat".to_owned(),
    )
    .await?;
    evidence(&format!(
        "FIXTURE row={row} profile=w01b-rat vocation=sorcerer level=50 session={}",
        uuid_text(session.as_bytes())
    ));
    full_row_w01b::logout(&mut staging, clients).await?;
    drop(staging);

    let mut client = connect_character(clients, tag, 0).await?;
    if client.join_snapshot().game_session_id == session {
        return Err("W01b seed reused the staging session".into());
    }
    let stats = client
        .session_mut()
        .gated_command(
            cyclopedia_character::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            cyclopedia_character::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[1, 0, 0, 1],
        )
        .await?;
    if stats.status != CommandStatus::Accepted {
        return Err(format!("W01b seeded GeneralStats refused: {stats:?}").into());
    }
    let vocation_selected = general_stats::selected(&client);
    let vocation = general_stats::validate(&stats.payload, vocation_selected)?;
    let level = u32::from_le_bytes(stats.payload[9..13].try_into()?);
    if level != LEVEL
        || (vocation_selected && vocation != cyclopedia_character::vocation_id(VOCATION))
    {
        return Err(format!(
            "W01b seeded GeneralStats mismatch: level={level} vocation={vocation:?}"
        )
        .into());
    }
    unequip_w01b_hands(&mut client).await?;
    // Crystal's Rat flees at low health. Set ordinary chase before the first attack.
    let modes = FightModes {
        chase: ChaseMode::Chase,
        ..FightModes::DEFAULT
    };
    client.take_events();
    let reply = client.session_mut().set_fight_modes(&modes).await?;
    if reply.status != CommandStatus::Accepted || reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("W01b chase mode refused: {reply:?}").into());
    }
    // The command result precedes its domain-10 state delta on the wire.
    tokio::time::timeout(Duration::from_secs(6), async {
        loop {
            for event in client.take_events() {
                if let oteryn_dev_client::SessionEvent::ActorCombatState(delta) = event
                    && delta.server_sequence > reply.result_server_sequence
                {
                    if delta.value.modes != modes {
                        return Err(
                            format!("W01b chase mode delta mismatch: {:?}", delta.value).into()
                        );
                    }
                    return TestResult::Ok(());
                }
            }
            client.service_liveness(Duration::from_millis(100)).await?;
        }
    })
    .await
    .map_err(|_| "W01b chase mode state delta missing")??;
    evidence(&format!(
        "W01B_SEEDED row={row} level={level} hands=empty chase=on"
    ));
    Ok(client)
}
