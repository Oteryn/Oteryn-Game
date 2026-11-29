//! C15 — hunting stamina drain, offline recovery, and XP effects.
//!
//! Verify a refused self-target, a single Rat kill with exact stamina and XP,
//! and offline recovery after a committed logout and fresh admission.

use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::{attack::AttackIntentDisposition, cyclopedia_character as character};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Progress {
    pub(super) xp: u64,
    pub(super) level: u32,
    pub(super) stamina: u16,
}

async fn progress(client: &mut DevClientSession) -> TestResult<Progress> {
    Ok(client_row_c15::progress(client).await?.0)
}

pub(super) fn decode_progress(payload: &[u8], vocation_selected: bool) -> TestResult<Progress> {
    if payload.len() != 42 + usize::from(vocation_selected)
        || payload.first() != Some(&(character::CharacterTab::GeneralStats as u8))
        || payload[33] > 1
    {
        return Err(format!("step-1 malformed GeneralStats frame: len={}", payload.len()).into());
    }
    let value = Progress {
        xp: u64::from_le_bytes(payload[1..9].try_into()?),
        level: u32::from_le_bytes(payload[9..13].try_into()?),
        stamina: u16::from_le_bytes(payload[29..31].try_into()?),
    };
    if value.level == 0 || value.stamina > 2_520 {
        return Err(format!("step-1 invalid GeneralStats values: {value:?}").into());
    }
    Ok(value)
}

pub(super) fn adjacent_hunt_target(
    entity: &oteryn_dev_client::WorldSpatialEntity,
    at: oteryn_protocol_oteryn::world_spatial::ActorPosition,
) -> bool {
    entity.kind == oteryn_dev_client::EntityKind::Creature
        && entity.position.floor == at.floor
        && entity
            .position
            .x
            .abs_diff(at.x)
            .max(entity.position.y.abs_diff(at.y))
            <= 1
        && entity
            .display_name
            .as_ref()
            .and_then(|name| name.as_str().ok())
            .is_some_and(|name| name == "Rat")
}

pub(super) fn check_hunt_event(event: &oteryn_dev_client::SessionEvent) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    if matches!(
        event,
        SessionEvent::Inventory(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::AchievementEarned(_)
    ) {
        return Err(format!("C15 unexpected collateral publication: {event:?}").into());
    }
    Ok(())
}

pub(super) fn check_hunt_events(client: &mut DevClientSession) -> TestResult {
    for event in client.take_events() {
        check_hunt_event(&event)?;
    }
    let duplicates = client.take_duplicate_outcomes();
    if !duplicates.is_empty() {
        return Err(format!("C15 unexpected duplicate outcomes: {duplicates:?}").into());
    }
    Ok(())
}

