//! Crystal 201189f data-global/scripts/quests/assassin_outfit/movements_erayo_house.lua.
use super::*;

pub(in crate::gameplay_transport) fn stairs() -> MovementLocalPosition {
    let (x, y, floor) = ERAYO_HUT.stairs;
    MovementLocalPosition { x, y, floor }
}

fn ejection() -> MovementLocalPosition {
    let (x, y, floor) = ERAYO_HUT.ejection;
    MovementLocalPosition { x, y, floor }
}

pub(in crate::gameplay_transport) fn is_hut_approach(
    map: &BundleMap,
    origin: MovementLocalPosition,
) -> bool {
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
            .any(|item| item.definition.production_key == ERAYO_HUT.ring))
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
struct ErayoHut<'a> {
    stairs: (i32, i32, i16),
    ejection: (i32, i32, i16),
    ring: &'a str,
    warning: &'a str,
    x: u16,
    y: u16,
    hut: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static ERAYO_HUT: std::sync::LazyLock<ErayoHut<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/erayo-hut.json"
    ))
    .expect("invalid erayo-hut content")
});

#[test]
fn loads_erayo_hut() {
    assert!(!ERAYO_HUT.warning.is_empty());
}
