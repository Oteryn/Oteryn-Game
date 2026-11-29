//! Client replay capture for SCENARIO_MATRIX C16b (Paralyze rune).
//!
//! A caster casts the real Paralyze rune on an independently admitted player. The paralysed
//! player then queries its own condition status; the raw non-empty reply (icon 14, positive
//! remaining time) is the captured payload. The consumer is `ConditionStatusPanel::finish` in
//! `crates/client-ui/src/features/0276-condition-status/state.rs`, projected by `panel_text` in
//! that feature's `view.rs`.

use super::*;
use oteryn_protocol_oteryn::condition_status::{
    CAPABILITY_CONDITION_STATUS_V1, COMMAND_TYPE_CONDITION_STATUS_QUERY, ConditionStatus,
};

const PARALYSED_ICON: u8 = 14;
const PARALYZE_LIFETIME: Duration = Duration::from_secs(6);

pub(super) async fn walk_once_per_tile(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    for &direction in path {
        let wait = step_once(client, world, direction).await?;
        if wait != 0 {
            client
                .service_liveness(Duration::from_millis(u64::from(wait)))
                .await?;
        }
    }
    Ok(())
}

async fn step_once(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    direction: StepDirection,
) -> TestResult<u32> {
    let before = tile(client.world_spatial().actor_position)?;
    let expected = destination(world, before, direction).ok_or("C16b invalid planned landing")?;
    let outcome = client.step(direction).await?;
    if outcome.status != CommandStatus::Accepted
        || outcome.disposition != StepDisposition::Moved
        || outcome.world_spatial_delta.is_none()
        || tile(client.world_spatial().actor_position)? != expected
    {
        let occupants: Vec<_> = client
            .world_entities()
            .into_iter()
            .flat_map(|entities| entities.iter())
            .filter(|entity| tile(entity.position).ok() == Some(expected))
            .map(|entity| entity.entity)
            .collect();
        return Err(format!(
            "C16b STEP failed from={before:?} expected={expected:?} actual={:?} occupants={occupants:?} outcome={outcome:?}",
            client.world_spatial().actor_position
        ).into());
    }
    verdict::Harness::global().progress("walk");
    Ok(outcome.step_wait_ms)
}

pub(super) async fn logout_once(client: &mut oteryn_dev_client::DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::logout::LogoutResult;
    let outcome = client.session_mut().logout().await?;
    if outcome.status != CommandStatus::Accepted || outcome.result != Some(LogoutResult::Accepted) {
        return Err(format!("C16b first logout failed: {outcome:?}").into());
    }
    Ok(())
}

pub(super) async fn return_and_logout(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    let path = route(world, from, |at| at == TOWN).ok_or("C16b town return route absent")?;
    walk_once_per_tile(client, world, &path).await?;
    logout_once(client).await
}

pub(super) async fn run_packet(clients: &SeamClients<'_>, world: &BundleWorld) {
    let result = verdict::indexed_timeout(
        Duration::from_secs(240),
        verdict::observe(journey(clients, world)),
    )
    .await;
    match result.unwrap_or_else(|_| Err("C16b.client journey timeout".into())) {
        Ok(()) => evidence(
            "e2e_all scenario=C16b.client status=CAPTURED evidence=paralyze-condition-status-reply",
        ),
        Err(error) => evidence(&format!(
            "e2e_all scenario=C16b.client status=FAIL evidence={error}"
        )),
    }
}

