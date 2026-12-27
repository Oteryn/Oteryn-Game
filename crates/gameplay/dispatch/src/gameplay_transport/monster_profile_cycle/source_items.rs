//! Native monster field creation/removal through the existing durable Item owner.
use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::creature_auto_attack::ProfileAbilityProposal;
use crate::durability::spell_item_transaction::SpellItemError;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::ComposedFreshAdmission;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::source_items::SOURCE_CASTS;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_monsters::gameplay_transport::monster_profile_cycle::source_items::{capture};
pub(super) use oteryn_gameplay_dispatch_monsters::gameplay_transport::monster_profile_cycle::source_items::{SourceItemResults};

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    permit: &SpellLanePermit,
    proposals: &[ProfileAbilityProposal],
) -> Result<SourceItemResults, SpellItemError> {
    oteryn_gameplay_dispatch_monsters::gameplay_transport::monster_profile_cycle::source_items::execute(&owner.monsters(), runtime, room, native, permit, proposals).await
}
