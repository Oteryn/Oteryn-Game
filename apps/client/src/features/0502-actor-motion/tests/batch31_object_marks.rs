//! The marks over changed world objects, as a used quest door, from the server's frames to the
//! drawn tiles. The server sends a change from `connection/serve/use_effects.rs` and the whole
//! set from `connection/serve/snapshot.rs` and `house_transfer.rs`.
use super::*;
use oteryn_renderer::world::MARKER_CELL;
use std::collections::BTreeSet;
use wire::world_object::{self, WorldObjectOverlayEntry};

const DOOR: ActorPosition = ActorPosition {
    x: 98,
    y: 98,
    floor: 7,
};
const SECOND_DOOR: ActorPosition = ActorPosition {
    x: 103,
    y: 97,
    floor: 7,
};
const DOOR_ABOVE: ActorPosition = ActorPosition {
    x: 99,
    y: 103,
    floor: 6,
};

/// A changed door as the server names it: the digest of the bundle and the key of the cell.
fn changed(door: ActorPosition, revision: u64) -> Result<WorldObjectOverlayEntry, Failure> {
    let floor = u64::try_from(door.floor)?;
    let key = u64::try_from(door.x)? << 32 | u64::try_from(door.y)? << 16 | floor << 8;
    let mut placement = vec![7; 32];
    placement.extend(key.to_be_bytes());
    Ok(WorldObjectOverlayEntry {
        content_generation: [1; 32],
        placement,
        state: b"open".to_vec(),
        revision,
    })
}

impl Client {
    /// The tiles of the map with a mark.
    fn batch31_marked(&mut self) -> Result<BTreeSet<(i32, i32)>, Failure> {
        self.view.advance_presentation(Instant::now())?;
        let scene = self.view.scene();
        let mark = scene.atlas().uv_rect(MARKER_CELL)?;
        let minimap = scene.minimap_quad_range();
        let side = scene.view().tile_px() as f32;
        let own = scene
            .view()
            .tile_to_screen(TileCoord::new(OWN.x, OWN.y));
        Ok(scene
            .sprites()
            .instances()
            .iter()
            .enumerate()
            .filter(|(index, quad)| !minimap.contains(index) && quad.uv == mark)
            .map(|(_, quad)| {
                let away = |axis: usize| ((quad.position[axis] - own[axis]) / side).round() as i32;
                (OWN.x + away(0), OWN.y + away(1))
            })
            .collect())
    }

    async fn batch31_change(&mut self, door: ActorPosition, revision: u64) -> TestResult {
        let payload = world_object::encode_world_object_overlay_delta(&changed(door, revision)?)
            .map_err(|error| format!("change: {error:?}"))?;
        self.send_delta(
            world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
            world_object::DELTA_TYPE_WORLD_OBJECT_OVERLAY_V1,
            &payload,
        )
        .await
    }

    /// The server replaces the whole set.
    async fn batch31_replace(
        &mut self,
        snapshot: u64,
        revision: u64,
        doors: &[ActorPosition],
    ) -> TestResult {
        let entries = doors
            .iter()
            .map(|door| changed(*door, revision))
            .collect::<Result<Vec<_>, _>>()?;
        let payload = world_object::encode_world_object_overlay_snapshot(&entries)
            .map_err(|error| format!("set: {error:?}"))?;
        self.sequence += 1;
        let frames = wire::encode_single_chunk_snapshot(
            1,
            snapshot,
            self.sequence,
            &[wire::DomainSnapshot {
                domain_id: world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                revision,
                snapshot_type: world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                payload: &payload,
            }],
        )?;
        for frame in frames {
            write_frame(&mut self.peer, &frame).await?;
        }
        Ok(())
    }
}

#[test]
fn a_changed_object_is_marked_on_its_tile_until_the_server_takes_it_back() -> TestResult {
    async fn scenario(mut client: Client, _: [Remote; 2]) -> TestResult {
        let at = |door: ActorPosition| (door.x, door.y);
        assert_eq!(client.batch31_marked()?, BTreeSet::new(), "after the join");

        client.batch31_change(DOOR, 2).await?;
        client.until(|view| view.markers.len() == 1).await?;
        assert_eq!(client.batch31_marked()?, BTreeSet::from([at(DOOR)]));

        // A door on another floor has no mark here, and the first one keeps its mark.
        client.batch31_change(DOOR_ABOVE, 3).await?;
        client.until(|view| view.markers.len() == 2).await?;
        assert_eq!(client.batch31_marked()?, BTreeSet::from([at(DOOR)]));

        client.batch31_change(SECOND_DOOR, 4).await?;
        client.until(|view| view.markers.len() == 3).await?;
        let both = BTreeSet::from([at(DOOR), at(SECOND_DOOR)]);
        assert_eq!(client.batch31_marked()?, both);

        client.batch31_replace(2, 5, &[SECOND_DOOR]).await?;
        client.until(|view| view.markers.len() != 3).await?;
        assert_eq!(client.batch31_marked()?, BTreeSet::from([at(SECOND_DOOR)]));

        client.batch31_replace(3, 6, &[]).await?;
        client.until(|view| view.markers.len() != 1).await?;
        assert_eq!(client.batch31_marked()?, BTreeSet::new(), "after the reset");
        Ok(())
    }
    run(scenario)
}
