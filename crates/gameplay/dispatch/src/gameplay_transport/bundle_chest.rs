//! Source and authored chests on the bundle World's real USE route. Content owns the
//! binding; DUR-03 owns the claim, reservation, replay and atomic backpack MINT.

use super::ComposedFreshAdmission;
use super::connection::{UseCommand, UseOutcome};
#[cfg(test)]
use crate::content::world_reward_claims::RewardContainerItem;
#[cfg(test)]
use crate::content::{
    ReferenceItemField, ReferenceItemFluid, TypedDefinitionRef as ContentItemRef,
};
#[cfg(test)]
use crate::durability::reward_claim_mint::{RewardClaimMintError, RewardClaimRefusal};
use crate::foundation::ExactActorRef;
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::bundle_chest::{
    item_ref, outcome, reward_occurrence,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_items::gameplay_transport::bundle_chest::{
    logged_mint_refusal, validate_direct_reward_fluids,
};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::bundle_chest::{
    resolve_reward_chest, reward_item_admitted,
};
#[cfg(test)]
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
#[cfg(test)]
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn bears_reward(
        &self,
        map: &crate::map::boot::BundleMap,
        target: &WorldObjectTarget,
    ) -> bool {
        self.items().bears_reward(map, target)
    }

    /// `None` leaves an unbound object to the existing door owner. Content binds
    /// the exact position and appearance with a source UID or authored ordinal.
    pub(super) async fn use_bundle_chest(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &crate::map::boot::BundleMap,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        if let Some(result) = self.use_viola_book(actor, command, map, target).await {
            return Some(result);
        }
        if let Some(result) = self.use_falcon_chest(actor, command, map, target).await {
            return Some(result);
        }
        if let Some(result) = self
            .use_arena_prize_chest(actor, command, map, target)
            .await
        {
            return Some(result);
        }
        #[cfg(test)]
        if let Some(shards) = self.states.quest_callbacks.reward_claims_fixture.get() {
            return self
                .use_bundle_chest_from_shards(
                    actor,
                    command,
                    map,
                    target,
                    &shards.iter().map(String::as_str).collect::<Vec<_>>(),
                )
                .await;
        }
        self.use_bundle_chest_bound(actor, command, map, target, None)
            .await
    }

    #[cfg(test)]
    pub(super) async fn use_bundle_chest_from_shards(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &crate::map::boot::BundleMap,
        target: &WorldObjectTarget,
        shards: &[&str],
    ) -> Option<UseOutcome> {
        self.items()
            .use_bundle_chest_from_shards(actor, command, map, target, shards)
            .await
    }

    async fn use_bundle_chest_bound(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &crate::map::boot::BundleMap,
        target: &WorldObjectTarget,
        shards: Option<&[&str]>,
    ) -> Option<UseOutcome> {
        self.items()
            .use_bundle_chest_bound(actor, command, map, target, shards)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::{DefinitionFamily, DefinitionRevisionRef, ProductionKey};

    #[test]
    fn chest_mint_refusal_logs_typed_reason_and_preserves_capacity_detail()
    -> Result<(), &'static str> {
        let mut uuid = [0x11; 16];
        uuid[6] = 0x70;
        uuid[8] = 0x80;
        let command = UseCommand {
            game_session_id: crate::foundation::GameSessionId::decode(&uuid)
                .map_err(|_| "session")?,
            command_id: 27,
            item_fence: None,
        };
        let lines = oteryn_error_codes::capture(|| {
            let result = logged_mint_refusal(
                command,
                RewardClaimMintError::Refused(RewardClaimRefusal::CarryingCapacity),
            );
            assert_eq!(result.disposition, UseDisposition::Rejected);
            assert_eq!(
                result.refusal_detail,
                Some(RefusalDetail::NotEnoughCapacity)
            );
        });
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("event=chest_command_refused"));
        assert!(lines[0].contains("command_id=27"));
        assert!(lines[0].contains("reason=CarryingCapacity"));
        Ok(())
    }

    #[test]
    fn train6_direct_reward_root_uses_native_vessel_policy()
    -> Result<(), Box<dyn std::error::Error>> {
        let revision = DefinitionRevisionRef::new("definition-r1")?;
        let vessel = ContentItemRef::new(
            DefinitionFamily::Item,
            ProductionKey::new("oteryn:item.tibia.i2901")?,
            revision.clone(),
        );
        let ordinary_item = ContentItemRef::new(
            DefinitionFamily::Item,
            ProductionKey::new("oteryn:item.tibia.i3031")?,
            revision,
        );
        let vessel_policy = ReferenceItemField::Known(ReferenceItemFluid {
            fluid_type: ReferenceItemField::NotApplicable,
        });
        let ordinary_policy = ReferenceItemField::NotApplicable;
        let fluid_policy = |item: &ContentItemRef| {
            if item == &vessel {
                Some(&vessel_policy)
            } else if item == &ordinary_item {
                Some(&ordinary_policy)
            } else {
                None
            }
        };
        let subtype = Some(3);
        let child = RewardContainerItem {
            fluid_subtype: subtype,
            item: vessel.clone(),
            count: 1,
            key_number: None,
            text: None,
            charges_remaining: None,
        };
        assert_eq!(
            validate_direct_reward_fluids(&vessel, subtype, &[], fluid_policy),
            Ok(subtype),
        );
        assert_eq!(
            validate_direct_reward_fluids(
                &ordinary_item,
                None,
                std::slice::from_ref(&child),
                fluid_policy,
            ),
            Ok(None),
        );
        assert_eq!(
            validate_direct_reward_fluids(
                &ordinary_item,
                None,
                &[RewardContainerItem {
                    item: ordinary_item.clone(),
                    ..child
                }],
                fluid_policy,
            ),
            Err(UseDisposition::Rejected),
        );
        assert_eq!(
            validate_direct_reward_fluids(&ordinary_item, subtype, &[], fluid_policy),
            Err(UseDisposition::Rejected),
        );
        Ok(())
    }
}
