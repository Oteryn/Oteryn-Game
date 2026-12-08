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
