//! Plain corpse USE bindings and admission for personal quest materials.
use super::*;

use super::super::item_view::ItemKey;
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::corpse_rewards::corpse_reward;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_quest_corpse_reward(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: ItemKey,
    ) -> Result<Option<UseOutcome>, ()> {
        self.quests()
            .use_quest_corpse_reward(actor, command, target)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corpse_use_reward_routes_only_live_ground_handles() -> Result<(), String> {
        use crate::gameplay_transport::item_view::{ItemHandleTable, View};

        let carried = ItemKey::Instance([1; 16]);
        let body = ItemKey::Instance([2; 16]);
        let mut table = ItemHandleTable::default();
        table
            .replace(View::Inventory, &[carried])
            .map_err(|e| format!("{e:?}"))?;
        table
            .replace(View::Map, &[body])
            .map_err(|e| format!("{e:?}"))?;
        let carried_handle = table.handle(&carried).ok_or("carried handle")?;
        let body_handle = table.handle(&body).ok_or("body handle")?;
        assert_eq!(table.resolve_ground_use(carried_handle), None);
        assert_eq!(table.resolve_ground_use(body_handle), Some(body));
        table
            .replace(View::Map, &[])
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(table.resolve_ground_use(body_handle), None);
        Ok(())
    }

    #[test]
    fn corpse_use_reward_matches_both_donor_materials() -> Result<(), &'static str> {
        let scale = corpse_reward("oteryn:item.tibia.i11589").ok_or("Glitterscale corpse")?;
        let sinew = corpse_reward("oteryn:item.tibia.i11590").ok_or("Heoni corpse")?;
        assert_eq!(scale.item, "oteryn:item.tibia.i11550");
        assert_eq!(sinew.item, "oteryn:item.tibia.i11548");
        assert_ne!(scale.claim, sinew.claim);
        assert!(corpse_reward(&scale.item).is_none());
        assert!(corpse_reward(&sinew.item).is_none());
        Ok(())
    }
}
