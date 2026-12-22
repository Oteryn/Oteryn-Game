//! W10 player scenario, derived from the matrix row, re-audit, and the native Hazard owner:
//! 1. Admit a node-boot character and send an empty Hazard command. Expect ACCEPTED and the
//!    two-byte `[unlocked, selected]` state delta, initially with level 1 selected.
//! 2. Send selection level 1. Expect ACCEPTED, the same two-byte state, and no unrelated state
//!    mutation. Then send locked level 2 and expect a REJECTED reply with no payload (the refusal).
//! 3. Walk to the authored Primal Menace lever, enter through the native activity handoff,
//!    attack, and require a committed victory and return to the channel.
//! 4. Require the kill's Hazard unlock reply to change `[1, 1]` to `[2, 1]`; select level 2 and
//!    require `[2, 2]`. Fight and loot an authored Hazard-area creature, asserting combat vitals
//!    and carried-inventory deltas rather than inspecting storage directly.
//! 5. Log out, freshly admit the same character, query Hazard again, and require `[2, 2]` plus the
//!    retained loot. Re-select locked level 3 and require the same empty REJECTED refusal.
//!
//! Every command above is a native player command. If authored encounter access prevents a later
//! command, the row reports the first observed step and reply/path failure; it never claims PASS.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::hazard;

const PRIMAL: &str = "oteryn:creature.the_primal_menace";

#[derive(Debug)]
struct StepFailure {
    step: u8,
    observed: String,
    need: &'static str,
    source: Option<Box<dyn std::error::Error>>,
}

type StepResult<T = ()> = Result<T, StepFailure>;

fn failed(step: u8, observed: impl std::fmt::Display, need: &'static str) -> StepFailure {
    StepFailure {
        step,
        observed: observed.to_string().replace(' ', "_"),
        need,
        source: None,
    }
}

async fn command(
    client: &mut DevClientSession,
    selection: Option<u8>,
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let payload = selection.map_or_else(Vec::new, |level| vec![level]);
    let reply = client
        .session_mut()
        .gated_command(
            hazard::CAPABILITY_HAZARD_V1,
            hazard::COMMAND_TYPE_HAZARD,
            &payload,
        )
        .await?;
    Ok((reply.status, reply.payload))
}

fn accepted(step: u8, reply: (CommandStatus, Vec<u8>), expected: [u8; 2]) -> StepResult {
    if reply.0 != CommandStatus::Accepted || reply.1 != expected {
        return Err(failed(
            step,
            format!("status={:?},payload={:?}", reply.0, reply.1),
            "an accepted Hazard reply carrying the exact unlocked/selected delta",
        ));
    }
    evidence(&format!(
        "W10_CHECK step={step} status=PASS reply=ACCEPTED hazard={}/{}",
        expected[0], expected[1]
    ));
    Ok(())
}

fn rejected(step: u8, reply: (CommandStatus, Vec<u8>)) -> StepResult {
    if reply.0 != CommandStatus::Rejected || !reply.1.is_empty() {
        return Err(failed(
            step,
            format!("status={:?},payload={:?}", reply.0, reply.1),
            "an empty REJECTED reply for a locked Hazard level",
        ));
    }
    evidence(&format!(
        "W10_CHECK step={step} status=PASS reply=REJECTED payload=empty"
    ));
    Ok(())
}

const GORE_HORN: &str = "oteryn:creature.gore_horn";
const GORE_HORN_NAME: &str = "Gore Horn";

fn in_gnomprona(at: TilePos) -> bool {
    oteryn_gameplay_encounters::bosses::hazard_primal::gnomprona_contains(
        i32::from(at.x),
        i32::from(at.y),
        -i16::from(at.floor),
    )
}

