//! Hunt through network attack, visibility, corpse USE and item-move replies.
use super::client_world::{move_item_unless_busy, report_progress, travel_to_spawn, verdict};
use super::*;
use crate::map::boot::BundleWorld;
use oteryn_dev_client::{EntityDetail, ItemHandle};

fn corpse_handle(detail: EntityDetail) -> TestResult<ItemHandle> {
    match detail {
        EntityDetail::Object {
            item_handle: Some(handle),
            ..
        }
        | EntityDetail::ObjectWithAppearance {
            item_handle: Some(handle),
            ..
        } => Ok(handle),
        _ => Err("hunt corpse has no server-issued item handle".into()),
    }
}

/// One step towards `at`: along the longer axis, the other one, or diagonally past a corner.
async fn step_towards(
    client: &mut oteryn_dev_client::DevClientSession,
    at: ActorPosition,
) -> TestResult {
    let from = client.world_spatial().actor_position;
    let vertical = (from.y != at.y).then_some(if at.y < from.y {
        StepDirection::North
    } else {
        StepDirection::South
    });
    let horizontal = (from.x != at.x).then_some(if at.x < from.x {
        StepDirection::West
    } else {
        StepDirection::East
    });
    let mut directions = [vertical, horizontal];
    if from.x.abs_diff(at.x) > from.y.abs_diff(at.y) {
        directions.reverse();
    }
    let diagonal = match (vertical, horizontal) {
        (Some(StepDirection::North), Some(StepDirection::East)) => Some(StepDirection::NorthEast),
        (Some(StepDirection::North), Some(_)) => Some(StepDirection::NorthWest),
        (Some(_), Some(StepDirection::East)) => Some(StepDirection::SouthEast),
        (Some(_), Some(_)) => Some(StepDirection::SouthWest),
        _ => None,
    };
    for direction in directions.into_iter().chain([diagonal]).flatten() {
        if client.step_retrying(direction).await?.disposition == StepDisposition::Moved {
            return Ok(());
        }
    }
    Err(format!("hunt corpse unreachable: actor={from:?} corpse={at:?}").into())
}

/// Where a living target stands that is no longer beside the player.
fn fled_to(
    client: &oteryn_dev_client::DevClientSession,
    target: &oteryn_dev_client::EntityRef,
) -> Option<ActorPosition> {
    let at = client.world_spatial().actor_position;
    client
        .world_entities()
        .and_then(|entities| entities.get(target))
        .map(|entry| entry.position)
        .filter(|to| to.floor == at.floor && to.x.abs_diff(at.x).max(to.y.abs_diff(at.y)) > 1)
}

/// One step after a target that moved away, as a player does. A blocked step is tried again at
/// the next call.
pub(super) async fn chase(
    client: &mut oteryn_dev_client::DevClientSession,
    target: &oteryn_dev_client::EntityRef,
    next_step: &mut tokio::time::Instant,
) {
    if tokio::time::Instant::now() >= *next_step
        && let Some(to) = fled_to(client, target)
    {
        let _ = step_towards(client, to).await;
        *next_step = tokio::time::Instant::now() + Duration::from_millis(300);
    }
}

/// The hunted monster got out of view alive; nothing was killed.
#[derive(Debug)]
struct TargetLeft(String);

