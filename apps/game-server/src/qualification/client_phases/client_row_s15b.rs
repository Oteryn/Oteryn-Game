//! S15b client replay capture: the in-fight logout refusal after a real rat fight. Character one
//! walks out of town protection, attacks an exact Rat placed by the qualification spawn fixture,
//! and sends the native LOGOUT while in
//! fight; the server refuses it (`InFight`), and logout on a protection tile
//! is accepted. The capture preserves the full admission-to-logout wire exchange.
use super::*;
use oteryn_dev_client::EntityKind;
use oteryn_protocol_oteryn::{attack::AttackIntentDisposition, logout::LogoutResult};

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
        if outcome.disposition != StepDisposition::Moved {
            evidence(&format!(
                "S15B_STEP_REFUSED command_id={} server_sequence={} disposition={:?}",
                outcome.command_id, outcome.result_server_sequence, outcome.disposition
            ));
            if outcome.disposition == StepDisposition::Blocked {
                let at = tile(client.world_spatial().actor_position)?;
                let occupants = client.world_entities().into_iter().flat_map(|view| {
                    view.iter().filter_map(|entry| {
                        (tile(entry.position).ok() == Some(expected)).then_some(entry.entity)
                    })
                });
                let occupant = harness_support::route_occupant(at == from, occupants)?;
                evidence(&format!("S15B_STEP_OCCUPANT at={expected:?} entity={occupant:?}"));
            }
        }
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
    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_S15B_CLIENT_ACCOUNT").await?;
    let (accounts, characters) = dedicated.replace_slot(clients, 1)?;
    let clients = &SeamClients { accounts: &accounts, characters: &characters, ..*clients };
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    // Save a position outside protection first. The captured admission can then
    // initiate combat before its fresh-admission monster protection expires.
    let mut setup = connect_character(clients, 0x63, 1).await?;
    let mut collateral = Collateral::default();
    collateral.require_admission_capacity(&mut setup).await?;
    // Use a connected exit beyond the northern full-row arena, including the
    // unprotected streets that lead around the temple walls.
    let outside_client_arena = |at: TilePos| {
        at.floor == TOWN.floor && at.x <= TOWN.x - 10 && logout_enabled(world, at)
    };
    let path = route_avoiding(
        world,
        tile(setup.world_spatial().actor_position)?,
        outside_client_arena,
        |at| at.y >= 32231 || at.x <= TOWN.x - 7,
    )
    .ok_or("step=setup need=connected-western-client-exit")?;
    walk_s15b(&mut collateral, &mut setup, world, &path).await?;
    let starting_position = setup.world_spatial().actor_position;
    if !outside_client_arena(tile(starting_position)?) {
        return Err("step=setup client did not reach its separate combat area".into());
    }
    evidence(&format!("S15B_CLIENT_ARENA position={starting_position:?}"));
    harness_support::asserted_logout(&mut setup, clients.url).await?;
    collateral.take_checked_events(&mut setup)?;
    drop(setup);
    oteryn_dev_client::native_session::capture_qualification_transcript(capture_combat(
        clients,
        capture_dir,
        world,
        starting_position,
    ))
    .await
}

fn logout_enabled(world: &BundleWorld, at: TilePos) -> bool {
    world
        .base()
        .tile(at.x, at.y, at.floor)
        .is_some_and(|tile| !tile.protection_zone() && !tile.no_logout())
}

