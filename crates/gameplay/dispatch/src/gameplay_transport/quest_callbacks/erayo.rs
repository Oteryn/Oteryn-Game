//! Crystal 201189f data-global/scripts/quests/assassin_outfit/movements_erayo_house.lua.
use super::*;

pub(in crate::gameplay_transport) const STAIRS: MovementLocalPosition = MovementLocalPosition {
    x: 32517,
    y: 32910,
    floor: 8,
};
const EJECTION: MovementLocalPosition = MovementLocalPosition {
    x: 32519,
    y: 32914,
    floor: 7,
};

pub(in crate::gameplay_transport) fn is_hut_approach(
    map: &BundleMap,
    origin: MovementLocalPosition,
) -> bool {
    origin.floor == 7
        && origin.x.abs_diff(32517) <= 1
        && origin.y.abs_diff(32909) <= 1
        && map
            .overlay
            .base()
            .tile(32517, 32909, -7)
            .is_some_and(|tile| {
                (0..tile.depths().len()).any(|index| {
                    u8::try_from(index)
                        .ok()
                        .is_some_and(|i| tile.appearance(i) == Some(485))
                })
            })
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn erayo_ring(
        &self,
        session: GameSessionId,
    ) -> Result<bool, ()> {
        let fence = self.current_quest_fence(session).await?.ok_or(())?;
        let items = self
            .root
            .read_item_use_inventory(self.character, self.holder, fence.item_fence())
            .await
            .map_err(|_| ())?;
        Ok(items
            .equipment
            .iter()
            .chain(
                items
                    .backpack
                    .iter()
                    .flat_map(|bag| bag.entries.iter().map(|entry| &entry.item)),
            )
            .chain(items.nested.iter().map(|(_, entry)| &entry.item))
            .any(|item| item.definition.production_key == "oteryn:item.tibia.i3086"))
    }

    /// Commit only the outside landing. A failed ejection leaves the visitor at
    /// the approach square, with no intermediate position inside the hut.
    #[allow(
        clippy::too_many_arguments,
        reason = "binds the current movement turn and its exact source and blockers"
    )]
    pub(in crate::gameplay_transport) fn eject_erayo_visitor(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        map: &BundleMap,
        blocker: &dyn crate::map::floor::CellBlocker,
    ) -> Result<MovementPositionSnapshot, crate::movement::MovementError> {
        let proof = crate::map::floor::prepare_quest_callback_teleport(
            runtime,
            self.movement_cells(),
            actor,
            session,
            origin,
            EJECTION,
            false,
            blocker,
        )?;
        let snapshot = runtime
            .commit_source_step(proof)
            .map_err(crate::movement::MovementError::Actor)?;
        self.states.chat.push_quest_feedback(
            session,
            "Why are you sneaking around to my house? Think I don't see you?",
        );
        if let Some(at) = native(snapshot.position()) {
            let _ = map.facts.emit_movement_effect(at, 3);
        }
        Ok(snapshot)
    }
}
