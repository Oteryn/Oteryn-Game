//! Exact source addEvent queue; Pod callbacks survive parent death.

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::primal_callbacks::deferred::DeferredCallbacks;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    type TestResult<T = ()> = Result<T, String>;
    use crate::foundation::MovementLocalPosition;
    use oteryn_gameplay_encounters::bosses::hazard_primal::primal_menace_think::{
        PrimalMenaceEffect, WaveKind,
    };

    #[test]
    fn primal_native_due_cutoff_uses_original_execution_not_retry_wake() -> TestResult {
        let at = MovementLocalPosition {
            x: 33558,
            y: 32759,
            floor: 15,
        };
        let mut callbacks = DeferredCallbacks::default();
        callbacks
            .enqueue_at(
                PrimalMenaceEffect::ReplaceWithFungosaurus {
                    beast: 17,
                    position: at,
                },
                600,
            )
            .map_err(|_| "actual replacement execution".to_owned())?;
        callbacks
            .enqueue_at(
                PrimalMenaceEffect::SpawnSparkle {
                    position: at,
                    at_ms: 700,
                },
                400,
            )
            .map_err(|_| "later original source deadline".to_owned())?;
        assert_eq!(
            callbacks.next_due(),
            Some(0),
            "retry wake remains immediate"
        );
        assert!(
            callbacks
                .peek_due_through(1_000, 599)
                .map_err(|_| "no old work".to_owned())?
                .is_none()
        );
        let first = callbacks
            .peek_due_through(1_000, 600)
            .map_err(|_| "due-only owner must consume eligible original work".to_owned())?
            .ok_or("original replacement, despite wake0")?;
        assert_eq!(first.original_due_ms, 600);
        callbacks
            .acknowledge(first.id)
            .map_err(|_| "known source replacement".to_owned())?;
        assert_eq!(callbacks.next_due(), Some(700));
        assert!(
            callbacks
                .peek_due_through(1_000, 600)
                .map_err(|_| "later work retained".to_owned())?
                .is_none()
        );
        let later = callbacks
            .peek_due_through(1_000, 700)
            .map_err(|_| "real owner time stays1000".to_owned())?
            .ok_or("original700ms source work")?;
        assert_eq!(later.original_due_ms, 700);
        Ok(())
    }

    #[test]
    fn primal_native_deferred_retry_retains_original_creation_occurrence() -> TestResult {
        let effect = PrimalMenaceEffect::ScheduledSpawn {
            kind: WaveKind::Beast,
            position: MovementLocalPosition {
                x: 33558,
                y: 32759,
                floor: 15,
            },
            at_ms: 24_000,
        };
        let mut callbacks = DeferredCallbacks::default();
        callbacks
            .enqueue(effect)
            .map_err(|_| "source addEvent".to_owned())?;
        let first = callbacks.take_due(24_000, true).remove(0);
        let id = first.id;
        callbacks
            .retry(first)
            .map_err(|_| "unknown Map retains original callback".to_owned())?;
        callbacks
            .enqueue(effect)
            .map_err(|_| "a distinct later source creation".to_owned())?;
        let retried = callbacks.take_due(25_000, true);
        assert_eq!(retried.len(), 2);
        assert_eq!(retried[0].id, id);
        assert_eq!(retried[0].effect, effect);
        assert_ne!(
            retried[1].id, id,
            "failed placement cannot alias a later literal creation"
        );
        Ok(())
    }

    #[test]
    fn primal_native_deferred_retained_replacement_stays_due_after_parent_death() -> TestResult {
        let mut callbacks = DeferredCallbacks::default();
        callbacks
            .enqueue(PrimalMenaceEffect::ReplaceWithFungosaurus {
                beast: 17,
                position: MovementLocalPosition {
                    x: 33558,
                    y: 32759,
                    floor: 15,
                },
            })
            .map_err(|_| "actual aged beast replacement".to_owned())?;
        let callback = callbacks.take_due(25_000, false).remove(0);
        callbacks
            .retry(callback)
            .map_err(|_| "unavailable map retains source replacement".to_owned())?;
        assert_eq!(
            callbacks.next_due(),
            Some(0),
            "a pending replacement must wake without a live parent profile"
        );
        Ok(())
    }

    #[test]
    fn primal_native_deferred_callbacks_keep_exact_due_and_pod_after_boss_death() -> TestResult {
        let at = MovementLocalPosition {
            x: 33558,
            y: 32759,
            floor: 15,
        };
        let mut callbacks = DeferredCallbacks::default();
        callbacks
            .enqueue(PrimalMenaceEffect::ScheduledSpawn {
                kind: WaveKind::Pod,
                position: at,
                at_ms: 24_000,
            })
            .map_err(|_| "bounded source event".to_owned())?;
        callbacks
            .enqueue(PrimalMenaceEffect::ScheduledSpawn {
                kind: WaveKind::Beast,
                position: at,
                at_ms: 24_000,
            })
            .map_err(|_| "bounded source event".to_owned())?;
        assert!(callbacks.take_due(23_999, false).is_empty());
        let due = callbacks.take_due(24_000, false);
        assert_eq!(
            due.len(),
            1,
            "source Pod callback ignores dead parent; beast checks parent"
        );
        assert_eq!(
            due[0].effect,
            PrimalMenaceEffect::ScheduledSpawn {
                kind: WaveKind::Pod,
                position: at,
                at_ms: 24_000
            }
        );
        assert!(
            callbacks.take_due(24_001, true).is_empty(),
            "callbacks execute once"
        );
        Ok(())
    }
}
