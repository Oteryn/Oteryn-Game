//! One original native Think batch and its ordered, cancellation-safe consumers.

use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::host::{MonsterHost, MonsterOwner};
use crate::movement::monster_map::CurrentMonsterMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::retained::{
    Consumer, Cursor,
};
use std::sync::Arc;

/// One retained consumer selected by the global original-due arbiter. A source
/// or AI prefix still awaiting preparation, and the detached Item tail, remain
/// owned by drive_monster_profiles; this port never reserves a fresh Think.
#[allow(clippy::too_many_arguments)]
#[allow(clippy::result_unit_err)]
pub async fn resume_one_due(
    owner: &MonsterOwner<'_, '_, '_, '_, impl MonsterHost>,
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    map: &mut CurrentMonsterMap<'_, '_>,
    parties: &oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::physical_spell::ReferenceParties,
    through: u64,
    execution_now: u64,
    native_health_names: &oteryn_gameplay_dispatch_core::gameplay_transport::source_names::NativeHealthNamesData,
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
                let _ =
                    crate::gameplay_transport::soul_war_callbacks::drive_retained_attack_proposal(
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
                    let _ =
                        crate::gameplay_transport::soul_war_callbacks::drive_attack_due_through(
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
            #[cfg(any(test, feature = "test-support"))]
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
            crate::gameplay_transport::monster_profile_cycle::physical_spell::execute_proposals(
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
            crate::gameplay_transport::monster_profile_cycle::physical_spell::drain_due_through(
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
    #[cfg(any(test, feature = "test-support"))]
    if matches!(cursor, Cursor::Proposal(_, Consumer::Physical))
        && states.native_profile_pass.take_physical_pause()
    {
        std::future::pending::<()>().await;
    }
    Ok(true)
}
