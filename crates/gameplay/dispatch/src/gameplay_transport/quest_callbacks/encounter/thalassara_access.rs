//! Step into the Light opens when the eight native statues occupy eight distinct floors.
use super::*;
use crate::map::view::MapFacts;
use oteryn_gameplay_entities::carrier::thalassara_fanatic::PETRIFIED_FANATIC;

pub(super) const ENTRY: &str = "oteryn:quest-callback/authored-make-believe/step-into-light-entry";
pub(in crate::gameplay_transport::quest_callbacks) const PORTAL: &str =
    "oteryn:quest-callback/authored-make-believe/step-into-light-portal";
pub(in crate::gameplay_transport::quest_callbacks) const EXIT: &str =
    "oteryn:quest-callback/authored-make-believe/step-into-light-exit";
static NORTH: std::sync::LazyLock<TilePos> =
    std::sync::LazyLock::new(|| super::super::phosphorus::journey_portal(LIGHT.north_stage).1);

/// The caller has already bound `key` to the exit's authored tile and ordinal.
pub(in crate::gameplay_transport::quest_callbacks) fn matches_exit(
    map: &BundleMap,
    key: u64,
    appearance: u16,
) -> bool {
    map.facts
        .quest_callback_native_teleport(key, appearance, LIGHT.raw_return)
}

pub(in crate::gameplay_transport::quest_callbacks) fn matches_open_portal(
    map: &BundleMap,
    key: u64,
    id: u32,
) -> bool {
    placement_key(*NORTH, LIGHT.portal_ordinal) == Some(key)
        && map
            .facts
            .quest_callback_native_teleport(key, LIGHT.open_portal, LIGHT.raw_exit)
        && map
            .facts
            .base_entry(*NORTH, LIGHT.portal_ordinal, id)
            .is_some_and(|entry| entry.appearance_id == LIGHT.open_portal)
}

pub(super) fn project_portal(map: &BundleMap, opened: bool) -> bool {
    let appearance = if opened {
        LIGHT.open_portal
    } else {
        LIGHT.closed_portal
    };
    let Some(key) = placement_key(*NORTH, LIGHT.portal_ordinal) else {
        return false;
    };
    let Some(seal) = placement_key(*NORTH, LIGHT.seal_ordinal) else {
        return false;
    };
    let Some(tile) = map.overlay.base().tile(NORTH.x, NORTH.y, NORTH.floor) else {
        return false;
    };
    let Some(&id) = tile.ids().get(usize::from(LIGHT.portal_ordinal)) else {
        return false;
    };
    let Some(&seal_id) = tile.ids().get(usize::from(LIGHT.seal_ordinal)) else {
        return false;
    };
    if map
        .facts
        .quest_callback_base_appearance(*NORTH, LIGHT.portal_ordinal, id)
        != Some(LIGHT.open_portal)
        || map
            .facts
            .quest_callback_base_appearance(*NORTH, LIGHT.seal_ordinal, seal_id)
            != Some(LIGHT.sealed_passage)
    {
        return false;
    }
    if map
        .facts
        .base_entry(*NORTH, LIGHT.portal_ordinal, id)
        .is_some_and(|facts| facts.appearance_id == appearance)
        && map.facts.base_hidden(seal) == opened
    {
        return true;
    }
    let Some(after) = map.facts.quest_callback_replacement(key, appearance) else {
        return false;
    };
    // The solid seal shares the forcefield's tile and returns when the room resets.
    map.facts.apply_quest_callback(
        key,
        map.facts.object_revision(key),
        after,
        &[seal],
        &[(key, after, opened)],
        !opened,
        None,
    )
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ThalassaraAccessContent {
    #[serde(rename = "source")]
    _source: &'static str,
    pads: [(u16, u16); PAD_COUNT],
    ornamented_floor: u16,
    closed_portal: u16,
    open_portal: u16,
    sealed_passage: u16,
    #[serde(deserialize_with = "read_tile")]
    raw_exit: TilePos,
    #[serde(deserialize_with = "read_tile")]
    raw_return: TilePos,
    north_stage: &'static str,
    portal_ordinal: u8,
    seal_ordinal: u8,
    petrified_us: u64,
    watch_us: u64,
}
// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static LIGHT: std::sync::LazyLock<ThalassaraAccessContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../../content/encounters/thalassara-access.json"
    ))
    .expect("invalid thalassara access content")
});
const PAD_COUNT: usize = 8;
fn read_tile<'de, D: serde::Deserializer<'de>>(d: D) -> Result<TilePos, D::Error> {
    let (x, y, floor) = serde::Deserialize::deserialize(d)?;
    Ok(TilePos { x, y, floor })
}
#[test]
fn thalassara_access_content_invariants() {
    assert_eq!(LIGHT.pads.len(), 8);
    assert!(
        LIGHT
            .pads
            .iter()
            .enumerate()
            .all(|(i, row)| !LIGHT.pads[..i].iter().any(|prior| prior == row))
    );
    assert_eq!(NORTH.floor, -8);
}

