use super::*;

fn proficiency_notice_after_houses_edit(
    character: &'static str,
    action: &'static str,
    exhausted: bool,
) -> TestResult {
    proficiency_recovery_thread(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                retain_paid_submission(character, WORLD_A).await?;
                let (session, reply) = if exhausted {
                    for session in 2..=3 {
                        let (sent, _) =
                            proficiency_readmit(character, WORLD_A, session, LookupReply::Rejected)
                                .await?;
                        assert_eq!(sent.len(), 1);
                    }
                    (4, LookupReply::Rejected)
                } else {
                    (2, LookupReply::Decoded(Reply::NotFound))
                };
                let (sent, _) =
                    proficiency_readmit_with(character, WORLD_A, session, reply, false, |link| {
                        assert!(link.weapon_proficiency_recovery_notice_pending());
                        link.test_proficiency_after_houses_world_edit(WORLD_B, action, true)?;
                        Ok(())
                    })
                    .await?;
                assert_eq!(sent.len(), 1);
                Ok(())
            })
    })
}

#[cfg_attr(not(bevy_shell), test)]
pub fn proficiency_houses_query_keeps_not_found_notice() -> TestResult {
    proficiency_notice_after_houses_edit("query-not-found", "Query", false)
}

#[cfg_attr(not(bevy_shell), test)]
pub fn proficiency_houses_map_keeps_not_found_notice() -> TestResult {
    proficiency_notice_after_houses_edit("map-not-found", "Show entrance map", false)
}

#[cfg_attr(not(bevy_shell), test)]
pub fn proficiency_houses_query_keeps_retry_exhaustion_notice() -> TestResult {
    proficiency_notice_after_houses_edit("query-exhausted", "Query", true)
}

#[cfg_attr(not(bevy_shell), test)]
pub fn proficiency_houses_map_keeps_retry_exhaustion_notice() -> TestResult {
    proficiency_notice_after_houses_edit("map-exhausted", "Show entrance map", true)
}

#[cfg_attr(not(bevy_shell), test)]
pub fn proficiency_houses_edit_before_startup_keeps_original_lookup_key() -> TestResult {
    proficiency_recovery_thread(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let character = "houses-edit-before-startup";
                retain_paid_submission(character, WORLD_A).await?;
                let (link, commands, outbox) =
                    crate::play::PlayLink::admitted_play_channel(WORLD_A, character);
                link.house_world(WORLD_A);
                let queries = Arc::new(Mutex::new(Vec::new()));
                let (ready, settled) = tokio::sync::oneshot::channel();
                // Keep startup unpolled until Bevy has persisted the Houses edit.
                let startup = run_session(
                    Peer {
                        paid: Arc::default(),
                        receipt: Some(ReceiptPeer {
                            probes: None,
                            session: 2,
                            next_command_id: 60,
                            response: Some(LookupReply::Decoded(Reply::NotFound)),
                            selected: true,
                            queries: queries.clone(),
                            ready: Some(ready),
                        }),
                    },
                    commands,
                    outbox,
                );
                link.test_proficiency_after_houses_world_edit(WORLD_B, "Show entrance map", false)?;
                let task = tokio::spawn(startup);
                tokio::time::timeout(Duration::from_secs(2), settled).await??;
                assert_eq!(
                    queries
                        .lock()
                        .map_err(|_| "receipt queries lock")?
                        .as_slice(),
                    [Request {
                        actor_placement: [42; 16],
                        original_session: oteryn_protocol_oteryn::GameSessionId::decode(
                            &receipt_session(1),
                        )?,
                        original_command_id: std::num::NonZeroU64::new(34).ok_or("mutation id")?,
                        submission: Submission::Modify,
                    }],
                );
                drop(link);
                tokio::time::timeout(Duration::from_secs(2), task).await??;
                Ok(())
            })
    })
}
