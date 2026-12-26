//! Routes the bed commands of `oteryn-gameplay-dispatch-house` to the admission authority.
use super::connection::{FreshAdmissionAuthority, UseCommand, UseOutcome};
use super::item_view::{ItemKey, SessionItemView};
use crate::foundation::ExactActorRef;
use oteryn_protocol_oteryn::bed::BedSleepIntent;
use oteryn_protocol_oteryn::world_interaction::WorldInteractionWireError;
use oteryn_protocol_oteryn::world_object::UseDisposition;

pub(super) use oteryn_gameplay_dispatch_house::gameplay_transport::bed_sleep::*;

pub(super) async fn sleep_with_owner(
    authority: &(impl FreshAdmissionAuthority + ?Sized),
    actor: ExactActorRef,
    command: UseCommand,
    intent: BedSleepIntent,
    target: ItemKey,
) -> Result<UseOutcome, crate::durability::DurabilityError> {
    let Some(owner) = authority
        .prepare_bed_sleep(actor, command, intent, target)
        .await
    else {
        return Ok(UseOutcome::rejected());
    };
    finish_owner(command, intent, owner).await
}

pub(super) async fn dispatch(
    authority: &impl FreshAdmissionAuthority,
    actor: ExactActorRef,
    command: UseCommand,
    intent: Result<BedSleepIntent, WorldInteractionWireError>,
    view: Option<&SessionItemView>,
) -> Result<UseOutcome, crate::durability::DurabilityError> {
    let Ok(intent) = intent else {
        return Ok(UseOutcome::rejected());
    };
    let Some(target) = view.and_then(|view| view.resolve(intent.target)) else {
        return Ok(UseOutcome {
            disposition: UseDisposition::StaleState,
            ..UseOutcome::rejected()
        });
    };
    if !matches!(target, ItemKey::MapBase { .. }) {
        return Ok(UseOutcome {
            disposition: UseDisposition::NotPossible,
            ..UseOutcome::rejected()
        });
    }
    // C10: the production bed owner (House fence re-proof, bed head and House
    // position capture) made this future large; boxing keeps it off the stack of
    // every connection command future that only might route a bed USE.
    Box::pin(authority.sleep_in_bed(actor, command, intent, target)).await
}
