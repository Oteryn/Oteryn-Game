//! W02 player scenario, derived from the matrix/re-audit row and the
//! `boss_activity_wire` owner:
//! 1. Query the admitted character's boss cooldowns; expect an accepted, bounded
//!    native reply with no Faceless Bane cooldown for a fresh character.
//! 2. Walk the compiled world toward an authored Faceless Bane lever cell and send
//!    `BOSS_LEVER(oteryn:boss.faceless_bane)`; expect either an accepted activity
//!    reply plus the Instance scope/position deltas, or a typed refusal identifying
//!    the first unmet player prerequisite (position, level 250, party count,
//!    cooldown, capacity, or content).
//! 3. In an accepted fresh Instance, find the served boss entity, attack it through
//!    native combat until its removal/death frames, and require return to Channel.
//! 4. Query cooldowns and the personal reward chest; require the new boss deadline,
//!    participation kill progress, and a nonempty personal reward group.
//! 5. Send the lever command again while its deadline is active; require the typed
//!    `Cooldown` refusal and no second Instance handoff.
//! 6. Log out normally, obtain a fresh admission, and query cooldown/reward state
//!    again; require the same durable deadline and personal reward group.
//!
//! This journey always performs steps 1 and 2. If the ordinary node-boot character
//! cannot legitimately reach/qualify for the lever, its runtime refusal is the row
//! verdict and the later dependent steps are reported as unproven rather than
//! fabricated.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::boss_encounter as wire;

pub(super) const BOSS: &str = "oteryn:boss.faceless_bane";
const LEVERS: &[TilePos] = &[
    TilePos {
        x: 33638,
        y: 32562,
        floor: -13,
    },
    TilePos {
        x: 33639,
        y: 32562,
        floor: -13,
    },
    TilePos {
        x: 33640,
        y: 32562,
        floor: -13,
    },
    TilePos {
        x: 33641,
        y: 32562,
        floor: -13,
    },
    TilePos {
        x: 33642,
        y: 32562,
        floor: -13,
    },
];

fn lever_route_gap(from: TilePos) -> String {
    format!(
        "step-2-lever-walk:observed=no-route-from-{from:?};need=walk-to-authored-Faceless-Bane-lever;source=tools/qualification/node_boot/run.sh:139"
    )
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(240), verdict::observe(journey(clients)))
            .await;
    match result {
        Ok(Ok(())) => evidence(&format!(
            "e2e_all scenario=W02.full status=PASS seconds={:.3} evidence=lever-instance-defeat-cooldown-participation-reward-fresh-admission",
            started.elapsed().as_secs_f64()
        )),
        Ok(Err(error)) => {
            evidence(&format!("W02_GAP {error}"));
            evidence(&format!(
                "e2e_all scenario=W02.full status=FAIL seconds={:.3} evidence={}",
                started.elapsed().as_secs_f64(),
                evidence_token(&error.to_string())
            ));
        }
        Err(_) => {
            evidence(
                "W02_GAP step=journey observed=240s-timeout need=completed-native-boss-lifecycle",
            );
            evidence(&format!(
                "e2e_all scenario=W02.full status=FAIL seconds={:.3} evidence=step-timeout:240s;need=completed-native-boss-lifecycle",
                started.elapsed().as_secs_f64()
            ));
        }
    }
}

fn evidence_token(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || "-_.:=,;".contains(character) {
                character
            } else {
                '-'
            }
        })
        .collect()
}

async fn command(
    client: &mut DevClientSession,
    kind: u32,
    payload: &[u8],
) -> TestResult<oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse> {
    Ok(client
        .session_mut()
        .gated_command(wire::CAPABILITY_BOSS_ENCOUNTER_V1, kind, payload)
        .await?)
}

use oteryn_dev_client::client_runtime::boss_encounter as client_wire;

async fn cooldowns(client: &mut DevClientSession) -> TestResult<client_wire::Snapshot> {
    let reply = command(client, wire::COMMAND_TYPE_BOSS_COOLDOWNS, &[]).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("cooldown query refused: {reply:?}").into());
    }
    client_wire::decode(&reply.payload).ok_or_else(|| "malformed boss cooldown reply".into())
}

async fn rewards(client: &mut DevClientSession) -> TestResult<client_wire::RewardChest> {
    let reply = command(client, wire::COMMAND_TYPE_BOSS_REWARD_OPEN, &[]).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("reward query refused: {reply:?}").into());
    }
    client_wire::decode_rewards(&reply.payload).ok_or_else(|| "malformed boss reward reply".into())
}

