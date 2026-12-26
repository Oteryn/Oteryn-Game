//! Step into the Light opens when the eight native statues occupy eight distinct floors.
use super::*;
use crate::map::view::MapFacts;
use oteryn_gameplay_entities::carrier::thalassara_fanatic::PETRIFIED_FANATIC;

pub(super) const ENTRY: &str = "oteryn:quest-callback/authored-make-believe/step-into-light-entry";
pub(in crate::gameplay_transport::quest_callbacks) const PORTAL: &str =
    "oteryn:quest-callback/authored-make-believe/step-into-light-portal";
pub(in crate::gameplay_transport::quest_callbacks) const EXIT: &str =
    "oteryn:quest-callback/authored-make-believe/step-into-light-exit";
const NORTH: TilePos = TilePos {
    x: 33998,
    y: 32620,
    floor: -8,
};
const RAW_EXIT: TilePos = TilePos {
    x: 33990,
    y: 32617,
    floor: -1,
};

/// Where the map itself sends the room's south portal; the quest exit replaces it.
const RAW_RETURN: TilePos = TilePos {
    x: 33990,
    y: 32623,
    floor: -1,
};

/// The caller has already bound `key` to the exit's authored tile and ordinal.
pub(in crate::gameplay_transport::quest_callbacks) fn matches_exit(
    map: &BundleMap,
    key: u64,
    appearance: u16,
) -> bool {
    map.facts
        .quest_callback_native_teleport(key, appearance, RAW_RETURN)
}

pub(in crate::gameplay_transport::quest_callbacks) fn matches_open_portal(
    map: &BundleMap,
    key: u64,
    id: u32,
) -> bool {
    placement_key(NORTH, ACCESS_RULES.portal_ordinal) == Some(key)
        && map
            .facts
            .quest_callback_native_teleport(key, ACCESS_RULES.open_portal, RAW_EXIT)
        && map
            .facts
            .base_entry(NORTH, ACCESS_RULES.portal_ordinal, id)
            .is_some_and(|entry| entry.appearance_id == ACCESS_RULES.open_portal)
}

pub(super) fn project_portal(map: &BundleMap, opened: bool) -> bool {
    let appearance = if opened {
        ACCESS_RULES.open_portal
    } else {
        ACCESS_RULES.closed_portal
    };
    let Some(key) = placement_key(NORTH, ACCESS_RULES.portal_ordinal) else {
        return false;
    };
    let Some(seal) = placement_key(NORTH, ACCESS_RULES.seal_ordinal) else {
        return false;
    };
    let Some(tile) = map.overlay.base().tile(NORTH.x, NORTH.y, NORTH.floor) else {
        return false;
    };
    let Some(&id) = tile.ids().get(usize::from(ACCESS_RULES.portal_ordinal)) else {
        return false;
    };
    let Some(&seal_id) = tile.ids().get(usize::from(ACCESS_RULES.seal_ordinal)) else {
        return false;
    };
    if map
        .facts
        .quest_callback_base_appearance(NORTH, ACCESS_RULES.portal_ordinal, id)
        != Some(ACCESS_RULES.open_portal)
        || map
            .facts
            .quest_callback_base_appearance(NORTH, ACCESS_RULES.seal_ordinal, seal_id)
            != Some(ACCESS_RULES.sealed_passage)
    {
        return false;
    }
    if map
        .facts
        .base_entry(NORTH, ACCESS_RULES.portal_ordinal, id)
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
const PADS: [(u16, u16); 8] = [
    (33995, 32623),
    (34001, 32623),
    (33995, 32627),
    (34001, 32627),
    (33995, 32631),
    (34001, 32631),
    (33997, 32625),
    (33999, 32629),
];

pub(super) struct Access {
    statues: [ExactActorRef; PADS.len()],
    until: [Option<u64>; PADS.len()],
    next: u64,
    opened: bool,
}

impl Access {
    pub(super) fn arm(
        runtime: &mut ChannelRuntimeV1,
        actors: &[ExactActorRef],
        now: u64,
    ) -> Result<Self, crate::foundation::CarrierError> {
        let statues: [ExactActorRef; PADS.len()] = actors
            .try_into()
            .map_err(|_| crate::foundation::CarrierError::PlanConflict)?;
        for actor in statues {
            runtime.arm_thalassara_fanatic(actor)?;
        }
        Ok(Self {
            statues,
            until: [None; PADS.len()],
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
        self.next = now.saturating_add(ACCESS_RULES.watch_us);
        for (actor, until) in self.statues.into_iter().zip(&mut self.until) {
            match *until {
                None if runtime.live_creature_health(actor) == Some(ACCESS_RULES.statue_health) => {
                    if runtime.petrify_thalassara_fanatic(actor).is_ok() {
                        *until = Some(now.saturating_add(ACCESS_RULES.petrified_us));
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
        let complete = PADS.into_iter().all(|(x, y)| {
            let tile = TilePos { x, y, floor: -8 };
            let Some(base) = map.overlay.base().tile(x, y, -8) else {
                return false;
            };
            base.ids()
                .first()
                .and_then(|id| map.facts.base_entry(tile, 0, *id))
                .is_some_and(|entry| entry.appearance_id == ACCESS_RULES.ornamented_floor)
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

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AccessRules {
    ornamented_floor: u16,
    closed_portal: u16,
    open_portal: u16,
    sealed_passage: u16,
    portal_ordinal: u8,
    seal_ordinal: u8,
    statue_health: u64,
    petrified_us: u64,
    watch_us: u64,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static ACCESS_RULES: std::sync::LazyLock<AccessRules> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../../content/quests/thalassara-access.json"
    ))
    .expect("invalid thalassara-access content")
});

#[test]
fn loads_access_rules() {
    assert!(ACCESS_RULES.open_portal != ACCESS_RULES.closed_portal);
}
