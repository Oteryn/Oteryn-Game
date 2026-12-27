//! One original native Think batch and its ordered, cancellation-safe consumers.
use super::*;
use std::sync::Arc;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::retained::PendingProfilePass;
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::retained::ProfilePassOwner;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::retained::{Consumer, Cursor};

/// One retained consumer selected by the global original-due arbiter. A source
/// or AI prefix still awaiting preparation, and the detached Item tail, remain
/// owned by drive_monster_profiles; this port never reserves a fresh Think.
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
    let Some(due) = states.native_profile_pass.next_due(runtime)? else {
        return Ok(false);
    };
    if due > through || due > execution_now {
        return Ok(false);
    }
    let pending = states.native_profile_pass.pending().ok_or(())?;
    if !pending.consumers_ready()? {
        return Ok(false);
    }
    let (cursor, proposal) = pending.current()?;
    let current = proposal
        .as_ref()
        .map_or(&[][..], |retained| std::slice::from_ref(&retained.proposal));
    match cursor {
        Cursor::Prelude(Consumer::SoulWar) | Cursor::Proposal(_, Consumer::SoulWar) => {
            if let Some(captured) = proposal
                .as_ref()
                .and_then(|retained| retained.soul_war.as_ref())
            {
                let _ = super::super::soul_war_callbacks::drive_retained_attack_proposal(
                    runtime,
                    states,
                    room,
                    native,
                    map,
                    Arc::clone(captured),
                    execution_now,
                )
                .await?;
            } else {
                // A later retry clock must not run a later scheduled attack
                // ahead of the original proposal prefix or another source owner.
                while states
                    .soul_war_callbacks
                    .next_attack_due()
                    .is_some_and(|next| next <= due)
                {
                    let _ = super::super::soul_war_callbacks::drive_attack_due_through(
                        runtime,
                        states,
                        room,
                        native,
                        map,
                        due,
                        execution_now,
                    )
                    .await?;
                }
            }
        }
        Cursor::Prelude(Consumer::Native) | Cursor::Proposal(_, Consumer::Native) => {
            #[cfg(test)]
            if states
                .native_profile_pass
                .take_native_pause(current.first().map(|p| p.ability.key.as_str()))
            {
                std::future::pending::<()>().await;
            }
            if let Some(active) = owner.active_generation {
                let callbacks = states.native_callbacks.clone();
                callbacks
                    .execute(
                        active,
                        runtime,
                        states,
                        attack,
                        room,
                        native,
                        map,
                        current,
                        parties,
                        due,
                        execution_now,
                        native_health_names,
                    )
                    .await?;
            }
        }
        Cursor::Prelude(Consumer::Physical) | Cursor::Proposal(_, Consumer::Physical) => {
            physical_spell::execute_proposals(
                runtime,
                states,
                attack,
                room,
                native,
                map,
                current,
                parties,
                execution_now,
                owner.imported_charms,
                native_health_names,
                owner.bundle_map(),
            )
            .await?;
        }
        Cursor::Drain => {
            physical_spell::drain_due_through(
                runtime,
                states,
                attack,
                room,
                native,
                map,
                parties,
                due,
                execution_now,
                owner.imported_charms,
            )
            .await?;
        }
        Cursor::Items => return Ok(false),
    }
    // Do not acknowledge an unavailable physical read as a completed proposal.
    // This is synchronous: no new cancellation point follows a successful HP write.
    if !map.view().matches(runtime) {
        return Err(());
    }
    // There is no await between a completed physical consumer and this cursor.
    pending.advance(cursor)?;
    #[cfg(test)]
    if matches!(cursor, Cursor::Proposal(_, Consumer::Physical))
        && states.native_profile_pass.take_physical_pause()
    {
        std::future::pending::<()>().await;
    }
    Ok(true)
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
