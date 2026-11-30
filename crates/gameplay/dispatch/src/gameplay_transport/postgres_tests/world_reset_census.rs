use super::TestResult;
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::planned_world_reset_fixtures::reset_fixture;
use crate::foundation::{ChannelId, WorldId};
use crate::gameplay_transport::format_connection_trace;

#[test]
fn census_refusal_logs_named_condition() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    const CHILD: &str = "OTERYN_TEST_WORLD_RESET_CENSUS_CHILD";
    if std::env::var_os(CHILD).is_some() {
        return scenario_thread::run_async(async |admin| {
            let h = Harness::create(admin, "reset_census", true).await?;
            let world = WorldId::decode(&id(42)).map_err(debug)?;
            let channel = ChannelId::decode(&id(43)).map_err(debug)?;
            reset_fixture::seed_retiring(&h.pool, world).await?;
            let reset = h.root.retiring_world_reset(world).await?.ok_or("reset")?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            for replace in [false, true] {
                if replace {
                    reset_fixture::replace(&h, world, channel, &h.node).await?;
                }
                assert!(
                    !h.root
                        .retire_world_reset_ground(&authority, &h.node, &reset)
                        .await
                        .map_err(debug)?
                );
            }
            drop(authority);
            drop(seal);
            h.cleanup().await
        });
    }

    // Capture the real stderr stream, including lines emitted outside the test thread.
    let (_, module) = module_path!().split_once("::").ok_or("test module path")?;
    let name = format!("{module}::census_refusal_logs_named_condition");
    let output = std::process::Command::new(std::env::current_exe()?)
        .args(["--exact", &name, "--nocapture"])
        .env(CHILD, "1")
        .output()?;
    let stderr = String::from_utf8(output.stderr)?;
    let stdout = String::from_utf8(output.stdout)?;
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{stderr}\n{stdout}"
    );
    let world = format_connection_trace(id(42));
    let channel = format_connection_trace(id(43));
    let session = format_connection_trace(id(50));
    let events: Vec<_> = stderr
        .lines()
        .filter_map(|line| line.strip_prefix("event=world_reset_census_wait "))
        .collect();
    assert_eq!(
        events,
        [
            format!("reason=stale_generation world={world} channel={channel} session=- count=1"),
            format!(
                "reason=live_reconnect_session world={world} channel=- session={session} count=1"
            ),
        ]
    );
    eprintln!("POSTGRES_CASE_EXECUTED world_reset_census {events:?}");
    Ok(())
}
