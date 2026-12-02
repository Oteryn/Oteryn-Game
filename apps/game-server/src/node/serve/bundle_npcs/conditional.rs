//! Source-bound conditional contacts; availability comes from the reset owner's frozen calendar.
use super::{NpcBoot, NpcPlacementError};
use crate::foundation::{ChannelRuntimeV1, MovementFacing, NpcPlacement};
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::ConditionalNpcActor;
use oteryn_gameplay_world_change::owner::SeasonalWindow;

struct Contact {
    npc: &'static str,
    position: (u16, u16, i8),
    window: SeasonalWindow,
}

const FROSTY: &str = "oteryn:npc.frosty";
const STAN: &str = "oteryn:npc.stan";
const VALENTINA: &str = "oteryn:npc.valentina";

const CONTACTS: [Contact; 4] = [
    // Crystal 201189f8 world-npc.xml:484 and the durable Winterlight reset window.
    Contact {
        npc: FROSTY,
        position: (33888, 31016, 6),
        window: SeasonalWindow {
            start: (12, 22),
            end: (1, 10),
        },
    },
    // BR NPC snapshot revision 357473 and Tibiopedia Hoaxette (all April).
    Contact {
        npc: "oteryn:npc.hoaxette",
        position: (32380, 32215, 7),
        window: SeasonalWindow {
            start: (4, 1),
            end: (5, 1),
        },
    },
    // Crystal 201189f8 world-npc.xml:804-805 and Dia das Máscaras revision 419853.
    Contact {
        npc: STAN,
        position: (32944, 32110, 6),
        window: SeasonalWindow {
            start: (2, 1),
            end: (3, 1),
        },
    },
    // Crystal 201189f8 world-npc.xml:1813-1814 and the February 2026 event calendar.
    Contact {
        npc: VALENTINA,
        position: (32271, 32052, 7),
        window: SeasonalWindow {
            start: (2, 14),
            end: (2, 15),
        },
    },
];

pub(super) fn seasonal_merchant(npc: &str) -> bool {
    matches!(npc, FROSTY | STAN | VALENTINA)
}

#[derive(Debug, Default)]
pub(super) struct ConditionalNpcSpawns {
    actors: [Option<ConditionalNpcActor>; CONTACTS.len()],
    calendar: Option<(u8, u8)>,
}

impl ConditionalNpcSpawns {
    pub(super) fn admit(boot: Option<&NpcBoot>, enterable: impl Fn(TilePos) -> bool) -> Self {
        let actors = std::array::from_fn(|index| {
            let contact = &CONTACTS[index];
            let (x, y, z) = contact.position;
            let floor = -z;
            if !boot.is_some_and(|boot| boot.admits(contact.npc))
                || !enterable(TilePos { x, y, floor })
            {
                return None;
            }
            ConditionalNpcActor::new(
                contact.npc.into(),
                NpcPlacement {
                    x,
                    y,
                    floor,
                    direction: if seasonal_merchant(contact.npc) {
                        MovementFacing::North
                    } else {
                        MovementFacing::South
                    },
                },
            )
            .ok()
        });
        Self {
            actors,
            calendar: None,
        }
    }

    pub(super) fn set_calendar(&mut self, calendar: Option<(u8, u8)>) {
        self.calendar = calendar;
    }

    pub(super) fn is_empty(&self) -> bool {
        self.actors.iter().all(Option::is_none)
    }

    pub(super) fn tick(&mut self, runtime: &mut ChannelRuntimeV1) -> Result<(), NpcPlacementError> {
        for (contact, actor) in CONTACTS.iter().zip(&mut self.actors) {
            if let Some(actor) = actor {
                let present = self
                    .calendar
                    .is_some_and(|(month, day)| contact.window.contains(month, day));
                actor.reconcile_or_defer(runtime, present)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foundation::{NpcPlacementTable, NpcPlacements};

    const FROSTY_KEY: &str = "oteryn:npc.frosty";

    fn frosty_boot() -> Result<(NpcBoot, NpcPlacement), Box<dyn std::error::Error>> {
        let bundle: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../../content/world/npc-placements/placements-00000-00055.json"
        ))?;
        let source = bundle["records"]
            .as_array()
            .and_then(|records| {
                records
                    .iter()
                    .map(|record| &record["declaration"])
                    .find(|declaration| declaration["npc"] == FROSTY_KEY)
            })
            .ok_or("Frosty bundle declaration")?;
        let cell = &source["cell"];
        assert_eq!(source["direction"], "north");
        let placement = NpcPlacement {
            x: serde_json::from_value(cell["x"].clone())?,
            y: serde_json::from_value(cell["y"].clone())?,
            floor: -serde_json::from_value::<i8>(cell["floor"].clone())?,
            direction: MovementFacing::North,
        };
        let boot = NpcBoot::Place {
            table: NpcPlacementTable {
                npcs: vec![NpcPlacements {
                    key: FROSTY_KEY.into(),
                    placements: vec![placement],
                }],
            },
            catalogue_sha256: "test-catalogue".into(),
            admitted: [FROSTY_KEY.into()].into(),
            production: true,
            talk: Default::default(),
        };
        Ok((boot, placement))
    }

    #[test]
    fn train6_frosty_skips_static_bundle_placement() -> Result<(), Box<dyn std::error::Error>> {
        let (boot, _) = frosty_boot()?;
        let mut runtime = super::super::tests::channel_runtime_with(8);
        let placed = super::super::place(&mut runtime, Some(&boot), None)
            .map_err(|error| error.to_string())?;
        assert_eq!(placed, 0, "Frosty is owned by the reset calendar");
        assert!(runtime.visible_entities().npcs.is_empty());
        Ok(())
    }

    #[test]
    fn train6_frosty_follows_committed_winterlight_window() -> Result<(), Box<dyn std::error::Error>>
    {
        let (boot, placement) = frosty_boot()?;
        let anchor = TilePos {
            x: placement.x,
            y: placement.y,
            floor: placement.floor,
        };
        let mut runtime = super::super::tests::channel_runtime_with(8);
        let mut spawns = ConditionalNpcSpawns::admit(Some(&boot), |tile| tile == anchor);
        for (calendar, count) in [
            (None, 0),
            (Some((12, 21)), 0),
            (Some((12, 22)), 1),
            (Some((12, 22)), 1),
            (Some((1, 9)), 1),
            (Some((1, 10)), 0),
        ] {
            spawns.set_calendar(calendar);
            spawns
                .tick(&mut runtime)
                .map_err(|error| format!("{error:?}"))?;
            let visible = runtime.visible_entities();
            assert_eq!(visible.npcs.len(), count, "reset calendar {calendar:?}");
            if let Some(npc) = visible.npcs.first() {
                assert_eq!(runtime.npc_key(npc.actor), Some(FROSTY_KEY));
                assert_eq!(
                    (npc.position.x, npc.position.y, npc.position.floor),
                    (
                        i32::from(anchor.x),
                        i32::from(anchor.y),
                        -i16::from(anchor.floor)
                    )
                );
                let position = runtime
                    .read_movement_actor_position(npc.actor)
                    .map_err(|error| format!("{error:?}"))?;
                assert_eq!(position.facing(), Some(placement.direction));
            }
        }
        Ok(())
    }
}
