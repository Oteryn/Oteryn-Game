//! E12's delivered meal and fresh-session readback, using the served World and Inbox.
use super::super::*;
use super::hireling_lifecycle_checks as lifecycle;
use crate::foundation::GameSessionId;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::{house, house_transfer, raw_feature};
use oteryn_protocol_oteryn::{
    depot_search as depot, hireling::management, logout, skill_display, world_object,
};
use sqlx::Connection;

pub(super) const MEAL: &str = "carrot pie";
pub(super) const CARROT_PIE: u32 = 29409;
type HousePosition = (u16, u16, i8); // wire floor, positive depth

pub(in super::super) struct OwnedHouse {
    pub(super) row: house::Row,
    town: String,
    entrance: TilePos,
    doorway: TilePos,
    house_id: u32,
}

pub(in super::super) async fn database(
    clients: &SeamClients<'_>,
) -> TestResult<sqlx::PgConnection> {
    Ok(sqlx::PgConnection::connect(clients.url).await?)
}

fn wire_position(at: TilePos) -> HousePosition {
    (at.x, at.y, -at.floor)
}

pub(in super::super) async fn owned_house(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    client: &mut DevClientSession,
) -> TestResult<OwnedHouse> {
    let mut db = database(clients).await?;
    let key: String = sqlx::query_scalar(
        "SELECT p.house_key FROM game_house_properties p
         JOIN game_durability_reconnect_sessions s
           ON s.world_id=p.world_id AND s.character_id=p.owner_character_id
         WHERE s.game_session_id=encode($1,'hex')::uuid
           AND p.kind='private_house' AND p.state=3 ORDER BY p.house_key LIMIT 1",
    )
    .bind(client.join_snapshot().game_session_id.as_bytes().as_slice())
    .fetch_optional(&mut db)
    .await?
    .ok_or("no settled private house for the admitted character")?;
    let (town, house_id, entrance) = authored_house(&key)?;
    let owned = query_owned_house(client, clients.world, &town, &key).await?;
    if owned.entrance != Some(wire_position(entrance)) {
        return Err("owned house query returned the wrong authored entrance".into());
    }
    // Same cardinal order as the bundle owner's house_door_destination.
    let doorway = [(0, -1), (1, 0), (0, 1), (-1, 0)]
        .into_iter()
        .filter_map(|(dx, dy)| {
            Some(TilePos {
                x: entrance.x.checked_add_signed(dx)?,
                y: entrance.y.checked_add_signed(dy)?,
                floor: entrance.floor,
            })
        })
        .find(|at| world.facts().house_door(*at, house_id).is_some())
        .ok_or("authored entrance has no door for the owned house")?;
    Ok(OwnedHouse {
        row: owned,
        town,
        entrance,
        doorway,
        house_id,
    })
}

impl OwnedHouse {
    pub(super) async fn enter(
        &self,
        db: &mut sqlx::PgConnection,
        client: &mut DevClientSession,
        world: &BundleWorld,
    ) -> TestResult {
        if client
            .session_mut()
            .gated_snapshot(house_transfer::STATE_DOMAIN_HOUSE_SCOPE)
            .is_some()
        {
            return Err("expected an actual Channel-to-House transfer".into());
        }
        let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
            at == self.entrance
        })
        .ok_or("no route to the owned house entrance")?;
        walk_confirmed(client, world, &path).await?;
        transfer(db, client, &self.row.house, false, self.doorway).await
    }

    pub(in super::super) async fn summon_tile(
        &self,
        db: &mut sqlx::PgConnection,
        client: &mut DevClientSession,
        world: &BundleWorld,
    ) -> TestResult<HousePosition> {
        self.enter(db, client, world).await?;
        let facts = world.facts();
        let inside = |at| facts.house_id(at) == Some(self.house_id);
        if !inside(self.doorway) {
            return Err("authored doorway is outside the owned house".into());
        }
        let path = route_avoiding(
            world,
            self.doorway,
            |at| inside(at) && facts.house_door(at, self.house_id).is_none(),
            inside,
        )
        .ok_or("no reachable non-door tile in the owned house")?;
        Ok(wire_position(walk_confirmed(client, world, &path).await?))
    }

    pub(in super::super) async fn exit(
        &self,
        db: &mut sqlx::PgConnection,
        client: &mut DevClientSession,
    ) -> TestResult {
        transfer(db, client, &self.row.house, true, self.entrance).await
    }

    async fn verify(&self, client: &mut DevClientSession, world: [u8; 16]) -> TestResult {
        if query_owned_house(client, world, &self.town, &self.row.house).await? != self.row {
            return Err("fresh admission changed the served owned-house row".into());
        }
        Ok(())
    }
}

