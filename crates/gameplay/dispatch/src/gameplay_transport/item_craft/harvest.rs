//! Source map harvesting through ordinary object USE and the existing map-item handle.
use super::*;
#[cfg(test)]
use crate::map::overlay::TilePos;
#[cfg(test)]
use oteryn_gameplay_items::event_planting as fishing;
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

#[cfg(test)]
pub use oteryn_gameplay_dispatch_core::gameplay_transport::item_craft::harvest::OwedOpenings;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_map_harvest_object(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: &WorldObjectTarget,
    ) -> Result<Option<UseOutcome>, ()> {
        self.items()
            .use_map_harvest_object(actor, command, target)
            .await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod owed_tests {
    use super::*;
    use crate::foundation::GameSessionId;

    #[test]
    fn an_opening_whose_answer_is_lost_is_given_once() -> Result<(), Box<dyn std::error::Error>> {
        let pinch = (1..=10_000)
            .filter_map(|roll| fishing::map_harvest(197, roll)?.opening)
            .find(|opening| opening.damage > 0)
            .ok_or("a seashell can pinch")?;
        let session = |tag| {
            GameSessionId::decode(&[1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, tag])
        };
        let at = TilePos {
            x: 1,
            y: 2,
            floor: 0,
        };
        let owed = OwedOpenings::default();
        let first = CommandRef::new(session(1)?, CommandId::new(7)?);
        let other = CommandRef::new(session(2)?, CommandId::new(7)?);
        owed.owe(first, (at, pinch));
        owed.owe(other, (at, pinch));
        assert_eq!(owed.take(first).map(|(_, opening)| opening), Some(pinch));
        assert!(owed.take(first).is_none(), "the receipt is found again");
        owed.forget(session(2)?);
        assert!(owed.take(other).is_none(), "the session is over");
        Ok(())
    }
}
