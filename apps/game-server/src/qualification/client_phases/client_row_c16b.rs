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
    drop(caster);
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
    let target = character_prep::Seeded {
        profile: "s08-knight",
        reason: "meet Open PvP protection level for the real Paralyze target",
    };
    let target = full_e2ef5::with_observer_liveness(
        &mut caster,
        target.connect_at(clients, 0x17, 0, "NODE_BOOT_PVP_CONTROL_SOCKET"),
    )
    .await?;
    capture(&mut caster, target, world, reference, capture_dir).await?;
    let cast_session = caster.join_snapshot().game_session_id;
    drop(caster);
    let fresh = connect_character(&scoped, 0x16, 0).await?;
    if fresh.join_snapshot().game_session_id == cast_session
        || full_e2ef5::rune_quantity(&fresh, reference)? != 0
    {
        return Err("C16b rune debit did not survive fresh admission".into());
    }
    Ok(())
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
        full_e2ef5::with_observer_liveness(caster, walk(&mut target, world, &path)).await?;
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
        full_e2ef5::with_observer_liveness(&mut target, walk(caster, world, &approach)).await?;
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
        if query(&mut target)
            .await?
            .1
            .conditions
            .iter()
            .any(|c| c.icon == PARALYSED_ICON)
        {
            return Err("C16b target was paralysed before the cast".into());
        }
        let payment = full_e2ef5::paralyze_payment(caster, reference)?;
        full_e2ef5::cast_rune(caster, spell, reference, Some(entity), None).await?;
        let (payload, status) = query(&mut target).await?;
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
        if condition.remaining_ms <= 0 {
            return Err(format!(
                "C16b Paralysed has no positive duration: {}",
                condition.remaining_ms
            )
            .into());
        }
        let seconds =
            condition.remaining_ms / 1_000 + i64::from(condition.remaining_ms % 1_000 != 0);
        use std::io::Write;
        for (name, bytes) in [
            ("c16b-condition.bin", payload),
            (
                "c16b-expected.txt",
                format!("≪ Paralysed: {seconds}s\r\n").into_bytes(),
            ),
        ] {
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(capture_dir.join(name))?
                .write_all(&bytes)?;
        }
        Ok::<(), Box<dyn std::error::Error>>(())
    })
    .await;
    let cleanup = verdict::observe(full_e2ef5::with_observer_liveness(
        caster,
        full_e2ef5::rune_cleanup(&mut target, world),
    ))
    .await;
    result.map_err(|_| "C16b journey exceeded 120s")??;
    cleanup
}

async fn query(
    client: &mut oteryn_dev_client::DevClientSession,
) -> TestResult<(Vec<u8>, ConditionStatus)> {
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
    Ok((reply.payload, status))
}
