//! P15 client replay capture: the real exercise-training replies (STATUS, refused START, running
//! START, STOP) of a legitimately carried exercise weapon and an authored exercise dummy. The
//! consumer is `apply` in `apps/client/src/features/0054-training/protocol.rs`.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::{
    item_view::ItemHandle, loop_training as wire,
    skill_progress::{self, SkillProgressSnapshot},
};

use super::full_row_p15::{
    DummyView, carried_weapon, dummy_distance, dummy_positions, exercise_character,
    observe_first_charge, walk_to_probe,
};
use oteryn_dev_client::client_runtime::raw_feature::GatedCommandResult;
use std::io::Write;

fn capture(root: &Path, name: &str, bytes: &[u8]) -> TestResult {
    std::fs::File::create_new(root.join(name))?.write_all(bytes)?;
    Ok(())
}

fn take_varint(bytes: &[u8], cursor: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..70).step_by(7) {
        let byte = *bytes.get(*cursor)?;
        *cursor += 1;
        if shift == 63 && byte > 1 {
            return None;
        }
        value |= u64::from(byte & 127) << shift;
        if byte & 128 == 0 {
            return Some(value);
        }
    }
    None
}

fn push_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 128 {
        out.push((value as u8 & 127) | 128);
        value >>= 7;
    }
    out.push(value as u8);
}

/// Decode a training reply exactly as the wire encoder lays it out (used by P14 and P15).
pub(super) fn training_reply(bytes: &[u8]) -> Option<wire::TrainingResult> {
    let mut values = [None; 4];
    let mut cursor = 0;
    while cursor < bytes.len() {
        let tag = take_varint(bytes, &mut cursor)?;
        if !matches!(tag, 8 | 16 | 24 | 32) {
            return None;
        }
        let slot = &mut values[usize::try_from(tag / 8 - 1).ok()?];
        if slot.is_some() {
            return None;
        }
        *slot = Some(take_varint(bytes, &mut cursor)?);
    }
    let result = wire::TrainingResult {
        disposition: u8::try_from(values[0]?).ok()?,
        revision: values[1]?,
        pool_seconds: u32::try_from(values[2]?).ok()?,
        charges: u32::try_from(values[3]?).ok()?,
    };
    (wire::encode_training_result(result).ok()?.as_slice() == bytes).then_some(result)
}

async fn exercise(
    client: &mut DevClientSession,
    intent: wire::ExerciseIntent,
    expected_status: CommandStatus,
) -> TestResult<(Vec<u8>, wire::TrainingResult)> {
    let mut payload = vec![8];
    match intent {
        wire::ExerciseIntent::Start { weapon, dummy } => {
            payload.extend([1, 16]);
            push_varint(&mut payload, weapon.get());
            payload.push(24);
            push_varint(&mut payload, dummy.get());
        }
        wire::ExerciseIntent::Status => payload.push(2),
        wire::ExerciseIntent::Stop => payload.push(3),
    }
    let reply: GatedCommandResult = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_TRAINING_V1,
            wire::COMMAND_TYPE_EXERCISE_TRAINING,
            &payload,
        )
        .await?;
    if reply.status != expected_status {
        return Err(format!("exercise command status={:?}", reply.status).into());
    }
    let decoded = training_reply(&reply.payload).ok_or("malformed training reply")?;
    let captured = serde_json::to_vec(&(
        *client.join_snapshot().game_session_id.as_bytes(),
        reply.command_id,
        reply.server_sequence,
        reply.status as u32,
        reply.payload,
    ))?;
    Ok((captured, decoded))
}

async fn skills(client: &mut DevClientSession) -> TestResult<SkillProgressSnapshot> {
    let reply = client
        .session_mut()
        .gated_command(
            skill_progress::CAPABILITY_SKILL_PROGRESS_V1,
            skill_progress::COMMAND_TYPE_SKILL_PROGRESS_QUERY,
            &[],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("exercise skill query status={:?}", reply.status).into());
    }
    SkillProgressSnapshot::decode(&reply.payload).ok_or_else(|| "malformed exercise skill snapshot".into())
}

fn verify_sword_gain(before: SkillProgressSnapshot, after: SkillProgressSnapshot) -> TestResult {
    // The served integer profile awards seven Sword Fighting tries per charge,
    // including on a 110% dummy (7.7 truncates to seven).
    let mut expected = before;
    let sword = &mut expected.skills[3];
    sword.progress = sword.progress.checked_add(7).ok_or("sword progress overflow")?;
    if sword.progress >= sword.required {
        return Err("exercise fixture must have seven tries of headroom before the next sword level".into());
    }
    sword.percent = u16::try_from(
        (u128::from(sword.progress) * 10_000 + u128::from(sword.required) / 2)
            / u128::from(sword.required),
    )?;
    if after != expected {
        return Err(format!("one exercise charge must award Sword Fighting only: before={before:?} after={after:?} expected={expected:?}").into());
    }
    Ok(())
}

