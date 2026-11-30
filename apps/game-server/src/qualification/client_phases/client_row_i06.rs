//! I06 client replay capture: kill one real rat, leave its loot in the corpse, and retain the
//! exact entity-domain payloads that introduce and retire that corpse. The matching session
//! test replays them through `Session::apply_state_delta` in `crates/session/src/domain_dispatch.rs`
//! and observes the projection exposed by `Session::world_entities` in
//! `crates/session/src/session_access.rs` (and `DevClientSession::world_entities` in
//! `tools/dev-client/src/lib.rs`).
use super::*;
use oteryn_dev_client::{
    EntityDetail, EntityKind, SessionEvent, WorldSpatialEntitiesDelta, WorldSpatialEntity,
};
use oteryn_protocol_oteryn::attack::{AttackIntentDisposition, ChaseMode, FightMode, FightModes};
use oteryn_protocol_oteryn::world_spatial_entities::encode_world_spatial_entities_delta;

fn capture(
    introduced: &WorldSpatialEntitiesDelta,
    retired: &WorldSpatialEntitiesDelta,
    expected: &str,
) -> TestResult {
    let directory = capture_directory()?;
    for (name, delta) in [("i06-corpse.bin", introduced), ("i06-decay.bin", retired)] {
        let bytes = encode_world_spatial_entities_delta(delta)
            .map_err(|error| format!("I06 capture encode {name}: {error:?}"))?;
        write_capture(&directory.join(name), &bytes)?;
    }
    write_capture(&directory.join("i06-expected.txt"), expected.as_bytes())?;
    Ok(())
}

fn capture_directory() -> TestResult<std::path::PathBuf> {
    std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .map(std::path::PathBuf::from)
        .ok_or_else(|| "I06 requires a fresh capture directory".into())
}

fn write_capture(path: &Path, bytes: &[u8]) -> TestResult {
    use std::io::Write;

    std::fs::File::create_new(path)?.write_all(bytes)?;
    Ok(())
}

// Crystal 201189f8, Rat corpse 5964: 10 + 300 + 300 + 60 seconds.
const RAT_LIFETIME_MS: i64 = 670_000;
pub(super) const RETIREMENT_OBSERVATION_BUDGET: Duration = Duration::from_secs(700);

pub(super) struct CorpseReceipt {
    item_id: Vec<u8>,
    materialized_at: i64,
}

impl CorpseReceipt {
    pub(super) async fn load(
        clients: &SeamClients<'_>,
        corpse: &WorldSpatialEntity,
        target: oteryn_dev_client::EntityRef,
    ) -> TestResult<Self> {
        type Receipt = (Vec<u8>, i64, Vec<u8>, i64);
        let mut db = sqlx::PgConnection::connect(clients.url).await?;
        let rows: Vec<Receipt> = sqlx::query_as(
            "SELECT uuid_send(m.item_instance_id), m.materialized_at,
                    substring(sha256(convert_to('oteryn:runtime-player-placement:v1','UTF8')
                    || key.bytes) FROM 1 FOR 16), m.death_actor_local_generation::bigint
             FROM game_item_mint_receipts m
             CROSS JOIN LATERAL (SELECT uuid_send(m.death_world_id)
                 || uuid_send(m.death_channel_id) || int8send(m.death_scope_ownership_generation::bigint)
                 || int4send(m.death_actor_local_id::int) || int8send(m.death_actor_local_generation::bigint)
                 AS bytes) key
             WHERE m.death_world_id=encode($1,'hex')::uuid
               AND m.death_channel_id=encode($2,'hex')::uuid
               AND m.loot_purpose_key='CORPSE_MATERIALIZATION' AND m.draw_ordinal=0
               AND m.loot_table_production_key='oteryn:item.tibia.i5964'
               AND substring(sha256(convert_to('oteryn:runtime-corpse-placement:v1','UTF8')
                    || key.bytes) FROM 1 FOR 16)=$3 LIMIT 2",
        )
        .bind(clients.world.as_slice())
        .bind(clients.channel.as_slice())
        .bind(corpse.entity.identity.as_slice())
        .fetch_all(&mut db)
        .await?;
        let [(item_id, materialized_at, actor_identity, generation)] = rows.as_slice() else {
            return Err(
                "I06 expected exactly one durable Rat corpse mint bound to the wire identity"
                    .into(),
            );
        };
        if actor_identity.as_slice() != target.identity
            || u64::try_from(*generation).ok() != Some(target.generation)
        {
            return Err("I06 corpse mint belongs to a different creature incarnation".into());
        }
        Ok(Self {
            item_id: item_id.clone(),
            materialized_at: *materialized_at,
        })
    }

