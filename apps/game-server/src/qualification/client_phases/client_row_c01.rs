//! C01 client replay capture: actual domain-10 admission and first combat delta.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::attack::{
    self, ActorCombatState, AttackIntentDisposition, ChaseMode, FightMode, FightModes,
};

const INITIAL: ActorCombatState = ActorCombatState {
    target: None,
    modes: FightModes::DEFAULT,
    in_fight: false,
};
const AFTER_MODES: ActorCombatState = ActorCombatState {
    modes: FightModes {
        fight_mode: FightMode::Offensive,
        chase: ChaseMode::Chase,
        secure: true,
    },
    ..INITIAL
};

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let result =
        verdict::indexed_timeout(Duration::from_secs(20), verdict::observe(capture(clients))).await;
    match result {
        Ok(Ok(())) => evidence(
            "e2e_capture scenario=C01.client status=CAPTURED evidence=domain-10-first-exact-delta",
        ),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=C01.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=C01.client status=FAIL evidence=timeout"),
    }
}

async fn capture(clients: &SeamClients<'_>) -> TestResult {
    let directory = std::path::PathBuf::from(required("E2E_ALL_CAPTURE_DIR")?);
    let head = required("E2E_ALL_CAPTURE_HEAD")?;
    let mut client = connect_world(clients, 0xc1).await?;
    let admission_sequence = client.last_server_sequence();
    let admission = client
        .session_mut()
        .combat_admission_snapshot()
        .ok_or("domain-10 combat admission snapshot absent")?;
    let snapshot = admission.payload.clone();
    let revision = admission.revision;
    let snapshot_type = admission.snapshot_type;
    if client.session_mut().combat_state() != Some(&INITIAL) {
        return Err("fresh admission did not install the server's default combat state".into());
    }
    let reply = client
        .session_mut()
        .set_fight_modes(&AFTER_MODES.modes)
        .await?;
    if reply.status != CommandStatus::Accepted || reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("fight/chase command refused: {reply:?}").into());
    }
    let delta = first_combat_delta(&mut client, 0, AFTER_MODES).await?;
    if delta.base_revision != revision {
        return Err("first combat delta does not extend the admission snapshot".into());
    }
    std::fs::write(directory.join("c01-snapshot.bin"), snapshot)?;
    std::fs::write(directory.join("c01-modes.bin"), &delta.payload)?;
    std::fs::write(
        directory.join("c01-revisions.txt"),
        format!(
            "{admission_sequence} {revision} {snapshot_type} {} {} {} {}",
            delta.server_sequence, delta.base_revision, delta.new_revision, delta.delta_type,
        ),
    )?;
    std::fs::write(directory.join("c01-head.txt"), head)?;
    Ok(())
}

pub(super) async fn first_combat_delta(
    client: &mut DevClientSession,
    after_sequence: u64,
    expected: ActorCombatState,
) -> TestResult<oteryn_dev_client::native_session::RawReplayDelta> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(raw) = client
            .session_mut()
            .raw_combat_deltas()
            .iter()
            .find(|raw| raw.server_sequence > after_sequence)
        {
            let state = attack::decode_actor_combat_state(&raw.payload)
                .map_err(|error| format!("first combat delta failed to decode: {error:?}"))?;
            if raw.delta_type != attack::DELTA_TYPE_ACTOR_COMBAT_STATE_V1 || state != expected {
                return Err(
                    format!("first combat delta expected {expected:?}, served {state:?}").into(),
                );
            }
            return Ok(raw.clone());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("first domain-10 combat delta absent".into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
}
