//! Carried rope climbs a rope spot or pulls through a resolved open hole.

pub mod pull;

use crate::content::{LogicalCell, NativeEntryMovementCells};
use crate::durability::HolderBusy;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, MovementLocalPosition};
use crate::map::view;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_craft::rope::{
    is_hole, ordinary_rope, secret_agent_rope,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_protocol_oteryn::world_object::{MapUseTarget, UseDisposition, UseIntent, UseTarget};
use oteryn_simulation_determinism::SemanticTimeMicros;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    /// Parks one USE as it reaches the rope handler, after the earlier USE handlers.
    pub static ROPE_TOOL_ENTERED:
        std::cell::RefCell<Option<std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>>>;
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    /// Makes the instance-target probe exhaust its private retry window once. The
    /// command-level holder FIFO must then re-run the real route.
    pub static ROPE_INSTANCE_PROBE_BUSY: std::cell::Cell<bool>;
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    /// Drops the reply after a rope pull's durable item relocation commits.
    pub static ROPE_PULL_LOST_ACK: ();
}

pub enum RopeUseError {
    Preflight,
    /// The holder stayed busy for the whole command window; nothing was committed.
    HolderBusy(crate::durability::HolderBusy),
    OutcomeUnknown,
}

pub fn rope_definition(key: &str) -> bool {
    ordinary_rope(key) || secret_agent_rope(key)
}

pub fn carried_rope<'a>(
    inventory: &'a crate::durability::item_use::ItemUseInventory,
    index: &crate::content::item_ref::ItemDefinitionIndex,
    intent: &UseIntent,
    source: Option<ItemKey>,
) -> Option<(&'a TypedDefinitionRef, [u8; 16])> {
    let tool = match intent.target {
        UseTarget::Item(_) => match source {
            Some(ItemKey::Instance(id)) => Some(id),
            _ => None,
        },
        UseTarget::ItemByDefinition(wanted) => {
            index.definition_at(wanted).and_then(|(key, revision)| {
                inventory
                    .first_unreserved(
                        &TypedDefinitionRef {
                            family: "Item".into(),
                            production_key: key.into(),
                            revision_ref: revision.into(),
                        },
                        &[],
                    )
                    .ok()
            })
        }
        _ => None,
    }?;
    inventory
        .backpack
        .iter()
        .flat_map(|bag| &bag.entries)
        .chain(inventory.nested.iter().map(|(_, entry)| entry))
        .find(|entry| entry.item.item_instance_id == tool && entry.item.quantity > 0)
        .map(|entry| (&entry.item.definition, entry.item.item_instance_id))
        .filter(|(definition, _)| {
            rope_definition(&definition.production_key)
                && index
                    .definition_ref(
                        &definition.family,
                        &definition.production_key,
                        &definition.revision_ref,
                    )
                    .is_some()
        })
}

/// Resolve a tool's selected entry to its tile, retaining the placement only for base transforms.
pub fn terrain_target(
    map: &oteryn_gameplay_dispatch_core::gameplay_transport::world_map::MapViewSource<
        '_,
        impl view::MapFacts,
    >,
    intent: &MapUseTarget,
    key: Option<ItemKey>,
) -> Result<(crate::map::overlay::TilePos, Option<u64>), UseDisposition> {
    use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::MapHandleTarget;
    use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::resolve_map_handle;
    use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::resolve_map_target;
    match intent {
        MapUseTarget::Object(object) => resolve_map_target(map, object, |_| None::<()>)
            .map(|target| (target.pos, Some(target.placement_key)))
            .map_err(|_| UseDisposition::StaleState),
        MapUseTarget::Item(_) => {
            match resolve_map_handle(map, key.ok_or(UseDisposition::StaleState)?)? {
                MapHandleTarget::Base {
                    pos, placement_key, ..
                } => Ok((pos, Some(placement_key))),
                MapHandleTarget::Added { pos, .. } | MapHandleTarget::Ground { pos, .. } => {
                    Ok((pos, None))
                }
            }
        }
    }
}

pub fn is_rope_spot(
    overlay: &crate::map::overlay::ChannelOverlay,
    facts: &impl view::MapFacts,
    pos: crate::map::overlay::TilePos,
) -> bool {
    view::compose_tile(overlay, facts, pos)
        .ok()
        .flatten()
        .as_ref()
        .is_some_and(crate::map::floor::is_bundle_rope_spot)
}

#[derive(Debug, PartialEq, Eq)]
pub enum RopeTurn {
    Refused(UseDisposition),
    Jam,
    Hole {
        spot: crate::map::overlay::TilePos,
        placement: u64,
    },
    Moved {
        origin: MovementLocalPosition,
        revision: u64,
    },
}

