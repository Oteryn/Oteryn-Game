#[test]
fn proficiency_nondefinitive_receipts_retry_and_stop_after_three_admissions() -> TestResult {
    use oteryn_client_runtime::weapon_proficiency::{SelectPerkReply, SelectPerkResult};
    proficiency_recovery_thread(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let character = "bounded-receipt-recovery";
                retain_paid_submission(character, WORLD_A).await?;
                let wrong_tag = Reply::Selected(SelectPerkReply {
                    result: SelectPerkResult::Accepted,
                    selections: vec![Some(0)],
                });
                let mut original = None;
                for (session, reply) in [
                    (2, LookupReply::Rejected),
                    (3, LookupReply::Decoded(wrong_tag)),
                    (4, LookupReply::Malformed),
                ] {
                    let (sent, panel) = proficiency_readmit_with(
                        character,
                        WORLD_A,
                        session,
                        reply,
                        false,
                        |link| {
                            assert_eq!(
                                link.weapon_proficiency_recovery_notice_pending(),
                                session == 4
                            );
                            Ok(())
                        },
                    )
                    .await?;
                    assert_eq!(sent.len(), 1);
                    let key = original.get_or_insert(sent[0]);
                    assert_eq!(&sent, std::slice::from_ref(key));
                    assert!(panel.result.is_none());
                    assert!(panel.feedback.is_none());
                }
                let (sent, panel) = proficiency_readmit(
                    character,
                    WORLD_A,
                    5,
                    LookupReply::Decoded(Reply::NotFound),
                )
                .await?;
                assert!(sent.is_empty());
                assert!(panel.feedback.is_none());
                Ok(())
            })
    })
}

#[test]
fn proficiency_handoff_during_receipt_lookup_does_not_resend_until_readmission() -> TestResult {
    proficiency_recovery_thread(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let character = "handoff-receipt-recovery";
                retain_paid_submission(character, WORLD_A).await?;
                let (sent, panel) =
                    proficiency_readmit(character, WORLD_A, 2, LookupReply::Handoff).await?;
                assert_eq!(sent.len(), 1);
                assert!(panel.result.is_none());
                let (retry, _) = proficiency_readmit(
                    character,
                    WORLD_A,
                    3,
                    LookupReply::Decoded(Reply::NotFound),
                )
                .await?;
                assert_eq!(retry, sent);
                Ok(())
            })
    })
}

#[test]
fn proficiency_receipt_is_bound_to_the_world() -> TestResult {
    proficiency_recovery_thread(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let character = "world-bound-receipt";
                retain_paid_submission(character, WORLD_A).await?;
                let (different, _) = proficiency_readmit(
                    character,
                    WORLD_B,
                    2,
                    LookupReply::Decoded(Reply::NotFound),
                )
                .await?;
                assert!(different.is_empty());
                let (same, _) = proficiency_readmit(
                    character,
                    WORLD_A,
                    3,
                    LookupReply::Decoded(Reply::NotFound),
                )
                .await?;
                assert_eq!(same.len(), 1);
                Ok(())
            })
    })
}

