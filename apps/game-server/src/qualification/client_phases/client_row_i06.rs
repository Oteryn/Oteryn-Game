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
    const PREPARATION: character_prep::Seeded = character_prep::Seeded {
        profile: "knight",
        reason: "survive the rat encounter while observing corpse retirement",
    };
    character_prep::declare_seeded("I06.client", "knight-level-100", PREPARATION.reason);
    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_Q_I06_ACCOUNT").await?;
    let clients = &identity.clients(clients);
    let mut client = PREPARATION.connect(clients, 0xc6, 0).await?;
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
    let remaining = client
        .open_container()
        .map_or(0, |container| container.entries.len());
    if remaining == 0 {
        return Err("I06 corpse had no remaining loot to retire".into());
    }
    let decay_deadline = tokio::time::Instant::now() + Duration::from_secs(75);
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
            return Err("I06 corpse did not retire before 75s".into());
        }
    };
    if retired.actor_position != introduced.actor_position {
        return Err("I06 observer moved before corpse retirement".into());
    }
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

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    if let Err(error) = verdict::observe(journey(clients)).await {
        evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=I06.client status=FAIL evidence={}",
            error.to_string().replace([' ', '\n'], "_")
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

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
