use oteryn_gameplay_content::content::{
    NativeEntryMovementCells, native_cell_lookup::NativeMovementCollisionIndex,
};
use oteryn_gameplay_dispatch_core::{ExactActorRef, composedadm_seam::VisibleKind};
use oteryn_gameplay_entities::{ChannelRuntimeV1, MovementLocalPosition};
use oteryn_gameplay_world::map::boot::{BundleCollisionIndexExt, BundleMap};
use oteryn_protocol_oteryn::world_spatial::{ActorPosition, WorldSpatialObservation};

/// Bundle runtimes own positive z; entry fixtures retain their authored frame.
pub fn runtime_floor(cells: &NativeEntryMovementCells, floor: i16) -> i16 {
    if bundle_map(cells).is_some() {
        oteryn_protocol_oteryn::world_spatial::runtime_floor(floor)
    } else {
        floor
    }
}

/// MAP-CUTOVER-1b: the map view of a bundle World, which its movement cells carry; `None`
/// on a fixture World.
pub fn bundle_map(cells: &NativeEntryMovementCells) -> Option<&BundleMap> {
    match cells.index() {
        NativeMovementCollisionIndex::Bundle(index) => Some(index.map()),
        _ => None,
    }
}

pub fn observation(
    runtime: &ChannelRuntimeV1,
    position: MovementLocalPosition,
) -> WorldSpatialObservation {
    WorldSpatialObservation {
        content_generation: runtime.content_pin().client_artifact_digest(),
        actor_position: ActorPosition {
            x: position.x,
            y: position.y,
            floor: position.floor,
        },
    }
}

/// Source metadata is projected under the same current physical-owner lock as
/// position and health. It carries no authority to change the source state.
pub fn source_icons(
    runtime: &ChannelRuntimeV1,
    kind: VisibleKind,
    actor: ExactActorRef,
    torment: Option<u16>,
) -> oteryn_protocol_oteryn::world_spatial_entities::NativeCreatureIcons {
    use oteryn_protocol_oteryn::world_spatial_entities::{
        NativeCreatureIcon, NativeCreatureIcons, SoulpitCreatureIcon,
    };
    let icons: Vec<_> = match kind {
        VisibleKind::Player => {
            let keys = runtime.rotten_blood_keyed_icons(actor).unwrap_or_default();
            let hazard = runtime.positioned_actor_census().ok().and_then(|census| {
                let (_, _, session) = census
                    .iter()
                    .find(|(candidate, _, _)| *candidate == actor)?;
                oteryn_gameplay_combat::hazard::effective_level(runtime, actor, (*session)?)
            });
            project_player_source_icons(keys, hazard, torment)
        }
        VisibleKind::Creature => runtime
            .soulpit_variant(actor)
            .and_then(|tag| SoulpitCreatureIcon::from_stack(tag.stack as u8).ok())
            .map(|icon| NativeCreatureIcon {
                category: 1,
                id: icon.icon(),
                count: u16::from(icon.count()),
            })
            .into_iter()
            .collect(),
        _ => Vec::new(),
    };
    NativeCreatureIcons::new(&icons).unwrap_or_default()
}

// All source keys must be combined before Creature's three-icon wire bound.
fn project_player_source_icons(
    keys: [Option<(&'static str, u8, u8, u16)>; 4],
    hazard: Option<u16>,
    torment: Option<u16>,
) -> Vec<oteryn_protocol_oteryn::world_spatial_entities::NativeCreatureIcon> {
    use oteryn_protocol_oteryn::world_spatial_entities::NativeCreatureIcon;
    let mut keyed: Vec<_> = keys
        .into_iter()
        .flatten()
        .chain(
            hazard
                .filter(|count| *count != 0)
                .map(|count| ("hazard", 0, 22, count)),
        )
        .chain(
            torment
                .filter(|count| *count != 0)
                .map(|count| ("goshnars-hatred-damage", 0, 2, count)),
        )
        .collect();
    // Crystal Creature::icons is std::map<string,CreatureIcon>; the protocol
    // takes its first three entries, including distinct keys sharing an ID.
    keyed.sort_unstable_by_key(|(key, _, _, _)| *key);
    keyed
        .into_iter()
        .take(3)
        .map(|(_, category, id, count)| NativeCreatureIcon {
            category,
            id,
            count,
        })
        .collect()
}

#[cfg(test)]
mod source_icon_tests {
    use super::project_player_source_icons;
    #[test]
    fn srx3_general_hazard_merges_lexical_keys_before_first_three() {
        let actual = project_player_source_icons(
            [
                Some(("agony-stacks", 0, 2, 0)),
                Some(("rotten-area", 0, 17, 100)),
                Some(("rotten-hazard", 0, 22, 4)),
                Some(("white-cross", 0, 2, 0)),
            ],
            Some(12),
            None,
        );
        let actual: Vec<_> = actual
            .into_iter()
            .map(|icon| (icon.category, icon.id, icon.count))
            .collect();
        assert_eq!(actual, vec![(0, 2, 0), (0, 22, 12), (0, 17, 100)]);
    }
    #[test]
    fn srx3_general_and_rotten_hazard_keep_distinct_source_keys() {
        let actual = project_player_source_icons(
            [
                None,
                None,
                Some(("rotten-hazard", 0, 22, 4)),
                Some(("white-cross", 0, 2, 0)),
            ],
            Some(12),
            None,
        );
        let actual: Vec<_> = actual
            .into_iter()
            .map(|icon| (icon.category, icon.id, icon.count))
            .collect();
        assert_eq!(actual, vec![(0, 22, 12), (0, 22, 4), (0, 2, 0)]);
    }

    #[test]
    fn srx3_torment_hazard_and_rotten_share_one_lexical_first_three() {
        let actual = project_player_source_icons(
            [
                Some(("agony-stacks", 0, 2, 0)),
                Some(("rotten-area", 0, 17, 100)),
                Some(("rotten-hazard", 0, 22, 4)),
                Some(("white-cross", 0, 2, 0)),
            ],
            Some(12),
            Some(24),
        );
        let actual: Vec<_> = actual
            .into_iter()
            .map(|icon| (icon.category, icon.id, icon.count))
            .collect();
        assert_eq!(actual, vec![(0, 2, 0), (0, 2, 24), (0, 22, 12)]);
    }
}
