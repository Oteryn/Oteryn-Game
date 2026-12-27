//! Project the domestic cohort while the current World occurrence is stabled.
use crate::durability::DurabilityRoot;
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::map::{boot::BundleWorld, overlay::TilePos};
use sha2::{Digest, Sha256};

pub(crate) struct Stable {
    from: (u16, u16),
    to: (u16, u16),
    floor: i8,
    creatures: [(&'static str, usize); 3],
}

// Crystal, Global silent on exact paddock bounds and the domestic mix:
// zimbadev/crystalserver@201189f, data-global/scripts/globalevents/spawn/
// horse_station_world_change.lua:1-9,18-22,39-43.

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../../content/encounters/world-changes/horse-station.json"),
    source: Key,
    stable: [([u16;3],[u16;3],[(Key,usize);3]);2],
    escaped: [([u16;3],[u16;3],[(Key,usize);4]);2],
    duration_hours: u16,
    wave_hours: u16,
    start_roll: u16,
    start_outcomes: u16,
    return_roll: u16,
    return_outcomes: u16,
    return_appearance: u16,
);

#[test]
fn loads_horse_station() -> Result<(), serde_json::Error> {
    let source: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/encounters/world-changes/horse-station.json"
    ))?;
    assert_eq!(
        source,
        serde_json::json!({
            "source":PROFILE.source, "stable":PROFILE.stable,"escaped":PROFILE.escaped,
            "duration_hours": PROFILE.duration_hours,
            "wave_hours": PROFILE.wave_hours,
            "start_roll": PROFILE.start_roll,
            "start_outcomes": PROFILE.start_outcomes,
            "return_roll": PROFILE.return_roll,
            "return_outcomes": PROFILE.return_outcomes,
            "return_appearance": PROFILE.return_appearance,
        })
    );
    Ok(())
}

// The cycle owner also uses the escaped cohorts. Boot projects only stabled horses.
const fn stable(index: usize) -> Stable {
    let (from, to, creatures) = PROFILE.stable[index];
    assert!(from[0] <= to[0] && from[1] <= to[1] && from[2] == to[2] && from[2] <= 15);
    Stable {
        from: (from[0], from[1]),
        to: (to[0], to[1]),
        floor: -(from[2] as i8),
        creatures,
    }
}

pub(crate) const STABLES: [Stable; 2] = {
    let _ = (PROFILE.source, PROFILE.escaped);
    let rule = oteryn_gameplay_world_change::owner::creature_cycle::HORSE_STATION;
    assert!(PROFILE.duration_hours as i64 * 3_600_000 == rule.duration_ms);
    assert!(PROFILE.wave_hours as i64 * 3_600_000 == rule.wave_ms);
    assert!(PROFILE.start_roll as u64 == rule.start_roll);
    assert!(PROFILE.start_outcomes as u64 == rule.start_outcomes);
    assert!(PROFILE.return_roll as u64 == rule.return_roll);
    assert!(PROFILE.return_outcomes as u64 == rule.return_outcomes);
    assert!(PROFILE.return_appearance == rule.return_appearance);
    [stable(0), stable(1)]
};

impl Stable {
    #[cfg(test)]
    pub(crate) fn contains(&self, x: u16, y: u16) -> bool {
        (self.from.0..=self.to.0).contains(&x) && (self.from.1..=self.to.1).contains(&y)
    }

    pub(crate) fn cohort(&self) -> impl Iterator<Item = (&'static str, usize)> {
        self.creatures.into_iter()
    }

    fn cells(&self) -> impl Iterator<Item = TilePos> {
        (self.from.1..=self.to.1).flat_map(move |y| {
            (self.from.0..=self.to.0).map(move |x| TilePos {
                x,
                y,
                floor: self.floor,
            })
        })
    }
}

pub(crate) async fn project_boot(
    root: &DurabilityRoot,
    runtime: &mut ChannelRuntimeV1,
    map: &BundleWorld,
    epoch: u64,
) -> Result<usize, super::super::BootError> {
    use super::super::BootError;
    let scope = runtime.binding().runtime_scope();
    let world = scope.world_id();
    let refuse = || BootError::Readiness("Horse Station spawn projection");
    if map.overlay().runtime_scope() != scope
        || map.map_revision_digest() != runtime.content_pin().map_revision_digest()
    {
        return Err(refuse());
    }
    if epoch == 0
        || !STABLES
            .iter()
            .flat_map(Stable::cells)
            .any(|pos| map.base().tile(pos.x, pos.y, pos.floor).is_some())
        || !root
            .horse_station_stabled(world, epoch)
            .await
            .map_err(|_| refuse())?
    {
        return Ok(0);
    }

    let mut seed = Sha256::new();
    seed.update(b"oteryn.horse_station.boot.v1\0");
    seed.update(world.as_bytes());
    seed.update(epoch.to_be_bytes());
    let mut placed = 0;
    for stable in &STABLES {
        let mut cells: Vec<_> = stable
            .cells()
            .filter(|pos| {
                map.base().tile(pos.x, pos.y, pos.floor).is_some()
                    && map.enterable(*pos)
                    && !map.floors().contains(*pos)
                    && map.floors().teleport(*pos).is_none()
            })
            .collect();
        // Crystal draws inside each rectangle. Use a World/epoch ordering and
        // choose distinct available cells so Channels and restarts agree.
        cells.sort_by_cached_key(|pos| {
            let mut draw = seed.clone();
            draw.update(pos.x.to_be_bytes());
            draw.update(pos.y.to_be_bytes());
            <[u8; 32]>::from(draw.finalize())
        });
        let mut cells = cells.into_iter();
        for (key, count) in stable.cohort() {
            for _ in 0..count {
                let Some((pos, at)) = cells.by_ref().find_map(|pos| {
                    let at = MovementLocalPosition {
                        x: i32::from(pos.x),
                        y: i32::from(pos.y),
                        floor: -i16::from(pos.floor),
                    };
                    runtime.native_summon_cell_free(at).then_some((pos, at))
                }) else {
                    break;
                };
                runtime
                    .place_horse_station_boot_creature(key, at, |_, _| Some(map.enterable(pos)))
                    .map_err(|_| refuse())?;
                placed += 1;
            }
        }
    }
    Ok(placed)
}
