use crate::domain::progression::ProgressionRevisionContext;
use crate::durability::DurabilityRoot;
use crate::qualification_spell_character::{
    PLAYABLE_VOCATIONS, TestResult, debug, fixture_policy, progression_busy, retry_holder,
    source_experience,
};

#[test]
fn a_busy_qualification_holder_fails_at_once_where_holder_waits_are_forbidden() -> TestResult {
    use crate::durability::spell_owner_commit::SpellLane;
    use crate::foundation::{ChannelId, WorldId};
    use std::cell::Cell;

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?;
    runtime.block_on(async {
        let root = DurabilityRoot::connect_test_runtime("postgres://x@127.0.0.1:1/unused")?;
        let identity = |seed| {
            [
                seed, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, seed,
            ]
        };
        let lane = SpellLane::new(
            WorldId::decode(&identity(1)).map_err(debug)?,
            ChannelId::decode(&identity(2)).map_err(debug)?,
        );
        let _permit = lane.try_acquire_unparked().ok_or("free spell lane")?;
        let attempts = Cell::new(0_u32);
        let result = retry_holder(
            Some(&root),
            tokio::time::Instant::now() + std::time::Duration::from_millis(300),
            |_| true,
            async || {
                attempts.set(attempts.get() + 1);
                Err::<(), _>(())
            },
        )
        .await;
        assert!(result.is_err());
        assert_eq!(attempts.get(), 1);
        Ok(())
    })
}

#[test]
fn retry_holder_waits_after_busy_then_succeeds() -> TestResult {
    use std::cell::Cell;

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?;
    runtime.block_on(async {
        let attempts = Cell::new(0_u32);
        let started = tokio::time::Instant::now();
        let result = retry_holder(
            None,
            started + std::time::Duration::from_secs(1),
            |error: &&str| *error == "busy",
            async || {
                attempts.set(attempts.get() + 1);
                if attempts.get() == 1 {
                    Err("busy")
                } else {
                    Ok("acquired")
                }
            },
        )
        .await;
        assert_eq!(result, Ok("acquired"));
        assert_eq!(attempts.get(), 2);
        assert!(tokio::time::Instant::now() >= started + std::time::Duration::from_millis(50));
        Ok(())
    })
}

#[tokio::test]
async fn qualification_holder_busy_retries_then_succeeds() {
    use crate::durability::DurabilityError;
    let mut attempts = 0;
    let result = retry_holder(
        None,
        tokio::time::Instant::now() + std::time::Duration::from_secs(1),
        |error| matches!(error, DurabilityError::RootNotReady),
        async || {
            attempts += 1;
            if attempts == 1 {
                Err(DurabilityError::RootNotReady)
            } else {
                Ok(42)
            }
        },
    )
    .await;
    assert!(matches!(result, Ok(42)), "{result:?}");
    assert_eq!(attempts, 2);
}

#[tokio::test]
async fn qualification_holder_busy_stops_at_deadline() {
    use crate::durability::DurabilityError;
    let mut attempts = 0;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(20);
    let result: Result<(), _> = retry_holder(
        None,
        deadline,
        |error| matches!(error, DurabilityError::RootNotReady),
        async || {
            attempts += 1;
            Err(DurabilityError::RootNotReady)
        },
    )
    .await;
    assert!(matches!(result, Err(DurabilityError::RootNotReady)));
    assert!(tokio::time::Instant::now() >= deadline);
    assert_eq!(attempts, 1);
}

#[tokio::test]
async fn qualification_holder_nonbusy_error_is_final() {
    use crate::durability::{DurabilityError, character_progression::CharacterProgressionError};
    for unknown_commit in [false, true] {
        let mut attempts = 0;
        let result: Result<(), _> = retry_holder(
            None,
            tokio::time::Instant::now() + std::time::Duration::from_secs(1),
            progression_busy,
            async || {
                attempts += 1;
                if unknown_commit {
                    Err(CharacterProgressionError::Unavailable(
                        DurabilityError::CommitOutcomeUnknown,
                    ))
                } else {
                    Err(CharacterProgressionError::AuthorityRejected)
                }
            },
        )
        .await;
        if unknown_commit {
            assert!(matches!(
                result,
                Err(CharacterProgressionError::Unavailable(
                    DurabilityError::CommitOutcomeUnknown
                ))
            ));
        } else {
            assert!(matches!(
                result,
                Err(CharacterProgressionError::AuthorityRejected)
            ));
        }
        assert_eq!(attempts, 1);
    }
}

#[tokio::test]
async fn qualification_current_character_retries_typed_holder_busy() {
    use crate::durability::{DurabilityError, HolderBusy, character_authority::CharacterAuthorityError};
    use crate::qualification_spell_character::authority_busy;

    let mut attempts = 0;
    let result = retry_holder(
        None,
        tokio::time::Instant::now() + std::time::Duration::from_secs(1),
        authority_busy,
        async || {
            attempts += 1;
            if attempts == 1 {
                Err(CharacterAuthorityError::Unavailable(DurabilityError::HolderBusy(
                    HolderBusy::deadline(),
                )))
            } else {
                Ok(42)
            }
        },
    )
    .await;
    assert!(matches!(result, Ok(42)), "{result:?}");
    assert_eq!(attempts, 2);
}

#[test]
fn source_fixture_matches_known_level_thresholds() -> TestResult {
    for (level, xp) in [(1, 0), (2, 100), (8, 4200), (20, 98800), (100, 15694800)] {
        assert_eq!(source_experience(level)?, xp);
    }
    assert!(source_experience(0).is_err());
    assert!(source_experience(1002).is_err());
    Ok(())
}

#[test]
fn finite_policy_covers_every_base_vocation_level_without_extrapolation() -> TestResult {
    let context = ProgressionRevisionContext {
        profile: "fixture-profile".into(),
        ruleset: "fixture-ruleset".into(),
        content: "fixture-content".into(),
        simulation: "fixture-simulation".into(),
        evidence: "fixture-evidence".into(),
        declaration: "fixture-declaration".into(),
    };
    let policy = fixture_policy(context.clone())?;
    crate::domain::progression::validate_policy(&policy).map_err(debug)?;
    assert_eq!(policy.context, context);
    assert_eq!(policy.thresholds[999].level, 1000);
    for vocation in PLAYABLE_VOCATIONS {
        assert!(crate::spell::Vocation::from_key(vocation).is_some());
    }
    assert!(!PLAYABLE_VOCATIONS.contains(&"master_sorcerer"));
    Ok(())
}
