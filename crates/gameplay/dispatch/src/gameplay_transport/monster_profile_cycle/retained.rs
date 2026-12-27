//! One original native Think batch and its ordered, cancellation-safe consumers.
use super::*;
#[cfg(test)]
use std::sync::Arc;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::retained::PendingProfilePass;
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::retained::ProfilePassOwner;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::retained::{Consumer, Cursor};

#[allow(clippy::too_many_arguments)]
pub(in crate::gameplay_transport) async fn resume_one_due(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    map: &mut CurrentMonsterMap<'_, '_>,
    parties: &physical_spell::ReferenceParties,
    through: u64,
    execution_now: u64,
    native_health_names: &super::super::source_names::NativeHealthNamesData,
) -> Result<bool, ()> {
    oteryn_gameplay_dispatch_monsters::gameplay_transport::monster_profile_cycle::retained::resume_one_due(&owner.monsters(), runtime, states, attack, room, native, map, parties, through, execution_now, native_health_names).await
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use crate::content::channel_content_pin::ChannelContentPin;
    use crate::foundation::{ChannelId, NodeId, WorldId};
    use std::future::Future;

    #[test]
    fn cancellation_retains_the_original_batch_and_never_grants_a_retired_owner()
    -> Result<(), String> {
        let id = |seed| {
            let mut value = [seed; 16];
            value[6] = 0x70;
            value[8] = 0x80;
            value
        };
        let world = WorldId::decode(&id(1)).map_err(|e| format!("world: {e:?}"))?;
        let pin = ChannelContentPin::from_activation(
            world,
            1,
            [1; 32],
            [2; 32],
            [3; 32],
            [4; 32],
            (0, 0, 0),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            ChannelId::decode(&id(2)).map_err(|e| format!("channel: {e:?}"))?,
            NodeId::decode(&id(3)).map_err(|e| format!("node: {e:?}"))?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            8,
            pin,
        )
        .map_err(|e| format!("runtime: {e:?}"))?;
        let mut table = crate::ai_think::CreatureAiTable::default();
        let batch = Arc::new(
            table
                .reserve_current_thinks(&mut runtime, 5)
                .ok_or("real owner batch")?,
        );
        let mut owner = ProfilePassOwner::default();
        let pending = owner
            .prepare(Arc::clone(&batch))
            .map_err(|_| "retain real batch")?;
        assert!(Arc::ptr_eq(&batch, &pending.shared_batch()));
        assert_eq!(owner.next_due(&runtime), Ok(Some(5)));
        assert!(
            owner.complete(&pending).is_err(),
            "unfinished consumers cannot be forgotten"
        );
        let lease = Arc::clone(&pending);
        let mut cancelled = Box::pin(async move {
            let _lease = lease;
            std::future::pending::<()>().await;
        });
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(cancelled.as_mut().poll(&mut cx).is_pending());
        drop(cancelled);
        assert!(owner.has_pending());
        assert!(Arc::ptr_eq(
            &pending,
            &owner.pending().ok_or("retained owner after cancellation")?
        ));
        assert_eq!(
            owner.next_due(&runtime),
            Ok(Some(5)),
            "no fresh retry timestamp"
        );
        runtime.retire_owner_cycle();
        assert!(owner.next_due(&runtime).is_err());
        assert!(
            owner.has_pending(),
            "stale authority cannot silently clear the queued work"
        );
        Ok(())
    }
}
