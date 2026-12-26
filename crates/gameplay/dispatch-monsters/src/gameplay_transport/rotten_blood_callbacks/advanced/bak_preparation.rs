//! Retain the actual FIRST think across the existing durable owner boundary.
//! Entry, movement and later think occurrences cannot replace its causal key.
use super::*;
use crate::durability::quest_state::rotten_flame::BakFirstThinkClaim;
use crate::gameplay_transport::host::rotten_blood_callbacks::advanced::bak_preparation::{
    Pending, Sources,
};

#[allow(clippy::result_unit_err)]
pub fn before_drive(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    occurrences: &[ThinkOccurrence],
    now: u64,
) -> Result<Option<Arc<BakFirstThinkClaim>>, ()> {
    if room.pinned_activity_source_room()
        != Some(crate::content::bosses::activity_template::PinnedActivitySourceRoom::Bakragore)
    {
        return Ok(None);
    }
    if let Some(pending) = &states.rotten_blood_callbacks.advanced.first_think {
        if pending.resolved {
            return Ok(None);
        }
        return pending
            .claim
            .current(runtime)
            .then(|| Some(Arc::clone(&pending.claim)))
            .ok_or(());
    }
    if states
        .rotten_blood_callbacks
        .prepared_bak
        .as_ref()
        .and_then(|proof| proof.current_mask(runtime))
        .is_some()
    {
        return Ok(None);
    }
    let Some(occurrence) = occurrences.iter().find(|occurrence| {
        runtime.matches_live_creature_identity(occurrence.actor, bak::BAKRAGORE_KEY.as_bytes())
    }) else {
        return Ok(None);
    };
    await_claim(runtime, states, room, native, *occurrence, now)?;
    Ok(states
        .rotten_blood_callbacks
        .advanced
        .first_think
        .as_ref()
        .map(|pending| Arc::clone(&pending.claim)))
}

pub(super) fn await_claim(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    occurrence: ThinkOccurrence,
    now: u64,
) -> Result<bool, ()> {
    let prepared = states
        .rotten_blood_callbacks
        .prepared_bak
        .as_ref()
        .and_then(|proof| proof.current_mask(runtime))
        .is_some();
    let advanced = &mut states.rotten_blood_callbacks.advanced;
    if let Some(pending) = &advanced.first_think {
        return Ok(!pending.resolved || !prepared);
    }
    if prepared {
        return Ok(false);
    }
    let claim = BakFirstThinkClaim::from_current_owner(runtime, native, occurrence).ok_or(())?;
    // All three source capabilities are qualified by the original live Think,
    // before its durable boundary. A retry never admits a fresh HP0 Think.
    let sources = Sources {
        spawn: Arc::new(runtime.qualify_rotten_blood_spawn_source(occurrence.actor, native).map_err(|_| ())?),
        portal: Arc::new(crate::durability::creature_source_items::RottenPortalSource::from_current_native_think(runtime, room, native, &occurrence).map_err(|_| ())?),
        icon: Arc::new(runtime.qualify_rotten_blood_icon_source(occurrence.actor, native).map_err(|_| ())?),
    };
    advanced.first_think = Some(Pending {
        claim: Arc::new(claim),
        occurrence,
        started_us: now,
        resolved: false,
        sources,
        publication: None,
    });
    states.owner_wake.notify_one();
    Ok(true)
}
