//! S15b client replay capture: the in-fight logout refusal after a real rat fight. Character one
//! walks out of town protection, takes a hit from a Rat placed by the qualification spawn fixture,
//! and sends the native LOGOUT while in
//! fight; the server refuses it (`InFight`), and logout on a protection tile
//! is accepted. The capture preserves the full admission-to-logout wire exchange.
use super::*;
use oteryn_dev_client::EntityKind;
use oteryn_protocol_oteryn::logout::LogoutResult;

pub(super) async fn walk_s15b(
    collateral: &mut Collateral,
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    for &direction in path {
        let from = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, from, direction).ok_or("S15b missing step landing")?;
        let outcome = client.step(direction).await?;
        if outcome.disposition != StepDisposition::Moved
            || outcome.world_spatial_delta.is_none()
            || tile(client.world_spatial().actor_position)? != expected
        {
            return Err(format!(
                "S15b step {direction:?} from={from:?} expected={expected:?} observed={outcome:?}"
            )
            .into());
        }
        verdict::Harness::global().progress("walk");
        collateral.take_checked_events(client)?;
        if outcome.step_wait_ms != 0 {
            client
                .service_liveness(Duration::from_millis(u64::from(outcome.step_wait_ms)))
                .await?;
        }
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>, capture_dir: &Path) -> TestResult<String> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let mut collateral = Collateral::default();
    let mut client = connect_character(clients, 0x64, 1).await?;
    let mut durability = tokio::time::timeout(
        Duration::from_secs(3),
        sqlx::PgConnection::connect(clients.url),
    )
    .await??;
    let durable_before = durable_inventory(&mut durability, clients).await?;
    let inventory = client
        .inventory()
        .ok_or("step=setup missing inventory")?
        .clone();
    let initial_position = client.world_spatial().actor_position;
    let session_id = client.join_snapshot().game_session_id;
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|tile| !tile.protection_zone())
    })
    .ok_or("step=setup need=walkable-unprotected-tile")?;
    walk_s15b(&mut collateral, &mut client, world, &path).await?;
    if !client
        .session_mut()
        .combat_state()
        .is_some_and(|state| !state.in_fight)
    {
        return Err("step=setup expected no combat lock before Rat placement".into());
    }
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let spawn = request_spawn(session, "oteryn:creature.rat".into())
        .await
        .map_err(|error| format!("step=setup Rat fixture refused: {error}"))?;
    let rat_ref = parse_spawned_entity(&spawn)?;
    let visible_by = tokio::time::Instant::now() + Duration::from_secs(5);
    let target = loop {
        if let Some(rat) = client
            .world_entities()
            .and_then(|view| view.get(&rat_ref))
            .copied()
        {
            if rat.kind != EntityKind::Creature {
                return Err("step=setup spawned Rat did not have creature kind".into());
            }
            break rat;
        }
        if tokio::time::Instant::now() >= visible_by {
            return Err("step=setup need=exact-spawned-Rat-visible".into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    };
    evidence(&format!(
        "mechanic=S15b.client fixture=FIXTURE_PLACEMENT creature=oteryn:creature.rat entity={rat_ref:?} position={:?}",
        target.position
    ));
    let here = client.world_spatial().actor_position;
    let rat = tile(target.position)?;
    let approach = route_avoiding(
        world,
        tile(here)?,
        |at| {
            at.floor == rat.floor
                && u32::from(at.x.abs_diff(rat.x)) + u32::from(at.y.abs_diff(rat.y)) == 1
                && world
                    .base()
                    .tile(at.x, at.y, at.floor)
                    .is_some_and(|tile| !tile.protection_zone())
        },
        |at| at != rat,
    )
    .ok_or("step=attack no cardinal, unprotected approach to the Rat")?;
    walk_s15b(&mut collateral, &mut client, world, &approach).await?;
    let current = client
        .world_entities()
        .and_then(|view| view.get(&target.entity))
        .ok_or("step=attack target Rat left the entity view")?;
    let here = client.world_spatial().actor_position;
    if current.position.floor != here.floor
        || u64::from(current.position.x.abs_diff(here.x))
            + u64::from(current.position.y.abs_diff(here.y))
            != 1
    {
        return Err(format!(
            "step=attack Rat moved away from cardinal adjacency: actor={here:?} rat={:?}",
            current.position
        )
        .into());
    }
    evidence(&format!(
        "S15B_CLIENT_TARGET actor={here:?} rat={:?}",
        current.position
    ));
    if !client
        .session_mut()
        .combat_state()
        .is_some_and(|state| state.target.is_none())
    {
        return Err("step=attack expected no selected target".into());
    }
    let before = full_row_s15b::health(&client)?;
    collateral.take_checked_events(&mut client)?;
    let combat_deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let mut damage = 0;
    loop {
        let remaining = combat_deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(
                "step=attack missing actual Rat damage and served combat logout lock".into(),
            );
        }
        client
            .service_liveness(remaining.min(Duration::from_millis(50)))
            .await?;
        damage += collateral
            .take_checked_events(&mut client)?
            .iter()
            .map(|event| full_row_s15b::incoming_damage(event, Some(rat_ref)))
            .sum::<u64>();
        if full_row_s15b::exact_health_loss(before, full_row_s15b::health(&client)?, damage)
            && client
                .session_mut()
                .combat_state()
                .is_some_and(|state| state.in_fight && state.target.is_none())
        {
            break;
        }
    }
    evidence(&format!(
        "S15B_CLIENT_HIT rat={rat_ref:?} damage={damage} hp_before={before} hp_after={}",
        full_row_s15b::health(&client)?
    ));
    let refusal_position = client.world_spatial().actor_position;
    let refusal_tile = tile(refusal_position)?;
    if !world
        .base()
        .tile(refusal_tile.x, refusal_tile.y, refusal_tile.floor)
        .is_some_and(|tile| !tile.protection_zone() && !tile.no_logout())
    {
        return Err("step=logout-refusal expected a logout-enabled tile outside protection".into());
    }
    let refusal_combat = client.session_mut().combat_state().copied();
    let refused = client.session_mut().logout().await?;
    let Some(LogoutResult::InFight { retry_after_ms }) = refused.result else {
        return Err(format!("step=logout-refusal observed {refused:?}, expected InFight").into());
    };
    require_exact_logout_lock(session_id.as_bytes(), retry_after_ms, Some(rat_ref))?;
    if client.world_spatial().actor_position != refusal_position
        || client.join_snapshot().game_session_id != session_id
        || client.session_mut().combat_state() != refusal_combat.as_ref()
    {
        return Err("step=logout-refusal changed position, session, or combat state".into());
    }
    evidence(&format!(
        "S15B_CLIENT_CHECK outside-refusal=InFight retry_after_ms={retry_after_ms} state=unchanged command_id={} server_sequence={}",
        refused.command_id, refused.result_server_sequence
    ));
    let shelter = route(world, tile(client.world_spatial().actor_position)?, |at| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|tile| tile.protection_zone() && !tile.no_logout())
    })
    .ok_or("step=logout-cleanup no walkable protection tile outside Rat aggro")?;
    walk_s15b(&mut collateral, &mut client, world, &shelter).await?;
    let saved_position = client.world_spatial().actor_position;
    if saved_position == initial_position {
        return Err("step=logout-cleanup saved position equals the admission position".into());
    }
    const ACTIVE: i16 = 2;
    const TERMINAL: i16 = 3;
    let before_logout = observe_logout_session(&mut durability, session_id.as_bytes()).await?;
    if before_logout != (ACTIVE, true, false) {
        return Err(format!(
            "step=logout-in-protection-zone expected an active session with no control loss; observed={before_logout:?}"
        ).into());
    }
    if !client
        .session_mut()
        .combat_state()
        .is_some_and(|state| state.in_fight && state.target.is_none())
    {
        return Err(
            "step=logout-in-protection-zone expected active combat with target cleared".into(),
        );
    }
    let accepted = client.session_mut().logout().await?;
    if accepted.result != Some(LogoutResult::Accepted) {
        return Err(format!("step=logout-in-protection-zone observed {accepted:?}").into());
    }
    let released = observe_logout_session(&mut durability, session_id.as_bytes()).await?;
    if released != (TERMINAL, false, false) {
        return Err(format!(
            "step=logout-release expected terminal session without control loss before client drop; observed={released:?}"
        ).into());
    }
    collateral.take_checked_events(&mut client)?;
    if client.inventory() != Some(&inventory) {
        return Err("step=logout changed inventory".into());
    }
    client
        .session_mut()
        .expect_logout_transport_end(Duration::from_secs(3))
        .await?;
    evidence(&format!(
        "S15B_CLIENT_CHECK protection-zone=accepted-in-fight release=terminal-without-control-loss command_id={} server_sequence={}",
        accepted.command_id, accepted.result_server_sequence
    ));
    let transcript = oteryn_dev_client::native_session::take_qualification_transcript()
        .filter(|bytes| !bytes.is_empty())
        .ok_or("missing S15b live transcript")?;
    drop(client);
    let mut fresh = connect_character(clients, 0x65, 1).await?;
    if fresh.join_snapshot().game_session_id == session_id
        || fresh.world_spatial().actor_position != saved_position
        || fresh
            .inventory()
            .is_none_or(|view| !same_inventory(view, &inventory))
    {
        return Err(
            "step=relog expected a new session with the saved position and inventory".into(),
        );
    }
    evidence(&format!(
        "S15B_CLIENT_CHECK relog=new-session exact-saved-position={saved_position:?}"
    ));
    if durable_inventory(&mut durability, clients).await? != durable_before {
        return Err("step=relog durable inventory or nested containment changed".into());
    }
    let cleanup = fresh.session_mut().logout().await?;
    if cleanup.result != Some(LogoutResult::Accepted) {
        return Err(format!("step=relog-cleanup observed {cleanup:?}").into());
    }
    collateral.take_checked_events(&mut fresh)?;
    fresh
        .session_mut()
        .expect_logout_transport_end(Duration::from_secs(3))
        .await?;
    let manifest = format!(
        "{} {} {} {} {} {}\n",
        uuid_text(session_id.as_bytes()),
        refused.command_id,
        refused.result_server_sequence,
        accepted.command_id,
        accepted.result_server_sequence,
        retry_after_ms
    );
    use std::io::Write as _;
    for (name, bytes) in [
        ("s15b-wire.bin", transcript.as_slice()),
        ("s15b-expected.txt", manifest.as_bytes()),
    ] {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(capture_dir.join(name))?
            .write_all(bytes)?;
    }
    Ok(manifest.split_whitespace().collect::<Vec<_>>().join(","))
}

