//! Core part of `gameplay_transport::encounter_phases::stage`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::BundleCollisionIndexExt;
use super::*;
use crate::gameplay_transport::paced_movement::special_movement::tile_entries;
use crate::map::boot::BundleMap;
use crate::spell::Vocation;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_gameplay_world::map::overlay::TilePos;

pub type Player = (
    ExactActorRef,
    crate::foundation::MovementPositionSnapshot,
    Option<GameSessionId>,
);

pub const SAY: u8 = 36;

pub const YELL: u8 = 37;

/// Everything outside the runtime that a fight tick asks for.
#[allow(clippy::type_complexity)]
pub struct Stage<'a> {
    pub inside: &'a dyn Fn(MovementLocalPosition) -> bool,
    pub dead: &'a dyn Fn(ExactActorRef) -> bool,
    pub walkable: &'a dyn Fn(&ChannelRuntimeV1, MovementLocalPosition) -> bool,
    pub eject: &'a dyn Fn(
        &mut ChannelRuntimeV1,
        Vec<Player>,
        MovementLocalPosition,
    ) -> Result<(), CarrierError>,
    /// The appearance of the mirror now on this tile, if one of the given ids is there.
    pub mirror: &'a dyn Fn(Position, [u16; 4]) -> Option<u16>,
    /// The base vocation of a player, by its content key.
    pub vocation:
        &'a dyn Fn(&ChannelRuntimeV1, ExactActorRef, GameSessionId) -> Option<&'static str>,
}

impl Stage<'_> {
    /// Living players with a session inside the room.
    pub fn players(&self, runtime: &ChannelRuntimeV1) -> Result<Vec<Player>, CarrierError> {
        Ok(runtime
            .positioned_melee_player_rows()?
            .into_iter()
            .filter(|(actor, at, session)| {
                session.is_some() && !(self.dead)(*actor) && (self.inside)(at.position())
            })
            .collect())
    }
}

/// One presentation or map effect of a tick, published after the fight ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cue {
    Say(ExactActorRef, u8, &'static str),
    /// Words over a tile; the actor only lends the voice.
    Cry(ExactActorRef, MovementLocalPosition, u8, &'static str),
    Effect(MovementLocalPosition, u16),
    /// A fight-owned item on a tile.
    Item {
        at: MovementLocalPosition,
        appearance: u16,
        remove: bool,
    },
    /// Transform the ground of a tile.
    Ground {
        at: Position,
        appearance: u16,
    },
    /// Transform the mirror on a tile. The look 0 stands for an object that is away.
    Mirror {
        at: Position,
        ids: [u16; 4],
        appearance: u16,
    },
}

pub fn local(at: Position) -> MovementLocalPosition {
    super::opposed_forces::local(at)
}

pub fn tile(at: MovementLocalPosition) -> Option<TilePos> {
    Some(TilePos {
        x: u16::try_from(at.x).ok()?,
        y: u16::try_from(at.y).ok()?,
        floor: i8::try_from(at.floor.checked_neg()?).ok()?,
    })
}

pub fn bundle(cells: &crate::content::NativeEntryMovementCells) -> Option<&BundleMap> {
    match cells.index() {
        crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) => {
            Some(index.map())
        }
        _ => None,
    }
}

pub fn mirror_at(map: &BundleMap, at: Position, ids: [u16; 4]) -> Option<(u64, u16)> {
    tile_entries(map, local(at))?
        .entries
        .into_iter()
        .find(|(_, facts)| ids.contains(&facts.appearance_id))
        .map(|(key, facts)| (key, facts.appearance_id))
}

/// An object that lies on the tile as a ground Item, such as the vortex that a corrupted
/// soul leaves behind.
fn ground_item(map: &BundleMap, at: Position, ids: [u16; 4]) -> Option<u16> {
    let stack =
        crate::map::view::compose_tile(&map.overlay, &map.facts, tile(local(at))?).ok()??;
    stack
        .entries
        .iter()
        .map(|entry| entry.facts.appearance_id)
        .find(|id| ids.contains(id))
}

/// The vocation before its promotion.
pub const fn base_vocation(vocation: Vocation) -> Option<&'static str> {
    match vocation {
        Vocation::None => None,
        Vocation::Druid | Vocation::ElderDruid => Some("druid"),
        Vocation::Sorcerer | Vocation::MasterSorcerer => Some("sorcerer"),
        Vocation::Knight | Vocation::EliteKnight => Some("knight"),
        Vocation::Paladin | Vocation::RoyalPaladin => Some("paladin"),
        Vocation::Monk | Vocation::ExaltedMonk => Some("monk"),
    }
}

/// Run one fight tick against the live room.
pub fn drive(
    states: &ChannelSpellStates,
    room: &Encounter,
    cells: &crate::content::NativeEntryMovementCells,
    run: impl FnOnce(&Stage<'_>) -> Result<bool, CarrierError>,
) -> Result<bool, CarrierError> {
    let inside = |at| crate::gameplay_transport::quest_callbacks::room_contains(room, at);
    let dead = |actor| states.is_dead(actor);
    let walkable = |runtime: &ChannelRuntimeV1, at| super::placement(cells, runtime, at);
    let eject = |runtime: &mut ChannelRuntimeV1, players: Vec<Player>, to| {
        super::eject_room(runtime, cells, players, to)
    };
    let mirror = |at, ids| {
        let map = bundle(cells)?;
        mirror_at(map, at, ids)
            .map(|found| found.1)
            .or_else(|| ground_item(map, at, ids))
    };
    let vocation = |runtime: &ChannelRuntimeV1, actor, session| {
        base_vocation(
            states
                .get(runtime, actor, session)?
                .character_facts()
                .vocation,
        )
    };
    run(&Stage {
        inside: &inside,
        dead: &dead,
        walkable: &walkable,
        eject: &eject,
        mirror: &mirror,
        vocation: &vocation,
    })
}