#[cfg(bevy_shell)]
impl crate::play::Outbox {
    pub fn test_proficiency_receipt_after_device_forget(
        character: &'static str,
        expect_lookup: bool,
        forget: impl Fn() -> TestResult + Send + 'static,
    ) -> TestResult {
        use crate::play::feature_0195_weapon_proficiency::protocol::receipt;
        proficiency_recovery_thread(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(retain_paid_submission(character, WORLD_A))?;
            let world = oteryn_platform_client::native_login::parse_uuid_v7(WORLD_A)
                .ok_or("receipt fixture WorldId")?;
            receipt::with_device_forget_fixture((world, character.into()), &forget)?;
            let (sent, _) = runtime.block_on(proficiency_readmit(
                character,
                WORLD_A,
                2,
                LookupReply::Decoded(Reply::NotFound),
            ))?;

            runtime.block_on(retain_paid_submission(character, WORLD_A))?;
            for session in 3..=5 {
                let (sent, _) = runtime.block_on(proficiency_readmit(
                    character,
                    WORLD_A,
                    session,
                    LookupReply::Rejected,
                ))?;
                assert_eq!(sent.len(), 1);
            }
            let identity = (world, character.into());
            assert!(receipt::recovery_presentation(&identity).is_some());
            receipt::with_device_forget_fixture(identity, &forget)?;
            let mut notice = None;
            let (notice_lookups, _) = runtime.block_on(proficiency_readmit_with(
                character,
                WORLD_A,
                6,
                LookupReply::Decoded(Reply::NotFound),
                false,
                |link| {
                    notice = link.weapon_proficiency_recovery_text();
                    Ok(())
                },
            ))?;
            assert!(notice_lookups.is_empty());
            assert_eq!(
                (sent.len(), notice.as_deref()),
                (
                    usize::from(expect_lookup),
                    expect_lookup.then_some("The server refused the proficiency action"),
                ),
                "receipt lookups and notice after same-character readmission",
            );
            Ok(())
        })
    }
}

#[cfg(bevy_shell)]
pub mod options_forget {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/features/0195-weapon-proficiency/tests/options_forget.rs"
    ));
}

#[test]
fn proficiency_third_lookup_timeout_keeps_the_receipt_for_readmission() -> TestResult {
    proficiency_recovery_thread(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let character = "receipt-timeout-after-two-replies";
                retain_paid_submission(character, WORLD_A).await?;
                let (first, _) =
                    proficiency_readmit(character, WORLD_A, 2, LookupReply::Rejected).await?;
                assert_eq!(first.len(), 1);
                for (session, response) in [
                    (3, LookupReply::Rejected),
                    (4, LookupReply::Timeout),
                    (5, LookupReply::Decoded(Reply::NotFound)),
                ] {
                    let (sent, _) =
                        proficiency_readmit(character, WORLD_A, session, response).await?;
                    assert_eq!(sent, first);
                }
                Ok(())
            })
    })
}

#[test]
fn proficiency_exhausted_notice_survives_poll_and_readmission() -> TestResult {
    proficiency_recovery_thread(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let character = "receipt-notice-after-readmission";
                retain_paid_submission(character, WORLD_A).await?;
                for session in 2..=4 {
                    let (sent, _) = proficiency_readmit_with(
                        character,
                        WORLD_A,
                        session,
                        LookupReply::Rejected,
                        session == 4,
                        |link| {
                            assert_eq!(
                                link.weapon_proficiency_recovery_notice_pending(),
                                session == 4
                            );
                            Ok(())
                        },
                    )
                    .await?;
                    assert_eq!(sent.len(), 1);
                }
                let (sent, _) = proficiency_readmit_with(
                    character,
                    WORLD_A,
                    5,
                    LookupReply::Decoded(Reply::NotFound),
                    true,
                    |link| {
                        assert!(link.weapon_proficiency_recovery_notice_pending());
                        assert!(link.weapon_proficiency_panel().feedback.is_none());
                        for _ in 0..2 {
                            assert_eq!(
                                link.weapon_proficiency_recovery_text().as_deref(),
                                Some("The server refused the proficiency action"),
                            );
                        }
                        assert!(link.weapon_proficiency_recovery_notice_pending());
                        Ok(())
                    },
                )
                .await?;
                assert!(sent.is_empty());
                Ok(())
            })
    })
}

pub mod matched_outcome {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/features/0195-weapon-proficiency/tests/matched_outcome.rs"
    ));
}

#[cfg(bevy_shell)]
pub mod houses_world {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/features/0195-weapon-proficiency/tests/houses_world.rs"
    ));
}

#[cfg(bevy_shell)]
pub mod notice_handoff {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/features/0195-weapon-proficiency/tests/notice_handoff.rs"
    ));
}

mod shaping_recovery {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/features/0195-weapon-proficiency/tests/shaping_recovery.rs"
    ));
}
