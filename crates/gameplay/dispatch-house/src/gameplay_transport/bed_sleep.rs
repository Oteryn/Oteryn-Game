//! The command-31 transport boundary. The House owner must independently
//! resolve the active pair, reservation, ACL and fenced logout at its turn.

use super::house_query::host::{UseCommand, UseOutcome};
use oteryn_protocol_oteryn::bed::BedSleepIntent;
use oteryn_protocol_oteryn::world_object::UseDisposition;

pub async fn finish_owner(
    command: UseCommand,
    intent: BedSleepIntent,
    owner: crate::durability::bed_sleep::BedSleepOwner<'_, '_, '_>,
) -> Result<UseOutcome, crate::durability::DurabilityError> {
    finish_owner_with_house_position(command, intent, owner, None).await
}

pub async fn finish_owner_with_house_position(
    command: UseCommand,
    intent: BedSleepIntent,
    owner: crate::durability::bed_sleep::BedSleepOwner<'_, '_, '_>,
    house: Option<(
        crate::durability::character_last_position::HouseLastPosition,
        String,
    )>,
) -> Result<UseOutcome, crate::durability::DurabilityError> {
    finish_skill_with_house_position(command, intent.skill, owner, house, None).await
}

pub async fn finish_skill_with_house_position(
    command: UseCommand,
    skill: u8,
    owner: crate::durability::bed_sleep::BedSleepOwner<'_, '_, '_>,
    house: Option<(
        crate::durability::character_last_position::HouseLastPosition,
        String,
    )>,
    reservation: Option<crate::durability::bed_sleep::BedReservation>,
) -> Result<UseOutcome, crate::durability::DurabilityError> {
    if command.item_fence != Some(owner.request.fence)
        || command.game_session_id != owner.request.fence.game_session_id
        || command.command_id != owner.request.command_id
        || skill != owner.request.skill
    {
        return Ok(UseOutcome::rejected());
    }
    let disposition = bed_sleep_disposition(
        owner
            .commit_with_house_reservation(house, reservation)
            .await?,
    );
    Ok(UseOutcome {
        disposition,
        ..UseOutcome::rejected()
    })
}

/// Keep the durable ACL/reservation decisions on the real USE response path.
/// Crystal 201189f `src/items/bed.cpp:126-142,162-175` distinguishes an
/// authorized wake/sleep from a bed occupied by another character.
fn bed_sleep_disposition(outcome: crate::durability::bed_sleep::BedSleepOutcome) -> UseDisposition {
    use crate::durability::bed_sleep::BedSleepOutcome;
    match outcome {
        BedSleepOutcome::Slept => UseDisposition::OfflineTraining,
        BedSleepOutcome::Occupied => UseDisposition::BedOccupied,
        BedSleepOutcome::Stale | BedSleepOutcome::Conflict => UseDisposition::StaleState,
        BedSleepOutcome::Denied => UseDisposition::Rejected,
    }
}