/// Snapshot exact item instances and placement edges, including unopened nested containers.
pub(super) async fn durable_inventory(
    connection: &mut sqlx::PgConnection,
    clients: &SeamClients<'_>,
) -> TestResult<Vec<String>> {
    let rows = tokio::time::timeout(
        Duration::from_secs(3),
        sqlx::query_scalar::<_, String>(
            r#"WITH RECURSIVE edges AS NOT MATERIALIZED (
                SELECT item_instance_id, NULL::uuid AS parent, 'backpack'::text AS location,
                       '0'::text AS position FROM game_item_container_slots
                 WHERE character_id = encode($1,'hex')::uuid AND world_id = encode($2,'hex')::uuid
                UNION ALL
                SELECT item_instance_id, NULL, 'equipment', slot::text
                  FROM game_character_equipment_slots
                 WHERE character_id = encode($1,'hex')::uuid AND world_id = encode($2,'hex')::uuid
                UNION ALL
                SELECT item_instance_id, parent_item_instance_id, 'main', placement_ordinal::text
                  FROM game_item_container_entries
                 WHERE character_id = encode($1,'hex')::uuid AND world_id = encode($2,'hex')::uuid
                UNION ALL
                SELECT item_instance_id, parent_item_instance_id, 'nested', placement_ordinal::text
                  FROM game_item_nested_entries WHERE world_id = encode($2,'hex')::uuid
            ), carried AS (
                SELECT * FROM edges WHERE parent IS NULL OR location = 'main'
                UNION
                SELECT e.* FROM edges e JOIN carried c ON e.parent = c.item_instance_id
            )
            SELECT jsonb_build_array(c.parent,c.location,c.position,to_jsonb(i))::text
              FROM carried c JOIN game_item_instances i USING (item_instance_id)
             WHERE i.world_id = encode($2,'hex')::uuid
             ORDER BY c.item_instance_id,c.parent,c.location,c.position"#,
        )
        .bind(clients.characters[1].as_slice())
        .bind(clients.world.as_slice())
        .fetch_all(connection),
    )
    .await??;
    if rows.is_empty() {
        return Err("missing durable inventory baseline".into());
    }
    Ok(rows)
}