async fn journey(clients: &SeamClients<'_>, world: &BundleWorld) -> TestResult {
    let capture_dir =
        std::env::var_os("OTERYN_C16B_CAPTURE_DIR").ok_or("C16b capture directory required")?;
    let capture_dir = Path::new(&capture_dir);
    character_prep::declare_seeded(
        "C16b.client",
        "druid-level-100,magic-level-18,rune-3165",
        "Paralyze cast and condition reply",
    );
    let pvp = full_row_s02::pvp_world().await?;
    let clients = &SeamClients {
        address: pvp.address,
        accounts: &pvp.accounts,
        characters: &pvp.characters,
        world: pvp.world,
        channel: pvp.channel,
        scope_generation: pvp.scope_generation,
        url: &pvp.url,
        runtime: None,
        ..*clients
    };
    let fixture = character_prep::dedicated_character(clients, "NODE_BOOT_C16B_ACCOUNT").await?;
    let scoped = fixture.clients(clients);
    let mut caster = connect_character(&scoped, 0x16, 0).await?;
    let original = caster.join_snapshot().game_session_id;
    request_fixture_control_at(
        "NODE_BOOT_PVP_CONTROL_SOCKET",
        uuid_text(original.as_bytes()),
        "--profile",
        "c16b-druid".into(),
    )
    .await?;
    logout_once(&mut caster).await?;
    caster = connect_character(&scoped, 0x16, 0).await?;
    if caster.join_snapshot().game_session_id == original
        || full_e2ef5::level(&mut caster).await? != 100
        || full_e2ef5::current_vocation(&mut caster).await? != crate::spell::Vocation::Druid
    {
        return Err("C16b missing freshly admitted level-100 Druid".into());
    }
    let stats = full_e2ef5::general_stats_payload(&mut caster).await?;
    let magic = stats
        .get(13..15)
        .ok_or("C16b missing GeneralStats magic level")?;
    if u16::from_le_bytes(magic.try_into()?) != 18 {
        return Err("C16b expected magic level 18 on fresh admission".into());
    }
    let reference = provisioning::item_reference(&provisioning::item_index()?, 3165)?;
    if full_e2ef5::rune_quantity(&caster, reference)? != 1 {
        return Err("C16b fixture must supply exactly one Paralyze rune".into());
    }
    full_row_s02::set_open_attack(&mut caster).await?;
    let target = full_e2ef5::with_observer_liveness(&mut caster, async {
        let mut target = connect_character(clients, 0x17, 0).await?;
        let previous = target.join_snapshot().game_session_id;
        request_fixture_control_at(
            "NODE_BOOT_PVP_CONTROL_SOCKET",
            uuid_text(previous.as_bytes()),
            "--profile",
            "s08-knight".into(),
        )
        .await?;
        evidence("FIXTURE row=C16b.client target_profile=s08-knight");
        logout_once(&mut target).await?;
        let target = connect_character(clients, 0x17, 0).await?;
        if target.join_snapshot().game_session_id == previous {
            return Err("C16b target preparation reused its original session".into());
        }
        Ok(target)
    })
    .await?;
    capture(&mut caster, target, world, reference, capture_dir).await?;
    let cast_session = caster.join_snapshot().game_session_id;
    let from = tile(caster.world_spatial().actor_position)?;
    let path = route(world, from, |at| at == TOWN).ok_or("C16b caster town route absent")?;
    walk_once_per_tile(&mut caster, world, &path).await?;
    let mana = caster
        .actor_vitals()
        .ok_or("C16b caster logout vitals absent")?
        .mana;
    logout_once(&mut caster).await?;
    let mut fresh = connect_character(&scoped, 0x16, 0).await?;
    if fresh.join_snapshot().game_session_id == cast_session
        || tile(fresh.world_spatial().actor_position)? != TOWN
        || full_e2ef5::rune_quantity(&fresh, reference)? != 0
        || fresh
            .actor_vitals()
            .is_none_or(|vitals| vitals.mana != mana)
    {
        return Err("C16b rune custody, mana or position differs on fresh admission".into());
    }
    logout_once(&mut fresh).await
}