pub(super) async fn wait_for_combat_expiry(client: &mut DevClientSession) -> TestResult {
    if !client
        .session_mut()
        .combat_state()
        .is_some_and(|state| state.in_fight)
    {
        return Err("C15 kill did not publish an active combat lock".into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(920);
    verdict::Harness::global().bounded_wait(deadline, "combat-lock-expiry");
    loop {
        client.service_liveness(Duration::from_millis(250)).await?;
        check_hunt_events(client)?;
        if client
            .session_mut()
            .combat_state()
            .is_some_and(|state| !state.in_fight)
        {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("C15 combat lock expiry was not published".into());
        }
    }
}

pub(super) async fn inventory_tree(
    clients: &SeamClients<'_>,
) -> TestResult<Vec<serde_json::Value>> {
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let rows = sqlx::query_scalar(
        "WITH RECURSIVE placements(item_instance_id, placement) AS (
            SELECT item_instance_id, to_jsonb(b) FROM game_item_container_slots b
             WHERE character_id=encode($1,'hex')::uuid
            UNION ALL
            SELECT item_instance_id, to_jsonb(e) FROM game_character_equipment_slots e
             WHERE character_id=encode($1,'hex')::uuid
         ), edges AS (
            SELECT item_instance_id, parent_item_instance_id, to_jsonb(c) AS placement
              FROM game_item_container_entries c
            UNION ALL
            SELECT item_instance_id, parent_item_instance_id, to_jsonb(n)
              FROM game_item_nested_entries n
         ), carried AS (
            SELECT * FROM placements
            UNION
            SELECT e.item_instance_id, e.placement FROM edges e
             JOIN carried c ON e.parent_item_instance_id=c.item_instance_id
         )
         SELECT jsonb_build_array(c.placement, to_jsonb(i))
           FROM carried c JOIN game_item_instances i USING (item_instance_id)
          ORDER BY item_instance_id",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_all(&mut database)
    .await?;
    if rows.is_empty() {
        return Err("C15 durable carried inventory is empty".into());
    }
    Ok(rows)
}

pub(super) async fn assert_durable(clients: &SeamClients<'_>, expected: Progress) -> TestResult {
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let (xp, level, stamina): (i64, i64, i32) = sqlx::query_as(
        "SELECT p.total_experience::bigint,p.level,b.stamina_minutes
           FROM game_character_progression_state p
           JOIN game_character_build_state b USING (character_id)
          WHERE p.character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_one(&mut database)
    .await?;
    let durable = Progress {
        xp: xp.try_into()?,
        level: level.try_into()?,
        stamina: stamina.try_into()?,
    };
    if durable != expected {
        return Err(format!("C15 durable progression {durable:?}, expected {expected:?}").into());
    }
    evidence(&format!("C15_DURABLE {durable:?}"));
    Ok(())
}

pub(super) async fn assert_kill_receipt(
    clients: &SeamClients<'_>,
    target: oteryn_dev_client::EntityRef,
    before: Progress,
    expected: Progress,
) -> TestResult {
    use crate::foundation::{
        ActorLocalGeneration, ActorLocalId, ActorRef, ExactActorRef, ScopeOwnershipGeneration,
    };
    use sqlx::Connection;

    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let rows: Vec<(Vec<u8>, String, i64, i64, i32, i64, i64)> = sqlx::query_as(
        "SELECT r.death_key, r.creature_key, r.base_xp, m.raw_share,
                m.stamina_minutes, x.experience_awarded, r.death_at_ms
           FROM game_party_kill_xp_members m
           JOIN game_party_kill_xp_receipts r USING (death_key)
           JOIN game_character_xp_receipts x USING (reward_occurrence_id)
          WHERE m.character_id=encode($1,'hex')::uuid AND x.experience_before >= $2",
    )
    .bind(clients.characters[0].as_slice())
    .bind(i64::try_from(before.xp)?)
    .fetch_all(&mut database)
    .await?;
    let [(key, creature, base, share, stamina, xp, at)] = rows.as_slice() else {
        return Err(format!("C15 expected exactly one XP receipt, got {}", rows.len()).into());
    };
    if key.len() != 52 || key[..16] != clients.world || key[16..32] != clients.channel {
        return Err("C15 XP receipt did not name a death in the admitted channel".into());
    }
    let scope = ScopeOwnershipGeneration::new(u64::from_be_bytes(key[32..40].try_into()?))?;
    let local = ActorLocalId(u32::from_be_bytes(key[40..44].try_into()?));
    let generation = u64::from_be_bytes(key[44..52].try_into()?);
    let actor = ExactActorRef(ActorRef::from_owner_parts(
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
        scope,
        local,
        ActorLocalGeneration(generation),
    ));
    if actor.placement_identity() != target.identity
        || generation != target.generation
        || creature != "oteryn:creature.rat"
        || *base != 5
        || *share != 5
        || *stamina != i32::from(expected.stamina)
        || u64::try_from(*xp)? != expected.xp - before.xp
    {
        return Err(
            format!("C15 XP receipt does not match the asserted Rat kill: {rows:?}").into(),
        );
    }
    evidence(&format!(
        "C15_KILL_RECEIPT server_ts={at} target={target:?} xp={xp} stamina={stamina}"
    ));
    Ok(())
}

pub(super) async fn assert_recovery_receipt(
    clients: &SeamClients<'_>,
    predecessor: crate::foundation::GameSessionId,
    successor: crate::foundation::GameSessionId,
    saved: Progress,
) -> TestResult {
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let (logout_at, settled_at, before, after): (i64, i64, i32, i32) = sqlx::query_as(
        "SELECT logout.committed_at_us, settled.committed_at_us,
                receipt.stamina_minutes_before, receipt.stamina_minutes_after
           FROM game_character_training_markers logout
           JOIN game_character_training_markers settled
             ON settled.character_id=logout.character_id
            AND settled.lease_generation=logout.lease_generation+1
           JOIN game_character_build_receipts receipt
             ON receipt.build_occurrence_id=settled.build_occurrence_id
          WHERE logout.game_session_id=encode($1,'hex')::uuid AND logout.cause='logout'
            AND settled.game_session_id=encode($2,'hex')::uuid AND settled.cause='offline_settlement'",
    )
    .bind(predecessor.as_bytes().as_slice())
    .bind(successor.as_bytes().as_slice())
    .fetch_one(&mut database)
    .await?;
    let seconds = u64::try_from(
        settled_at
            .checked_sub(logout_at)
            .ok_or("C15 recovery clock overflow")?,
    )? / 1_000_000;
    let required = recovery_interval(saved.stamina).as_secs();
    if !(required..required + 360).contains(&seconds)
        || before != i32::from(saved.stamina)
        || after != before + 1
    {
        return Err(format!(
            "C15 recovery receipt mismatch: elapsed_seconds={seconds} stamina={before}->{after}"
        )
        .into());
    }
    evidence(&format!(
        "C15_RECOVERY logout_server_ts={logout_at} settlement_server_ts={settled_at} elapsed_seconds={seconds} stamina={before}->{after}"
    ));
    Ok(())
}

/// Rat has 5 base XP. At level 50 the low-level bonus is zero, and Premium
/// green stamina awards 150% rounded down. Sources are TibiaWiki's Rat,
/// Experience Table and Experience Point, and Tibia Fandom's Stamina.
pub(super) fn expected_rat_settlement(before: Progress) -> TestResult<Progress> {
    let fixture = Progress {
        xp: 1_847_300,
        level: 50,
        stamina: 2_520,
    };
    if before != fixture {
        return Err(format!("C15 expected precondition {fixture:?}, got {before:?}").into());
    }
    Ok(Progress {
        xp: 1_847_307,
        level: 50,
        stamina: 2_518,
    })
}

// Fandom Stamina: ten minutes offline, then three or six minutes per point.
pub(super) fn recovery_interval(stamina: u16) -> Duration {
    Duration::from_secs(if stamina < 2_340 { 780 } else { 960 })
}

/// Establish the fixture before any observation under test. A fresh admission
/// loads the level through the normal progression and attack owners.
pub(super) async fn prepare_hunter(
    clients: &SeamClients<'_>,
    tag: u8,
    row: &str,
) -> TestResult<DevClientSession> {
    let mut client = connect_character(clients, tag, 0).await?;
    let session = client.join_snapshot().game_session_id;
    request_fixture_control(
        uuid_text(session.as_bytes()),
        "--profile",
        "c15-knight".into(),
    )
    .await?;
    evidence(&format!(
        "FIXTURE row={row} vocation=knight level=50 session={session:?}"
    ));
    harness_support::asserted_logout(&mut client, clients.url).await?;
    let fresh = connect_character_once(clients, tag, 0).await?;
    if fresh.join_snapshot().game_session_id == session {
        return Err("C15 prepared hunter reused its previous session".into());
    }
    Ok(fresh)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let fixture =
        character_prep::dedicated_character(clients, "NODE_BOOT_C15_FULL_ACCOUNT").await?;
    let scope = fixture.clients(clients);
    let clients = &scope;
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let mut client = prepare_hunter(clients, 0xc5, "C15.full").await?;
    let first_session = client.join_snapshot().game_session_id;
    character_prep::grant_premium(&client).await?;
    evidence(&format!(
        "FIXTURE row=C15.full premium=true session={first_session:?}"
    ));
    let before = progress(&mut client).await?;
    let inventory = inventory_tree(clients).await?;
    let expected = expected_rat_settlement(before)?;

    let own = client
        .world_entities()
        .and_then(|entities| {
            entities
                .iter()
                .find(|entity| entity.entity.identity == *entities.own_identity())
        })
        .map(|entity| entity.entity)
        .ok_or("step-2 own visible actor missing")?;
    let refusal = client.session_mut().attack_target(Some(&own)).await?;
    evidence(&format!("C15_EXPECTED_REFUSAL {refusal:?}"));
    if refusal.status != CommandStatus::Accepted
        || refusal.disposition != AttackIntentDisposition::TargetNotACreature
    {
        return Err(format!(
            "step-2 self-target ATTACK did not return TargetNotACreature: {refusal:?}"
        )
        .into());
    }
    client.service_liveness(Duration::from_millis(100)).await?;
    if progress(&mut client).await? != before {
        return Err("step-2 refused self-target ATTACK changed XP, level, or stamina".into());
    }

    let target = client_row_c15::hunt(&mut client, world).await?;
    let after = progress(&mut client).await?;
    if after != expected {
        return Err(format!(
            "step-3 kill settlement mismatch: expected={expected:?} after={after:?}"
        )
        .into());
    }
    wait_for_combat_expiry(&mut client).await?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    check_hunt_events(&mut client)?;
    drop(client);
    assert_durable(clients, after).await?;
    if inventory_tree(clients).await? != inventory {
        return Err("C15 hunt changed durable carried inventory".into());
    }
    assert_kill_receipt(clients, target, before, expected).await?;

    let recovery = recovery_interval(after.stamina);
    verdict::Harness::global()
        .bounded_wait(tokio::time::Instant::now() + recovery, "offline-recovery");
    tokio::time::sleep(recovery).await;
    let mut fresh = connect_character_once(clients, 0xc6, 0).await?;
    if fresh.join_snapshot().game_session_id == first_session {
        return Err("step-5 fresh admission reused the previous game session".into());
    }
    let recovered = progress(&mut fresh).await?;
    if recovered.xp != after.xp
        || recovered.level != after.level
        || recovered.stamina != after.stamina + 1
    {
        return Err(format!(
            "step-5 durable/offline recovery mismatch: saved={after:?} fresh={recovered:?}"
        )
        .into());
    }
    assert_durable(clients, recovered).await?;
    if inventory_tree(clients).await? != inventory {
        return Err("C15 readmission changed durable carried inventory".into());
    }
    assert_recovery_receipt(
        clients,
        first_session,
        fresh.join_snapshot().game_session_id,
        after,
    )
    .await?;
    assert_kill_receipt(clients, target, before, expected).await?;
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    check_hunt_events(&mut fresh)?;
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(
        Duration::from_secs(1_800),
        verdict::observe(journey(clients)),
    )
    .await;
    let result = match result {
        Ok(result) => result,
        Err(_) => Err("C15 journey deadline after a real native lifecycle attempt".into()),
    };
    if let Err(error) = &result {
        evidence(&format!("C15_GAP {error}"));
    }
    evidence(&format!(
        "SEAM_EVIDENCE e2e_all scenario=C15.full status={} seconds={:.3}{}",
        if result.is_ok() { "PASS" } else { "FAIL" },
        started.elapsed().as_secs_f64(),
        result
            .as_ref()
            .err()
            .map(|error| format!(" evidence=step-observation:{error}").replace(' ', "_"))
            .unwrap_or_default(),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_wait_recovers_one_minute_in_the_saved_stamina_band() {
        assert_eq!(recovery_interval(2_339), Duration::from_secs(780));
        assert_eq!(recovery_interval(2_340), Duration::from_secs(960));
        assert_eq!(recovery_interval(2_519), Duration::from_secs(960));
    }

    #[test]
    fn hunt_targets_the_adjacent_rat_only() -> TestResult {
        use oteryn_dev_client::{EntityDetail, EntityKind, EntityRef, WorldSpatialEntity};
        use oteryn_protocol_oteryn::{
            entity_names::EntityDisplayName, world_spatial::ActorPosition,
        };

        let at = ActorPosition {
            x: 100,
            y: 100,
            floor: -7,
        };
        let mut creature = WorldSpatialEntity {
            motion: None,
            display_name: Some(
                EntityDisplayName::new("Rat").map_err(|error| format!("{error:?}"))?,
            ),
            kind: EntityKind::Creature,
            entity: EntityRef {
                identity: [7; 16],
                generation: 1,
            },
            position: ActorPosition { x: 101, ..at },
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        };
        assert!(adjacent_hunt_target(&creature, at));
        creature.position.x = 102;
        assert!(!adjacent_hunt_target(&creature, at));
        creature.position.x = 101;
        creature.display_name =
            Some(EntityDisplayName::new("Cave Rat").map_err(|error| format!("{error:?}"))?);
        assert!(!adjacent_hunt_target(&creature, at));
        Ok(())
    }

    #[test]
    fn general_stats_decoder_reads_xp_level_and_stamina() -> TestResult {
        let payload = character::TabView::GeneralStats(character::GeneralStats {
            experience: 123,
            level: 7,
            stamina_minutes: 2_519,
            ..character::GeneralStats::default()
        })
        .encode()
        .map_err(|error| format!("encode fixture: {error:?}"))?;
        assert_eq!(
            decode_progress(&payload, false)?,
            Progress {
                xp: 123,
                level: 7,
                stamina: 2_519
            }
        );
        assert!(decode_progress(&payload[..41], false).is_err());
        Ok(())
    }
}
