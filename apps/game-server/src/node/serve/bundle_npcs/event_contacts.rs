//! Event presence projects the existing committed world-change owner; no calendar is inferred.
use super::{NpcBoot, NpcPlacementError};
use crate::foundation::{ChannelRuntimeV1, MovementFacing, NpcPlacement};
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::ConditionalNpcActor;

/// Oteryn binding for the event named in Rascalio's retained source metadata.
pub(super) const EVENT: &str = "nimmersatts_lair";

// Reset event, NPC, tile, faces north. Chip uses BR snapshot 416548.
type EventPlacement<'a> = (&'a str, &'a str, u16, u16, i8, bool);
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct EventPlacements<'a> {
    #[serde(borrow)]
    contacts: [EventPlacement<'a>; 2],
}

// Invalid embedded content is a build defect. Never use a partial catalogue.
#[allow(clippy::expect_used)]
static EVENT_PLACEMENTS: std::sync::LazyLock<EventPlacements<'static>> =
    std::sync::LazyLock::new(|| {
        let data: EventPlacements = serde_json::from_str(include_str!(
            "../../../../../../content/npcs/event-presence.json"
        ))
        .expect("invalid event-presence content");
        assert!(
            data.contacts[1].0 == EVENT
                && data.contacts.iter().all(|c| !c.0.is_empty()
                    && c.1.starts_with("oteryn:npc.")
                    && (-15..=0).contains(&c.4))
        );
        data
    });

#[test]
fn loads_event_placements() {
    std::sync::LazyLock::force(&EVENT_PLACEMENTS);
}

pub(super) fn owns_presence(npc: &str) -> bool {
    EVENT_PLACEMENTS.contacts.iter().any(|row| row.1 == npc)
}

#[derive(Debug)]
struct Contact {
    actor: ConditionalNpcActor,
    event: &'static str,
    active: bool,
}

#[derive(Debug, Default)]
pub(super) struct EventContacts {
    contacts: Vec<Contact>,
}

impl EventContacts {
    pub(super) fn admit(boot: Option<&NpcBoot>, enterable: impl Fn(TilePos) -> bool) -> Self {
        let contacts = EVENT_PLACEMENTS
            .contacts
            .into_iter()
            .filter_map(|(event, npc, x, y, floor, north)| {
                let tile = TilePos { x, y, floor };
                if !boot.is_some_and(|boot| boot.admits(npc)) || !enterable(tile) {
                    return None;
                }
                let actor = ConditionalNpcActor::new(
                    npc.into(),
                    NpcPlacement {
                        x: tile.x,
                        y: tile.y,
                        floor: tile.floor,
                        direction: if north {
                            MovementFacing::North
                        } else {
                            MovementFacing::South
                        },
                    },
                )
                .ok()?;
                Some(Contact {
                    actor,
                    event,
                    active: false,
                })
            })
            .collect();
        Self { contacts }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.contacts.is_empty()
    }

    pub(super) fn events(&self) -> std::collections::BTreeSet<&'static str> {
        self.contacts.iter().map(|contact| contact.event).collect()
    }

    pub(super) fn set_active(&mut self, active: &super::EventContactPresence) {
        for contact in &mut self.contacts {
            if let Some(present) = active.get(contact.event) {
                contact.active = *present;
            }
        }
    }

    pub(super) fn tick(&mut self, runtime: &mut ChannelRuntimeV1) -> Result<(), NpcPlacementError> {
        for contact in &mut self.contacts {
            contact.actor.reconcile_or_defer(runtime, contact.active)?;
        }
        Ok(())
    }
}
