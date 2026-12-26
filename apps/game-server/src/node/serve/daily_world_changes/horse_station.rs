//! Project the domestic cohort while the current World occurrence is stabled.
use crate::durability::DurabilityRoot;
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::map::{boot::BundleWorld, overlay::TilePos};
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Stable {
    from: (u16, u16),
    to: (u16, u16),
    counts: [usize; 3],
}

// Crystal, Global silent on exact paddock bounds and the domestic mix:
// zimbadev/crystalserver@201189f, data-global/scripts/globalevents/spawn/
// horse_station_world_change.lua:1-9,18-22,39-43.

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct HorseStation<'a> {
    floor: i8,
    #[serde(borrow)]
    horses: [&'a str; 3],
    stables: [Stable; 2],
}

// Invalid embedded content is a build defect. Never use a partial catalogue.
#[allow(clippy::expect_used)]
static HORSE_STATION: std::sync::LazyLock<HorseStation<'static>> = std::sync::LazyLock::new(|| {
    let data: HorseStation = serde_json::from_str(include_str!(
        "../../../../../../content/encounters/world-changes/horse-station.json"
    ))
    .expect("invalid horse-station content");
    assert!(
        (-15..=0).contains(&data.floor)
            && data
                .stables
                .iter()
                .all(|s| s.from.0 <= s.to.0 && s.from.1 <= s.to.1)
            && data
                .horses
                .iter()
                .all(|key| key.starts_with("oteryn:creature."))
    );
    data
});

#[test]
fn loads_horse_station() {
    std::sync::LazyLock::force(&HORSE_STATION);
}

pub(crate) static STABLES: std::sync::LazyLock<[Stable; 2]> =
    std::sync::LazyLock::new(|| HORSE_STATION.stables);

impl Stable {
    #[cfg(test)]
    pub(crate) fn contains(&self, x: u16, y: u16) -> bool {
        (self.from.0..=self.to.0).contains(&x) && (self.from.1..=self.to.1).contains(&y)
    }

    pub(crate) fn cohort(&self) -> impl Iterator<Item = (&'static str, usize)> {
        HORSE_STATION.horses.into_iter().zip(self.counts)
    }

    fn cells(&self) -> impl Iterator<Item = TilePos> {
        (self.from.1..=self.to.1).flat_map(|y| {
            (self.from.0..=self.to.0).map(move |x| TilePos {
                x,
                y,
                floor: HORSE_STATION.floor,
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
    for stable in STABLES.iter() {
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
