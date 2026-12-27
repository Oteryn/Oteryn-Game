//! Native USE consumer for the Goblin Merchant elevator's retained winches.
use super::*;
#[cfg(test)]
use crate::gameplay_transport::lock_runtime_and_spell_states;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn use_rafzane_elevator(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &BundleMap,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        self.quests()
            .use_rafzane_elevator(actor, command, map, target)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::task::Poll;

    #[tokio::test]
    async fn rafzane_elevator_busy_is_queued_instead_of_rejected() {
        let result = crate::gameplay_transport::detect_parked_command(async {
            let policy = crate::gameplay_transport::paced_movement::special_movement::command_movement_policy::<()>(
                Err(crate::gameplay_transport::HolderBusy::for_test()),
            );
            assert!(policy.is_none());
            oteryn_protocol_oteryn::world_object::UseDisposition::Rejected
        })
        .await;
        assert!(result.is_err());
    }

    #[test]
    fn rafzane_elevator_waits_without_holding_either_owner() -> Result<(), String> {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .map_err(|e| e.to_string())?
            .block_on(async {
                let (runtime, _, _, _) =
                    crate::gameplay_transport::spell_presentations::tests::runtime();
                let runtime = tokio::sync::Mutex::new(runtime);
                let states = tokio::sync::Mutex::new(ChannelSpellStates::default());
                {
                    let held = runtime.lock().await;
                    let mut acquiring =
                        std::pin::pin!(lock_runtime_and_spell_states(&runtime, &states));
                    std::future::poll_fn(|cx| {
                        assert!(acquiring.as_mut().poll(cx).is_pending());
                        Poll::Ready(())
                    })
                    .await;
                    assert!(
                        states.try_lock().is_ok(),
                        "an entity observer must be able to finish its spell-state read"
                    );
                    drop(held);
                    drop(acquiring.await);
                }
                {
                    let held = states.lock().await;
                    let mut acquiring =
                        std::pin::pin!(lock_runtime_and_spell_states(&runtime, &states));
                    std::future::poll_fn(|cx| {
                        assert!(acquiring.as_mut().poll(cx).is_pending());
                        Poll::Ready(())
                    })
                    .await;
                    assert!(
                        runtime.try_lock().is_ok(),
                        "a spell owner must be able to finish its runtime work"
                    );
                    drop(held);
                    drop(acquiring.await);
                }
                Ok(())
            })
    }
}