async fn capture_combat(
    clients: &SeamClients<'_>,
    capture_dir: &Path,
    world: &BundleWorld,
    starting_position: ActorPosition,
) -> TestResult<String> {
    let mut collateral = Collateral::default();
    let mut durability = tokio::time::timeout(
        Duration::from_secs(3),
        sqlx::PgConnection::connect(clients.url),
    )
    .await??;
    let durable_before = durable_inventory(&mut durability, clients).await?;
    let mut client = connect_character(clients, 0x64, 1).await?;
    collateral.require_admission_capacity(&mut client).await?;
    let inventory = client
        .inventory()
        .ok_or("step=setup missing inventory")?
        .clone();
    let initial_position = client.world_spatial().actor_position;
    let session_id = client.join_snapshot().game_session_id;
    if initial_position != starting_position
        || !client
            .session_mut()
            .combat_state()
            .is_some_and(|state| !state.in_fight && state.target.is_none())
    {
        return Err("step=setup expected the saved position and no combat lock".into());
    }
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let spawn = request_spawn(session.clone(), "oteryn:creature.rat".into())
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
    let here = tile(client.world_spatial().actor_position)?;
    let rat = tile(target.position)?;
    let staging = route_avoiding(
        world,
        here,
        |at| at.floor == rat.floor && at.x.abs_diff(rat.x).max(at.y.abs_diff(rat.y)) == 2,
        |at| logout_enabled(world, at) && at != rat,
    )
    .ok_or("step=attack no unprotected tile outside Rat melee range")?;
    walk_s15b(&mut collateral, &mut client, world, &staging).await?;
    let current = tile(
        client
            .world_entities()
            .and_then(|view| view.get(&rat_ref))
            .ok_or("step=attack exact Rat left view before selection")?
            .position,
    )?;
    let here = tile(client.world_spatial().actor_position)?;
    if current.floor != here.floor
        || current.x.abs_diff(here.x).max(current.y.abs_diff(here.y)) <= 1
    {
        return Err("step=attack expected exact Rat outside melee range before selection".into());
    }
    evidence(&format!(
        "S15B_CLIENT_TARGET before_selection actor={here:?} rat={current:?} id={rat_ref:?}"
    ));
    if !client
        .session_mut()
        .combat_state()
        .is_some_and(|state| state.target.is_none())
    {
        return Err("step=attack expected no selected target".into());
    }
    let modes = client
        .session_mut()
        .combat_state()
        .ok_or("step=attack missing combat state")?
        .modes;
    collateral.take_checked_events(&mut client)?;
    let (selected, selection_reply) = client
        .session_mut()
        .attack_target_with_result(Some(&rat_ref))
        .await?;
    evidence(&format!(
        "S15B_CLIENT_COMMAND attack-target result={selection_reply:?}"
    ));
    if selected.disposition != AttackIntentDisposition::Ok {
        return Err(format!(
            "step=attack expected successful selection of {rat_ref:?}, observed {selected:?}"
        )
        .into());
    }
    full_row_s15b::wait_combat_state(&mut client, Some(rat_ref), &modes, "step=attack").await?;
    let rat = tile(
        client
            .world_entities()
            .and_then(|view| view.get(&rat_ref))
            .ok_or("step=attack exact Rat left view after selection")?
            .position,
    )?;
    let approach = route_avoiding(
        world,
        tile(client.world_spatial().actor_position)?,
        |at| at.floor == rat.floor && at.x.abs_diff(rat.x).max(at.y.abs_diff(rat.y)) == 1,
        |at| logout_enabled(world, at) && at != rat,
    )
    .ok_or("step=attack no unprotected approach after target selection")?;
    walk_s15b(&mut collateral, &mut client, world, &approach).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        collateral.take_checked_events(&mut client)?;
        if client
            .session_mut()
            .combat_state()
            .is_some_and(|state| state.in_fight)
            && owner_rat_aggression(&read_owner_log()?, &session, rat_ref)?.is_some()
        {
            break;
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(
                "step=attack missing player aggression against the exact Rat and active combat lock"
                    .into(),
            );
        }
        client
            .service_liveness(remaining.min(Duration::from_millis(25)))
            .await?;
    }
    let (cleared, clear_reply) = client.session_mut().attack_target_with_result(None).await?;
    evidence(&format!(
        "S15B_CLIENT_COMMAND clear-target result={clear_reply:?}"
    ));
    if cleared.disposition != AttackIntentDisposition::Ok {
        return Err(
            format!("step=attack expected successful target clear, observed {cleared:?}").into(),
        );
    }
    full_row_s15b::wait_combat_state(&mut client, None, &modes, "step=clear-attack-target").await?;
    if !client
        .session_mut()
        .combat_state()
        .is_some_and(|state| state.in_fight)
    {
        return Err("step=clear-attack-target lost the active combat lock".into());
    }
    collateral.take_checked_events(&mut client)?;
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
    let refusal_vitals = client
        .actor_vitals()
        .copied()
        .ok_or("step=logout-refusal missing vitals")?;
    let refused = client.session_mut().logout().await?;
    let Some(LogoutResult::InFight { retry_after_ms }) = refused.result else {
        return Err(format!("step=logout-refusal observed {refused:?}, expected InFight").into());
    };
    let lock_deadline =
        require_exact_logout_lock(session_id.as_bytes(), retry_after_ms, Some(rat_ref))?;
    let refusal_events = collateral.take_checked_events(&mut client)?;
    require_unchanged_refusal_vitals(
        refusal_vitals,
        client.actor_vitals().copied(),
        &refusal_events,
    )?;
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
    let accepted = harness_support::asserted_logout_with_outcome(&mut client, clients.url).await?;
    require_active_pz_decision(&session, lock_deadline)?;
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
    evidence(&format!(
        "S15B_CLIENT_CHECK protection-zone=accepted-in-fight release=terminal-without-control-loss command_id={} server_sequence={}",
        accepted.command_id, accepted.result_server_sequence
    ));
    let transcript = oteryn_dev_client::native_session::take_qualification_transcript()
        .filter(|bytes| !bytes.is_empty())
        .ok_or("missing S15b live transcript")?;
    drop(client);
    let mut fresh = connect_character(clients, 0x65, 1).await?;
    collateral.require_admission_capacity(&mut fresh).await?;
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
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    collateral.take_checked_events(&mut fresh)?;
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
    capacity_stream: Option<(String, harness_support::CapacityAssertions)>,
    capacity: Option<oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity>,
}