async fn prepare_lever_character(clients: &SeamClients<'_>) -> TestResult {
    use sqlx::{Connection, PgConnection};

    // Materialize the ordinary saved Channel position before placing the released Character.
    let mut initial = connect_world(clients, 0xb1).await?;
    harness_support::asserted_logout(&mut initial, clients.url).await?;
    let character = clients.characters.get(1).ok_or("missing W02 character")?;
    let at = LEVERS[1];
    const LEVEL: i64 = 250;
    // Global: https://tibia.fandom.com/wiki/Experience_Table
    const EXPERIENCE: i64 = (((LEVEL - 6) * LEVEL + 17) * LEVEL - 12) / 6 * 100;
    let mut database = PgConnection::connect(clients.url).await?;
    let mut fixture = database.begin().await?;
    let placement = sqlx::query(
        "UPDATE game_character_last_positions
            SET tile_x = $1, tile_y = $2, tile_floor = $3, write_sequence = write_sequence + 1
          WHERE character_id = encode($4, 'hex')::uuid AND world_id = encode($5, 'hex')::uuid",
    )
    .bind(i32::from(at.x))
    .bind(i32::from(at.y))
    .bind(-i16::from(at.floor))
    .bind(character.as_slice())
    .bind(clients.world.as_slice())
    .execute(&mut *fixture)
    .await?;
    let level = sqlx::query(
        "UPDATE game_character_progression_state SET level = $1, total_experience = $2
          WHERE character_id = encode($3, 'hex')::uuid AND level < $1",
    )
    .bind(LEVEL)
    .bind(EXPERIENCE)
    .bind(character.as_slice())
    .execute(&mut *fixture)
    .await?;
    if placement.rows_affected() != 1 || level.rows_affected() != 1 {
        return Err("W02 placement and level fixture require one fresh released Character".into());
    }
    fixture.commit().await?;
    evidence(&format!(
        "FIXTURE_PLACEMENT row=W02.full character={} tile={at:?}",
        uuid_text(character)
    ));
    evidence(&format!(
        "FIXTURE row=W02.full character={} level={LEVEL} total_experience={EXPERIENCE}",
        uuid_text(character)
    ));
    Ok(())
}