async fn walk_confirmed(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult<TilePos> {
    let mut from = tile(client.world_spatial().actor_position)?;
    for &direction in path {
        let expected = destination(world, from, direction).ok_or("route lost its landing tile")?;
        let outcome = client.step_retrying(direction).await?;
        if outcome.status != CommandStatus::Accepted
            || outcome.disposition != StepDisposition::Moved
            || tile(client.world_spatial().actor_position)? != expected
        {
            return Err(format!("E12 step {direction:?} from {from:?} failed: {outcome:?}").into());
        }
        from = expected;
        verdict::Harness::global().progress("walk");
        // Use the duration committed by the server for this step's pacing.
        client
            .session_mut()
            .service_liveness_discarding_events(Duration::from_millis(u64::from(
                outcome.step_wait_ms,
            )))
            .await?;
    }
    Ok(from)
}

fn authored_house(key: &str) -> TestResult<(String, u32, TilePos)> {
    for catalogue in [
        include_str!("../../../../../content/houses/houses-00000-00499.json"),
        include_str!("../../../../../content/houses/houses-00500-00994.json"),
    ] {
        let catalogue: serde_json::Value = serde_json::from_str(catalogue)?;
        if let Some(row) = catalogue["houses"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["identity"]["key"] == key))
        {
            let town = row["town"]["key"].as_str().ok_or("house town key")?;
            let id = row["provenance"]["engine_house"]["house_id"]
                .as_u64()
                .ok_or("authored house ID")?;
            let coordinate = |name| {
                row["entrance"][name]
                    .as_u64()
                    .ok_or("authored entrance coordinate")
            };
            let entrance = TilePos {
                x: u16::try_from(coordinate("x")?)?,
                y: u16::try_from(coordinate("y")?)?,
                floor: -i8::try_from(coordinate("z")?)?,
            };
            return Ok((town.to_owned(), u32::try_from(id)?, entrance));
        }
    }
    Err(format!("house {key} absent from the authored catalogue").into())
}

async fn query_owned_house(
    client: &mut DevClientSession,
    world: [u8; 16],
    town: &str,
    key: &str,
) -> TestResult<house::Row> {
    let mut cursor = None;
    for _ in 0..1024_usize.div_ceil(oteryn_protocol_oteryn::house::PAGE_SIZE) {
        let query = house::query(world, town, cursor.as_deref())?;
        let reply = raw_feature::send(client.session_mut(), &query).await?;
        if reply.status != CommandStatus::Accepted {
            return Err(format!("house query refused: {:?}", reply.status).into());
        }
        let page = house::page(&reply.payload)?;
        if let Some(row) = page
            .rows
            .into_iter()
            .find(|row| row.house == key && row.owned && row.state == 3)
        {
            return Ok(row);
        }
        if page.cursor.is_none() || page.cursor == cursor {
            break;
        }
        cursor = page.cursor;
    }
    Err(format!("house query did not return {key} as owned").into())
}

