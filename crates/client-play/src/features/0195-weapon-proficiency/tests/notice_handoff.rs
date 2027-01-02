use super::*;
use oteryn_client_runtime::weapon_proficiency::{ModifiedSlot, SelectPerkReply, SelectPerkResult};

#[cfg_attr(not(bevy_shell), test)]
pub fn proficiency_distinct_notices_are_bounded_across_readmissions() -> TestResult {
    check_notices("bounded-distinct-notices", Submission::Modify, 4..12, |cycle, _| {
        Some(Reply::Modified(ModificationReply {
            result: ModificationResult::Accepted,
            slot: Some(ModifiedSlot {
                level: 0,
                entry_index: cycle,
                rank: 1,
                pending_offer: None,
            }),
        }))
    })
}

#[cfg_attr(not(bevy_shell), test)]
pub fn proficiency_recovered_select_notices_deduplicate_across_readmissions() -> TestResult {
    check_notices("deduplicated-select-notices", Submission::Select, 0..2, |_, perk| {
        Some(Reply::Selected(SelectPerkReply {
            result: SelectPerkResult::Accepted,
            selections: vec![Some(perk)],
        }))
    })
}

#[cfg_attr(not(bevy_shell), test)]
pub fn proficiency_revision_changed_notices_deduplicate_across_readmissions() -> TestResult {
    check_notices("deduplicated-shaping-notices", Submission::Modify, 0..1, |_, _| {
        Some(Reply::Modified(ModificationReply {
            result: ModificationResult::RevisionChanged,
            slot: None,
        }))
    })
}

#[cfg_attr(not(bevy_shell), test)]
pub fn proficiency_not_found_notices_deduplicate_across_readmissions() -> TestResult {
    check_notices("deduplicated-missing-notices", Submission::Select, 0..1, |_, _| {
        Some(Reply::NotFound)
    })
}

#[cfg_attr(not(bevy_shell), test)]
pub fn proficiency_exhaustion_notices_deduplicate_across_readmissions() -> TestResult {
    check_notices("deduplicated-exhaustion-notices", Submission::Select, 0..1, |_, _| None)
}

fn check_notices(
    character: &'static str,
    submission: Submission,
    retained_cycles: std::ops::Range<usize>,
    lookup_reply: impl Fn(u8, u8) -> Option<Reply> + Send + 'static,
) -> TestResult {
    const CYCLES: u8 = 12;

    proficiency_recovery_thread(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let mut expected = Vec::new();
                let mut observed = Vec::new();
                let mut rendered_head = None;
                let mut previous_perk = 0;
                for cycle in 0..CYCLES {
                    let session = 1 + cycle * 4;
                    let (link, commands, outbox) =
                        crate::play::PlayLink::admitted_play_channel(WORLD_A, character);
                    let (ready, settled) = tokio::sync::oneshot::channel();
                    let task = tokio::spawn(run_session(
                        Peer {
                            paid: Arc::default(),
                            receipt: Some(ReceiptPeer {
                                probes: None,
                                session,
                                next_command_id: 31,
                                response: Some(LookupReply::LoseMutationReply {
                                    weapon: 258,
                                    previously_selected: previous_perk,
                                }),
                                selected: true,
                                queries: Arc::default(),
                                ready: Some(ready),
                            }),
                        },
                        commands,
                        outbox,
                    ));
                    tokio::time::timeout(Duration::from_secs(2), settled).await??;
                    let perk = 1 - previous_perk;
                    link.test_proficiency_submit_from_panel(submission, perk).await?;
                    // ConnectionReset on the mutation ends this worker with the key retained.
                    tokio::time::timeout(Duration::from_secs(2), task).await??;
                    assert_eq!(link.weapon_proficiency_panel(), Default::default());
                    drop(link);

                    let response = match lookup_reply(cycle, perk) {
                        Some(reply) => {
                            if matches!(reply, Reply::Selected(_)) {
                                previous_perk = perk;
                            }
                            LookupReply::Decoded(reply)
                        }
                        None => {
                            for retry in [session + 1, session + 2] {
                                let (queries, _) = proficiency_readmit(
                                    character, WORLD_A, retry, LookupReply::Rejected,
                                ).await?;
                                assert_eq!(queries.len(), 1);
                            }
                            LookupReply::Rejected
                        }
                    };
                    let (queries, _) = proficiency_readmit_with(
                        character, WORLD_A, session + 3, response, false,
                        |link| {
                            if cycle == CYCLES - 1 {
                                observed = link.test_proficiency_retained_notice_keys();
                                rendered_head = link.test_proficiency_rendered_notice_key()?;
                            }
                            Ok(())
                        },
                    ).await?;
                    let [query] = queries.as_slice() else {
                        return Err(format!("one recovery lookup expected, got {queries:?}").into());
                    };
                    assert_eq!(query.submission, submission);
                    assert_eq!(query.original_session.as_bytes(), &receipt_session(session));
                    expected.push(query.encode());
                }
                assert_eq!(observed.len(), retained_cycles.len(), "retained recovery notice count");
                assert_eq!(observed, expected[retained_cycles]);
                assert_eq!(rendered_head.as_ref(), observed.first());
                Ok(())
            })
    })
}

#[cfg_attr(not(bevy_shell), test)]
pub fn proficiency_recovery_notice_survives_automatic_room_return() -> TestResult {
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

#[cfg_attr(not(bevy_shell), test)]
pub fn proficiency_projected_notices_survive_readmission() -> TestResult {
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

#[cfg(bevy_shell)]
#[cfg_attr(not(bevy_shell), test)]
pub fn proficiency_recovered_revision_change_renders_in_german() -> TestResult {
    use oteryn_client_ui::localization::{Language, with_language};

    proficiency_recovery_thread(|| {
        with_language(Language::De, || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let character = "german-recovered-revision-change";
                    retain_paid_submission(character, WORLD_A).await?;
                    let (queries, _) = proficiency_readmit_with(
                        character,
                        WORLD_A,
                        2,
                        LookupReply::Decoded(Reply::Modified(ModificationReply {
                            result: ModificationResult::RevisionChanged,
                            slot: None,
                        })),
                        false,
                        |link| {
                            let labels = link.bevy_item_details_link().test_proficiency_open_text()?;
                            assert!(labels.iter().flat_map(|label| label.lines()).any(|line|
                                line == "Die Formungsrevision hat sich geändert."
                            ), "{labels:?}");
                            Ok(())
                        },
                    )
                    .await?;
                    assert_eq!(queries.len(), 1);
                    Ok(())
                })
        })
    })
}
