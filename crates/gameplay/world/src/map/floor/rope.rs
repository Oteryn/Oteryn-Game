//! WORLD-INTERACTION-0 §6.3: rope-spot ascent uses the existing movement owner.
use super::*;

// canary:data/global.lua:83-84 and data/libs/functions/tile.lua:96.
#[allow(clippy::expect_used)] // Embedded player spell data is required at build time.
static ROPE_GROUND: std::sync::LazyLock<Vec<u32>> = std::sync::LazyLock::new(|| {
    let spells: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/abilities/definitions/player-spells.json"
    ))
    .expect("player spells");
    let parameters = spells["bundles"]
        .as_array()
        .expect("spell bundles")
        .iter()
        .filter_map(|row| row.pointer("/bundle/spell/execution/native_behavior/parameters"))
        .find(|p| p["mode"] == "rope_up")
        .expect("rope spell");
    let mut ids: Vec<u32> =
        serde_json::from_value(parameters["rope_ground_items"].clone()).expect("rope ground items");
    ids.sort_unstable();
    ids
});
/// Whether an authored ground or top-level item marks a rope spot.
pub fn is_rope_spot_item(source_id: u32, ground: bool) -> bool {
    if ground {
        ROPE_GROUND.binary_search(&source_id).is_ok()
    } else {
        source_id == *ROPE_OVERLAY
    }
}

#[allow(clippy::expect_used)] // Embedded spell parameters must identify a single overlay.
static ROPE_OVERLAY: std::sync::LazyLock<u32> = std::sync::LazyLock::new(|| {
    let spells: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/abilities/definitions/player-spells.json"
    ))
    .expect("player spells");
    let parameters = spells["bundles"]
        .as_array()
        .expect("spell bundles")
        .iter()
        .filter_map(|row| row.pointer("/bundle/spell/execution/native_behavior/parameters"))
        .find(|p| p["mode"] == "rope_up")
        .expect("rope spell");
    let [overlay]: [u32; 1] =
        serde_json::from_value(parameters["rope_top_items"].clone()).expect("rope overlay");
    overlay
});

#[test]
fn rope_overlay_content_loads() {
    assert_ne!(*ROPE_OVERLAY, 0);
}

/// Whether a resolved tile has a ground or top-level rope spot.
pub fn is_bundle_rope_spot(tile: &crate::map::view::ComposedTile) -> bool {
    let Some((ground_index, ground)) = tile.entries.iter().enumerate().find(|(_, entry)| {
        entry.facts.terrain_kind == Some(oteryn_world_bundle::bundle::TerrainKind::Ground)
    }) else {
        return false;
    };
    is_rope_spot_item(u32::from(ground.facts.appearance_id), true)
        || tile.entries.iter().enumerate().any(|(index, entry)| {
            index != ground_index && is_rope_spot_item(u32::from(entry.facts.appearance_id), false)
        })
}

// Accepted §6.3 order: south, north, east, west, then the diagonals.
pub(in crate::map) const OFFSETS: &[(i32, i32)] = &[
    (0, 1),
    (0, -1),
    (1, 0),
    (-1, 0),
    (-1, 1),
    (1, 1),
    (-1, -1),
    (1, -1),
];

/// Exact map identity selected by USE; recreated projections have a new identity.
#[derive(Clone, Copy)]
pub enum LadderTarget {
    Base { key: u64, revision: u64 },
    Added { id: u64 },
}

struct RopeProof<'a> {
    cells: &'a NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    expected: MovementPositionSnapshot,
    spot: LogicalCell,
    pz_blocked: bool,
    closed: &'a dyn CellBlocker,
    destination: MovementLocalPosition,
    ladder: Option<(&'a crate::map::boot::BundleMap, LadderTarget)>,
}

/// Qualify a resolved, in-reach rope spot and a free upstairs landing. This produces the same
/// sealed position successor as floor traversal; no respawn or spell state is cleared.
#[allow(
    clippy::too_many_arguments,
    reason = "independently resolved owner facts"
)]
pub fn prepare_bundle_rope<'a>(
    runtime: &ChannelRuntimeV1,
    cells: &'a NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    expected: MovementPositionSnapshot,
    spot: LogicalCell,
    pz_blocked: bool,
    closed: &'a dyn CellBlocker,
) -> Result<impl crate::foundation::SourceStepCommitProof + 'a, MovementError> {
    let mut proof = RopeProof {
        cells,
        actor,
        session,
        expected,
        spot,
        pz_blocked,
        closed,
        destination: expected.position(),
        ladder: None,
    };
    proof.destination = proof.resolve(runtime)?;
    Ok(proof)
}

/// Qualify an immovable ladder and the same native upstairs landing used by rope.
#[allow(clippy::too_many_arguments)]
pub fn prepare_bundle_ladder<'a>(
    runtime: &ChannelRuntimeV1,
    cells: &'a NativeEntryMovementCells,
    map: &'a crate::map::boot::BundleMap,
    actor: ExactActorRef,
    session: GameSessionId,
    expected: MovementPositionSnapshot,
    spot: LogicalCell,
    target: LadderTarget,
    pz_blocked: bool,
    closed: &'a dyn CellBlocker,
) -> Result<impl crate::foundation::SourceStepCommitProof + 'a, MovementError> {
    let mut proof = RopeProof {
        cells,
        actor,
        session,
        expected,
        spot,
        pz_blocked,
        closed,
        destination: expected.position(),
        ladder: Some((map, target)),
    };
    proof.destination = proof.resolve(runtime)?;
    Ok(proof)
}

