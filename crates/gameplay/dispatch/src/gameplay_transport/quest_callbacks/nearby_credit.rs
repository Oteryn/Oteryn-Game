//! The storage credit of every other player near a committed Use, such as the lava pumps
//! of the Dangerous Depths, which open the way for the whole team at once.
use super::script_debts::Payment;
use super::*;
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::nearby_credit::near;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn credit_players_nearby(
        &self,
        callback: &Callback,
        source: TilePos,
        user: ExactActorRef,
        command: UseCommand,
    ) {
        self.quests()
            .credit_players_nearby(callback, source, user, command)
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_square_on_the_same_floor_is_credited() {
        let at = |x, y, floor| MovementLocalPosition { x, y, floor };
        let pump = at(34033, 32000, 14);
        assert!(near(at(34028, 32005, 14), pump, 5));
        assert!(!near(at(34027, 32000, 14), pump, 5));
        assert!(!near(at(34033, 32006, 14), pump, 5));
        assert!(!near(at(34033, 32000, 13), pump, 5));
    }
}