async fn durable_inventory(
    database: &mut sqlx::PgConnection,
    character: &[u8; 16],
) -> TestResult<Vec<serde_json::Value>> {
    Ok(sqlx::query_scalar(
        "WITH RECURSIVE edges AS (
             SELECT item_instance_id, parent_item_instance_id, placement_ordinal FROM game_item_container_entries
             UNION ALL
             SELECT item_instance_id, parent_item_instance_id, placement_ordinal FROM game_item_nested_entries
         ), carried (id, parent, ordinal, root_slot, path) AS (
             (
                 SELECT item_instance_id, NULL::uuid, NULL::numeric, 0::smallint, ARRAY[item_instance_id]
                   FROM game_item_container_slots WHERE character_id = encode($1, 'hex')::uuid
                 UNION ALL
                 SELECT item_instance_id, NULL::uuid, NULL::numeric, slot, ARRAY[item_instance_id]
                   FROM game_character_equipment_slots WHERE character_id = encode($1, 'hex')::uuid
             )
             UNION ALL
             SELECT e.item_instance_id, e.parent_item_instance_id, e.placement_ordinal, c.root_slot,
                    c.path || e.item_instance_id
               FROM carried c JOIN edges e ON e.parent_item_instance_id = c.id
              WHERE NOT e.item_instance_id = ANY(c.path)
         )
         SELECT jsonb_build_object('id', i.item_instance_id, 'world', i.world_id,
                 'definition', ARRAY[i.definition_family, i.definition_production_key, i.definition_revision_ref],
                 'quantity', i.quantity, 'lifecycle', i.lifecycle, 'parent', c.parent,
                 'ordinal', c.ordinal, 'slot', c.root_slot)
           FROM carried c JOIN game_item_instances i ON i.item_instance_id = c.id
          ORDER BY i.item_instance_id, c.path",
    )
    .bind(character.as_slice())
    .fetch_all(database)
    .await?)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    use sqlx::Connection;

    prepare_lever_character(clients).await?;
    let mut client = connect_world(clients, 0xb2).await?;
    if tile(client.world_spatial().actor_position)? != LEVERS[1] {
        return Err("W02 did not enter at the declared lever approach tile".into());
    }
    let character = clients.characters.get(1).ok_or("missing W02 character")?;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let carried_before = durable_inventory(&mut database, character).await?;
    let before = cooldowns(&mut client).await?;
    if !before.cooldowns.is_empty()
        || !before.progress.is_empty()
        || before.points != 0
        || before.cooldown_next.is_some()
        || before.progress_next.is_some()
        || !rewards(&mut client).await?.entries.is_empty()
    {
        return Err("W02 requires a fresh character with no cooldown, credit, or reward".into());
    }

    defeat(&mut client, clients, Some(LEVERS[0])).await?;
    let after = cooldowns(&mut client).await?;
    let chest = rewards(&mut client).await?;
    let [reward] = chest.entries.as_slice() else {
        return Err(format!("expected exactly one Faceless Bane reward: {chest:?}").into());
    };
    let [(key, deadline)] = after.cooldowns.as_slice() else {
        return Err(format!("expected exactly one cooldown: {after:?}").into());
    };
    // Global: https://tibia.fandom.com/wiki/Faceless_Bane (20-hour cooldown).
    // Global: https://tibia.fandom.com/wiki/Reward_Chest (seven-day retention).
    const COOLDOWN_MS: u64 = 20 * 60 * 60 * 1_000;
    const REWARD_MS: u64 = 7 * 24 * 60 * 60 * 1_000;
    if key != BOSS
        || after.progress != [(BOSS.to_owned(), 1)]
        || after.cooldown_next.is_some()
        || after.progress_next.is_some()
        || reward.boss_key != BOSS
        || reward.minted_at_unix_ms.checked_add(REWARD_MS) != Some(reward.expires_at_unix_ms)
        || reward.item_count == 0
    {
        return Err(
            format!("incorrect cooldown, participation, or reward: {after:?} {chest:?}").into(),
        );
    }

    let payload =
        wire::encode_boss_key(BOSS).map_err(|error| format!("step-5-lever-encode:{error:?}"))?;
    let old_session = client.join_snapshot().game_session_id;
    let position = client.world_spatial().actor_position;
    let inventory = client
        .inventory()
        .ok_or("missing inventory before cooldown refusal")?
        .clone();
    let repeated = command(&mut client, wire::COMMAND_TYPE_BOSS_LEVER, &payload).await?;
    let repeated_reply = wire::decode_boss_activity_reply(&repeated.payload)
        .map_err(|error| format!("step-5-cooldown-refusal-decode:{error:?} {repeated:?}"))?;
    if repeated.status == CommandStatus::Rejected {
        evidence(&format!(
            "W02_REFUSAL session={old_session:?} command_id={} server_sequence={} reply={repeated_reply:?}",
            repeated.command_id, repeated.server_sequence
        ));
    }
    if repeated.status != CommandStatus::Rejected
        || repeated_reply != wire::BossActivityReply::Refused(wire::BossActivityRefusal::Cooldown)
        || client.join_snapshot().game_session_id != old_session
        || client.world_spatial().actor_position != position
        || client.inventory() != Some(&inventory)
    {
        return Err(format!("expected typed Cooldown with unchanged state: {repeated:?}").into());
    }
    check_collateral(&mut client)?;

    harness_support::asserted_logout(&mut client, clients.url).await?;
    check_collateral(&mut client)?;
    let mut fresh = connect_world(clients, 0xb3).await?;
    if fresh.join_snapshot().game_session_id == old_session
        || fresh.world_spatial().actor_position != position
        || !same_carried_items(
            fresh.inventory().ok_or("missing relog inventory")?,
            &inventory,
        )
    {
        return Err("fresh admission changed the character position or carried inventory".into());
    }
    let durable = cooldowns(&mut fresh).await?;
    let durable_chest = rewards(&mut fresh).await?;
    if durable.cooldowns != after.cooldowns
        || durable.progress != after.progress
        || durable.points != after.points
        || durable.cooldown_next.is_some()
        || durable.progress_next.is_some()
        || durable_chest.entries != chest.entries
    {
        return Err(format!(
            "boss state changed after fresh admission: {durable:?} {durable_chest:?}"
        )
        .into());
    }

    if durable_inventory(&mut database, character).await? != carried_before {
        return Err("W02 changed durable carried inventory, including nested custody".into());
    }
    let stored = sqlx::query_as::<_, (i64, i64, i64, i64, i64, i32, i64)>(
        "SELECT a.opened_at, c.available_at, p.kill_count::bigint, p.boss_points::bigint,
                r.minted_at, r.item_count, r.expires_at
           FROM game_character_boss_cooldowns c
           JOIN game_boss_room_activities a ON a.admission = c.admission AND a.boss_key = c.boss_key
           JOIN game_character_bosstiary_progress p ON p.character_id = c.character_id AND p.boss_key = c.boss_key
           JOIN game_character_boss_reward_chests r
             ON r.character_id = c.character_id AND r.boss_key = c.boss_key
            AND r.death_id = a.defeat_id AND r.world_id = a.world_id
          WHERE c.character_id = encode($1, 'hex')::uuid AND c.boss_key = $2
            AND r.death_id = encode($3, 'hex')::uuid AND r.world_id = encode($4, 'hex')::uuid",
    )
    .bind(character.as_slice())
    .bind(BOSS)
    .bind(reward.death.as_slice())
    .bind(clients.world.as_slice())
    .fetch_all(&mut database)
    .await?;
    let [(opened, stored_deadline, count, points, minted, items, expires)] = stored.as_slice()
    else {
        return Err(format!("expected exactly one durable boss settlement: {stored:?}").into());
    };
    if u64::try_from(*opened)?.checked_add(COOLDOWN_MS) != Some(*deadline)
        || u64::try_from(*stored_deadline)? != *deadline
        || *count != 1
        || u64::try_from(*points)? != durable.points
        || u64::try_from(*minted)? != reward.minted_at_unix_ms
        || u32::try_from(*items)? != reward.item_count
        || u64::try_from(*expires)? != reward.expires_at_unix_ms
    {
        return Err(format!(
            "durable boss settlement disagrees with the wire or Global timer: {stored:?}"
        )
        .into());
    }
    Ok(())
}

