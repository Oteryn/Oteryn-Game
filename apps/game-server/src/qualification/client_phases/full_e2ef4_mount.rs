{
    // Run before profile_journey provisions Character 0 through the root fixture.
    // Both peers here must retain their ordinary Platform-created starter state.
    evidence(&format!("E2EF4_GAP lifecycle {}", full_e2ef4::platform_admission_gap()));
    let started: TestResult<_> = async {
        let rat_xp = generation.rewards.row("oteryn:creature.rat")
            .map_err(|reason| format!("E2EF4 rat reward unavailable: {reason:?}"))?.xp_amount.get();
        Ok((rat_xp, connect_world(clients, 0x80).await?))
    }.await;
    let economy_social: TestResult = match started {
        Err(error) => {
            full_e2ef4::fail_rows(&error.to_string());
            Err(error)
        }
        Ok((rat_xp, client)) => {
            let mut client = Some(client);
            let fixture = full_e2ef4::run(&mut client, clients, world, &metadata.npcs, &metadata.spawns, rat_xp).await;
            let logout: TestResult = match client.as_mut() {
                // `run` already returned why the session is gone.
                None => Ok(()),
                Some(client) => match fixture_logout_retrying_busy(client).await {
                    Ok((Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted), ..)) => Ok(()),
                    Ok((_, logout, attempts, busy_timed_out)) => Err(format!("E2EF4 final logout refused: {logout}; attempts={attempts}; busy_timed_out={busy_timed_out}").into()),
                    Err(error) => Err(error),
                },
            };
            fixture.and(logout)
        }
    };
    if let Err(error) = &economy_social {
        evidence(&format!("E2EF4_GAP lifecycle {error}"));
    }
    // The rows carry their own verdicts; a broken fixture fails the stage at its end.
    packets_released = packets_released.and(economy_social);
}