async fn journey(
    clients: &SeamClients<'_>,
    fixture: &mut character_prep::PositionFixture,
) -> StepResult {
    let bytes = std::fs::read(
        required("NODE_BOOT_WORLD_BUNDLE")
            .map_err(|error| failed_error(1, error, "the node-boot compiled world bundle"))?,
    )
    .map_err(|error| failed_error(1, error, "the node-boot compiled world bundle"))?;
    let pin: serde_json::Value = serde_json::from_slice(
        &std::fs::read(
            required("NODE_BOOT_WORLD_PIN")
                .map_err(|error| failed_error(1, error, "the node-boot world pin"))?,
        )
        .map_err(|error| failed_error(1, error, "the node-boot world pin"))?,
    )
    .map_err(|error| failed_error(1, error, "a valid node-boot world pin"))?;
    let world = load_world(
        bytes.clone(),
        &pin,
        WorldId::decode(&clients.world).map_err(|error| failed(1, error, "a valid world id"))?,
        ChannelId::decode(&clients.channel)
            .map_err(|error| failed(1, error, "a valid channel id"))?,
    )
    .map_err(|error| failed_error(1, error, "the production world loader to accept the bundle"))?;
    client_row_w10::reset_kept_hazard_fixture(clients)
        .await
        .map_err(|error| failed_error(1, error, "a level-1 Hazard fixture"))?;
    let mut client = client_row_w10::provision_boss_knight(clients, W10_CHARACTER)
        .await
        .map_err(|error| failed_error(1, error, "a level-1000 knight fixture"))?;

    accepted(
        1,
        command(&mut client, None)
            .await
            .map_err(|error| failed_error(1, error, "a Hazard query reply"))?,
        [1, 1],
    )?;
    accepted(
        2,
        command(&mut client, Some(1))
            .await
            .map_err(|error| failed_error(2, error, "a Hazard selection reply"))?,
        [1, 1],
    )?;
    rejected(
        2,
        command(&mut client, Some(2))
            .await
            .map_err(|error| failed_error(2, error, "a locked-level refusal"))?,
    )?;

    full_row_w11::enter_and_defeat(clients, fixture, &mut client, world, PRIMAL)
        .await
        .map_err(|error| {
            failed_error(
                3,
                error,
                "a real Primal Ordeal lever handoff and committed victory",
            )
        })?;
    evidence("W10_CHECK step=3 status=PASS reply=ATTACK_OK committed-primal-victory=present");

    accepted(
        4,
        command(&mut client, None)
            .await
            .map_err(|error| failed_error(4, error, "the post-kill Hazard unlock delta"))?,
        [2, 1],
    )?;
    accepted(
        4,
        command(&mut client, Some(2))
            .await
            .map_err(|error| failed_error(4, error, "the level-2 Hazard selection delta"))?,
        [2, 2],
    )?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))
        .map_err(|error| failed_error(4, error, "the compiled Hazard-area spawn table"))?;
    let start = character_prep::spawn_start(world, &metadata.spawns, GORE_HORN, in_gnomprona)
        .ok_or_else(|| {
            failed(
                4,
                "no_gore_horn_fixture_start",
                "an authored Gnomprona spawn approach",
            )
        })?;
    fixture
        .relocate(clients, &mut client, start, GORE_HORN)
        .await
        .map_err(|error| failed_error(4, error, "fresh admission near the Gnomprona spawn"))?;
    full_row_w22a::travel_to_named_spawn(
        &mut client,
        world,
        &metadata.spawns,
        GORE_HORN,
        GORE_HORN_NAME,
    )
    .await
    .map_err(|error| {
        failed_error(
            4,
            error,
            "a live Gore Horn after walking to its authored spawn",
        )
    })?;
    let at = client.world_spatial().actor_position;
    let inventory_before = client
        .inventory()
        .ok_or_else(|| {
            failed(
                4,
                "inventory_snapshot_missing",
                "the pre-loot inventory frame",
            )
        })?
        .entries
        .clone();
    if !tile(at).is_ok_and(in_gnomprona) {
        return Err(failed(
            4,
            format!("outside_gnomprona={at:?}"),
            "a Hazard-area combat position",
        ));
    }
    let loot = verdict::indexed_timeout(
        Duration::from_secs(45),
        full_row_w22a::kill_and_open(&mut client, clients, W10_CHARACTER, GORE_HORN, GORE_HORN_NAME),
    )
    .await
    .map_err(|error| failed_error(4, error, "a completable Hazard-area combat target"))?
    .map_err(|error| failed_error(4, error, "native combat and the Gore Horn corpse"))?;
    full_row_w22a::move_loot(&mut client, &loot)
        .await
        .map_err(|error| failed_error(4, error, "ordinary corpse-to-backpack item moves"))?;
    let inventory_after = client
        .inventory()
        .ok_or_else(|| failed(4, "post_kill_inventory_missing", "the loot inventory delta"))?
        .entries
        .clone();
    if inventory_after == inventory_before {
        return Err(failed(
            4,
            "hazard_kill_had_no_carried_loot_delta",
            "a native corpse-loot action/result that exposes the scaled loot through the dev client",
        ));
    }
    evidence("W10_CHECK step=4 status=PASS scaled-combat=kill loot-delta=present");

    let old_session = client.join_snapshot().game_session_id;
    if client
        .session_mut()
        .logout()
        .await
        .map_err(|error| failed_error(5, error, "an accepted logout reply"))?
        .result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err(failed(5, "logout_refused", "an accepted logout reply"));
    }
    drop(client);
    let mut client = connect_character(clients, 0xd1, W10_CHARACTER)
        .await
        .map_err(|error| failed_error(5, error, "fresh native readmission"))?;
    if client.join_snapshot().game_session_id == old_session {
        return Err(failed(
            5,
            "session_not_fresh",
            "a new admitted game session",
        ));
    }
    accepted(
        5,
        command(&mut client, None)
            .await
            .map_err(|error| failed_error(5, error, "the reloaded Hazard state"))?,
        [2, 2],
    )?;
    if client
        .inventory()
        .is_none_or(|inventory| inventory.entries != inventory_after)
    {
        return Err(failed(
            5,
            "loot_inventory_changed_after_fresh_admission",
            "the durable carried loot snapshot",
        ));
    }
    rejected(
        5,
        command(&mut client, Some(3))
            .await
            .map_err(|error| failed_error(5, error, "the reloaded locked-level refusal"))?,
    )?;
    full_e2ef5::player_logout(&mut client)
        .await
        .map_err(|error| {
            failed_error(5, error, "final logout before restoring the fixture tile")
        })?;
    Ok(())
}