async fn transfer(
    db: &mut sqlx::PgConnection,
    client: &mut DevClientSession,
    house: &str,
    exit: bool,
    expected: TilePos,
) -> TestResult {
    let request =
        house_transfer::encode_house_transfer_intent(&house_transfer::HouseTransferIntent {
            exit,
            house: house.to_owned(),
        })
        .map_err(|error| format!("encode house transfer: {error:?}"))?;
    let previous = client.join_snapshot().game_session_id;
    let reply = client
        .session_mut()
        .gated_command(
            house_transfer::CAPABILITY_HOUSE_TRANSFER_V1,
            house_transfer::COMMAND_TYPE_HOUSE_TRANSFER,
            &request,
        )
        .await?;
    // One request per transfer. A Busy wire refusal fails the qualification.
    let current = client.join_snapshot().game_session_id;
    let (x, y, floor) = wire_position(expected);
    let ack = require_transfer_ack(
        reply.status,
        &reply.payload,
        (!exit).then_some(house),
        [i32::from(x), i32::from(y), i32::from(floor)],
    )
    .map_err(|error| {
        format!(
            "house transfer command={} exit={exit}: {error}",
            reply.command_id
        )
    })?;
    if current == previous
        || ack.session != *current.as_bytes()
        || tile(client.world_spatial().actor_position)? != expected
    {
        return Err(format!(
            "house transfer exit={exit} did not reach authored destination {expected:?} in a new session"
        )
        .into());
    }
    let committed: bool = sqlx::query_scalar(
        "SELECT EXISTS(
           SELECT 1 FROM game_house_transfer_receipts
           WHERE source_game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric
             AND destination_game_session_id=encode($3,'hex')::uuid AND state=2
             AND house_key=$4 AND direction=$5 AND (tile_x,tile_y,tile_floor)=($6,$7,$8)
         )",
    )
    .bind(previous.as_bytes().as_slice())
    .bind(reply.command_id.to_string())
    .bind(current.as_bytes().as_slice())
    .bind(house)
    .bind(if exit { 2_i16 } else { 1_i16 })
    .bind(i32::from(x))
    .bind(i32::from(y))
    .bind(i16::from(floor))
    .fetch_one(db)
    .await?;
    if !committed {
        return Err("house transfer has no matching commit at the authored placement".into());
    }
    Ok(())
}

fn require_transfer_ack(
    status: CommandStatus,
    payload: &[u8],
    house: Option<&str>,
    position: [i32; 3],
) -> TestResult<house_transfer::HouseTransferAck> {
    if status != CommandStatus::Accepted {
        let refusal = house_transfer::decode_house_transfer_refusal(payload);
        return Err(format!("house transfer status={status:?} refusal={refusal:?}").into());
    }
    let ack = house_transfer::decode_house_transfer_ack(payload)
        .map_err(|error| format!("decode accepted house transfer: {error:?}"))?;
    if ack.house.as_deref() != house || ack.position != position {
        return Err(format!(
            "house transfer did not acknowledge house {house:?} and authored placement {position:?}: {ack:?}"
        )
        .into());
    }
    Ok(ack)
}

