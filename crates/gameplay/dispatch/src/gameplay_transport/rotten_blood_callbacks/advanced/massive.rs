//! A committed teleport step retains its two massive attacks and warns the players of the room. The
//! attacks themselves are in `oteryn-gameplay-dispatch-monsters`.
use super::*;
use crate::durability::creature_source_items::RottenPortalCallback;
use oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::ROTTEN_ROOMS;

use oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::advanced::massive::Stage;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::advanced::massive::{Pending, set_paused};
use oteryn_gameplay_dispatch_monsters::gameplay_transport::rotten_blood_callbacks::advanced::massive::{main_target, named_boss};
pub(super) use oteryn_gameplay_dispatch_monsters::gameplay_transport::rotten_blood_callbacks::advanced::massive::{MAX_PENDING, deadlines};

pub(super) fn schedule(
    owner: &super::super::super::ComposedFreshAdmission<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    callback: Arc<RottenPortalCallback>,
    centre: RoomPosition,
) -> Result<(), ()> {
    let key = [vem::VEMIATH_KEY, chag::CHAGORZ_KEY, bak::BAKRAGORE_KEY]
        .into_iter()
        .find(|key| center(key) == centre)
        .ok_or(())?;
    let Some(boss) = named_boss(runtime, centre, key)? else {
        return Ok(());
    };
    if main_target(runtime, states, boss)?.is_none() {
        return Ok(());
    }
    let due = deadlines(callback.due_us())?;
    let recipients = runtime.positioned_melee_census().map_err(|_| ())?;
    let advanced = &mut states.rotten_blood_callbacks.advanced;
    if advanced.massive.len() + 2 > MAX_PENDING {
        return Err(());
    }
    for (actor, position, session) in recipients {
        if let Some(session) = session
            && near(centre, pos(position.position()), ROTTEN_ROOMS.radius)
            && let Some(position) = owner.wire_observation(runtime, super::super::at(centre))
        {
            owner.states.chat.publish_rotten_massive_warning(
                runtime,
                actor,
                session,
                position.actor_position,
            );
        }
    }
    for (index, due_us) in due.into_iter().enumerate() {
        advanced.massive.push(Pending {
            callback: Arc::clone(&callback),
            centre,
            key,
            due_us,
            phase: index as u8 + 1,
            stage: Stage::Attack,
        });
    }
    states.owner_wake.notify_one();
    Ok(())
}