    pub(super) async fn assert_retired(&self, clients: &SeamClients<'_>) -> TestResult {
        let mut db = sqlx::PgConnection::connect(clients.url).await?;
        let (deadline, occurred_at): (i64, i64) = sqlx::query_as(
            "SELECT deadline, occurred_at FROM game_item_decay_retire_receipts
             WHERE item_instance_id=encode($1,'hex')::uuid
               AND item_instance_id=corpse_item_instance_id AND cause_kind='CORPSE_DECAY'",
        )
        .bind(&self.item_id)
        .fetch_one(&mut db)
        .await?;
        assert_rat_lifetime(self.materialized_at, deadline, occurred_at)?;
        let all_retired: bool = sqlx::query_scalar(
            "SELECT NOT EXISTS (
                SELECT 1 FROM game_item_mint_receipts m
                LEFT JOIN game_item_decay_retire_receipts r ON r.item_instance_id=m.item_instance_id
                WHERE m.destination_parent_item_instance_id=encode($1,'hex')::uuid
                  AND (r.corpse_item_instance_id IS DISTINCT FROM encode($1,'hex')::uuid
                       OR r.cause_kind IS DISTINCT FROM 'CORPSE_DECAY')
             )",
        )
        .bind(&self.item_id)
        .fetch_one(&mut db)
        .await?;
        if !all_retired {
            return Err(
                "I06 at least one original corpse child lacks its exact retirement receipt".into(),
            );
        }
        Ok(())
    }
}

fn assert_rat_lifetime(materialized_at: i64, deadline: i64, occurred_at: i64) -> TestResult {
    if materialized_at.checked_add(RAT_LIFETIME_MS) != Some(deadline) || occurred_at < deadline {
        return Err(format!(
            "I06 Rat lifetime mismatch: materialized_at={materialized_at} deadline={deadline} retired_at={occurred_at} expected_ms={RAT_LIFETIME_MS}"
        ).into());
    }
    Ok(())
}

pub(super) fn same_inventory(
    before: &oteryn_protocol_oteryn::item_view::CharacterInventory,
    after: &oteryn_protocol_oteryn::item_view::CharacterInventory,
) -> bool {
    use oteryn_protocol_oteryn::item_view::ItemEntry;
    let item = |entry: &ItemEntry| {
        (
            entry.item_definition_ref,
            entry.appearance_id,
            entry.count,
            entry.sub_type,
        )
    };
    before.main_backpack.as_ref().map(item) == after.main_backpack.as_ref().map(item)
        && before
            .entries
            .iter()
            .map(item)
            .eq(after.entries.iter().map(item))
        && before
            .equipment
            .iter()
            .map(|entry| (entry.slot, item(&entry.item)))
            .eq(after
                .equipment
                .iter()
                .map(|entry| (entry.slot, item(&entry.item))))
}

fn identity_text(identity: &[u8; 16]) -> String {
    identity.iter().map(|byte| format!("{byte:02x}")).collect()
}

struct RatDeath {
    target: WorldSpatialEntity,
    left: bool,
}

