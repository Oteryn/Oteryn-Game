//! W05d seasonal actors are selected by the committed reset calendar.
use super::*;
use crate::durability::world_event::vintage::{EMILIE, EMILIE_CELL, EVENT, GRUFFY, GRUFFY_CELL};
use crate::map::overlay::TilePos;

const SANTA_COUNT: usize = 15;

// Crystal201189f data-global/npc/santa_claus.lua:1-25 identifies the native NPC;
// its donor spawn registry supplies no seasonal placement. Exact positions are
// retained structured BR source, not donor spawn coordinates:
// docs/reference/content-prep/season-20261107/seasonal-calendar-source.json:87
// binds all15 placements to Santa Claus revision443236, original lines38-52.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SeasonalContent {
    #[serde(rename = "source")]
    _source: &'static str,
    positions: [(u16, u16, i8); 20],
    #[serde(skip)]
    bakers: [&'static str; 5],
    #[serde(skip)]
    brutus_position: (u16, u16, i8),
    #[serde(skip)]
    brutus: &'static str,
    santa: &'static str,
    pub(super) casper: &'static str,
    pub(super) messenger: &'static str,
    casper_fallback: (u16, u16, i8),
}
// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub(super) static SEASONAL: std::sync::LazyLock<SeasonalContent> = std::sync::LazyLock::new(|| {
    let mut data: SeasonalContent = serde_json::from_str(include_str!(
        "../../../../../../content/npcs/seasonal-spawns.json"
    ))
    .expect("invalid seasonal content");
    let placement = oteryn_gameplay_entities::carrier::npc_actor::CAKE_PLACEMENT
        .as_ref()
        .expect("invalid cake placement");
    data.brutus = &placement.key;
    data.brutus_position = (placement.x, placement.y, -placement.floor);
    data.bakers = crate::durability::raid_runner::cake::CAKE_BAKERS
        .cities
        .map(|(key, _)| key);
    data
});

#[test]
fn seasonal_content_invariants() {
    assert_eq!(SEASONAL.positions.len(), 20);
    assert!(
        SEASONAL
            .positions
            .iter()
            .enumerate()
            .all(|(i, row)| !SEASONAL.positions[..i].iter().any(|prior| prior == row))
    );
    assert_eq!(SEASONAL.bakers.len(), 5);
    assert!(
        SEASONAL
            .bakers
            .iter()
            .enumerate()
            .all(|(i, row)| !SEASONAL.bakers[..i].iter().any(|prior| prior == row))
    );
    assert_eq!(
        SEASONAL.positions.len(),
        SANTA_COUNT + SEASONAL.bakers.len()
    );
}

fn key(index: usize) -> &'static str {
    if index < SANTA_COUNT {
        SEASONAL.santa
    } else {
        SEASONAL.bakers[index - SANTA_COUNT]
    }
}

#[derive(Debug)]
struct SeasonalPlacement {
    key: &'static str,
    placement: NpcPlacement,
    actor: Option<crate::foundation::ExactActorRef>,
}

#[derive(Debug, Default)]
pub(super) struct SeasonalNpcSpawns {
    brutus_admitted: bool,
    brutus_present: bool,
    brutus_actor: Option<crate::foundation::ExactActorRef>,
    placements: Vec<SeasonalPlacement>,
}

pub(in crate::node::serve) fn is_brutus_tile(position: TilePos) -> bool {
    let (x, y, z) = SEASONAL.brutus_position;
    (position.x, position.y, position.floor) == (x, y, -z)
}

