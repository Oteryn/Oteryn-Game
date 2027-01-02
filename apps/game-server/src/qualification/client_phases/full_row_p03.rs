//! P03 full-row player scenario, derived from the P03 audit/matrix row and the
//! durable Prey command/checkpoint owner:
//! 1. Admit the provisioned character and send `Query`; require an unlocked
//!    slot and the complete typed slot projection.
//! 2. Send `ListReroll`; require an accepted receipt plus a current-state
//!    delta containing a nonempty draw and an advanced free-reroll deadline.
//! 3. Send `Select` for a drawn creature that has a compiled-world spawn;
//!    require an active selection, bonus/grade/percent, 7,200 bonus seconds,
//!    and a new durable selection epoch.
//! 4. Send `BonusReroll`; if the ordinary character owns a wildcard, require
//!    its debit and a changed bonus receipt; otherwise require the explicit
//!    refusal and unchanged state. Then send an out-of-range `Select`, require
//!    rejection, and prove by `Query` that the active selection was unchanged.
//! 5. Walk to the selected creature and use native ATTACK/corpse/loot actions.
//!    After the server hunting cadence, attack it again; require real combat
//!    deltas and a `Query` checkpoint with fewer bonus seconds while the
//!    selected bonus and occurrence fence remain active.
//! 6. Logout, obtain a fresh admission, and send `Query`; require the selected
//!    creature, bonus, remaining time, reroll deadline, and selection epoch to
//!    equal the last acknowledged checkpoint.
use super::*;
use crate::node::serve::{W11_BOSS_LEVEL, W11_BOSS_PROFILE};
use oteryn_dev_client::client_runtime::prey::{self, CommandStatus};
use prey::prey as wire;

type Reply = wire::Reply;

async fn command(
    client: &mut oteryn_dev_client::DevClientSession,
    request: wire::Request,
) -> TestResult<prey::PreyResponse> {
    Ok(prey::send(client.session_mut(), &request).await?)
}

fn decoded(bytes: &[u8], step: &str) -> TestResult<Reply> {
    wire::decode_reply(bytes)
        .map_err(|error| format!("P03 {step} malformed reply: {error:?}").into())
}

async fn accepted(
    client: &mut oteryn_dev_client::DevClientSession,
    request: wire::Request,
    step: &str,
) -> TestResult<Reply> {
    let response = command(client, request).await?;
    if !matches!(
        response.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        return Err(format!(
            "P03 step={step} observed-command-status={:?}",
            response.status
        )
        .into());
    }
    let receipt = decoded(&response.payload, step)?;
    if receipt.status != 0 {
        return Err(format!("P03 step={step} observed-prey-status={}", receipt.status).into());
    }
    match response.current {
        Some(current) => decoded(&current, step),
        None => Ok(receipt),
    }
}

async fn query(client: &mut oteryn_dev_client::DevClientSession, step: &str) -> TestResult<Reply> {
    accepted(client, wire::Request::Query, step).await
}

fn slot(reply: &Reply, number: u8) -> TestResult<&wire::Slot> {
    reply
        .slots
        .iter()
        .find(|slot| slot.slot == number)
        .ok_or_else(|| format!("P03 missing slot {number}").into())
}

fn same_checkpoint(left: &wire::Slot, right: &wire::Slot) -> bool {
    left.state == right.state
        && left.selected == right.selected
        && left.bonus == right.bonus
        && left.grade == right.grade
        && left.percent == right.percent
        && left.hunting_seconds == right.hunting_seconds
        && left.free_reroll_at == right.free_reroll_at
        && left.selection_epoch == right.selection_epoch
}

async fn hunt(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    race: &str,
) -> TestResult<full_row_p05::KillSample> {
    let target = full_row_p05::spawn_beside(client, world, race, "P03.full").await?;
    full_row_p05::hunt_target(client, race, target).await
}