pub(super) async fn finish(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    db: &mut sqlx::PgConnection,
    mut client: DevClientSession,
    owned: OwnedHouse,
    active: management::Entry,
    meal_command: u64,
) -> TestResult {
    let cook_session = client.join_snapshot().game_session_id;
    let meal = check_delivery(
        db,
        cook_session,
        meal_command,
        &owned.row.house,
        active.hireling,
    )
    .await?;
    evidence("E12_CHECK exact-cook-price-and-inbox-delivery PASS");

    owned.exit(db, &mut client).await?;
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        near_locker(world, at)
    })
    .ok_or("no route from owned house to a depot locker")?;
    walk_confirmed(&mut client, world, &path).await?;
    let search = full_row_e09::depot_search(&mut client, CARROT_PIE).await?;
    if !matches!(search.results.as_slice(), [row] if (row.inbox, row.depot, row.stash) == (1, 0, 0))
    {
        return Err(format!("carrot pie not found exclusively in the Inbox: {search:?}").into());
    }
    let reference = provisioning::item_reference(&provisioning::item_index()?, CARROT_PIE)?;
    let inventory = client
        .inventory()
        .ok_or("backpack view absent before retrieval")?;
    if inventory
        .entries
        .iter()
        .any(|item| item.item_definition_ref == reference)
    {
        return Err("the backpack already contains carrot pie before retrieval".into());
    }
    let payload = depot::encode_request(depot::Request::Retrieve {
        client_id: CARROT_PIE,
        all: false,
    })
    .map_err(|e| format!("encode carrot pie retrieval: {e:?}"))?;
    let reply = client
        .session_mut()
        .settled_reply(
            depot::CAPABILITY_DEPOT_SEARCH_V1,
            depot::COMMAND_TYPE_DEPOT_SEARCH,
            &payload,
        )
        .await?;
    let retrieved =
        depot::decode_reply(&reply.payload).map_err(|e| format!("decode retrieval: {e:?}"))?;
    if reply.status != CommandStatus::Accepted
        || (retrieved.outcome, retrieved.retrieved) != (depot::Outcome::Retrieved, 1)
    {
        return Err(format!(
            "carrot pie retrieval failed: {:?}/{retrieved:?}",
            reply.status
        )
        .into());
    }

    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    let handle = loop {
        if let Some(item) = client.inventory().and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|item| item.item_definition_ref == reference)
        }) {
            break item.handle;
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("retrieved carrot pie did not appear in the backpack".into());
        }
        client.wait_for_events(remaining).await?;
    };
    evidence("E12_CHECK inbox-meal-retrieved-into-backpack PASS");
    let had_gourmet_bonus: bool = sqlx::query_scalar(
        "SELECT EXISTS(
           SELECT 1 FROM game_durability_reconnect_sessions r
           JOIN game_hireling_gourmet_state s USING(character_id)
           WHERE r.game_session_id=encode($1,'hex')::uuid AND s.attributes_ms>0
         )",
    )
    .bind(client.join_snapshot().game_session_id.as_bytes().as_slice())
    .fetch_one(&mut *db)
    .await?;
    if had_gourmet_bonus {
        return Err("character already had a gourmet skill condition before use".into());
    }
    let expected = live_distance(&mut client).await?.after_carrot_pie()?;
    let used = client.use_item(handle).await?;
    if used.status != CommandStatus::Accepted
        || used.disposition != world_object::UseDisposition::Committed
    {
        return Err(format!("carrot pie use failed: {used:?}").into());
    }
    let session = client.join_snapshot().game_session_id;
    check_meal_condition(db, &meal, &session, used.command_id).await?;
    require_distance(&mut client, expected).await?;
    evidence("E12_CHECK exact-delivered-meal-consumed-and-live-distance-bonus PASS");

    logout_once(&mut client).await?;
    drop(client);
    let mut fresh = connect_world(clients, 0xe2).await?;
    let fresh_session = fresh.join_snapshot().game_session_id;
    if fresh_session == session || fresh_session == cook_session {
        return Err("fresh readback reused a previous session".into());
    }
    // Ask the fresh Channel actor before any further handoff or use can restore the buff.
    require_distance(&mut fresh, expected).await?;
    check_meal_condition(db, &meal, &session, used.command_id).await?;
    owned.verify(&mut fresh, clients.world).await?;
    owned.enter(db, &mut fresh, world).await?;
    lifecycle::require_entry(&mut fresh, &active).await?;
    let npc = lifecycle::projected_npc(&mut fresh, &active).await?;
    evidence("E12_CHECK active-hireling-outfit-house-and-live-bonus-after-fresh-admission PASS");

    let dismissal_session = fresh.join_snapshot().game_session_id;
    let (inactive, lamp) =
        lifecycle::dismiss(db, &mut fresh, &owned.row.house, active, npc).await?;
    owned.exit(db, &mut fresh).await?;
    let before_relog = fresh.join_snapshot().game_session_id;
    logout_once(&mut fresh).await?;
    drop(fresh);
    let mut final_session = connect_world(clients, 0xe3).await?;
    if [
        before_relog,
        dismissal_session,
        fresh_session,
        session,
        cook_session,
    ]
    .contains(&final_session.join_snapshot().game_session_id)
    {
        return Err("dismissed hireling readback reused a previous session".into());
    }
    require_distance(&mut final_session, expected).await?;
    owned.verify(&mut final_session, clients.world).await?;
    owned.enter(db, &mut final_session, world).await?;
    lifecycle::require_dismissed(db, &mut final_session, &inactive, &lamp).await?;
    owned.exit(db, &mut final_session).await?;
    logout_once(&mut final_session).await?;
    evidence("E12_CHECK returned-lamp-and-inactive-outfit-after-fresh-admission PASS");
    Ok(())
}

async fn logout_once(client: &mut DevClientSession) -> TestResult {
    let reply = client.session_mut().logout().await?;
    if reply.status != CommandStatus::Accepted
        || reply.result != Some(logout::LogoutResult::Accepted)
    {
        return Err(format!("E12 logout was refused: {reply:?}").into());
    }
    Ok(())
}

