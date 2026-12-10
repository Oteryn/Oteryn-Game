use super::{
    Dependencies, TestResult,
    fixture::{Harness, debug, id, run},
    item_look_fixtures::large_stack,
    prepare_current_session,
};
use crate::durability::fresh_admission::{ExpiredLossReleaseV1, FreshAdmissionStore};
use crate::gameplay_transport::{canonical_uuid, connection::UseCommand, item_view::ItemKey};
use oteryn_protocol_oteryn::item_view::ItemHandle;
use oteryn_protocol_oteryn::timed_item::{
    TimedAction, TimedDisposition, TimedItemIntent, TimedItemResult, decode_timed_item_result,
    encode_timed_item_intent,
};

#[test]
fn timed_item_fence_read_refuses_busy_holder_and_disconnects_terminal_session() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    large_stack(|| {
        run(async |admin| {
            let harness =
                Harness::create_with_admission_seed(admin, "timed_fence_read", true, false).await?;
            let result = async {
                prepare_current_session(&harness).await?;
                let seal = harness.recovery.seal_current().map_err(debug)?;
                let authority = harness
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let dependencies = Dependencies::new()?;
                let owner = dependencies.owner(&harness, &authority);
                dependencies.initialize(&owner).await;

                let session = dependencies.admitted.game_session_id;
                let fence = owner
                    .current_quest_fence(session)
                    .await
                    .map_err(|_| "initial fence read failed")?
                    .ok_or("expected a live gameplay fence")?;
                let command = UseCommand {
                    game_session_id: session,
                    command_id: 1,
                    item_fence: Some(fence.item_fence()),
                };
                let intent = encode_timed_item_intent(TimedItemIntent {
                    action: TimedAction::Inspect,
                    target: ItemHandle::new(1).ok_or("item handle")?,
                    expected_revision: 0,
                    npc: None,
                })
                .map_err(debug)?;
                let item = Some(ItemKey::Instance(id(70)));

                let held = crate::gameplay_transport::fixture_checkout(harness.root.checkout_semantic_pass())?;
                assert!(owner.current_quest_fence(session).await.is_err());
                let reply = owner
                    .timed_item_command(dependencies.actor, command, &intent, item)
                    .await;
                held.run(|_, _| Box::pin(async { Ok(()) })).await?;
                let bytes = reply.ok_or("busy gameplay fence disconnected without a reply")?;
                assert_eq!(
                    decode_timed_item_result(&bytes).map_err(debug)?,
                    TimedItemResult::refused(TimedDisposition::Rejected)
                );

                dependencies.loss(&harness, -1).await?;
                assert!(matches!(
                    FreshAdmissionStore::from_root(harness.root.clone())
                        .release_expired_loss(session, &canonical_uuid(&id(40)))
                        .await
                        .map_err(debug)?,
                    ExpiredLossReleaseV1::Released { .. },
                ));
                assert!(matches!(owner.current_quest_fence(session).await, Ok(None)));
                // T7 (#3855): a terminal fence answers Inspect with a typed refusal.
                let bytes = owner
                    .timed_item_command(dependencies.actor, command, &intent, item)
                    .await
                    .ok_or("a terminal session Inspect got no typed refusal")?;
                assert_eq!(
                    decode_timed_item_result(&bytes).map_err(debug)?,
                    TimedItemResult::refused(TimedDisposition::Rejected)
                );
                eprintln!("POSTGRES_CASE_COMPLETED timed_item_fence_read");
                Ok(())
            }
            .await;
            harness.cleanup().await?;
            result
        })
    })
}
