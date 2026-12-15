//! Source identities for Pocaro's Recifar investigation.
use super::world_callbacks::Callback;

pub mod gong;

pub const QUEST: &str = "oteryn:quest.authored.make_believe_quest";
pub const THALASSARA: &str = "oteryn:quest-progress/make-believe/thalassara";
pub const CULT_CORPSE_USE: &str =
    "oteryn:quest-callback/authored-make-believe/cult-initiate-corpse";
pub const CULT_PORTAL: &str = "oteryn:quest-callback/authored-make-believe/recifar-portal";
pub const CULT_INITIATE: &str = "oteryn:creature.cult_initiate";
pub const MOONSILVER_CUSTODIAN: &str = "oteryn:creature.moonsilver_custodian";
pub const CULT_CORPSE: &str = "oteryn:item.tibia.i54568";
pub const CULT_LOOK: u32 = 1952;

pub fn recifar(x: i32, y: i32, floor: i16) -> bool {
    floor == 7 && (34090..=34118).contains(&x) && (32585..=32636).contains(&y)
}

pub(super) fn qualifies_corpse_use(callback: &Callback) -> bool {
    callback.key == CULT_CORPSE_USE
        && callback.quest == QUEST
        && callback.selector.target_definition.as_deref() == Some(CULT_CORPSE)
        && callback.actor_kind == super::world_callbacks::ActorKind::Player
        && callback.item_on_target.is_none()
        && callback.use_range == 1
        && !callback.is_read_only()
}

pub const MIMAR_FIGHT: &str = "oteryn:quest-callback/authored-make-believe/mimar-fight";
pub const MIMAR: &str = "oteryn:creature.mimar_haffar";
pub const LEFT_CANNON: &str = "oteryn:creature.energy_cannon";
pub const RIGHT_CANNON: &str = "oteryn:creature.energy_cannon_right";
pub const TRAPPED_SOUL: &str = "oteryn:creature.trapped_soul";

pub fn mimar_floor_portal(key: &str) -> bool {
    matches!(
        key,
        "oteryn:quest-callback/authored-make-believe/mimar-ascend"
            | "oteryn:quest-callback/authored-make-believe/mimar-descend-south"
            | "oteryn:quest-callback/authored-make-believe/mimar-descend-north"
    )
}

/// The published excavation switch admits a party of one to five onto the
/// native arena floor. Only this source uses the cannon encounter owner.
pub fn mimar_encounter(callback: &Callback) -> bool {
    use super::world_callbacks::{ActorKind, Position, Trigger};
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
            source.position
                != (Position {
                    x: 33810,
                    y: 32690,
                    floor: -15,
                })
                || source.ordinal != 1
                || source.appearance != 8911
        })
    {
        return false;
    }
    callback.effects.encounter.as_ref().is_some_and(|room| {
        room.minimum_level == 300
            && room.players.len() == 5
            && room.phase.is_none()
            && room.timing.is_none()
            && room
                .monsters
                .iter()
                .map(|monster| monster.creature.as_str())
                .eq([MIMAR, LEFT_CANNON, RIGHT_CANNON, TRAPPED_SOUL, TRAPPED_SOUL])
    })
}

pub const MAIOR_FIGHT: &str = "oteryn:quest-callback/authored-make-believe/maior-fight";
pub const MAIOR: &str = "oteryn:creature.maior_domus";
pub const MAIOR_GUARDIAN: &str = "oteryn:creature.moonsilver_guardian";

/// Only the published inner-sanctum lever may arm Maior's party rules.
pub fn maior_encounter(callback: &Callback) -> bool {
    use super::world_callbacks::{ActorKind, Position, Trigger};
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
            source.position
                != (Position {
                    x: 33679,
                    y: 32686,
                    floor: -15,
                })
                || source.ordinal != 2
                || source.appearance != 8911
        })
    {
        return false;
    }
    callback.effects.encounter.as_ref().is_some_and(|room| {
        room.minimum_level == 300
            && room.players.len() == 5
            && room.phase.is_none()
            && room.timing.is_none()
            && room.monsters.len() == 1
            && room.monsters[0].creature == MAIOR
    })
}

pub const PHOSPHORUS_FIGHT: &str = "oteryn:quest-callback/authored-make-believe/phosphorus-lever";

/// The final trial is admitted only by its native lever and five staging tiles.
pub fn phosphorus_encounter(callback: &Callback) -> bool {
    use super::world_callbacks::{ActorKind, Position, Trigger};
    let lever = Position {
        x: 33679,
        y: 32749,
        floor: -15,
    };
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
            source.position != lever || source.ordinal != 2 || source.appearance != 8911
        })
    {
        return false;
    }
    callback.effects.encounter.as_ref().is_some_and(|room| {
        room.minimum_level == 300
            && room
                .players
                .iter()
                .map(|seat| (seat.from.x, seat.from.y, seat.from.floor))
                .eq([
                    (33679, 32750, -15),
                    (33677, 32751, -15),
                    (33678, 32751, -15),
                    (33680, 32751, -15),
                    (33681, 32751, -15),
                ])
            && room.phase.is_none()
            && room.timing.is_none()
            && room
                .monsters
                .iter()
                .map(|m| m.creature.as_str())
                .eq(
                    std::iter::once("oteryn:creature.phosphorus").chain(std::iter::repeat_n(
                        "oteryn:creature.moonsilver_protector",
                        4,
                    )),
                )
    })
}