async fn check_delivery(
    db: &mut sqlx::PgConnection,
    session: GameSessionId,
    command: u64,
    house: &str,
    hireling: [u8; 16],
) -> TestResult<Vec<u8>> {
    let rows: Vec<(Vec<u8>, i64, i64, i64)> = sqlx::query_as(
        "SELECT uuid_send(r.food_item_instance_id), r.price_gold::bigint,
                f.fee_gold_units, f.burned_gold_units-f.change_gold_units+f.bank_debit_gold_units
         FROM game_hireling_food_receipts r
         JOIN game_item_character_inbox_locations i ON i.item_instance_id=r.food_item_instance_id
           AND i.character_id=r.character_id
         JOIN game_item_instances item ON item.item_instance_id=i.item_instance_id AND item.world_id=i.world_id
         JOIN game_item_fee_burns f ON f.transaction_id=r.fee_transaction_id
           AND f.cause_occurrence_id=r.fee_occurrence_id AND f.character_id=r.character_id
           AND f.world_id=i.world_id
         WHERE r.game_session_id=encode($1,'hex')::uuid AND r.command_id=$2::text::numeric
           AND r.hireling_id=encode($3,'hex')::uuid AND r.item_id=$4
           AND f.cause_kind=472 AND f.house_key=$5
           AND item.definition_production_key=$6 AND item.lifecycle=1 AND item.quantity=1
         LIMIT 2",
    )
    .bind(session.as_bytes().as_slice())
    .bind(command.to_string())
    .bind(hireling.as_slice())
    .bind(i64::from(CARROT_PIE))
    .bind(house)
    .bind(format!("oteryn:item.tibia.i{CARROT_PIE}"))
    .fetch_all(db)
    .await?;
    let [(meal, price, fee, net_debit)] = rows.as_slice() else {
        return Err("missing exact Inbox delivery for the specific carrot pie command".into());
    };
    require_specific_charge(*price, *fee, *net_debit)?;
    Ok(meal.clone())
}

