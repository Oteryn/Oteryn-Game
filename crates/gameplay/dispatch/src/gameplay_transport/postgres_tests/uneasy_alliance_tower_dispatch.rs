//! The live reward chest selector over the retained map, with no database setup.
use super::fixture::{debug, id};
use super::{TestResult, questpc8_native_slice};
use crate::gameplay_transport::bundle_chest::{resolve_reward_chest, reward_item_admitted};
use crate::gameplay_transport::world_map::MapViewSource;
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

#[test]
fn uneasy_alliance_tower_uses_the_existing_once_claim_on_an_untagged_chest() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("uneasy-alliance-tower-selector", || {
        let position = TilePos {
            x: 33154,
            y: 31297,
            floor: -3,
        };
        let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let activation = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id, "content-1",
        )?;
        let generation = activation.0.active().ok_or("active content")?;
        let native = generation
            .native_gameplay()
            .ok_or("native gameplay")?;
        let world = questpc8_native_slice::world(
            native,
            &[(33154, 31297, 33154, 31298, -3)],
            &[],
            TilePos {
                y: 31298,
                ..position
            },
        )?;
        let tile = world
            .base()
            .tile(position.x, position.y, position.floor)
            .ok_or("tower tile")?;
        let ordinal = super::qc_pinned_world::ordinal(tile, 2472, None)?;
        assert!(tile.unique(ordinal).is_none());
        let key = crate::map::view::placement_key(position, ordinal).ok_or("chest placement")?;
        let source = MapViewSource {
            overlay: world.overlay(),
            facts: world.facts(),
            content_generation: generation.identity().client_artifact_digest(),
            reset_epoch: 0,
        };
        let report = crate::content::world_reward_claims::bind_embedded_reward_claims(
            world.base().as_ref(),
            &|item| reward_item_admitted(native, item),
        )?;
        let mut placement = world.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        let target = WorldObjectTarget {
            placement,
            expected_revision: world.facts().object_revision(key),
        };
        let (claim, bound) = resolve_reward_chest(&source, &target, &report)
            .ok_or("untagged tower chest missing from the live USE selector")?;
        assert_eq!(
            claim.key.as_str(),
            "oteryn:reward-claim.quest.u8_54.tomes_of_knowledge.top_tower"
        );
        assert_eq!(bound.bundle_placement_key, key);
        assert_eq!(
            report
                .served
                .iter()
                .flat_map(|claim| &claim.placements)
                .filter(|placement| placement.bundle_placement_key == key)
                .count(),
            1
        );
        let [item] = bound.placement.items.as_slice() else {
            return Err("expected the single Tome of Knowledge reward".into());
        };
        assert_eq!(item.item.key().as_str(), "oteryn:item.tibia.i10217");
        assert_eq!(item.count, 1);
        assert!(
            resolve_reward_chest(
                &source,
                &WorldObjectTarget {
                    expected_revision: target.expected_revision + 1,
                    ..target
                },
                &report
            )
            .is_none()
        );
        Ok(())
    })
}