fn same_carried_items(
    observed: &oteryn_protocol_oteryn::item_view::CharacterInventory,
    expected: &oteryn_protocol_oteryn::item_view::CharacterInventory,
) -> bool {
    use oteryn_protocol_oteryn::item_view::ItemEntry;
    // Handles are session-scoped. Compare the durable item fields and exact slot/order.
    let item = |entry: &ItemEntry| {
        (
            entry.item_definition_ref,
            entry.appearance_id,
            entry.count,
            entry.sub_type,
        )
    };
    observed.main_backpack.as_ref().map(item) == expected.main_backpack.as_ref().map(item)
        && observed
            .entries
            .iter()
            .map(item)
            .eq(expected.entries.iter().map(item))
        && observed
            .equipment
            .iter()
            .map(|entry| (entry.slot, item(&entry.item)))
            .eq(expected
                .equipment
                .iter()
                .map(|entry| (entry.slot, item(&entry.item))))
}

pub(super) fn check_collateral(client: &mut DevClientSession) -> TestResult {
    assert_no_collateral(client.take_events())?;
    if !client.take_duplicate_outcomes().is_empty() {
        return Err("duplicate command outcome in W02 journey".into());
    }
    Ok(())
}

pub(super) fn assert_no_collateral(frames: Vec<oteryn_dev_client::SessionEvent>) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    for frame in frames {
        if matches!(
            frame,
            SessionEvent::Inventory(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_)
        ) {
            return Err(format!("unexpected inventory or container publication: {frame:?}").into());
        }
    }
    Ok(())
}

pub(super) async fn defeat_faceless_bane(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
) -> TestResult {
    defeat(client, clients, None).await
}