impl RopeProof<'_> {
    fn resolve(&self, runtime: &ChannelRuntimeV1) -> Result<MovementLocalPosition, MovementError> {
        qualify_origin(
            runtime,
            self.cells,
            self.actor,
            self.session,
            self.expected,
            None,
        )?;
        let origin = self.expected.position();
        if i32::from(origin.floor) != self.spot.z
            || origin.x.abs_diff(self.spot.x) > 1
            || origin.y.abs_diff(self.spot.y) > 1
        {
            return Err(MovementError::NotQualified);
        }
        let NativeMovementCollisionIndex::Bundle(collision) = self.cells.index() else {
            return Err(MovementError::NotQualified);
        };
        let map = collision.map();
        let position = crate::content::bundle_spell_tiles::tile_pos(self.spot)
            .ok_or(MovementError::NotQualified)?;
        if let Some((ladder_map, target)) = self.ladder {
            use crate::map::view::MapFacts;
            if !std::ptr::eq(map, ladder_map) {
                return Err(MovementError::NotQualified);
            }
            let entry = match target {
                LadderTarget::Base { key, revision } => {
                    let (pos, ordinal) =
                        crate::map::view::placement_of(key).ok_or(MovementError::NotQualified)?;
                    if pos != position
                        || map.facts.base_hidden(key)
                        || map.facts.object_revision(key) != revision
                    {
                        return Err(MovementError::NotQualified);
                    }
                    map.overlay
                        .base()
                        .tile(pos.x, pos.y, pos.floor)
                        .and_then(|tile| {
                            tile.ids()
                                .iter()
                                .zip(tile.depths())
                                .filter(|(_, d)| **d == 0)
                                .nth(usize::from(ordinal))
                        })
                        .and_then(|(id, _)| map.facts.base_entry(pos, ordinal, *id))
                }
                LadderTarget::Added { id } => {
                    let (pos, entry) = map
                        .facts
                        .movement_item(id)
                        .ok_or(MovementError::NotQualified)?;
                    if pos != position {
                        return Err(MovementError::NotQualified);
                    }
                    map.facts
                        .movement_items(pos)
                        .into_iter()
                        .find(|item| item.source == crate::map::view::EntrySource::Added(entry))
                        .map(|item| item.facts)
                }
            }
            .ok_or(MovementError::NotQualified)?;
            if entry.pickupable
                || !crate::map::ladder_catalogue::LADDERS.contains(&entry.appearance_id)
            {
                return Err(MovementError::NotQualified);
            }
        } else {
            // Spell tile facts are deliberately unknown when a pickupable item covers the ground.
            let tile = crate::map::view::compose_tile(&map.overlay, &map.facts.pinned(), position)
                .map_err(|_| MovementError::NotQualified)?;
            if !tile.as_ref().is_some_and(is_bundle_rope_spot) {
                return Err(MovementError::NotQualified);
            }
        }
        let floor = self
            .spot
            .z
            .checked_sub(1)
            .filter(|z| (0..=MAX_Z).contains(z))
            .ok_or(MovementError::CoordinateOverflow)?;
        let ground = ground_of(self.cells);
        let landable = landable_of(self.cells, self.pz_blocked, self.closed);
        for &(dx, dy) in OFFSETS {
            let (Some(x), Some(y)) = (self.spot.x.checked_add(dx), self.spot.y.checked_add(dy))
            else {
                continue;
            };
            let next = MovementLocalPosition {
                x,
                y,
                floor: i16::try_from(floor).map_err(|_| MovementError::CoordinateOverflow)?,
            };
            if ground((x, y, floor)) == Ground::Walkable
                && landable((x, y, floor))
                && !player_door_entry_blocked(
                    self.cells,
                    LogicalCell { x, y, z: floor },
                    self.closed,
                )
                && !runtime
                    .position_occupied_by_other(self.actor, next)
                    .map_err(MovementError::Actor)?
            {
                return Ok(next);
            }
        }
        Err(MovementError::Blocked)
    }
}

impl crate::foundation::source_step_seal::Sealed for RopeProof<'_> {}
impl crate::foundation::SourceStepCommitProof for RopeProof<'_> {
    fn validate_current(&self, runtime: &ChannelRuntimeV1) -> Result<(), CarrierError> {
        if self.resolve(runtime).ok() != Some(self.destination) {
            return Err(CarrierError::PlanConflict);
        }
        Ok(())
    }

    fn parts(
        &self,
    ) -> (
        ExactActorRef,
        MovementPositionSnapshot,
        MovementLocalPosition,
        MovementFacing,
    ) {
        (
            self.actor,
            self.expected,
            self.destination,
            self.expected.facing().unwrap_or(MovementFacing::South),
        )
    }
}

#[cfg(test)]
#[test]
fn rope_catalogue_invariants() {
    assert_eq!(ROPE_GROUND.len(), 12);
    assert!(ROPE_GROUND.windows(2).all(|w| w[0] < w[1]));
}
