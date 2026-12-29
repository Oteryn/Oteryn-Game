use crate::bestiary_postgres_harness::{
    Harness, TestResult, configured_admin, debug, fence, runtime,
};
use crate::durability::cast_consent::{CastConsent, CastConsentOutcome as Outcome};
use crate::durability::{observe_store_command_commit, with_store_commit_ack_loss};
use crate::foundation::{CommandId, CommandRef};

#[test]
fn consent_floor_survives_unknown_commit_and_explicit_enable() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(|e| e.to_string())?
                .block_on(consent_case(admin))
                .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "consent PG thread panicked")?
        .map_err(Into::into)
}

async fn consent_case(admin: String) -> TestResult {
    let h = Harness::create(admin, "cast_consent_unknown", true).await?;
    let result = async {
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let fence = fence(1)?;
        let consent = |change| {
            h.root
                .character_cast_consent(&authority, &h.node, fence, change)
        };
        assert_eq!(
            consent(Some((0, true))).await?,
            Outcome::Written(CastConsent {
                allowed: true,
                revision: 1
            })
        );
        let command = CommandRef::new(fence.game_session_id, CommandId::new(2).map_err(debug)?);
        let (withdrawal, reached) = with_store_commit_ack_loss(observe_store_command_commit(
            command,
            |_| {},
            consent(Some((1, false))),
        ))
        .await;
        assert!(
            reached && withdrawal.is_err(),
            "denial floor COMMIT acknowledgment was lost"
        );
        let reopened = crate::durability::DurabilityRoot::connect_test_runtime(&h.database.url)?;
        assert!(reopened.maintain_ready_once().await?);
        let authority = reopened
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let consent = |change| reopened.character_cast_consent(&authority, &h.node, fence, change);
        assert_eq!(
            consent(None).await?,
            Outcome::Read(CastConsent {
                allowed: false,
                revision: 1
            })
        );
        assert_eq!(
            consent(Some((1, true))).await?,
            Outcome::Written(CastConsent {
                allowed: true,
                revision: 2
            })
        );
        assert_eq!(
            reopened
                .read_cast_consents(&h.node, &[fence.character_id])
                .await?,
            vec![(
                fence.character_id,
                CastConsent {
                    allowed: true,
                    revision: 2
                }
            )]
        );
        Ok(())
    }
    .await;
    h.cleanup().await?;
    result
}
