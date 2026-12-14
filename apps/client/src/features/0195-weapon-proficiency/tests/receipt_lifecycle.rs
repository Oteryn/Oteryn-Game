use super::*;
use crate::combat_input::PlayCommand;

const MODIFY: ModificationOperation = ModificationOperation::Modify { level: 0 };

async fn check_admission(
    character: &str,
    id: u8,
    caps: &[u32],
    lookup: Option<Request>,
    expect_notice: bool,
) -> TestResult {
    let (link, mut peer, task) = start_session(character, id, None, caps).await?;
    let (info, payload) = read_command(&mut peer, 6241).await?;
    // Queue a regular read without marking the proficiency panel pending. The
    // worker checks for receipt recovery before it can send this read.
    link.commands
        .send(PlayCommand::Feature(FeatureCommand {
            capability: 500,
            kind: 6241,
            payload,
        }))
        .map_err(|_| "play worker stopped before the admission read")?;
    reply(&mut peer, info, CommandStatus::Rejected, &[]).await?;
    if let Some(expected) = lookup {
        let (id, payload) = read_command(&mut peer, 6476).await?;
        assert_eq!(Request::decode(&payload), Some(expected));
        let reply_payload = MATCHED.encode().ok_or("matched receipt")?;
        reply(&mut peer, id, CommandStatus::Accepted, &reply_payload).await?;
    }
    let (info, _) = read_command(&mut peer, 6241).await?;
    reply(&mut peer, info, CommandStatus::Rejected, &[]).await?;
    assert_eq!(
        link.weapon_proficiency_recovery_notice_pending(),
        expect_notice
    );
    drop(link);
    task.await?;
    Ok(())
}

#[test]
fn proficiency_j2_admission_without_736_retires_original_key() -> TestResult {
    run_case(async {
        let character = "j2-no-736";
        lose_shaping_reply(character, Intent::Modify, MODIFY).await?;
        check_admission(character, 2, &[4, 6, 195, 287, 448, 500], None, false).await?;
        check_admission(character, 3, CAPS, None, false).await
    })
}

#[test]
fn proficiency_j2_undecodable_acceptance_recovers_original_key() -> TestResult {
    run_case(async {
        let character = "j2-malformed-acceptance";
        let ((link, mut peer, task), key) =
            submit_shaping(character, 1, Intent::Modify, MODIFY).await?;
        reply(
            &mut peer,
            key.original_command_id.get(),
            CommandStatus::Accepted,
            &[],
        )
        .await?;
        task.await?;
        assert!(
            std::iter::from_fn(|| link.poll())
                .any(|event| matches!(event, crate::play::PlayEvent::Ended(_))),
            "the malformed acceptance must end the transport"
        );
        assert_eq!(link.weapon_proficiency_panel(), Default::default());
        drop(link);

        // The session teardown clears the panel. Exact-key recovery is still
        // required because the malformed receipt cannot settle the mutation.
        check_admission(character, 2, CAPS, Some(key), true).await?;
        check_admission(character, 3, CAPS, None, true).await
    })
}

async fn seed_device_receipts(character: &str) -> TestResult {
    let key = lose_shaping_reply(character, Intent::Modify, MODIFY).await?;
    check_admission(character, 2, CAPS, Some(key), true).await?;
    let ((_link, peer, task), _) = submit_shaping(character, 3, Intent::Modify, MODIFY).await?;
    drop(peer);
    task.await?;
    Ok(())
}

impl crate::play::Outbox {
    pub(crate) fn check_device_forget(
        character: &'static str,
        forget: impl FnOnce() -> TestResult + Send + 'static,
    ) -> TestResult {
        use crate::play::feature_0195_weapon_proficiency::protocol::receipt;

        proficiency_recovery_thread(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async {
                tokio::time::timeout(DEADLINE, seed_device_receipts(character)).await?
            })?;
            let world =
                oteryn_platform_client::native_login::parse_uuid_v7(WORLD_A).ok_or("world")?;
            receipt::with_device_forget_fixture((world, character.into()), forget)?;
            runtime.block_on(async {
                tokio::time::timeout(DEADLINE, check_admission(character, 4, CAPS, None, false))
                    .await?
            })
        })
    }
}

#[test]
fn proficiency_j2_reentry_forget_with_config_retires_receipts() -> TestResult {
    crate::play::Outbox::check_device_forget("j2-reentry-configured-forget", || {
        let mut entry = crate::reentry::Reentry::new(crate::ClientBootstrap::new()?);
        let folder = tempfile::tempdir()?;
        let config = crate::reentry::Reentry::device_test_config(
            folder.path().into(),
            "https://localhost:1",
        )
        .map_err(|error| error.to_string())?;
        assert!(entry.configure(config));
        assert!(entry.forget_native_session()?.is_some());
        Ok(())
    })
}

#[test]
fn proficiency_j2_reentry_forget_without_config_retires_receipts() -> TestResult {
    crate::play::Outbox::check_device_forget("j2-reentry-unconfigured-forget", || {
        let mut entry = crate::reentry::Reentry::new(crate::ClientBootstrap::new()?);
        assert!(entry.forget_native_session()?.is_none());
        Ok(())
    })
}
