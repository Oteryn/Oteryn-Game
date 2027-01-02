//! Crystal 201189f data-global/scripts/quests/assassin_outfit/movements_erayo_house.lua.

use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition, MovementPositionSnapshot,
};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::native;

pub fn stairs() -> MovementLocalPosition {
    let (x, y, floor) = ERAYO_HUT.stairs;
    MovementLocalPosition { x, y, floor }
}

pub fn ejection() -> MovementLocalPosition {
    let (x, y, floor) = ERAYO_HUT.ejection;
    MovementLocalPosition { x, y, floor }
}

pub fn is_hut_approach(map: &BundleMap, origin: MovementLocalPosition) -> bool {
    origin.floor == 7
        && origin.x.abs_diff(i32::from(ERAYO_HUT.x)) <= 1
        && origin.y.abs_diff(i32::from(ERAYO_HUT.y)) <= 1
        && map
            .overlay
            .base()
            .tile(ERAYO_HUT.x, ERAYO_HUT.y, -7)
            .is_some_and(|tile| {
                (0..tile.depths().len()).any(|index| {
                    u8::try_from(index)
                        .ok()
                        .is_some_and(|i| tile.appearance(i) == Some(ERAYO_HUT.hut))
                })
            })
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn erayo_ring(&self, session: GameSessionId) -> Result<bool, ()> {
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
            .any(|item| item.definition.production_key == ERAYO_HUT.ring))
    }

    /// Commit only the outside landing. A failed ejection leaves the visitor at
    /// the approach square, with no intermediate position inside the hut.
    #[allow(
        clippy::too_many_arguments,
        reason = "binds the current movement turn and its exact source and blockers"
    )]
    pub fn eject_erayo_visitor(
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
            ejection(),
            false,
            blocker,
        )?;
        let snapshot = runtime
            .commit_source_step(proof)
            .map_err(crate::movement::MovementError::Actor)?;
        self.states
            .chat
            .push_quest_feedback(session, ERAYO_HUT.warning);
        if let Some(at) = native(snapshot.position()) {
            let _ = map.facts.emit_movement_effect(at, 3);
        }
        Ok(snapshot)
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ErayoHut<'a> {
    pub stairs: (i32, i32, i16),
    pub ejection: (i32, i32, i16),
    pub ring: &'a str,
    pub warning: &'a str,
    pub x: u16,
    pub y: u16,
    pub hut: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static ERAYO_HUT: std::sync::LazyLock<ErayoHut<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/erayo-hut.json"
    ))
    .expect("invalid erayo-hut content")
});

#[test]
pub fn loads_erayo_hut() {
    assert!(!ERAYO_HUT.warning.is_empty());
}
