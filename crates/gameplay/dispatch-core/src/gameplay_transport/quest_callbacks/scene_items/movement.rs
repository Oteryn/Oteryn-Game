//! Core part of `gameplay_transport::quest_callbacks::scene_items::movement`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

#[derive(Clone, Copy)]
pub struct GroundSceneArrival {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub fence: crate::durability::character_progression::CurrentCharacterGameplayFence,
    pub entered: MovementPositionSnapshot,
    pub frame: [u8; 32],
    pub destination: Position,
    pub scripted_teleport: bool,
    pub effect: Option<u16>,
    pub optional_pvp: Option<bool>,
}