impl RatDeath {
    fn observe(
        &mut self,
        delta: &WorldSpatialEntitiesDelta,
    ) -> TestResult<Option<WorldSpatialEntity>> {
        if let Some(updated) = delta
            .update
            .iter()
            .find(|entry| entry.entity == self.target.entity)
        {
            self.target = *updated;
        }
        if delta
            .enter
            .iter()
            .any(|entry| entry.entity == self.target.entity)
        {
            return Err("I06 target reentered after leaving visibility".into());
        }
        self.left |= delta.leave.contains(&self.target.entity);
        if !self.left {
            return Ok(None);
        }
        let mut corpses = delta.enter.iter().filter(|entry| {
            entry.kind == EntityKind::Corpse && entry.position == self.target.position
        });
        let corpse = corpses.next().copied();
        if corpses.next().is_some() {
            return Err("I06 ambiguous corpse evidence on the target tile".into());
        }
        Ok(corpse)
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let directory = capture_directory()?;
    for name in ["i06-corpse.bin", "i06-decay.bin", "i06-expected.txt"] {
        if directory.join(name).symlink_metadata().is_ok() {
            return Err(format!("I06 capture already exists: {name}").into());
        }
    }
    const LEVEL: u32 = 100;
    evidence(
        "FIXTURE row=I06.client profile=knight level=100 account=dedicated legacy_gear=axe,rope,shovel_if_absent",
    );
    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_Q_I06_ACCOUNT").await?;
    let clients = &identity.clients(clients);
    let mut setup = connect_character(clients, 0xc6, 0).await?;
    let setup_id = setup.join_snapshot().game_session_id;
    request_fixture_control_at(
        "NODE_BOOT_CONTROL_SOCKET",
        uuid_text(setup_id.as_bytes()),
        "--profile",
        "knight".into(),
    )
    .await?;
    let logout = setup.session_mut().logout().await?;
    if logout.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("I06 fixture logout refused: {logout:?}").into());
    }
    setup.session_mut().drain_through_logout().await?;
    drop(setup);
    let mut client = connect_character(clients, 0xc6, 0).await?;
    if client.join_snapshot().game_session_id == setup_id {
        return Err("I06 fixture re-admission reused its session".into());
    }
    let level = full_e2ef7::player_level(&mut client).await?;
    let (max_health, max_mana, _) = oteryn_gameplay_characters::vitals::maxima(
        "knight",
        LEVEL,
        oteryn_protocol_oteryn::actor_spell::MAX_VITAL_POOL,
        oteryn_protocol_oteryn::actor_spell::MAX_SOUL,
    )
    .ok_or("I06 knight vitals unavailable")?;
    if level != LEVEL
        || !client.actor_vitals().is_some_and(|vitals| {
            vitals.health == max_health
                && vitals.max_health == max_health
                && vitals.max_mana == max_mana
        })
    {
        return Err(format!(
            "I06 seeded knight stats: level={level}, vitals={:?}",
            client.actor_vitals()
        )
        .into());
    }
    let modes = FightModes {
        fight_mode: FightMode::Offensive,
        chase: ChaseMode::Chase,
        ..FightModes::DEFAULT
    };
    let reply = client.session_mut().set_fight_modes(&modes).await?;
    if reply.status != CommandStatus::Accepted || reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("I06 fight modes refused: {reply:?}").into());
    }
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    travel_to_spawn(&mut client, world, &metadata.spawns, "oteryn:creature.rat").await?;
    let position = client.world_spatial().actor_position;
    let target = client
        .world_entities()
        .and_then(|entities| {
            entities.others().find(|entity| {
                entity.kind == EntityKind::Creature
                    && entity
                        .display_name
                        .as_ref()
                        .and_then(|name| name.as_str().ok())
                        == Some("Rat")
                    && entity.position.floor == position.floor
                    && entity
                        .position
                        .x
                        .abs_diff(position.x)
                        .max(entity.position.y.abs_diff(position.y))
                        <= 1
            })
        })
        .copied()
        .ok_or("I06 adjacent rat absent")?;
    client.take_events();
    let attack = client
        .session_mut()
        .attack_target(Some(&target.entity))
        .await?;
    if attack.status != CommandStatus::Accepted || attack.disposition != AttackIntentDisposition::Ok
    {
        return Err(format!("I06 attack refused: {attack:?}").into());
    }
    let kill_deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    verdict::Harness::global().bounded_wait(kill_deadline, "bounded-observation");
    let mut observation = RatDeath {
        target,
        left: false,
    };
    let (corpse, introduced) = loop {
        client.service_liveness(Duration::from_millis(100)).await?;
        let mut found = None;
        for event in client.take_events() {
            let SessionEvent::WorldSpatialEntities(delta) = event else {
                continue;
            };
            if let Some(corpse) = observation.observe(&delta.value)? {
                if found.is_some() {
                    return Err("I06 ambiguous corpse evidence across frames".into());
                }
                found = Some((corpse, delta.value));
            }
        }
        if let Some(found) = found {
            break found;
        }
        if tokio::time::Instant::now() >= kill_deadline {
            return Err(format!(
                "I06 kill produced no corpse entity payload: attack={attack:?}, target={:?}",
                target.entity
            )
            .into());
        }
    };
    let receipt = CorpseReceipt::load(clients, &corpse, target.entity).await?;
    let handle = match corpse.detail {
        EntityDetail::Object { item_handle, .. }
        | EntityDetail::ObjectWithAppearance { item_handle, .. } => item_handle,
        _ => None,
    }
    .ok_or("I06 corpse has no item handle")?;
    let inventory = client
        .inventory()
        .cloned()
        .ok_or("I06 inventory unavailable")?;
    let used = client.use_item(handle).await?;
    if used.status != CommandStatus::Accepted
        || used.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed
    {
        return Err(format!("I06 corpse open refused: {used:?}").into());
    }
    let open_deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let mut opened = false;
        for event in client.take_events() {
            match event {
                SessionEvent::OpenContainer(frame) => {
                    if opened
                        || frame.value.container_handle != Some(handle)
                        || frame.value.entries.is_empty()
                    {
                        return Err(format!(
                            "I06 unexpected first container publication: {frame:?}"
                        )
                        .into());
                    }
                    opened = true;
                }
                SessionEvent::Inventory(frame) if frame.value != inventory => {
                    return Err(format!("I06 corpse USE changed inventory: {frame:?}").into());
                }
                SessionEvent::WorldSpatialEntities(frame)
                    if frame.value.leave.contains(&corpse.entity) =>
                {
                    return Err("I06 corpse retired before container publication".into());
                }
                _ => {}
            }
        }
        if opened {
            break;
        }
        if tokio::time::Instant::now() >= open_deadline {
            return Err(format!("I06 corpse container publication absent: use={used:?}").into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    let loot = client
        .open_container()
        .ok_or("I06 open corpse absent")?
        .entries
        .clone();
    let remaining = loot.len();
    if remaining == 0 {
        return Err("I06 corpse had no remaining loot to retire".into());
    }
    let decay_deadline = tokio::time::Instant::now() + RETIREMENT_OBSERVATION_BUDGET;
    verdict::Harness::global().bounded_wait(decay_deadline, "I06 Rat retirement");
    let retired = loop {
        client.service_liveness(Duration::from_millis(200)).await?;
        let mut found = None;
        for event in client.take_events() {
            match event {
                SessionEvent::WorldSpatialEntities(frame)
                    if frame.value.leave.contains(&corpse.entity) =>
                {
                    if found.replace(frame.value).is_some() {
                        return Err("I06 duplicate corpse retirement publication".into());
                    }
                }
                SessionEvent::Inventory(frame) if frame.value != inventory => {
                    return Err(
                        format!("I06 corpse retirement changed inventory: {frame:?}").into(),
                    );
                }
                SessionEvent::OpenContainer(frame)
                    if frame
                        .value
                        .container_handle
                        .is_some_and(|open| open != handle) =>
                {
                    return Err(format!("I06 unrelated container publication: {frame:?}").into());
                }
                _ => {}
            }
        }
        if let Some(found) = found {
            break found;
        }
        if tokio::time::Instant::now() >= decay_deadline {
            return Err("I06 corpse retirement observation expired".into());
        }
    };
    if retired.actor_position != introduced.actor_position {
        return Err("I06 observer moved before corpse retirement".into());
    }
    receipt.assert_retired(clients).await?;
    if client
        .open_container()
        .is_some_and(|view| view.container_handle.is_some() || !view.entries.is_empty())
    {
        return Err("I06 retired corpse container remained open".into());
    }
    let stale = client.use_item(handle).await?;
    if stale.status != CommandStatus::Accepted
        || stale.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::StaleState
    {
        return Err(format!("I06 retired corpse USE: {stale:?}").into());
    }
    for entry in loot {
        let stale = client
            .move_item(&oteryn_dev_client::ItemMoveIntent {
                source: entry.handle,
                destination: oteryn_dev_client::ItemMoveDestination::MainBackpack,
            })
            .await?;
        if stale.outcome != oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Stale {
            return Err(format!("I06 retired loot MOVE: {stale:?}").into());
        }
    }
    if client.inventory() != Some(&inventory) {
        return Err("I06 retired handle probes changed inventory".into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(65);
    verdict::Harness::global().bounded_wait(deadline, "I06 combat release");
    while !client
        .session_mut()
        .combat_state()
        .is_some_and(|state| !state.in_fight)
    {
        if tokio::time::Instant::now() >= deadline {
            return Err("I06 combat lock did not clear".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
    }
    let old_session = client.join_snapshot().game_session_id;
    let logout = client.session_mut().logout().await?;
    if logout.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("I06 retirement logout refused: {logout:?}").into());
    }
    for event in client.take_events() {
        match event {
            SessionEvent::Inventory(frame) if frame.value != inventory => {
                return Err("I06 collateral inventory mutation before logout".into());
            }
            SessionEvent::WorldSpatialEntities(frame)
                if frame
                    .value
                    .enter
                    .iter()
                    .any(|entity| entity.entity == corpse.entity) =>
            {
                return Err("I06 retired corpse reappeared before logout".into());
            }
            SessionEvent::OpenContainer(frame)
                if frame.value.container_handle.is_some() || !frame.value.entries.is_empty() =>
            {
                return Err("I06 a container reopened before logout".into());
            }
            _ => {}
        }
    }
    client.session_mut().drain_through_logout().await?;
    drop(client);
    let fresh = connect_character(clients, 0xc7, 0).await?;
    if fresh.join_snapshot().game_session_id == old_session
        || fresh.world_spatial().actor_position != retired.actor_position
        || !fresh
            .world_entities()
            .is_some_and(|view| view.get(&corpse.entity).is_none())
        || !fresh
            .inventory()
            .is_some_and(|after| same_inventory(&inventory, after))
    {
        return Err("I06 fresh session failed corpse, position, or inventory readback".into());
    }
    receipt.assert_retired(clients).await?;
    capture(
        &introduced,
        &retired,
        &format!("{} {remaining}\n", identity_text(&corpse.entity.identity)),
    )?;
    evidence(&format!(
        "SEAM_EVIDENCE I06_CAPTURE_READY corpse={} remaining_loot={remaining}",
        identity_text(&corpse.entity.identity)
    ));
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) -> TestResult {
    let error = match verdict::observe(journey(clients)).await {
        Ok(()) => "I06 capture projection lacks native frame replay evidence".into(),
        Err(error) => error,
    };
    evidence(&format!(
        "e2e_all scenario=I06.client status=FAIL evidence={error}"
    ));
    Err(error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

    #[test]
    fn rat_lifetime_rejects_fallback_and_early_retirement() -> TestResult {
        let mint = 1_000;
        assert!(assert_rat_lifetime(mint, 61_000, 61_000).is_err());
        assert!(assert_rat_lifetime(mint, 671_000, 670_999).is_err());
        assert_rat_lifetime(mint, 671_000, 671_000)
    }

    #[test]
    fn corpse_requires_target_leave_and_exact_tile_across_frames() -> TestResult {
        let position = ActorPosition {
            x: 41,
            y: 42,
            floor: 7,
        };
        let target = WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: EntityKind::Creature,
            entity: EntityRef {
                identity: [1; 16],
                generation: 1,
            },
            position,
            detail: EntityDetail::Actor {
                direction: StepDirection::West,
                appearance_ref: 1,
                health_percent: 100,
            },
        };
        let corpse = WorldSpatialEntity {
            kind: EntityKind::Corpse,
            entity: EntityRef {
                identity: [2; 16],
                generation: 0,
            },
            detail: EntityDetail::Object {
                item_definition_ref: 1,
                quantity: 1,
                item_handle: None,
            },
            ..target
        };
        let mut observed = RatDeath {
            target,
            left: false,
        };
        let mut frame = WorldSpatialEntitiesDelta {
            content_generation: [0; 32],
            actor_position: position,
            enter: vec![corpse],
            update: vec![],
            leave: vec![],
        };
        assert_eq!(observed.observe(&frame)?, None);
        frame.enter.clear();
        frame.leave.push(target.entity);
        assert_eq!(observed.observe(&frame)?, None);
        frame.leave.clear();
        frame.enter.push(WorldSpatialEntity {
            position: ActorPosition { x: 40, ..position },
            ..corpse
        });
        assert_eq!(observed.observe(&frame)?, None);
        frame.enter = vec![corpse];
        assert_eq!(observed.observe(&frame)?, Some(corpse));
        frame.enter.push(WorldSpatialEntity {
            entity: EntityRef {
                identity: [3; 16],
                generation: 0,
            },
            ..corpse
        });
        assert!(observed.observe(&frame).is_err());
        frame.enter = vec![target];
        assert!(observed.observe(&frame).is_err());
        Ok(())
    }
}