async fn capture(
    caster: &mut oteryn_dev_client::DevClientSession,
    mut target: oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    reference: std::num::NonZeroU32,
    capture_dir: &Path,
) -> TestResult {
    let book = native_spell_book()?;
    let spell = book
        .rune(3165)
        .ok_or("C16b Paralyze rune not in pinned spell book")?;
    let result = verdict::indexed_timeout(Duration::from_secs(120), async {
        let path = route(world, tile(target.world_spatial().actor_position)?, |at| {
            full_e2ef5::rune_corridor(world, at).is_some()
        })
        .ok_or("C16b no reachable non-PZ equal-ground target corridor")?;
        full_e2ef5::with_observer_liveness(caster, walk_once_per_tile(&mut target, world, &path))
            .await?;
        let cells = full_e2ef5::rune_corridor(world, tile(target.world_spatial().actor_position)?)
            .ok_or("C16b target corridor vanished")?;
        let approach = route(world, tile(caster.world_spatial().actor_position)?, |at| {
            at.floor == cells[0].floor
                && !cells.contains(&at)
                && at.x.abs_diff(cells[0].x).max(at.y.abs_diff(cells[0].y)) <= 3
                && world
                    .base()
                    .tile(at.x, at.y, at.floor)
                    .is_some_and(|tile| !tile.protection_zone())
        })
        .ok_or("C16b caster cannot approach the independent target")?;
        full_e2ef5::with_observer_liveness(
            &mut target,
            walk_once_per_tile(caster, world, &approach),
        )
        .await?;
        caster.service_liveness(Duration::from_millis(50)).await?;
        let entity = target
            .world_entities()
            .and_then(|entities| {
                entities
                    .iter()
                    .find(|entity| &entity.entity.identity == entities.own_identity())
            })
            .map(|entity| entity.entity)
            .ok_or("C16b target own native entity absent")?;
        if caster
            .world_entities()
            .is_none_or(|entities| !entities.iter().any(|entry| entry.entity == entity))
        {
            return Err("C16b intended target generation is not visible to the caster".into());
        }
        if query(&mut target)
            .await?
            .1
            .conditions
            .iter()
            .any(|c| c.icon == PARALYSED_ICON)
        {
            return Err("C16b target was paralysed before the cast".into());
        }
        let forward =
            route(world, cells[0], |at| at == cells[1]).ok_or("C16b baseline direction absent")?;
        let reverse =
            route(world, cells[1], |at| at == cells[0]).ok_or("C16b return direction absent")?;
        let ([forward], [reverse]) = (forward.as_slice(), reverse.as_slice()) else {
            return Err("C16b equal-ground trial must use adjacent cardinal steps".into());
        };
        let baseline = full_e2ef5::with_observer_liveness(caster, async {
            let duration = step_once(&mut target, world, *forward).await?;
            target
                .service_liveness(Duration::from_millis(u64::from(duration)))
                .await?;
            walk_once_per_tile(&mut target, world, &[*reverse]).await?;
            Ok(duration)
        })
        .await?;
        if baseline == 0 {
            return Err("C16b missing server pacing receipt for baseline".into());
        }
        let payment = full_e2ef5::paralyze_payment(caster, reference)?;
        full_e2ef5::cast_rune(caster, spell, reference, Some(entity), None).await?;
        let latest_expiry = tokio::time::Instant::now() + PARALYZE_LIFETIME;
        let (reply, status) = tokio::time::timeout_at(latest_expiry, query(&mut target))
            .await
            .map_err(|_| "C16b first condition reply missed the six-second bound")??;
        full_e2ef5::with_observer_liveness(&mut target, async {
            full_e2ef5::assert_paralyze_payment(caster, payment).await
        })
        .await?;
        let [condition] = status.conditions.as_slice() else {
            return Err("C16b first post-cast reply must contain exactly one condition".into());
        };
        if condition.icon != PARALYSED_ICON || condition.sub_id != 0 {
            return Err(format!("C16b unexpected condition: {condition:?}").into());
        }
        if !(1..=6_000).contains(&condition.remaining_ms) {
            return Err(format!(
                "C16b Paralysed duration outside 1..=6000 ms: {}",
                condition.remaining_ms
            )
            .into());
        }
        let slowed = tokio::time::timeout_at(
            latest_expiry,
            full_e2ef5::with_observer_liveness(caster, step_once(&mut target, world, *forward)),
        )
        .await
        .map_err(|_| "C16b target step missed the active condition window")??;
        if slowed <= baseline {
            return Err(format!(
                "C16b pacing did not slow: baseline_ms={baseline} slowed_ms={slowed}"
            )
            .into());
        }
        use sha2::{Digest, Sha256};
        use std::io::Write;
        let capture_id = capture_dir
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("C16b capture identifier absent")?;
        let session = uuid_text(target.join_snapshot().game_session_id.as_bytes());
        let mut capture = format!(
            "{capture_id} {session} {} {}\n",
            reply.command_id, reply.server_sequence
        )
        .into_bytes();
        capture.extend_from_slice(&reply.payload);
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(capture_dir.join("c16b-condition.bin"))?
            .write_all(&capture)?;
        let digest: String = Sha256::digest(&capture)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        evidence(&format!("C16B_CAPTURE sha256={digest}"));
        full_e2ef5::with_observer_liveness(caster, async {
            target
                .service_liveness(
                    latest_expiry.saturating_duration_since(tokio::time::Instant::now()),
                )
                .await?;
            if query(&mut target)
                .await?
                .1
                .conditions
                .iter()
                .any(|condition| condition.icon == PARALYSED_ICON)
            {
                return Err("C16b Paralysed remained after six seconds".into());
            }
            let resumed = step_once(&mut target, world, *reverse).await?;
            if resumed != baseline {
                return Err(format!(
                    "C16b pacing did not recover: baseline_ms={baseline} resumed_ms={resumed}"
                )
                .into());
            }
            target
                .service_liveness(Duration::from_millis(u64::from(resumed)))
                .await?;
            Ok(())
        })
        .await?;
        Ok::<(), Box<dyn std::error::Error>>(())
    })
    .await;
    result.map_err(|_| "C16b journey exceeded 120s")??;
    full_e2ef5::with_observer_liveness(caster, return_and_logout(&mut target, world)).await
}

async fn query(
    client: &mut oteryn_dev_client::DevClientSession,
) -> TestResult<(
    oteryn_dev_client::native_session::GatedCommandResult,
    ConditionStatus,
)> {
    let reply = client
        .session_mut()
        .gated_command(
            CAPABILITY_CONDITION_STATUS_V1,
            COMMAND_TYPE_CONDITION_STATUS_QUERY,
            &[],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "C16b condition query refused: status={:?} command_id={} server_sequence={}",
            reply.status, reply.command_id, reply.server_sequence
        )
        .into());
    }
    let status = ConditionStatus::decode(&reply.payload).ok_or("C16b malformed condition reply")?;
    Ok((reply, status))
}