fn clear_public_sight(world: &BundleWorld, from: TilePos, target: TilePos) -> bool {
    use crate::map::view::MapFacts;

    let movement = |at: TilePos| crate::foundation::MovementLocalPosition {
        x: i32::from(at.x),
        y: i32::from(at.y),
        floor: -i16::from(at.floor),
    };
    !world.facts().house_tile(from)
        && !world.facts().house_tile(target)
        && crate::spell::world_execution::source_sight_steps(movement(from), movement(target))
            .is_ok_and(|steps| steps.into_iter().all(|(at, exempt)| {
                exempt || (|| {
                    let ray = TilePos {
                        x: u16::try_from(at.x).ok()?,
                        y: u16::try_from(at.y).ok()?,
                        floor: i8::try_from(-at.floor).ok()?,
                    };
                    let tile = world.base().tile(ray.x, ray.y, ray.floor)?;
                    Some(tile.ids().iter().zip(tile.depths())
                        .filter(|(_, depth)| **depth == 0).enumerate()
                        .all(|(ordinal, (id, _))| u8::try_from(ordinal).ok()
                            .and_then(|ordinal| world.facts().base_entry(ray, ordinal, *id))
                            .is_some_and(|fact| !fact.blocks_projectile)))
                })() == Some(true)
            }))
}

fn in_protection_zone(world: &BundleWorld, at: TilePos) -> bool {
    world.base().tile(at.x, at.y, at.floor).is_some_and(|tile| tile.protection_zone())
}