async fn defeat(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    required_lever: Option<TilePos>,
) -> TestResult {
    // Make the real walking attempt before operating the lever. `route` uses the
    // same immutable production map facts and bound as the other full-row phases.
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let from = tile(client.world_spatial().actor_position)?;
    let path = route(world, from, |at| match required_lever {
        Some(expected) => at == expected,
        None => LEVERS.contains(&at),
    })
    .ok_or_else(|| lever_route_gap(from))?;
    if let Some(lever) = required_lever {
        let mut at = from;
        for direction in path {
            at = destination(world, at, direction).ok_or("W02 route lost its planned landing")?;
            harness_support::route_step_expected(client, direction, at).await?;
            check_collateral(client)?;
        }
        if tile(client.world_spatial().actor_position)? != lever {
            return Err("W02 did not reach the exact lever tile".into());
        }
    } else {
        walk(client, world, &path).await?;
    }
    let lever_position = client.world_spatial().actor_position;
    let channel_session = client.join_snapshot().game_session_id;

    let payload =
        wire::encode_boss_key(BOSS).map_err(|error| format!("step-2-lever-encode:{error:?}"))?;
    check_collateral(client)?;
    let lever = command(client, wire::COMMAND_TYPE_BOSS_LEVER, &payload).await?;
    let activity = wire::decode_boss_activity_reply(&lever.payload).map_err(|error| {
        format!(
            "step-2-lever-reply:status={:?};decode={error:?}",
            lever.status
        )
    })?;
    match activity {
        wire::BossActivityReply::Refused(reason) => {
            // This is a real server decision after the native command, not a
            // source-derived verdict. Preserve the exact typed refusal in evidence.
            evidence(&format!(
                "W02_REFUSAL session={channel_session:?} command_id={} server_sequence={} reply={reason:?}",
                lever.command_id, lever.server_sequence
            ));
            return Err(format!(
                "step-2-lever-entry:observed-status={:?},refusal={reason:?};need=reachable-authored-lever-and-legitimate-level-250-party",
                lever.status
            ).into());
        }
        wire::BossActivityReply::Accepted { handoff, .. }
            if lever.status == CommandStatus::Accepted =>
        {
            // The accepted result names the handoff on the source session.
            // Only then service the independently validated destination snapshot.
            if client.join_snapshot().game_session_id != channel_session {
                return Err(
                    "step-2-instance-snapshot arrived before accepted lever handoff".into(),
                );
            }
            let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
            while client.join_snapshot().game_session_id == channel_session {
                if tokio::time::Instant::now() >= deadline {
                    return Err(format!(
                        "step-2-accepted handoff {handoff:?} missing instance snapshot"
                    )
                    .into());
                }
                client.service_liveness(Duration::from_millis(25)).await?;
                check_collateral(client)?;
            }
            let instance_session = client.join_snapshot().game_session_id;
            let scope = client
                .session_mut()
                .activity_scope()
                .ok_or("step-2-instance snapshot missing validated activity scope")?;
            if scope.handoff != handoff
                || scope.source_session != *channel_session.as_bytes()
                || scope.session != *instance_session.as_bytes()
                || !matches!(
                    scope.scope,
                    oteryn_protocol_oteryn::activity_scope::ActivityScope::Instance { .. }
                )
            {
                return Err(format!("step-2-unexpected activity handoff {scope:?}").into());
            }
            let instance_position = client.world_spatial().actor_position;
            if instance_session == channel_session || instance_position == lever_position {
                return Err(format!(
                    "step-2-instance-deltas:observed-reply=Accepted-handoff-{handoff:?},session-changed={},position-changed={};need=Instance-scope-and-position-deltas",
                    instance_session != channel_session,
                    instance_position != lever_position
                )
                .into());
            }
        }
        other => {
            return Err(format!("step-2-lever-entry:observed-status={:?},reply={other:?};need=accepted-consistent-handoff", lever.status).into());
        }
    }
    let instance_session = client.join_snapshot().game_session_id;

    // The accepted branch must observe a real boss before combat. It deliberately
    // fails with the served frames when the handoff did not publish the entity;
    // it never substitutes a defeated/timeout control command for a player kill.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let target = loop {
        if let Some(entities) = client.world_entities() {
            let mut candidates = entities.iter().filter(|entity| {
                entity.kind == oteryn_dev_client::EntityKind::Creature
                    && entity
                        .display_name
                        .is_some_and(|name| name.as_str() == Ok("Faceless Bane"))
            });
            if let Some(entity) = candidates.next() {
                if candidates.next().is_some() {
                    return Err("more than one Faceless Bane identity in the instance".into());
                }
                break *entity;
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("step-3-boss-combat:observed=accepted-handoff-without-creature-frame;need=served-instance-boss-entity".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        check_collateral(client)?;
    };
    let attack = client
        .session_mut()
        .attack_target(Some(&target.entity))
        .await?;
    if attack.disposition != oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok {
        return Err(
            format!("step-3-boss-combat:observed={attack:?};need=accepted-native-attack").into(),
        );
    }
    let defeat_deadline = tokio::time::Instant::now() + Duration::from_secs(150);
    verdict::Harness::global().bounded_wait(defeat_deadline, "bounded-observation");
    while client
        .world_entities()
        .is_some_and(|entities| entities.iter().any(|entity| entity.entity == target.entity))
    {
        if tokio::time::Instant::now() >= defeat_deadline {
            client.session_mut().attack_target(None).await?;
            return Err("step-3-boss-combat:observed=attack-accepted-boss-still-present-after-150s;need=legitimately-earned-combat-strength-or-longer-budget".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        check_collateral(client)?;
    }
    client.session_mut().attack_target(None).await?;
    let return_deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while client.join_snapshot().game_session_id == instance_session
        || client.world_spatial().actor_position != lever_position
    {
        if tokio::time::Instant::now() >= return_deadline {
            return Err(format!(
                "step-3-return-to-channel:observed-session-changed={},position={:?};need=new-Channel-session-at-{lever_position:?}",
                client.join_snapshot().game_session_id != instance_session,
                client.world_spatial().actor_position
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        check_collateral(client)?;
    }
    Ok(())
}