impl std::fmt::Display for TargetLeft {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for TargetLeft {}

/// Walks to a Rat and kills it. A hurt Rat flees; when one gets away alive, the player hunts
/// the next one, at most three in all.
pub(super) async fn hunt_rat(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult {
    let mut escaped = 0;
    loop {
        travel_to_spawn(client, world, spawns, "oteryn:creature.rat").await?;
        match hunt(client).await {
            Err(error) if escaped < 2 && error.is::<TargetLeft>() => {
                escaped += 1;
                evidence(&format!("mechanic=hunt escaped={escaped} {error}"));
                client.session_mut().attack_target(None).await?;
            }
            result => return result,
        }
    }
}

pub(super) async fn hunt(client: &mut oteryn_dev_client::DevClientSession) -> TestResult<()> {
    hunt_with_loot(client, None).await
}

pub(super) async fn hunt_with_loot(
    client: &mut oteryn_dev_client::DevClientSession,
    loot_definition: Option<std::num::NonZeroU32>,
) -> TestResult<()> {
    use oteryn_dev_client::EntityKind;
    if !client
        .selected_capabilities()
        .contains(&oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1)
    {
        evidence("mechanic=hunt skipped=entry_room_has_no_native_combat_and_loot_content");
        return Ok(());
    }
    let position = client.world_spatial().actor_position;
    let target = client
        .world_entities()
        .and_then(|entities| {
            entities.iter().find(|entry| {
                entry.kind == EntityKind::Creature
                    && entry.position.floor == position.floor
                    && entry
                        .position
                        .x
                        .abs_diff(position.x)
                        .max(entry.position.y.abs_diff(position.y))
                        <= 1
            })
        })
        .copied()
        .ok_or("hunt route has no visible monster")?;
    let existing_corpses: std::collections::BTreeSet<_> = client
        .world_entities()
        .into_iter()
        .flat_map(|entities| entities.iter())
        .filter(|entity| entity.kind == EntityKind::Corpse)
        .map(|entity| entity.entity)
        .collect();
    evidence(&format!(
        "mechanic=hunt state=attack_pending attacker_at={position:?} target_at={:?} target={:?}",
        target.position, target.entity
    ));
    client.take_events();
    let attack = client
        .session_mut()
        .attack_target(Some(&target.entity))
        .await?;
    if attack.status != CommandStatus::Accepted
        || attack.disposition != oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok
    {
        return Err(format!("hunt attack: {attack:?}").into());
    }
    report_progress("hunt-attack-accepted");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    let mut damaged = false;
    let mut lowest_health = match target.detail {
        EntityDetail::Actor { health_percent, .. }
        | EntityDetail::ActorWithIcons { health_percent, .. } => health_percent,
        _ => 100,
    };
    let mut last_position = target.position;
    let mut gone_since = None;
    let mut next_step = tokio::time::Instant::now();
    let mut last_update = tokio::time::Instant::now();
    let corpse = loop {
        verdict::Harness::global().bounded_wait(deadline, "hunt-corpse");
        client.service_liveness(Duration::from_millis(100)).await?;
        for event in client.take_events() {
            if let oteryn_dev_client::SessionEvent::WorldSpatialEntities(delta) = event
                && let Some(updated) = delta
                    .value
                    .update
                    .iter()
                    .find(|entry| entry.entity == target.entity)
            {
                last_position = updated.position;
                last_update = tokio::time::Instant::now();
                if let EntityDetail::Actor { health_percent, .. }
                | EntityDetail::ActorWithIcons { health_percent, .. } = updated.detail
                {
                    damaged |= health_percent < 100;
                    if health_percent < lowest_health {
                        lowest_health = health_percent;
                        report_progress("hunt-target-damaged");
                    }
                }
            }
        }
        if let Some(corpse) = client
            .world_entities()
            .and_then(|entities| {
                entities.iter().find(|entry| {
                    // The last step before the death can reach the client only as a removal, so
                    // the corpse of a target that is gone may lie one tile further.
                    let reach = u32::from(entities.get(&target.entity).is_none());
                    entry.kind == EntityKind::Corpse
                        && entry.position.floor == last_position.floor
                        && entry
                            .position
                            .x
                            .abs_diff(last_position.x)
                            .max(entry.position.y.abs_diff(last_position.y))
                            <= reach
                        && !existing_corpses.contains(&entry.entity)
                })
            })
            .copied()
        {
            // A one-hit kill publishes no partial health; the target's own new corpse shows it.
            damaged |= client
                .world_entities()
                .is_some_and(|entities| entities.get(&target.entity).is_none());
            break corpse;
        }
        // Waiting on is useless, and standing among the other monsters is deadly.
        if let Some(vitals) = client.actor_vitals()
            && (vitals.health == 0 || vitals.death_occurrence_id.is_some())
        {
            return Err(format!("hunt player died: {vitals:?}").into());
        }
        let gone = client
            .world_entities()
            .is_some_and(|entities| entities.get(&target.entity).is_none());
        gone_since = gone.then(|| gone_since.unwrap_or_else(tokio::time::Instant::now));
        if gone_since.is_some_and(|since| since.elapsed() >= Duration::from_secs(15)) {
            let corpses: Vec<_> = client
                .world_entities()
                .into_iter()
                .flat_map(|entities| entities.iter())
                .filter(|entry| {
                    entry.kind == EntityKind::Corpse && !existing_corpses.contains(&entry.entity)
                })
                .map(|entry| entry.position)
                .collect();
            return Err(Box::new(TargetLeft(format!(
                "hunt target left without a corpse: last={last_position:?} lowest_health={lowest_health} new_corpses={corpses:?}"
            ))));
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "hunt produced no corpse before deadline: actor={:?} last={last_position:?} lowest_health={lowest_health}",
                client.world_spatial().actor_position
            )
            .into());
        }
        // A hurt monster can flee: follow it, as a player does. A blocked step is tried again,
        // and a broken session shows at the next liveness call.
        let at = client.world_spatial().actor_position;
        let fled = fled_to(client, &target.entity);
        // Nothing happens to a living target next to the player: the player attacks it again. The
        // line keeps the stall visible.
        if fled.is_none() && !gone && last_update.elapsed() >= Duration::from_secs(20) {
            let again = client
                .session_mut()
                .attack_target(Some(&target.entity))
                .await?;
            evidence(&format!(
                "mechanic=hunt state=stalled quiet_ms={} at={at:?} target_at={last_position:?} lowest_health={lowest_health} vitals={:?} attacked_again={again:?}",
                last_update.elapsed().as_millis(),
                client.actor_vitals(),
            ));
            last_update = tokio::time::Instant::now();
        }
        chase(client, &target.entity, &mut next_step).await;
    };
    if !damaged
        || client
            .world_entities()
            .is_some_and(|entities| entities.get(&target.entity).is_some())
    {
        return Err("hunt did not observe damage and target removal".into());
    }
    report_progress("hunt-corpse-observed");
    let handle = corpse_handle(corpse.detail)?;
    let mut used = client.use_item(handle).await?;
    // The target can die a tile away from the attacker, out of reach of the USE.
    for _ in 0..3 {
        if used.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::TooFar {
            break;
        }
        step_towards(client, corpse.position).await?;
        used = client.use_item(handle).await?;
    }
    // A busy durable holder refuses the USE without committing it, so the player clicks again.
    let until = tokio::time::Instant::now() + Duration::from_secs(5);
    while used.disposition == oteryn_protocol_oteryn::world_object::UseDisposition::Rejected
        && tokio::time::Instant::now() < until
    {
        client.service_liveness(Duration::from_millis(250)).await?;
        used = client.use_item(handle).await?;
    }
    if used.status != CommandStatus::Accepted
        || used.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed
    {
        return Err(format!(
            "hunt corpse USE refused status={:?} disposition={:?} actor={:?} corpse={:?}",
            used.status,
            used.disposition,
            client.world_spatial().actor_position,
            corpse.position,
        )
        .into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while client
        .open_container()
        .is_none_or(|view| view.container_handle != Some(handle))
    {
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
        if tokio::time::Instant::now() >= deadline {
            return Err("hunt corpse container delta missing".into());
        }
    }
    let entries = client
        .open_container()
        .ok_or("corpse view")?
        .entries
        .clone();
    let mut picked = 0;
    if let Some(item) = entries.iter().find(|entry| {
        loot_definition.is_none_or(|definition| entry.item_definition_ref == definition)
    }) {
        let before = client
            .inventory()
            .ok_or("hunt backpack")?
            .entries
            .iter()
            .filter(|entry| entry.item_definition_ref == item.item_definition_ref)
            .map(|entry| u64::from(entry.count.get()))
            .sum::<u64>();
        let corpse_before = entries
            .iter()
            .filter(|entry| entry.item_definition_ref == item.item_definition_ref)
            .map(|entry| u64::from(entry.count.get()))
            .sum::<u64>();
        let (moved, payload, _) = move_item_unless_busy(
            client,
            &oteryn_dev_client::ItemMoveIntent {
                source: item.handle,
                destination: oteryn_dev_client::ItemMoveDestination::MainBackpack,
            },
        )
        .await?;
        if moved.outcome != oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved {
            return Err(format!("hunt loot move: {moved:?} payload={payload:?}").into());
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            let after = client
                .inventory()
                .ok_or("hunt inventory delta")?
                .entries
                .iter()
                .filter(|entry| entry.item_definition_ref == item.item_definition_ref)
                .map(|entry| u64::from(entry.count.get()))
                .sum::<u64>();
            let corpse_after = client
                .open_container()
                .ok_or("loot corpse delta")?
                .entries
                .iter()
                .filter(|entry| entry.item_definition_ref == item.item_definition_ref)
                .map(|entry| u64::from(entry.count.get()))
                .sum::<u64>();
            if after == before + u64::from(item.count.get())
                && corpse_after + u64::from(item.count.get()) == corpse_before
            {
                picked = item.count.get();
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err("hunt loot inventory conservation failed".into());
            }
            client.service_liveness(Duration::from_millis(50)).await?;
            client.take_events();
        }
    }
    evidence(&format!(
        "mechanic=hunt state=killed target={:?} corpse={:?} loot_entries={} picked={picked}",
        target.entity,
        corpse.entity,
        entries.len()
    ));
    Ok(())
}

#[cfg(test)]
#[test]
fn hunt_decodes_server_handles_from_both_corpse_projections() -> TestResult {
    let handle = ItemHandle::new(7).ok_or("test handle")?;
    let appearance_id = std::num::NonZeroU16::new(8).ok_or("test appearance")?;
    assert_eq!(
        corpse_handle(EntityDetail::Object {
            item_definition_ref: 9,
            quantity: 1,
            item_handle: Some(handle),
        })?,
        handle
    );
    assert_eq!(
        corpse_handle(EntityDetail::ObjectWithAppearance {
            item_definition_ref: 9,
            quantity: 1,
            item_handle: Some(handle),
            appearance_id,
        })?,
        handle
    );
    assert!(
        corpse_handle(EntityDetail::ObjectWithAppearance {
            item_definition_ref: 9,
            quantity: 1,
            item_handle: None,
            appearance_id,
        })
        .is_err()
    );
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) struct CorpseStage {
    pub fresh_ref: u32,
    pub mature_ref: u32,
}

fn corpse_definition(entity: &oteryn_dev_client::WorldSpatialEntity) -> Option<u32> {
    match entity.detail {
        oteryn_dev_client::EntityDetail::Object {
            item_definition_ref,
            ..
        }
        | oteryn_dev_client::EntityDetail::ObjectWithAppearance {
            item_definition_ref,
            ..
        } => Some(item_definition_ref),
        _ => None,
    }
}

pub(super) async fn wait_for_corpse_stage(
    client: &mut oteryn_dev_client::DevClientSession,
    initial: oteryn_dev_client::WorldSpatialEntity,
    stage: CorpseStage,
) -> TestResult<oteryn_dev_client::WorldSpatialEntity> {
    if corpse_definition(&initial) != Some(stage.fresh_ref) {
        return Err(format!(
            "fresh corpse did not have expected definition {}: {initial:?}",
            stage.fresh_ref
        )
        .into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(45);
    loop {
        let current = client
            .world_entities()
            .and_then(|entities| entities.get(&initial.entity))
            .filter(|entity| {
                entity.position == initial.position
                    && entity.kind == oteryn_dev_client::EntityKind::Corpse
            })
            .copied();
        let sequence = client.last_server_sequence();
        match current.and_then(|entity| corpse_definition(&entity).map(|reference| (reference, entity))) {
            Some((reference, corpse)) if reference == stage.mature_ref => {
                evidence(&format!("P01_CHECK rat-corpse-decay PASS server_sequence={sequence}"));
                return Ok(corpse);
            }
            Some((reference, _)) if reference == stage.fresh_ref => {}
            _ => return Err(format!(
                "Rat corpse disappeared or changed to the wrong stage: {current:?} server_sequence={sequence}"
            ).into()),
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "Rat corpse did not reach the expected decay stage: {current:?} server_sequence={sequence}"
            ).into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
    }
}

pub(super) async fn use_rat_corpse(
    client: &mut oteryn_dev_client::DevClientSession,
    handle: oteryn_dev_client::ItemHandle,
) -> TestResult<oteryn_dev_client::UseOutcome> {
    let command_id = client.next_command_id();
    let sequence = client.last_server_sequence();
    let result = client.use_item(handle).await;
    match result {
        Ok(reply) => {
            if reply.status != CommandStatus::Accepted
                || reply.disposition
                    != oteryn_protocol_oteryn::world_object::UseDisposition::Committed
            {
                evidence(&format!(
                    "P01_CORPSE_USE command_id={command_id} before_sequence={sequence} after_sequence={} reply={reply:?}",
                    client.last_server_sequence()
                ));
            }
            Ok(reply)
        }
        Err(error) => {
            evidence(&format!(
                "P01_CORPSE_USE command_id={command_id} before_sequence={sequence} after_sequence={} error={error}",
                client.last_server_sequence()
            ));
            Err(error.into())
        }
    }
}
