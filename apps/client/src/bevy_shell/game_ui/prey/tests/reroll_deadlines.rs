use super::*;

#[test]
fn elapsed_free_reroll_deadline_is_free() -> Result<(), reroll_wire::Error> {
    use crate::play::{play_channel, run_session};
    use std::time::Duration;

    const DEADLINE: u64 = 100;
    const NEXT_DEADLINE: u64 = DEADLINE + 1 + 20 * 3600;
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                tokio::time::timeout(Duration::from_secs(5), async {
                    let (session, peer) = reroll_wire::admit(DEADLINE, NEXT_DEADLINE).await?;
                    let (link, commands, outbox) = play_channel();
                    let task = tokio::spawn(run_session(session, commands, outbox));
                    while !link.prey_panel().selected {
                        tokio::task::yield_now().await;
                    }
                    link.prey_set_open(true);
                    link.prey_request(Intent::Refresh);
                    while link.prey_panel().confirmed.is_none() {
                        tokio::task::yield_now().await;
                    }

                    let mut app = prey_app(link).map_err(|error| error.to_string())?;
                    let panel = |app: &App| {
                        app.world()
                            .non_send::<HostOwner>()
                            .play
                            .as_ref()
                            .map(|play| play.link.prey_panel())
                            .ok_or("missing active play")
                    };
                    let received_at = observe_server_time(&app, DEADLINE - 1)?;
                    app.insert_resource(RerollClock(Box::new(move || received_at)));
                    app.update();
                    click(&mut app, Kind::Reroll(2))?;
                    app.update();
                    let mut texts = app.world_mut().query::<&Text>();
                    assert!(
                        texts
                            .iter(app.world())
                            .any(|text| text.0.contains("may charge gold"))
                    );
                    assert!(panel(&app)?.pending.is_none());

                    // Reprice the open confirmation at expiry, then reopen it past expiry.
                    app.insert_resource(RerollClock(Box::new(move || {
                        received_at + Duration::from_secs(1)
                    })));
                    app.update();
                    assert!(
                        texts.iter(app.world()).any(|text| {
                            text.0.starts_with(
                                "Reroll the creature list in slot 2? Free list reroll available.",
                            )
                        }),
                        "the open confirmation must be free at the deadline"
                    );
                    click(&mut app, Kind::Cancel)?;
                    app.insert_resource(RerollClock(Box::new(move || {
                        received_at + Duration::from_secs(2)
                    })));
                    app.update();
                    click(&mut app, Kind::Reroll(2))?;
                    app.update();
                    assert!(texts.iter(app.world()).any(|text| {
                        text.0.starts_with(
                            "Reroll the creature list in slot 2? Free list reroll available.",
                        )
                    }));
                    assert!(!texts.iter(app.world()).any(|text| text.0.contains("gold")));

                    click(&mut app, Kind::Confirm)?;
                    while !panel(&app)?
                        .slot(2)
                        .is_some_and(|slot| slot.free_reroll_at == NEXT_DEADLINE)
                    {
                        tokio::task::yield_now().await;
                    }
                    drop(app);
                    task.await?;
                    peer.await??;
                    Ok::<(), reroll_wire::Error>(())
                })
                .await?
            })?
        })?
        .join()
        .map_err(|_| "prey reroll scenario panicked")?
}

#[test]
fn prey_reroll_without_server_clock_waits_to_quote_gold() -> TestResult {
    let (mut app, mut commands) = fixture_level(5, 100, true)?;
    click(&mut app, Kind::Reroll(2))?;
    app.update();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0.contains("gold price is not provided"))
    );

    let received_at = observe_server_time(&app, 100)?;
    app.insert_resource(RerollClock(Box::new(move || received_at)));
    app.update();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0.contains("Free list reroll available."))
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}