async fn refused_at(
    client: &mut DevClientSession,
    weapon: ItemHandle,
    dummy: ItemHandle,
    probe: &str,
) -> TestResult<Vec<u8>> {
    use CommandStatus::{Accepted, Rejected};

    let position = client.world_spatial().actor_position;
    let trained = skills(client).await?;
    let inventory = client.inventory().cloned().ok_or("exercise probe inventory missing")?;
    let (_, baseline) = exercise(client, wire::ExerciseIntent::Status, Accepted).await?;
    let (bytes, refusal) = exercise(client, wire::ExerciseIntent::Start { weapon, dummy }, Rejected)
        .await.map_err(|error| format!("{probe} at {position:?}: {error}"))?;
    let (_, after) = exercise(client, wire::ExerciseIntent::Status, Accepted).await?;
    if refusal != wire::TrainingResult::REFUSED || after != baseline
        || skills(client).await? != trained
        || client.inventory() != Some(&inventory)
        || client.world_spatial().actor_position != position
    {
        return Err(format!("{probe} failed to leave state unchanged: {refusal:?} baseline={baseline:?} after={after:?}").into());
    }
    Ok(bytes)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    use CommandStatus::{Accepted, Rejected};

    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("P15 capture directory missing")?;
    let root = Path::new(&root);
    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_P15_ACCOUNT").await?;
    let clients = &dedicated.clients(clients);
    let mut client = exercise_character(clients, "P15.client", 0x41).await?;
    let (status_bytes, status) =
        exercise(&mut client, wire::ExerciseIntent::Status, Accepted).await?;
    if status.disposition != 2 || status.revision == 0 || status.charges != 0 {
        return Err(format!("STATUS reply={status:?}").into());
    }
    capture(root, "p15-status.json", &status_bytes)?;

    let before_refusal = client.world_spatial().actor_position;
    let inventory = client
        .inventory()
        .cloned()
        .ok_or("inventory frame missing")?;
    let missing = ItemHandle::new(u64::MAX).ok_or("nonzero refusal handle")?;
    let (refused_bytes, refused) = exercise(
        &mut client,
        wire::ExerciseIntent::Start {
            weapon: missing,
            dummy: missing,
        },
        Rejected,
    )
    .await?;
    if refused != wire::TrainingResult::REFUSED {
        return Err(format!("invalid START reply={refused:?}").into());
    }
    capture(root, "p15-refused.json", &refused_bytes)?;
    let (_, after_refusal) = exercise(&mut client, wire::ExerciseIntent::Status, Accepted).await?;
    if after_refusal != status
        || client.world_spatial().actor_position != before_refusal
        || client.inventory() != Some(&inventory)
    {
        return Err(
            format!("refused START changed exercise, position, or inventory state: STATUS {status:?} -> {after_refusal:?}").into(),
        );
    }

    let (weapon, full, range) = carried_weapon(&client)?;
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let positions = dummy_positions(&bytes)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let from = tile(client.world_spatial().actor_position)?;
    let legal = |at, target| {
        dummy_distance(at, target) == Some(range)
            && in_protection_zone(world, at)
            && in_protection_zone(world, target)
            && clear_public_sight(world, at, target)
    };
    let path = route(world, from, |at| positions.iter().any(|&target| legal(at, target)))
    .ok_or("no player-walkable route to an authored exercise dummy")?;
    let nearby = path.iter().try_fold(from, |at, &direction| {
        destination(world, at, direction).ok_or("planned exercise route has no landing")
    })?;
    let target = positions
        .into_iter()
        .find(|&target| legal(nearby, target))
        .ok_or("planned destination has no adjacent exercise dummy")?;
    let mut view = DummyView::admitted(&mut client, target)?;
    walk_to_probe(&mut client, world, &path, &mut view).await?;
    let outside = route(world, nearby, |at| {
        dummy_distance(at, target) == Some(range + 1) && clear_public_sight(world, at, target)
            && in_protection_zone(world, at)
    }).ok_or("no same-zone public tile with clear sight exactly one square beyond exercise range")?;
    walk_to_probe(&mut client, world, &outside, &mut view).await?;
    let outside = tile(client.world_spatial().actor_position)?;
    let dummy = view.handle(&mut client).await?;
    let range_bytes = refused_at(&mut client, weapon, dummy, "valid-handle out-of-range START").await?;
    capture(root, "p15-range-refused.json", &range_bytes)?;
    evidence(&format!("P15_CLIENT_CHECK range_refused distance={} limit={range} position={outside:?} dummy={target:?}", range + 1));

    let back = route(world, outside, |at| at == nearby).ok_or("cannot return to the selected legal exercise tile")?;
    walk_to_probe(&mut client, world, &back, &mut view).await?;
    let outside_zone = route(world, nearby, |at| {
        dummy_distance(at, target) == Some(range)
            && !in_protection_zone(world, at)
            && clear_public_sight(world, at, target)
    });
    if let Some(path) = outside_zone {
        walk_to_probe(&mut client, world, &path, &mut view).await?;
        let position = tile(client.world_spatial().actor_position)?;
        let dummy = view.handle(&mut client).await?;
        let bytes = refused_at(&mut client, weapon, dummy, "valid-handle START outside protection zone").await?;
        capture(root, "p15-protection-refused.json", &bytes)?;
        evidence(&format!("P15_CLIENT_CHECK protection_refused distance={range} position={position:?} dummy={target:?}"));
        let back = route(world, position, |at| at == nearby).ok_or("cannot return to the selected protection-zone tile")?;
        walk_to_probe(&mut client, world, &back, &mut view).await?;
    } else {
        evidence(&format!("P15_CLIENT_GAP protection_refusal selected dummy {target:?} has no reachable clear-sight in-range tile outside its protection zone"));
    }
    let before_gain = skills(&mut client).await?;
    let dummy = view.handle(&mut client).await?;
    let (running_bytes, running) = exercise(
        &mut client,
        wire::ExerciseIntent::Start { weapon, dummy },
        Accepted,
    )
    .await?;
    if running.disposition != 1 || running.revision == 0 || running.charges != full {
        return Err(format!("START reply={running:?}").into());
    }
    capture(root, "p15-running.json", &running_bytes)?;
    let ticked = observe_first_charge(&mut client, full).await?;
    let (stopped_bytes, stopped) =
        exercise(&mut client, wire::ExerciseIntent::Stop, Accepted).await?;
    if stopped.disposition != 2
        || stopped.charges != ticked.charges
        || stopped.revision < ticked.revision
    {
        return Err(format!("STOP reply={stopped:?} after {ticked:?}").into());
    }
    capture(root, "p15-stopped.json", &stopped_bytes)?;
    // Query STATUS before Skill Progress. A different command can itself interrupt training.
    client.service_liveness(Duration::from_secs(2)).await?;
    let (_, still_stopped) = exercise(&mut client, wire::ExerciseIntent::Status, Accepted).await?;
    if still_stopped != stopped {
        return Err(format!("exercise did not remain stopped online: STOP={stopped:?} STATUS={still_stopped:?}").into());
    }
    let gained = skills(&mut client).await?;
    verify_sword_gain(before_gain, gained)?;
    evidence(&format!("P15_CLIENT_CHECK stopped_online charges={} sword={:?}", still_stopped.charges, gained.skills[3]));

    let session = client.join_snapshot().game_session_id;
    let position = client.world_spatial().actor_position;
    logout(&mut client).await?;
    drop(client);
    let mut client = connect_character(clients, 0x42, 0).await?;
    if client.join_snapshot().game_session_id == session || client.world_spatial().actor_position != position {
        return Err("exercise relog must restore the same tile in a fresh session".into());
    }
    let (_, relogged) = exercise(&mut client, wire::ExerciseIntent::Status, Accepted).await?;
    if relogged.disposition != 2 || relogged.charges != 0 || relogged.revision < stopped.revision
        || skills(&mut client).await? != gained
    {
        return Err(format!("exercise relog did not preserve stopped state and exact Sword Fighting progress: {relogged:?}").into());
    }
    let (weapon, _, _) = carried_weapon(&client)?;
    let dummy = DummyView::admitted(&mut client, target)?.handle(&mut client).await?;
    let (_, resumed) = exercise(&mut client, wire::ExerciseIntent::Start { weapon, dummy }, Accepted).await?;
    if resumed.disposition != 1 || resumed.charges != stopped.charges || resumed.revision < stopped.revision {
        return Err(format!("exercise relog did not restore exact charges: {resumed:?}").into());
    }
    let interrupt = [
        StepDirection::North, StepDirection::East, StepDirection::South, StepDirection::West,
    ].into_iter().find(|&direction| {
        destination(world, nearby, direction).is_some_and(|at| at != nearby && legal(at, target))
    }).ok_or("no distinct one-step destination still inside the dummy's range and protection zone")?;
    let mut view = DummyView::admitted(&mut client, target)?;
    walk_to_probe(&mut client, world, &[interrupt], &mut view).await?;
    let (_, interrupted) = exercise(&mut client, wire::ExerciseIntent::Status, Accepted).await?;
    if interrupted.disposition != 2 || interrupted.charges != resumed.charges {
        return Err(format!("in-range protection-zone movement did not interrupt exercise without spending another charge: START={resumed:?} STATUS={interrupted:?}").into());
    }
    evidence(&format!("P15_CLIENT_CHECK movement_interrupted charges={} position={:?}", interrupted.charges, client.world_spatial().actor_position));
    let (_, restored) = exercise(&mut client, wire::ExerciseIntent::Stop, Accepted).await?;
    if restored.disposition != 2 || restored.charges != stopped.charges || skills(&mut client).await? != gained {
        return Err(format!("exercise relog readback changed the persisted outcome: {restored:?}").into());
    }
    logout(&mut client).await?;
    let expected = format!(
        "status_disposition={}\nstatus_charges={}\nrefused_disposition={}\nrunning_disposition={}\nrunning_charges={}\nstopped_disposition={}\nstopped_charges={}\nrestored_charges={}\n",
        status.disposition,
        status.charges,
        refused.disposition,
        running.disposition,
        running.charges,
        stopped.disposition,
        stopped.charges,
        restored.charges
    );
    capture(root, "p15-expected.txt", expected.as_bytes())?;
    Ok(expected.replace('\n', ";"))
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::logout::LogoutResult;

    let reply = client.session_mut().logout().await?;
    if reply.result != Some(LogoutResult::Accepted) {
        return Err(format!("exercise logout must succeed on the first request: {reply:?}").into());
    }
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(300), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(expected)) => {
            evidence(&format!(
                "e2e_all scenario=P15.client status=CAPTURED evidence={expected}"
            ));
            // Training results have no Server timestamp. The observation watchdog cannot
            // distinguish an early charge from the two-second Server cadence.
            evidence("e2e_all scenario=P15.client status=FAIL evidence=exercise-start-and-first-charge-server-timestamps-missing");
        }
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=P15.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=P15.client status=FAIL evidence=timeout"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use skill_progress::SkillProgress;

    #[test]
    fn sword_gain_rejects_no_gain_wrong_family_and_wrong_amount() -> TestResult {
        let before = SkillProgressSnapshot {
            skills: [SkillProgress { level: 10, progress: 0, required: 50, percent: 0 }; 8],
        };
        assert!(verify_sword_gain(before, before).is_err());
        let mut expected = before;
        expected.skills[3].progress = 7;
        expected.skills[3].percent = 1_400;
        verify_sword_gain(before, expected)?;
        let mut wrong_family = expected;
        wrong_family.skills.swap(2, 3);
        assert!(verify_sword_gain(before, wrong_family).is_err());
        let mut wrong_amount = expected;
        wrong_amount.skills[3].progress = 8;
        wrong_amount.skills[3].percent = 1_600;
        assert!(verify_sword_gain(before, wrong_amount).is_err());
        Ok(())
    }
}
