//! Retain a completed physical entry while its Ground retirement is uncertain.
use super::ComposedFreshAdmission;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_owner_commit::SpellLanePermit;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::field_removal::PendingFieldRemoval;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::field_removal::faults;
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::field_removal::is_machete;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::field_removal::park;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn use_machete_impl(
        &self,
        actor: crate::foundation::ExactActorRef,
        command: super::connection::UseCommand,
        intent: &oteryn_protocol_oteryn::world_object::UseIntent,
        source: Option<super::item_view::ItemKey>,
        target: Option<super::item_view::ItemKey>,
    ) -> Option<Option<super::connection::UseOutcome>> {
        self.combat()
            .use_machete_impl(actor, command, intent, source, target)
            .await
    }

    pub(super) async fn read_field_removal_receipt(
        &self,
        fence: CurrentCharacterItemFence,
        command: u64,
        tool: [u8; 16],
        binding: [u8; 32],
    ) -> Option<bool> {
        self.combat()
            .read_field_removal_receipt(fence, command, tool, binding)
            .await
    }

    pub(super) async fn resolve_field_removal(
        &self,
        permit: &mut SpellLanePermit,
        pending: PendingFieldRemoval,
    ) -> super::CheckoutResult<()> {
        self.combat().resolve_field_removal(permit, pending).await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::is_machete;

    #[test]
    fn global_machetes_and_secret_agent_tools_share_field_removal() {
        for id in [3308, 3330, 9594, 9596, 9598] {
            assert!(is_machete(&format!("oteryn:item.tibia.i{id}")), "{id}");
        }
        assert!(!is_machete("oteryn:item.tibia.i5908"));
        assert!(!is_machete("oteryn:item.tibia.i3457"));
    }

    #[test]
    fn multi_tools_keep_their_target_specific_terrain_actions() -> Result<(), &'static str> {
        use oteryn_gameplay_world::terrain_tools::{crystal_core_bindings, dispatch};

        let catalogue = crystal_core_bindings();
        for (id, target, action, transformed, yield_item) in [
            (9596, 3653, None, 3651, Some(3605)),
            (9596, 5464, None, 5463, Some(5466)),
            (9598, 4848, Some(40041), 3134, None),
        ] {
            let key = format!("oteryn:item.tibia.i{id}");
            assert!(is_machete(&key));
            let plan = dispatch(&catalogue, &key, target, action, 0).ok_or("terrain action")?;
            assert_eq!(plan.binding.transformed, transformed);
            assert_eq!(plan.binding.yield_item, yield_item);
            for field in [2130, 3635, 30224] {
                assert!(dispatch(&catalogue, &key, field, None, 0).is_none());
            }
        }
        Ok(())
    }
}
