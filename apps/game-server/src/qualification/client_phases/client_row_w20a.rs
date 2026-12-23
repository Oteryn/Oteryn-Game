//! W20a client replay capture: the natural World clock (domain 18). The join snapshot payload and
//! two consecutive raw clock delta payloads, exactly as the client received them, are written
//! byte for byte. `crates/session/src/tests/e2e_w20a.rs` replays them through `Session::admit`
//! and `Session::apply_state_delta` and asserts the server-observed minute, light level and
//! colour listed in the expected file. No fixture is used; a disposable qualification-clock
//! build advances time facts, and the production server still derives and sends every delta.
use super::*;
use oteryn_protocol_oteryn::world_clock::{
    CAPABILITY_WORLD_LIGHT_V1, STATE_DOMAIN_WORLD_CLOCK, decode_world_clock,
};

fn capture(name: &str, bytes: &[u8]) {
    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return;
    };
    if let Err(error) = std::fs::write(Path::new(&root).join(name), bytes) {
        evidence(&format!(
            "W20A_CLIENT_CAPTURE_WRITE_ERROR file={name} error={error}"
        ));
    }
}

fn advances_revision(previous: u64, base: u64, next: u64) -> bool {
    base == previous && next > previous
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let mut client = connect_world(clients, 0x96).await?;
    if !client
        .selected_capabilities()
        .contains(&CAPABILITY_WORLD_LIGHT_V1)
    {
        return Err("step=admission world light capability 19 not selected".into());
    }
    let snapshot = client
        .session_mut()
        .gated_snapshot(STATE_DOMAIN_WORLD_CLOCK)
        .ok_or("step=snapshot domain 18 absent")?;
    let (snapshot_revision, snapshot_payload) = (snapshot.revision, snapshot.payload.clone());
    let first = decode_world_clock(&snapshot_payload)
        .map_err(|error| format!("step=snapshot decode {error:?}"))?;
    let mut expected = format!(
        "snapshot_revision={snapshot_revision}\nsnapshot={}:{}:{}\n",
        first.tibian_minute, first.light_level, first.light_color
    );
    let mut previous = snapshot_revision;
    let mut last = first;
    for step in 1..=2 {
        // An hourly delta is 150 s apart (`WorldClockDeltaPacer`), past this row's wait. On the
        // qualification clock the hour is advanced as in W20a.full; on real time this is a no-op.
        super::full_e2ef7::advance_qualification_time(Duration::from_secs(150))?;
        let delta = tokio::time::timeout(
            Duration::from_secs(30),
            client
                .session_mut()
                .read_gated_delta(STATE_DOMAIN_WORLD_CLOCK, 1),
        )
        .await
        .map_err(|_| format!("step=delta{step} timeout"))??;
        let clock = decode_world_clock(&delta.payload)
            .map_err(|error| format!("step=delta{step} decode {error:?}"))?;
        if !advances_revision(previous, delta.base_revision, delta.new_revision)
            || clock.light_color != 215
            || clock.tibian_minute >= 1_440
        {
            return Err(format!(
                "step=delta{step} base={} new={} clock={clock:?}",
                delta.base_revision, delta.new_revision
            )
            .into());
        }
        capture(&format!("w20a-delta{step}.bin"), &delta.payload);
        expected.push_str(&format!(
            "delta{step}={}:{}:{}\ndelta{step}_sequence={}\ndelta{step}_base={}\ndelta{step}_new={}\n",
            clock.tibian_minute, clock.light_level, clock.light_color, delta.server_sequence, delta.base_revision, delta.new_revision
        ));
        previous = delta.new_revision;
        last = clock;
    }
    capture("w20a-snapshot.bin", &snapshot_payload);
    capture("w20a-expected.txt", expected.as_bytes());
    let logout = client.session_mut().logout().await?;
    if logout.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("step=logout observed={logout:?} need=Accepted").into());
    }
    Ok(format!(
        "minute={}..{} light={}",
        first.tibian_minute, last.tibian_minute, last.light_level
    ))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(90), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=W20a.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=W20a.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=W20a.client status=FAIL evidence=timeout"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn journey_regression_rejects_reversed_capture_revisions() {
        assert!(advances_revision(7, 7, 8));
        assert!(!advances_revision(7, 6, 8));
        assert!(!advances_revision(7, 7, 7));
        assert!(!advances_revision(7, 7, 6));
    }
}