#[allow(
    clippy::too_many_arguments,
    reason = "the existing owner turn's resolved facts"
)]
pub fn rope_in_channel(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    cells: &NativeEntryMovementCells,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &UseIntent,
    target: Option<ItemKey>,
    reset_epoch: u64,
    now: SemanticTimeMicros,
    overlay: Option<&crate::map::overlay::ChannelOverlay>,
    channel_states: Option<
        &oteryn_gameplay_dispatch_core::gameplay_transport::channel_states::ChannelSessionStates,
    >,
    jam: impl FnOnce() -> bool,
) -> RopeTurn {
    let session = command.game_session_id;
    if states.is_dead(actor)
        || !states.spell_idle(runtime, actor, session)
        || !runtime
            .player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
    {
        return RopeTurn::Refused(UseDisposition::Rejected);
    }
    let Some(at) =
        oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position(
            runtime, cells, actor,
        )
    else {
        return RopeTurn::Refused(UseDisposition::NothingToUse);
    };
    let facts = at.map.facts.pinned();
    let map = oteryn_gameplay_dispatch_core::gameplay_transport::world_map::MapViewSource {
        overlay: overlay.unwrap_or(&at.map.overlay),
        facts: &facts,
        content_generation: at.content_generation,
        reset_epoch,
    };
    let (spot, placement) = match &intent.use_with_map_item {
        Some(target_intent) => match terrain_target(&map, target_intent, target) {
            Ok(resolved) => resolved,
            Err(_) if matches!(target, Some(ItemKey::Instance(_))) => {
                return RopeTurn::Refused(UseDisposition::NothingToUse);
            }
            Err(disposition) => return RopeTurn::Refused(disposition),
        },
        None => return RopeTurn::Refused(UseDisposition::NothingToUse),
    };
    if i16::from(spot.floor) != at.at.floor
        || at.at.x.abs_diff(i32::from(spot.x)) > 1
        || at.at.y.abs_diff(i32::from(spot.y)) > 1
    {
        return RopeTurn::Refused(UseDisposition::TooFar);
    }
    if is_rope_spot(&at.map.overlay, &facts, spot) {
        if jam() {
            return RopeTurn::Jam;
        }
    } else if let Some(placement) = placement.filter(|&placement| is_hole(&map, placement)) {
        return if jam() {
            RopeTurn::Jam
        } else {
            RopeTurn::Hole { spot, placement }
        };
    }
    let spot = LogicalCell {
        x: i32::from(spot.x),
        y: i32::from(spot.y),
        z: -i32::from(spot.floor),
    };
    let Ok(expected) = runtime.read_actor_position(actor) else {
        return RopeTurn::Refused(UseDisposition::Rejected);
    };
    let blocking = crate::map::floor::BundleDoors(&at.map.facts);
    let door_access = channel_states.map(|states_by_session| {
        oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::PlayerDoorAccess {
            inner: &blocking,
            level: states
                .get(runtime, actor, session)
                .map(|state| state.character_facts().level),
            states: states_by_session,
            session,
        }
    });
    let blocking: &dyn crate::map::floor::CellBlocker = door_access
        .as_ref()
        .map_or(&blocking as &dyn crate::map::floor::CellBlocker, |access| {
            access
        });
    let blocked = oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::pz_blocked(
        states, actor, session, now,
    );
    let proof = match crate::map::floor::prepare_bundle_rope(
        runtime, cells, actor, session, expected, spot, blocked, blocking,
    ) {
        Ok(proof) => proof,
        Err(crate::movement::MovementError::NotQualified) => {
            return RopeTurn::Refused(UseDisposition::NothingToUse);
        }
        Err(_) => return RopeTurn::Refused(UseDisposition::NotPossible),
    };
    use oteryn_gameplay_spell_rules::cast::STAIRHOP_COOLDOWN_KEY;
    use oteryn_gameplay_spell_rules::cast::STAIRHOP_MICROS;
    let Ok(until) = now.checked_add(STAIRHOP_MICROS) else {
        return RopeTurn::Refused(UseDisposition::Rejected);
    };
    let cooldowns = states.get(runtime, actor, session).map(|state| {
        let mut next = state.cooldowns.clone();
        next.groups.insert(STAIRHOP_COOLDOWN_KEY.into(), until);
        next
    });
    let Ok(snapshot) = runtime.commit_source_step(proof) else {
        return RopeTurn::Refused(UseDisposition::Rejected);
    };
    use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::underwater_drown::underwater;
    states.stage_underwater_step(
        runtime,
        actor,
        session,
        now.get(),
        underwater(at.map, expected.position()),
        underwater(at.map, snapshot.position()),
    );
    if let Some(cooldowns) = cooldowns
        && let Some(state) = states.get_mut(runtime, actor, session)
    {
        state.cooldowns = cooldowns;
    }
    RopeTurn::Moved {
        origin: expected.position(),
        revision: snapshot.revision(),
    }
}
