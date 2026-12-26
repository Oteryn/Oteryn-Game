//! Source identities for Pocaro's Recifar investigation.
use super::world_callbacks::{Callback, Position};

pub mod gong;

super::const_facts::facts!(include_str!("../../../../../content/quests/make-believe-encounters.json"),
    quest: Key,
    thalassara: Key,
    cult_corpse_use: Key,
    cult_portal: Key,
    cult_initiate: Key,
    moonsilver_custodian: Key,
    cult_corpse: Key,
    mimar_fight: Key,
    mimar: Key,
    left_cannon: Key,
    right_cannon: Key,
    trapped_soul: Key,
    maior_fight: Key,
    maior: Key,
    maior_guardian: Key,
    phosphorus_fight: Key,
    cult_look: u32,
    recifar: (i32,i32,i32,i32,i16),
    use_range: u8,
    portals: [Key; 3],
    mimar_lever: (Position,u8,u16),
    maior_lever: (Position,u8,u16),
    phosphorus_lever: (Position,u8,u16),
    minimum_level: u32,
    party_size: usize,
    seats: [Position; 5],
    phosphorus: Key,
    protector: Key,
    protectors: usize,
    trapped_souls: usize,
);

pub const QUEST: &str = DATA.quest;
pub const THALASSARA: &str = DATA.thalassara;
pub const CULT_CORPSE_USE: &str = DATA.cult_corpse_use;
pub const CULT_PORTAL: &str = DATA.cult_portal;
pub const CULT_INITIATE: &str = DATA.cult_initiate;
pub const MOONSILVER_CUSTODIAN: &str = DATA.moonsilver_custodian;
pub const CULT_CORPSE: &str = DATA.cult_corpse;
pub const CULT_LOOK: u32 = DATA.cult_look;

pub fn recifar(x: i32, y: i32, floor: i16) -> bool {
    let (west, east, north, south, z) = DATA.recifar;
    floor == z && (west..=east).contains(&x) && (north..=south).contains(&y)
}

pub(super) fn qualifies_corpse_use(callback: &Callback) -> bool {
    callback.key == CULT_CORPSE_USE
        && callback.quest == QUEST
        && callback.selector.target_definition.as_deref() == Some(CULT_CORPSE)
        && callback.actor_kind == super::world_callbacks::ActorKind::Player
        && callback.item_on_target.is_none()
        && callback.use_range == DATA.use_range
        && !callback.is_read_only()
}

pub const MIMAR_FIGHT: &str = DATA.mimar_fight;
pub const MIMAR: &str = DATA.mimar;
pub const LEFT_CANNON: &str = DATA.left_cannon;
pub const RIGHT_CANNON: &str = DATA.right_cannon;
pub const TRAPPED_SOUL: &str = DATA.trapped_soul;

pub fn mimar_floor_portal(key: &str) -> bool {
    DATA.portals.contains(&key)
}

/// The published excavation switch admits a party of one to five onto the
/// native arena floor. Only this source uses the cannon encounter owner.
pub fn mimar_encounter(callback: &Callback) -> bool {
    use super::world_callbacks::{ActorKind, Trigger};
    if callback.key != MIMAR_FIGHT
        || callback.quest != QUEST
        || callback.trigger != Trigger::Use
        || callback.actor_kind != ActorKind::Player
        || !callback.requires_world_admission
        || !callback.has_personal_state()
        || callback.reversible
        || callback.lever.is_some()
        || callback.item_on_target.is_some()
        || !callback.offerings.is_empty()
        || callback.selector.native.as_ref().is_none_or(|source| {
            (source.position, source.ordinal, source.appearance) != DATA.mimar_lever
        })
    {
        return false;
    }
    callback.effects.encounter.as_ref().is_some_and(|room| {
        room.minimum_level == DATA.minimum_level
            && room.players.len() == DATA.party_size
            && room.phase.is_none()
            && room.timing.is_none()
            && room
                .monsters
                .iter()
                .map(|monster| monster.creature.as_str())
                .eq([MIMAR, LEFT_CANNON, RIGHT_CANNON]
                    .into_iter()
                    .chain(std::iter::repeat_n(TRAPPED_SOUL, DATA.trapped_souls)))
    })
}

pub const MAIOR_FIGHT: &str = DATA.maior_fight;
pub const MAIOR: &str = DATA.maior;
pub const MAIOR_GUARDIAN: &str = DATA.maior_guardian;

/// Only the published inner-sanctum lever may arm Maior's party rules.
pub fn maior_encounter(callback: &Callback) -> bool {
    use super::world_callbacks::{ActorKind, Trigger};
    if callback.key != MAIOR_FIGHT
        || callback.quest != QUEST
        || callback.trigger != Trigger::Use
        || callback.actor_kind != ActorKind::Player
        || !callback.requires_world_admission
        || !callback.has_personal_state()
        || callback.reversible
        || callback.lever.is_some()
        || callback.item_on_target.is_some()
        || !callback.offerings.is_empty()
        || callback.selector.native.as_ref().is_none_or(|source| {
            (source.position, source.ordinal, source.appearance) != DATA.maior_lever
        })
    {
        return false;
    }
    callback.effects.encounter.as_ref().is_some_and(|room| {
        room.minimum_level == DATA.minimum_level
            && room.players.len() == DATA.party_size
            && room.phase.is_none()
            && room.timing.is_none()
            && room.monsters.len() == 1
            && room.monsters[0].creature == MAIOR
    })
}

pub const PHOSPHORUS_FIGHT: &str = DATA.phosphorus_fight;

/// The final trial is admitted only by its native lever and five staging tiles.
pub fn phosphorus_encounter(callback: &Callback) -> bool {
    use super::world_callbacks::{ActorKind, Trigger};

    if callback.key != PHOSPHORUS_FIGHT
        || callback.quest != QUEST
        || callback.trigger != Trigger::Use
        || callback.actor_kind != ActorKind::Player
        || !callback.requires_world_admission
        || !callback.has_personal_state()
        || callback.reversible
        || callback.lever.is_some()
        || callback.item_on_target.is_some()
        || !callback.offerings.is_empty()
        || callback.selector.native.as_ref().is_none_or(|source| {
            (source.position, source.ordinal, source.appearance) != DATA.phosphorus_lever
        })
    {
        return false;
    }
    callback.effects.encounter.as_ref().is_some_and(|room| {
        room.minimum_level == DATA.minimum_level
            && room.players.iter().map(|seat| seat.from).eq(DATA.seats)
            && room.phase.is_none()
            && room.timing.is_none()
            && room
                .monsters
                .iter()
                .map(|m| m.creature.as_str())
                .eq(std::iter::once(DATA.phosphorus)
                    .chain(std::iter::repeat_n(DATA.protector, DATA.protectors)))
    })
}