impl SeasonalNpcSpawns {
    pub(super) fn admit(
        boot: Option<&NpcBoot>,
        seasonal: &[String],
        enterable: impl Fn(TilePos) -> bool,
    ) -> Self {
        let mut placements = Vec::new();
        let christmas = seasonal.iter().any(|event| event == "christmas");
        let cake = seasonal.iter().any(|event| event == "piece_of_cake");
        for (index, (x, y, z)) in SEASONAL.positions.into_iter().enumerate() {
            let key = key(index);
            let active = if index < SANTA_COUNT { christmas } else { cake };
            if active
                && boot.is_some_and(|boot| boot.admits(key))
                && enterable(TilePos { x, y, floor: -z })
            {
                placements.push(SeasonalPlacement {
                    key,
                    placement: NpcPlacement {
                        x,
                        y,
                        floor: -z,
                        direction: MovementFacing::South,
                    },
                    actor: None,
                });
            }
        }
        if seasonal.iter().any(|event| event == EVENT) {
            for (key, [x, y, z]) in [(EMILIE, EMILIE_CELL), (GRUFFY, GRUFFY_CELL)] {
                let Ok(z) = i8::try_from(z) else {
                    continue;
                };
                if boot.is_some_and(|boot| boot.admits(key))
                    && enterable(TilePos { x, y, floor: -z })
                {
                    placements.push(SeasonalPlacement {
                        key,
                        placement: NpcPlacement {
                            x,
                            y,
                            floor: -z,
                            direction: MovementFacing::South,
                        },
                        actor: None,
                    });
                }
            }
        }
        // The bundle supplies the cells and facing; the reset calendar supplies activation.
        if seasonal
            .iter()
            .any(|event| event == oteryn_gameplay_world_change::seasonal::LAST_CREEP)
            && let Some(NpcBoot::Place {
                table, admitted, ..
            }) = boot
            && admitted.contains(SEASONAL.casper)
        {
            let fallback = [NpcPlacement {
                x: SEASONAL.casper_fallback.0,
                y: SEASONAL.casper_fallback.1,
                floor: SEASONAL.casper_fallback.2,
                direction: MovementFacing::South,
            }];
            let cells = table
                .npcs
                .iter()
                .find(|npc| npc.key == SEASONAL.casper)
                .map_or(fallback.as_slice(), |npc| npc.placements.as_slice());
            for &placement in cells {
                if enterable(TilePos {
                    x: placement.x,
                    y: placement.y,
                    floor: placement.floor,
                }) {
                    placements.push(SeasonalPlacement {
                        key: SEASONAL.casper,
                        placement,
                        actor: None,
                    });
                }
            }
        }
        if christmas
            && let Some(NpcBoot::Place {
                table, admitted, ..
            }) = boot
            && admitted.contains(SEASONAL.messenger)
            && let Some(messenger) = table.npcs.iter().find(|npc| npc.key == SEASONAL.messenger)
        {
            placements.extend(
                messenger
                    .placements
                    .iter()
                    .copied()
                    .filter_map(|placement| {
                        enterable(TilePos {
                            x: placement.x,
                            y: placement.y,
                            floor: placement.floor,
                        })
                        .then_some(SeasonalPlacement {
                            key: SEASONAL.messenger,
                            placement,
                            actor: None,
                        })
                    }),
            );
        }
        let (x, y, z) = SEASONAL.brutus_position;
        Self {
            brutus_admitted: boot.is_some_and(|boot| boot.admits(SEASONAL.brutus))
                && enterable(TilePos { x, y, floor: -z }),
            brutus_present: false,
            brutus_actor: None,
            placements,
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        !self.brutus_admitted && self.placements.is_empty()
    }

    /// Crystal data-global/scripts/lib/a_piece_of_cake_config.lua:456-483 and cake_server_save.lua:8-10: the persisted
    /// next-save projection owns Brutus, independently of the stage-one calendar.
    pub(super) fn set_brutus_present(&mut self, present: bool) {
        self.brutus_present = present;
    }

    pub(super) fn reconcile_brutus(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
    ) -> Result<(), NpcPlacementError> {
        if !self.brutus_admitted {
            return Ok(());
        }
        if !self.brutus_present {
            if let Some(actor) = self.brutus_actor {
                runtime.remove_dynamic_npc_actor(actor)?;
                self.brutus_actor = None;
            }
            return Ok(());
        }
        if self
            .brutus_actor
            .is_some_and(|actor| runtime.npc_key(actor) == Some(SEASONAL.brutus))
        {
            return Ok(());
        }
        // Crystal data-global/scripts/lib/a_piece_of_cake_config.lua:242-243.
        let (x, y, z) = SEASONAL.brutus_position;
        if let Some(npc) = runtime.visible_entities().npcs.into_iter().find(|npc| {
            runtime.npc_key(npc.actor) == Some(SEASONAL.brutus)
                && npc.position.x == i32::from(x)
                && npc.position.y == i32::from(y)
                && npc.position.floor == i16::from(z)
        }) {
            self.brutus_actor = Some(npc.actor);
            return Ok(());
        }
        self.brutus_actor = Some(runtime.place_cake_brutus_npc()?);
        Ok(())
    }

    pub(super) fn tick(&mut self, runtime: &mut ChannelRuntimeV1) -> Result<(), NpcPlacementError> {
        let present: Vec<_> = runtime
            .visible_entities()
            .npcs
            .into_iter()
            .map(|npc| (npc.actor, npc.position))
            .collect();
        let mut outcome = self.reconcile_brutus(runtime);
        for entry in &mut self.placements {
            let key = entry.key;
            let NpcPlacement { x, y, floor, .. } = entry.placement;
            if entry
                .actor
                .is_some_and(|actor| runtime.npc_key(actor) == Some(key))
            {
                continue;
            }
            if let Some((actor, _)) = present.iter().find(|(actor, position)| {
                position.x == i32::from(x)
                    && position.y == i32::from(y)
                    && position.floor == -i16::from(floor)
                    && runtime.npc_key(*actor) == Some(key)
            }) {
                entry.actor = Some(*actor);
                continue;
            }
            let placed = runtime.place_dynamic_npc(key, entry.placement);
            outcome = outcome.and(placed.map(|actor| {
                entry.actor = Some(actor);
            }));
        }
        outcome
    }
}