impl Collateral {
    pub(super) async fn require_admission_capacity(
        &mut self,
        client: &mut oteryn_dev_client::DevClientSession,
    ) -> TestResult {
        let snapshot_sequence = client.last_server_sequence();
        let expected = snapshot_sequence.checked_add(1).ok_or("admission sequence exhausted")?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        loop {
            for event in self.take_checked_events(client)? {
                if let oteryn_dev_client::SessionEvent::InventoryCapacity(delta) = event {
                    if delta.server_sequence != expected {
                        return Err(format!("first capacity sequence {} expected {expected}", delta.server_sequence).into());
                    }
                    evidence(&format!("S15B_ADMISSION_CAPACITY server_sequence={expected}"));
                    return Ok(());
                }
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Err("missing capacity immediately after admission".into());
            }
            client.service_liveness(remaining.min(Duration::from_millis(25))).await?;
        }
    }

    pub(super) fn take_checked_events(
        &mut self,
        client: &mut oteryn_dev_client::DevClientSession,
    ) -> TestResult<Vec<oteryn_dev_client::SessionEvent>> {
        let events = client.take_events();
        for event in &events {
            if let oteryn_dev_client::SessionEvent::InventoryCapacity(delta) = event {
                let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
                let log = read_owner_log()?;
                let reports = || log.lines().filter(|line| {
                    owner_field(line, "event") == Some("inventory_capacity_read")
                        && owner_field(line, "session") == Some(session.as_str())
                });
                if self.capacity_stream.as_ref().is_none_or(|(id, _)| *id != session) {
                    let first = reports().next().ok_or("missing committed admission capacity")?;
                    let committed = oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity {
                        capacity: owner_number(first, "capacity")?.try_into()?,
                        free: owner_number(first, "free")?.try_into()?,
                    };
                    let carried = committed.capacity.checked_sub(committed.free)
                        .ok_or("invalid committed admission capacity")?;
                    self.capacity_stream = Some((session, harness_support::CapacityAssertions::new(
                        client.selected_capabilities(),
                        committed,
                        u64::from(carried),
                        owner_number(first, "sequence")?,
                    )?));
                }
                self.capacity_stream.as_mut().ok_or("missing capacity stream")?.1
                    .observe_capacity(delta.value, delta.server_sequence, &mut None)?;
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
) -> TestResult<u64> {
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
        let session = uuid_text(session_id);
        let aggression = owner_rat_aggression(&log, &session, rat)?
            .ok_or("step=logout-refusal missing player aggression against exact Rat")?;
        if aggression > owner_us {
            return Err("step=logout-refusal aggression arrived after owner decision".into());
        }
        let attacker = uuid_text(&rat.identity);
        let generation = rat.generation.to_string();
        let incoming = log
            .lines()
            .filter(|line| {
                owner_field(line, "event") == Some("monster_melee_swing")
                    && owner_field(line, "session") == Some(session.as_str())
                    && owner_field(line, "attacker") == Some(attacker.as_str())
                    && owner_field(line, "generation") == Some(generation.as_str())
                    && matches!(
                        owner_field(line, "outcome"),
                        Some("hit" | "blocked_or_miss" | "zero_roll")
                    )
            })
            .map(|line| owner_number(line, "owner_us"))
            .collect::<TestResult<Vec<_>>>()?;
        let incoming = incoming.into_iter().filter(|at| *at <= owner_us).max();
        let latest = aggression.max(incoming.unwrap_or(0));
        evidence(&format!(
            "S15B_LOCK_SOURCE player_us={aggression} rat_us={incoming:?} effective_us={latest}"
        ));
        if !fresh_pve_lock(latest, owner_us, until_us, retry_after_ms) {
            return Err(format!(
                "step=logout-refusal expected a fresh 60s lock from latest aggression at {latest}: {line}"
            ).into());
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
    Ok(until_us)
}

pub(super) fn owner_field<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    line.split_whitespace()
        .filter_map(|token| token.split_once('='))
        .find_map(|(key, value)| (key == name).then_some(value))
}

fn owner_number(line: &str, key: &str) -> TestResult<u64> {
    Ok(owner_field(line, key).ok_or(key)?.parse()?)
}

pub(super) fn read_owner_log() -> TestResult<String> {
    Ok(std::fs::read_to_string(required(
        "NODE_BOOT_CAST_EVIDENCE_LOG",
    )?)?)
}

fn owner_rat_aggression(
    log: &str,
    session: &str,
    rat: oteryn_dev_client::EntityRef,
) -> TestResult<Option<u64>> {
    let identity = uuid_text(&rat.identity);
    let generation = rat.generation.to_string();
    let Some(line) = log.lines().rev().find(|line| {
        owner_field(line, "event") == Some("player_rat_aggression")
            && owner_field(line, "session") == Some(session)
            && owner_field(line, "target") == Some(identity.as_str())
            && owner_field(line, "generation") == Some(generation.as_str())
    }) else {
        return Ok(None);
    };
    Ok(Some(owner_number(line, "owner_us")?))
}

pub(super) fn require_active_pz_decision(session: &str, previous_expiry: u64) -> TestResult {
    let log = std::fs::read_to_string(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
    let mut decisions = log.lines().filter(|line| {
        owner_field(line, "event") == Some("logout_pz_decision")
            && owner_field(line, "session") == Some(session)
    });
    let line = decisions
        .next()
        .ok_or("step=logout-in-protection-zone missing owner decision")?;
    if decisions.next().is_some()
        || owner_field(line, "trace").is_none()
        || !active_pz_lock(
            owner_number(line, "owner_us")?,
            owner_number(line, "until_us")?,
            previous_expiry,
        )
    {
        return Err(
            format!("step=logout-in-protection-zone expected a still-active lock: {line}").into(),
        );
    }
    evidence(&format!("S15B_OWNER_PZ_LOGOUT {line}"));
    Ok(())
}

fn active_pz_lock(owner_us: u64, until_us: u64, previous_expiry: u64) -> bool {
    owner_us < until_us && previous_expiry <= until_us
}

fn require_unchanged_refusal_vitals(
    before: oteryn_protocol_oteryn::actor_spell::ActorVitals,
    after: Option<oteryn_protocol_oteryn::actor_spell::ActorVitals>,
    frames: &[oteryn_dev_client::SessionEvent],
) -> TestResult {
    if after != Some(before) || frames.iter().any(|frame| {
        matches!(frame, oteryn_dev_client::SessionEvent::ActorVitals(delta) if delta.value != before)
    }) {
        return Err("step=logout-refusal changed actor vitals".into());
    }
    Ok(())
}

#[test]
fn attack_selection_and_other_rat_incarnations_do_not_prove_aggression() {
    let rat = oteryn_dev_client::EntityRef {
        identity: [0; 16],
        generation: 2,
    };
    let hit = "event=player_rat_aggression session=s target=00000000-0000-0000-0000-000000000000 generation=2 owner_us=100";
    assert_eq!(
        owner_rat_aggression("event=attack_target session=s", "s", rat).unwrap(),
        None
    );
    assert_eq!(
        owner_rat_aggression(&hit.replace("generation=2", "generation=1"), "s", rat).unwrap(),
        None
    );
    assert_eq!(owner_rat_aggression(hit, "s", rat).unwrap(), Some(100));
}

#[test]
fn refused_logout_rejects_restored_hp_even_if_the_final_vitals_match() {
    use oteryn_dev_client::{AppliedDelta, SessionEvent};
    use oteryn_protocol_oteryn::actor_spell::ActorVitals;
    let before = ActorVitals {
        health: 90,
        max_health: 100,
        ..Default::default()
    };
    let restored = ActorVitals {
        health: 100,
        ..before
    };
    assert!(require_unchanged_refusal_vitals(before, Some(before), &[]).is_ok());
    assert!(require_unchanged_refusal_vitals(before, Some(restored), &[]).is_err());
    let frames = [SessionEvent::ActorVitals(AppliedDelta {
        server_sequence: 1,
        base_revision: 1,
        new_revision: 2,
        value: restored,
    })];
    assert!(require_unchanged_refusal_vitals(before, Some(before), &frames).is_err());
}

#[test]
fn pz_logout_rejects_a_lock_expired_at_the_owner_decision() {
    assert!(active_pz_lock(99, 100, 100));
    assert!(!active_pz_lock(100, 100, 100));
    assert!(!active_pz_lock(101, 100, 100));
    assert!(!active_pz_lock(80, 90, 100));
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
pub(super) async fn observe_logout_session(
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
            journey(clients, Path::new(&capture_dir)),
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