pub(super) async fn run_packet(
    clients: &SeamClients<'_>,
    fixture: &mut character_prep::PositionFixture,
) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(
        Duration::from_secs(150),
        verdict::observe(journey(clients, fixture)),
    )
    .await;
    match result {
        Ok(Ok(())) => evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=W10.full status=PASS seconds={:.3}",
            started.elapsed().as_secs_f64()
        )),
        Ok(Err(error)) => {
            evidence(&format!(
                "W10_GAP step={} observed={} need={}",
                error.step,
                error.observed,
                error.need.replace(' ', "_")
            ));
            evidence(&format!(
                "SEAM_EVIDENCE e2e_all scenario=W10.full status=FAIL seconds={:.3} evidence=step{}:{}",
                started.elapsed().as_secs_f64(),
                error.step,
                error.observed
            ));
        }
        Err(_) => evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=W10.full status=FAIL seconds={:.3} evidence=step3:journey_timeout",
            started.elapsed().as_secs_f64()
        )),
    }
}

impl std::error::Error for StepFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source.as_deref()
    }
}

impl verdict::IndexedError for StepFailure {
    fn as_error(&self) -> &(dyn std::error::Error + 'static) {
        self
    }
}

impl std::fmt::Display for StepFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "step={};observed={};need={}",
            self.step, self.observed, self.need
        )
    }
}

fn failed_error(
    step: u8,
    error: impl Into<Box<dyn std::error::Error>>,
    need: &'static str,
) -> StepFailure {
    let error = error.into();
    verdict::record_error(error.as_ref());
    let mut failure = failed(step, &error, need);
    failure.source = Some(error);
    failure
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hazard_reply_checks_require_exact_status_and_delta() {
        assert!(accepted(1, (CommandStatus::Accepted, vec![1, 1]), [1, 1]).is_ok());
        assert!(accepted(1, (CommandStatus::Accepted, vec![2, 1]), [1, 1]).is_err());
        assert!(rejected(2, (CommandStatus::Rejected, Vec::new())).is_ok());
        assert!(rejected(2, (CommandStatus::Accepted, Vec::new())).is_err());
    }
}