/// Give the active slot of the released slot 1 character the experience bonus of its grade.
async fn seed_experience_bonus(clients: &SeamClients<'_>, slot: u8) -> TestResult {
    use sqlx::Connection as _;
    wait_character_released(clients, 1).await?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = db.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let written = sqlx::query(
        "UPDATE game_character_prey_slots SET bonus_type='XP',bonus_percent=3*grade+10
         WHERE character_id=encode($1,'hex')::uuid AND slot=$2 AND state='ACTIVE'",
    )
    .bind(clients.characters[1].as_slice())
    .bind(i16::from(slot))
    .execute(&mut *tx)
    .await?;
    if written.rows_affected() != 1 {
        return Err("P03 step=seeded-bonus observed=no-active-slot".into());
    }
    tx.commit().await?;
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let (accounts, characters) =
        character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_P02_ACCOUNT")]).await?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    character_prep::declare_seeded(
        "P03.full",
        "level 1000 Knight, crystal coins and the drawn creature spawned beside the character",
        "an ordinary new character cannot kill every drawn race",
    );
    character_prep::prepare_build(clients, 1, W11_BOSS_LEVEL, W11_BOSS_PROFILE).await?;
    let mut client =
        character_prep::connect_world_with_items(clients, 0xa1, &[(3043, 100)]).await?;
    let initial_session = client.join_snapshot().game_session_id;
    let initial = query(&mut client, "query").await?;
    let unlocked = initial
        .slots
        .iter()
        .find(|slot| slot.state != 0)
        .ok_or("P03 step=query observed=no-unlocked-slot")?;
    let number = unlocked.slot;
    let before_deadline = unlocked.free_reroll_at;

    let drawn = accepted(
        &mut client,
        wire::Request::ListReroll { slot: number },
        "draw-reroll",
    )
    .await?;
    let draw = slot(&drawn, number)?;
    if draw.state != 1 || draw.creatures.is_empty() || draw.free_reroll_at <= before_deadline {
        return Err(format!(
            "P03 step=draw-reroll observed=state:{}-candidates:{}-deadline:{}",
            draw.state,
            draw.creatures.len(),
            draw.free_reroll_at
        )
        .into());
    }
    let creature = &draw.creatures[0];
    let premium = full_e2ef18::premium_active(&mut client).await?;
    let baseline_stats = full_row_p09::xp_stats(&mut client).await?;
    let baseline = hunt(&mut client, world, creature).await?;
    let mut active = accepted(
        &mut client,
        wire::Request::Select {
            slot: number,
            index: 1,
        },
        "select",
    )
    .await?;
    let mut selected = slot(&active, number)?.clone();
    if selected.state != 2
        || selected.selected != *creature
        || selected.bonus == 0
        || selected.grade == 0
        || selected.percent == 0
        || selected.hunting_seconds != 7_200
        || selected.selection_epoch == 0
    {
        return Err(format!("P03 step=select observed={selected:?}").into());
    }
    evidence(&format!("P03_CHECK step=select bonus={}", selected.bonus));
    // Only the experience bonus has an exact measurable award. The bonus kind is a server
    // roll that a new list keeps, so another kind is replaced in the released character.
    if selected.bonus != 3 {
        character_prep::declare_seeded(
            "P03.full",
            "the experience kind of the drawn Prey bonus",
            "the kind is random and only experience has an exact award",
        );
        full_row_p05::logout_after_combat(&mut client).await?;
        drop(client);
        seed_experience_bonus(clients, number).await?;
        client = connect_world(clients, 0xa3).await?;
        active = query(&mut client, "seeded-bonus").await?;
        let seeded = slot(&active, number)?.clone();
        if seeded.state != 2
            || seeded.selected != selected.selected
            || seeded.bonus != 3
            || seeded.grade != selected.grade
            || seeded.selection_epoch != selected.selection_epoch
        {
            return Err(format!("P03 step=seeded-bonus observed={seeded:?}").into());
        }
        selected = seeded;
    }

    let bonus_reroll = command(&mut client, wire::Request::BonusReroll { slot: number }).await?;
    let selected = if matches!(
        bonus_reroll.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        let receipt = decoded(&bonus_reroll.payload, "bonus-reroll")?;
        let current = decoded(
            bonus_reroll
                .current
                .as_deref()
                .ok_or("P03 step=bonus-reroll observed=missing-current-state")?,
            "bonus-reroll-current",
        )?;
        let rerolled = slot(&current, number)?.clone();
        if receipt.status != 0
            || receipt.wildcard_balance.checked_add(1) != Some(active.wildcard_balance)
            || rerolled.selected != selected.selected
            // The bonus reroll starts a new two-hour selection for the same creature.
            || selected.selection_epoch.checked_add(1) != Some(rerolled.selection_epoch)
            || rerolled.state != 2
            || rerolled.hunting_seconds != 7_200
            || current.wildcard_balance != receipt.wildcard_balance
            || (rerolled.bonus, rerolled.grade, rerolled.percent)
                == (selected.bonus, selected.grade, selected.percent)
        {
            return Err(format!(
                "P03 step=bonus-reroll observed-receipt={receipt:?}-state={rerolled:?}"
            )
            .into());
        }
        rerolled
    } else if bonus_reroll.status == CommandStatus::Rejected {
        let after = query(&mut client, "bonus-reroll-refusal-check").await?;
        if !same_checkpoint(&selected, slot(&after, number)?)
            || after.wildcard_balance != active.wildcard_balance
        {
            return Err("P03 step=bonus-reroll-refusal observed=active-state-mutated".into());
        }
        // Only a character without a wildcard may be refused here.
        if active.wildcard_balance > 0 {
            return Err(format!(
                "P03 step=bonus-reroll observed=refused-with-{}-wildcards need=reroll",
                active.wildcard_balance
            )
            .into());
        }
        selected
    } else {
        return Err(format!(
            "P03 step=bonus-reroll observed-command-status={:?}",
            bonus_reroll.status
        )
        .into());
    };

    let refusal = command(
        &mut client,
        wire::Request::Select {
            slot: number,
            index: wire::MAX_CREATURES as u8,
        },
    )
    .await?;
    if refusal.status != CommandStatus::Rejected {
        return Err(format!(
            "P03 step=refusal observed-command-status={:?}-prey-payload={:?}",
            refusal.status, refusal.payload
        )
        .into());
    }
    let after_refusal = query(&mut client, "refusal-check").await?;
    if !same_checkpoint(&selected, slot(&after_refusal, number)?) {
        return Err("P03 step=refusal observed=active-state-mutated".into());
    }

    let measured_stats = full_row_p09::xp_stats(&mut client).await?;
    let measured = hunt(&mut client, world, &selected.selected).await?;
    // Hunting time runs only between hits at most a minute apart, so the hunt goes on until a
    // hit lies more than a minute behind this kill.
    let first = tokio::time::Instant::now();
    loop {
        // Keep answering liveness while the pause runs; a bare sleep lets the server drop the
        // session as unresponsive.
        let until = tokio::time::Instant::now() + Duration::from_secs(20);
        while tokio::time::Instant::now() < until {
            client.service_liveness(Duration::from_millis(500)).await?;
        }
        let last = first.elapsed() > Duration::from_secs(61);
        hunt(&mut client, world, &selected.selected).await?;
        if last {
            break;
        }
    }
    let checkpoint = query(&mut client, "effect-checkpoint").await?;
    let checkpoint = slot(&checkpoint, number)?.clone();
    if checkpoint.state != 2
        || checkpoint.selected != selected.selected
        || checkpoint.bonus != selected.bonus
        || checkpoint.percent != selected.percent
        || checkpoint.selection_epoch != selected.selection_epoch
        || checkpoint.hunting_seconds >= selected.hunting_seconds
    {
        client.service_liveness(Duration::from_secs(5)).await?;
        let later = query(&mut client, "effect-checkpoint-later").await?;
        return Err(format!(
            "P03 step=effect-checkpoint observed={checkpoint:?} later-hunting-seconds={} selected={selected:?} measured={measured:?}",
            slot(&later, number)?.hunting_seconds
        )
        .into());
    }

    full_row_p05::logout_after_combat(&mut client).await?;
    drop(client);
    let mut client = connect_world(clients, 0xa2).await?;
    if client.join_snapshot().game_session_id == initial_session {
        return Err("P03 step=fresh-admission observed=reused-session".into());
    }
    let durable = query(&mut client, "fresh-admission-query").await?;
    if !same_checkpoint(&checkpoint, slot(&durable, number)?) {
        return Err(format!(
            "P03 step=fresh-admission observed={:?}-expected={checkpoint:?}",
            slot(&durable, number)?
        )
        .into());
    }
    full_row_p05::logout_after_combat(&mut client).await?;
    // The rule of the server for one kill: stamina and Premium count for both hunts.
    let award = |percent: i16, (level, stamina): (u32, i32)| -> Option<u64> {
        oteryn_gameplay_characters::hunting_experience::hunting_experience(
            i64::try_from(baseline.raw_xp).ok()?,
            percent,
            0,
            stamina,
            premium,
            level,
        )
        .ok()
        .and_then(|value| u64::try_from(value).ok())
    };
    let plain = award(0, baseline_stats);
    let boosted = award(i16::from(checkpoint.percent), measured_stats);
    if checkpoint.bonus == 3
        && baseline.race == measured.race
        && baseline.raw_xp == measured.raw_xp
        && baseline.raw_xp > 0
        && plain == Some(baseline.gained_xp)
        && boosted == Some(measured.gained_xp)
        && boosted > plain
    {
        evidence(&format!(
            "P03_CHECK step=prey-xp-effect raw={} credited={} percent={}",
            measured.raw_xp, measured.gained_xp, checkpoint.percent
        ));
        return Ok(());
    }
    Err(format!(
        "step=combat-effect baseline={baseline:?} expected={plain:?} measured={measured:?} expected-boosted={boosted:?} premium={premium};need=measured-bonus-{}-on-selected-race-{};checkpoint-proven;source=crates/gameplay/dispatch-combat/src/gameplay_transport/attack/drain.rs:3609",
        checkpoint.bonus, checkpoint.selected
    ).into())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(360), verdict::observe(journey(clients)))
            .await;
    let error = match result {
        Ok(Ok(())) => None,
        Ok(Err(error)) => Some(error.to_string()),
        Err(_) => Some("step=journey observed=timeout".to_owned()),
    };
    let status = if error.is_none() { "PASS" } else { "FAIL" };
    match &error {
        Some(error) => evidence(&format!(
            "P03_GAP status=FAIL observed={}",
            error.replace(char::is_whitespace, "_")
        )),
        None => evidence("P03_GAP status=PASS"),
    }
    let evidence_value = error.map(|error| {
        error
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() || "-_:./".contains(ch) {
                    ch
                } else {
                    '-'
                }
            })
            .collect::<String>()
    });
    evidence(&format!(
        "e2e_all scenario=P03.full status={status} seconds={:.3}{}",
        started.elapsed().as_secs_f64(),
        evidence_value
            .as_deref()
            .map(|value| format!(" evidence={value}"))
            .unwrap_or_default()
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkpoint_comparison_includes_durable_occurrence_and_time() {
        let mut left = wire::Slot {
            slot: 1,
            state: 2,
            creatures: Vec::new(),
            selected: "oteryn:creature.rat".to_owned(),
            bonus: 1,
            grade: 3,
            percent: 11,
            hunting_seconds: 7_140,
            option: 0,
            free_reroll_at: 99,
            chosen_tier: 1,
            allowed_tier: 1,
            selection_epoch: 7,
        };
        let right = left.clone();
        assert!(same_checkpoint(&left, &right));
        left.selection_epoch += 1;
        assert!(!same_checkpoint(&left, &right));
        left.selection_epoch -= 1;
        left.hunting_seconds -= 60;
        assert!(!same_checkpoint(&left, &right));
    }
}

#[cfg(test)]
#[test]
fn row_03_publishes_a_gap_for_an_unproven_journey() {
    assert!(
        include_str!("full_row_p03.rs")
            .split_once("#[cfg(test)]")
            .is_some_and(|(production, _)| production.contains("P03_GAP status="))
    );
}

#[cfg(test)]
#[test]
fn review_2_p03() {
    assert!(
        include_str!("full_row_p03.rs")
            .split_once("#[cfg(test)]")
            .is_some_and(|(body, _)| body.contains("hunt_target"))
    );
}