fn same_inventory(
    left: &oteryn_protocol_oteryn::item_view::CharacterInventory,
    right: &oteryn_protocol_oteryn::item_view::CharacterInventory,
) -> bool {
    use oteryn_protocol_oteryn::item_view::ItemEntry;
    // Handles are assigned anew by each admission. Compare the item data and slots.
    let contents = |item: &ItemEntry| {
        (
            item.item_definition_ref,
            item.count,
            item.sub_type,
            item.appearance_id,
        )
    };
    left.main_backpack.as_ref().map(contents) == right.main_backpack.as_ref().map(contents)
        && left
            .entries
            .iter()
            .map(contents)
            .eq(right.entries.iter().map(contents))
        && left
            .equipment
            .iter()
            .map(|entry| (entry.slot, contents(&entry.item)))
            .eq(right
                .equipment
                .iter()
                .map(|entry| (entry.slot, contents(&entry.item))))
}

#[derive(Default)]
pub(super) struct Collateral {
    capacity: Option<oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity>,
}

impl Collateral {
    pub(super) fn take_checked_events(
        &mut self,
        client: &mut oteryn_dev_client::DevClientSession,
    ) -> TestResult<Vec<oteryn_dev_client::SessionEvent>> {
        let events = client.take_events();
        for event in &events {
            if let oteryn_dev_client::SessionEvent::InventoryCapacity(delta) = event {
                let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
                let committed = format!(
                    "event=inventory_capacity_read session={session} sequence={} capacity={} free={}",
                    delta.server_sequence, delta.value.capacity, delta.value.free,
                );
                let log = std::fs::read_to_string(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
                // The structured logger may interleave the connection trace with these fields.
                if log
                    .lines()
                    .filter(|line| {
                        committed.split_whitespace().all(|expected| {
                            line.split_whitespace().any(|actual| actual == expected)
                        })
                    })
                    .count()
                    != 1
                {
                    return Err(
                        format!("missing unique committed capacity evidence: {committed}").into(),
                    );
                }
            }
            self.check(event)?;
        }
        Ok(events)
    }

    fn check(&mut self, event: &oteryn_dev_client::SessionEvent) -> TestResult {
        use oteryn_dev_client::SessionEvent;

        if let SessionEvent::InventoryCapacity(delta) = event {
            // Capacity is an advisory sidecar first sent after admission. Keep the
            // first reading across transport replacement and fresh admission.
            let baseline = self.capacity.get_or_insert(delta.value);
            if *baseline != delta.value {
                return Err(format!(
                    "unexpected capacity change during S15b: baseline={baseline:?} observed={delta:?}"
                ).into());
            }
        }
        if matches!(
            event,
            SessionEvent::Inventory(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_)
                | SessionEvent::AchievementEarned(_)
        ) {
            return Err(format!("unexpected collateral change during S15b: {event:?}").into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod collateral_tests {
    use super::*;

    #[test]
    fn initial_capacity_is_observed_and_subsequent_change_is_rejected() {
        use oteryn_dev_client::SessionEvent;
        use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
        let sample = |sequence, free| {
            SessionEvent::InventoryCapacity(oteryn_dev_client::AppliedDelta {
                server_sequence: sequence,
                base_revision: sequence - 1,
                new_revision: sequence,
                value: InventoryCapacity {
                    capacity: 60_000,
                    free,
                },
            })
        };
        let mut collateral = Collateral::default();
        assert!(collateral.check(&sample(1, 37_730)).is_ok());
        assert!(collateral.check(&sample(2, 37_730)).is_ok());
        assert!(collateral.check(&sample(3, 37_729)).is_err());
    }
}

pub(super) fn require_exact_logout_lock(
    session_id: &[u8; 16],
    retry_after_ms: u32,
    fresh_rat: Option<oteryn_dev_client::EntityRef>,
) -> TestResult {
    let log = std::fs::read_to_string(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
    let binding = format!("session={}", uuid_text(session_id));
    let mut decisions = log.lines().filter(|line| {
        let has = |token| line.split_whitespace().any(|field| field == token);
        has("event=logout_pve_lock") && has(&binding)
    });
    let line = decisions
        .next()
        .ok_or("step=logout-refusal missing owner lock decision")?;
    let number = |key: &str| -> TestResult<u64> {
        let value = line
            .split_whitespace()
            .filter_map(|token| token.split_once('='))
            .find_map(|(name, value)| (key == name).then_some(value))
            .ok_or(key)?;
        Ok(value.parse()?)
    };
    let until_us = number("until_us")?;
    let owner_us = number("owner_us")?;
    let remaining_us = until_us
        .checked_sub(owner_us)
        .ok_or("step=logout-refusal owner lock had already expired")?;
    if let Some(rat) = fresh_rat {
        let attacker = format!("attacker={}", uuid_text(&rat.identity));
        let generation = format!("generation={}", rat.generation);
        let last_swing = log
            .lines()
            .filter(|line| {
                let has = |token| line.split_whitespace().any(|field| field == token);
                has("event=monster_melee_swing")
                    && has(&binding)
                    && has(&attacker)
                    && has(&generation)
                    && !has("outcome=rejected")
            })
            .filter_map(|line| {
                line.split_whitespace()
                    .find_map(|field| field.strip_prefix("owner_us="))
                    .and_then(|value| value.parse::<u64>().ok())
            })
            .filter(|at| *at <= owner_us)
            .max();
        let last_swing =
            last_swing.ok_or("step=logout-refusal missing exact Rat swing on owner clock")?;
        if !fresh_pve_lock(last_swing, owner_us, until_us, retry_after_ms) {
            return Err(format!("step=logout-refusal expected a fresh 60s lock from Rat swing at {last_swing}: {line}").into());
        }
    }
    if decisions.next().is_some()
        || !line
            .split_whitespace()
            .any(|field| field.starts_with("trace="))
        || !(1..=60_000_000).contains(&remaining_us)
        || remaining_us.div_ceil(1_000) != u64::from(retry_after_ms)
        || number("retry_ms")? != u64::from(retry_after_ms)
    {
        return Err(format!(
            "step=logout-refusal retry_after_ms={retry_after_ms} disagrees with {line}"
        )
        .into());
    }
    evidence(&format!("S15B_OWNER_LOGOUT {line}"));
    Ok(())
}

fn fresh_pve_lock(swing_us: u64, sample_us: u64, expiry_us: u64, retry_ms: u32) -> bool {
    expiry_us.checked_sub(swing_us) == Some(60_000_000)
        && expiry_us
            .checked_sub(sample_us)
            .is_some_and(|remaining| remaining.div_ceil(1_000) == u64::from(retry_ms))
        && (55_000..=60_000).contains(&retry_ms)
}

#[test]
fn a_fresh_pve_lock_rejects_a_shortened_or_stale_deadline() {
    assert!(fresh_pve_lock(10_000, 1_010_000, 60_010_000, 59_000));
    assert!(!fresh_pve_lock(10_000, 10_000, 1_010_000, 1_000));
    assert!(!fresh_pve_lock(10_000, 59_010_000, 60_010_000, 1_000));
    assert!(!fresh_pve_lock(10_000, 1_010_000, 59_010_000, 58_000));
}

// Observe the same admission before and after LOGOUT. A grace release requires a
// control-loss epoch, which terminal release retains in the original session row.
async fn observe_logout_session(
    connection: &mut sqlx::PgConnection,
    session: &[u8],
) -> TestResult<(i16, bool, bool)> {
    Ok(tokio::time::timeout(
        Duration::from_secs(3),
        sqlx::query_as(
            "SELECT session_state, current_transport_ref IS NOT NULL, control_loss_epoch IS NOT NULL \
             FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid",
        )
        .bind(session)
        .fetch_one(connection),
    )
    .await??)
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let Some(capture_dir) = std::env::var_os("OTERYN_S15B_CAPTURE_DIR")
        .or_else(|| std::env::var_os("E2E_ALL_CAPTURE_DIR"))
    else {
        evidence("e2e_all scenario=S15b.client status=FAIL evidence=missing-capture-directory");
        return;
    };
    match verdict::indexed_timeout(
        Duration::from_secs(240),
        verdict::observe(oteryn_dev_client::native_session::trace_client_frames(
            oteryn_dev_client::native_session::capture_qualification_transcript(journey(
                clients,
                Path::new(&capture_dir),
            )),
        )),
    )
    .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=S15b.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=S15b.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=S15b.client status=FAIL evidence=timeout"),
    }
}