fn require_specific_charge(price: i64, fee: i64, net_debit: i64) -> TestResult {
    let expected = i64::try_from(crate::domain::hireling::food::SPECIFIC_PRICE)?;
    if [price, fee, net_debit] != [expected; 3] {
        return Err(format!(
            "specific carrot pie should cost {expected} gold: price={price}, fee={fee}, net_debit={net_debit}"
        )
        .into());
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Distance {
    trained: u16,
    loyalty: u16,
    current: u32,
}

impl Distance {
    fn from_display(status: CommandStatus, body: &[u8]) -> TestResult<Self> {
        // SkillDisplay's ordering is declared by the server owner: Magic, Fist, Club,
        // Sword, Axe, Distance, Shielding, Fishing.
        const INDEX: usize = 5;
        if status != CommandStatus::Accepted {
            return Err("live Skill Display query was not accepted".into());
        }
        let page =
            skill_display::SkillDisplay::decode(body).ok_or("invalid Skill Display reply")?;
        let levels = page
            .current_levels
            .ok_or("Skill Display omitted the admitted actor's live levels")?;
        Ok(Self {
            trained: page.trained.skills[INDEX].level,
            loyalty: page.loyalty_levels[INDEX],
            current: levels[INDEX],
        })
    }

    fn after_carrot_pie(self) -> TestResult<Self> {
        use crate::domain::hireling::food::{GourmetEffect, gourmet_effect};
        let Some(GourmetEffect::Distance(bonus)) = gourmet_effect(CARROT_PIE) else {
            return Err("carrot pie lacks its native Distance rule".into());
        };
        Ok(Self {
            current: self
                .current
                .checked_add(u32::from(bonus))
                .ok_or("Distance bonus overflow")?,
            ..self
        })
    }
}

async fn live_distance(client: &mut DevClientSession) -> TestResult<Distance> {
    let reply = client
        .session_mut()
        .settled_reply(
            skill_display::CAPABILITY_SKILL_DISPLAY_V1,
            skill_display::COMMAND_TYPE_SKILL_DISPLAY_QUERY,
            &[],
        )
        .await?;
    Distance::from_display(reply.status, &reply.payload)
}

async fn require_distance(client: &mut DevClientSession, expected: Distance) -> TestResult {
    check_live_distance(live_distance(client).await?, expected)
}

fn check_live_distance(actual: Distance, expected: Distance) -> TestResult {
    if actual != expected {
        return Err(format!(
            "live Distance missing the carrot pie bonus: expected {expected:?}, got {actual:?}"
        )
        .into());
    }
    Ok(())
}

async fn check_meal_condition(
    db: &mut sqlx::PgConnection,
    meal: &[u8],
    session: &GameSessionId,
    command: u64,
) -> TestResult {
    let applied = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(
            SELECT 1 FROM game_item_use_records u
            JOIN game_hireling_gourmet_receipts r USING(transaction_id,character_id)
            JOIN game_hireling_gourmet_state s ON s.last_transaction_id=r.transaction_id
               AND s.character_id=r.character_id
            WHERE u.source_item_instance_id=encode($1,'hex')::uuid
              AND u.game_session_id=encode($2,'hex')::uuid AND u.command_id=$3::text::numeric
              AND u.source_quantity_after=0 AND r.food_id=$4 AND s.attributes_item=$4 AND s.attributes_ms>0
         )",
    )
    .bind(meal)
    .bind(session.as_bytes().as_slice())
    .bind(command.to_string())
    .bind(i32::try_from(CARROT_PIE)?)
    .fetch_one(db)
    .await?;
    if !applied {
        return Err("the exact delivered pie did not produce a persisted gourmet condition".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn e12_house_transfer_requires_one_accepted_ack_at_the_authored_tile() -> TestResult {
        let id = [0, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1];
        let house = "oteryn:content.house.test_house";
        let position = [100, 200, 7];
        let mut ack = house_transfer::HouseTransferAck {
            transfer: id,
            session: id,
            world: id,
            channel: id,
            house: Some(house.into()),
            scope_generation: 1,
            connection_generation: 1,
            lease_generation: 1,
            selection: vec![house_transfer::CAPABILITY_HOUSE_TRANSFER_V1],
            position,
        };
        let check = |status, body: &[u8]| require_transfer_ack(status, body, Some(house), position);
        let encode = |ack: &house_transfer::HouseTransferAck| {
            house_transfer::encode_house_transfer_ack(ack)
                .map_err(|error| format!("fixture encoding: {error:?}"))
        };
        check(CommandStatus::Accepted, &encode(&ack)?)?;
        assert!(check(CommandStatus::DuplicateReplay, &encode(&ack)?).is_err());
        let busy = house_transfer::HouseTransferRefusal::Busy.encode();
        assert!(check(CommandStatus::Rejected, &busy).is_err());
        ack.position[0] += 1;
        assert!(check(CommandStatus::Accepted, &encode(&ack)?).is_err());
        Ok(())
    }

    #[test]
    fn e12_specific_meal_requires_exact_price_fee_and_net_debit() -> TestResult {
        require_specific_charge(90_000, 90_000, 90_000)?;
        assert!(require_specific_charge(15_000, 15_000, 15_000).is_err());
        assert!(require_specific_charge(90_000, 15_000, 90_000).is_err());
        assert!(require_specific_charge(90_000, 90_000, 15_000).is_err());
        Ok(())
    }

    #[test]
    fn e12_distance_readback_requires_live_bonus_from_fresh_actor() -> TestResult {
        let baseline = Distance {
            trained: 10,
            loyalty: 11,
            current: 13,
        };
        let expected = baseline.after_carrot_pie()?;
        assert_eq!(expected.current, 20);
        let mut page = skill_display::SkillDisplay {
            level: 1,
            ..Default::default()
        };
        page.trained.skills[5].level = 10;
        page.loyalty_levels[5] = 11;
        let read = |page: &skill_display::SkillDisplay| {
            Distance::from_display(
                CommandStatus::Accepted,
                &page.encode().ok_or("skill fixture")?,
            )
        };
        assert!(read(&page).is_err());
        let mut levels = [0; 8];
        levels[5] = 13;
        page.current_levels = Some(levels);
        assert!(check_live_distance(read(&page)?, expected).is_err());
        levels[5] = 20;
        page.current_levels = Some(levels);
        check_live_distance(read(&page)?, expected)
    }
}