pub(super) struct Access {
    statues: [ExactActorRef; PAD_COUNT],
    until: [Option<u64>; PAD_COUNT],
    next: u64,
    opened: bool,
}

impl Access {
    pub(super) fn arm(
        runtime: &mut ChannelRuntimeV1,
        actors: &[ExactActorRef],
        now: u64,
    ) -> Result<Self, crate::foundation::CarrierError> {
        let statues: [ExactActorRef; PAD_COUNT] = actors
            .try_into()
            .map_err(|_| crate::foundation::CarrierError::PlanConflict)?;
        for actor in statues {
            runtime.arm_thalassara_fanatic(actor)?;
        }
        Ok(Self {
            statues,
            until: [None; PAD_COUNT],
            next: now,
            opened: false,
        })
    }

    pub(super) fn opened(&self) -> bool {
        self.opened
    }

    pub(super) fn next_due(&self) -> Option<u64> {
        (!self.opened).then_some(self.next)
    }

    pub(super) fn tick(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        map: &BundleMap,
        now: u64,
    ) -> bool {
        if self.opened || self.next > now {
            return false;
        }
        self.next = now.saturating_add(LIGHT.watch_us);
        for (actor, until) in self.statues.into_iter().zip(&mut self.until) {
            match *until {
                None if runtime.live_creature_health(actor).is_some_and(|health| i64::try_from(health) == Ok(crate::content::bosses::activity_template::thalassara_fanatic::STATUE_HEALTH)) => {
                    if runtime.petrify_thalassara_fanatic(actor).is_ok() {
                        *until = Some(now.saturating_add(LIGHT.petrified_us));
                    }
                }
                Some(due) if due <= now && runtime.restore_thalassara_fanatic(actor).is_ok() => {
                    *until = None;
                }
                _ => {}
            }
        }
        let at = |actor| {
            let position = runtime.read_actor_position(actor).ok()?.position();
            runtime
                .matches_live_creature_identity(actor, PETRIFIED_FANATIC.as_bytes())
                .then_some(position)
        };
        // A statue on a neighbouring tile, one out of its timer window, or a
        // different actor's appearance cannot witness an occupied source floor.
        let complete = LIGHT.pads.into_iter().all(|(x, y)| {
            let tile = TilePos { x, y, floor: -8 };
            let Some(base) = map.overlay.base().tile(x, y, -8) else {
                return false;
            };
            base.ids()
                .first()
                .and_then(|id| map.facts.base_entry(tile, 0, *id))
                .is_some_and(|entry| entry.appearance_id == LIGHT.ornamented_floor)
                && self
                    .statues
                    .into_iter()
                    .zip(self.until)
                    .any(|(actor, until)| {
                        until.is_some_and(|due| due > now)
                            && at(actor).is_some_and(|position: MovementLocalPosition| {
                                position == local(Position { x, y, floor: -8 })
                            })
                    })
        });
        self.opened = complete && project_portal(map, true);
        self.opened
    }
}

#[test]
fn open_and_closed_portals_differ() {
    assert!(LIGHT.open_portal != LIGHT.closed_portal);
}
