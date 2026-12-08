use super::*;

#[test]
fn proficiency_recovery_notice_survives_automatic_room_return() -> TestResult {
    for (character, exhausted) in [
        ("room-return-not-found", false),
        ("room-return-exhausted", true),
    ] {
        proficiency_recovery_thread(move || {
            let (link, commands, outbox) =
                crate::play::PlayLink::proficiency_notice_test_channel(character, exhausted)?;
            let (return_room, handoff) = tokio::sync::oneshot::channel();
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async move {
                    let task = tokio::spawn(run_session(
                        Peer {
                            paid: Arc::default(),
                            receipt: Some(ReceiptPeer {
                                probes: None,
                                session: 6,
                                next_command_id: 60,
                                response: Some(LookupReply::AutomaticReturn(handoff)),
                                selected: true,
                                queries: Arc::default(),
                                ready: None,
                            }),
                        },
                        commands,
                        outbox.clone(),
                    ));
                    tokio::time::timeout(Duration::from_secs(5), async {
                        while !link.weapon_proficiency_panel().selected {
                            tokio::task::yield_now().await;
                        }
                        link.test_proficiency_notice_after_room_return(async |link| {
                            return_room
                                .send(())
                                .map_err(|_| "automatic return signal")?;
                            while !outbox.scope_waiting() {
                                tokio::task::yield_now().await;
                            }
                            assert!(!link.weapon_proficiency_is_open());
                            link.scope_presented(receipt_session(9));
                            while outbox.scope_waiting() {
                                tokio::task::yield_now().await;
                            }
                            Ok(())
                        })
                        .await?;
                        task.await?;
                        Ok(())
                    })
                    .await?
                })
        })?;
    }
    Ok(())
}

#[test]
fn proficiency_projected_notices_survive_readmission() -> TestResult {
    for (character, exhausted) in [
        ("projected-not-found", false),
        ("projected-exhausted", true),
    ] {
        let (link, _commands, outbox) =
            crate::play::PlayLink::proficiency_notice_test_channel(character, exhausted)?;
        outbox.weapon_proficiency_initialize(true);
        let before = link.test_proficiency_open_text()?;
        outbox.end(oteryn_platform_client::native_login::PublicClass::SessionUnavailable);
        let (link, _commands, outbox) =
            crate::play::PlayLink::admitted_play_channel(WORLD_A, character);
        outbox.weapon_proficiency_initialize(true);
        let after = link.test_proficiency_open_text()?;
        let notice = "The server refused the proficiency action";
        assert!(
            before
                .iter()
                .flat_map(|text| text.lines())
                .any(|line| line == notice)
        );
        assert!(
            after
                .iter()
                .flat_map(|text| text.lines())
                .any(|line| line == notice),
            "{character}"
        );
    }
    Ok(())
}
