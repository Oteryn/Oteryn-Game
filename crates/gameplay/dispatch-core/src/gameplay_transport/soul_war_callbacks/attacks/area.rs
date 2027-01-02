//! Core part of `gameplay_transport::soul_war_callbacks::attacks::area`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

#[derive(Clone, Copy, Debug)]
pub struct Geometry {
    pub caster: MovementLocalPosition,
    pub target: MovementLocalPosition,
}

#[derive(Debug)]
pub struct Target {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub at: MovementLocalPosition,
    pub blue_ground: bool,
}

#[derive(Debug)]
pub struct Tile {
    pub at: MovementLocalPosition,
    pub heal: Option<u32>,
}

/// Private construction joins the actual native proposal with the current Map
/// transaction and captured top-Player cohort. This is not a fresh cast port.
#[derive(Debug)]
pub struct PreparedSoulWarArea {
    pub binding: AttackOwnerBinding,
    pub stamp: crate::foundation::RuntimeWorkStamp,
    pub kind: Kind,
    pub occurrence: String,
    pub targets: Vec<Target>,
    pub tiles: Vec<Tile>,
    pub tile_cursor: usize,
    pub target_cursor: usize,
}

impl PreparedSoulWarArea {
    pub fn current(&self, runtime: &ChannelRuntimeV1, native: &NativeGameplayState) -> bool {
        self.binding == binding(runtime)
            && native.source_digest() == runtime.content_pin().server_artifact_digest()
            && runtime
                .owner_fence()
                .is_ok_and(|fence| fence.accepts_stamp(self.stamp))
    }

    pub(in crate::gameplay_transport) fn permits_blue_target(
        &self,
        runtime: &ChannelRuntimeV1,
        native: &NativeGameplayState,
        target: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.kind == Kind::MegalomaniaBlue
            && self.current(runtime, native)
            && self.targets.iter().any(|captured| {
                captured.actor == target && captured.session == session && captured.blue_ground
            })
            && runtime.player_control_facts(target, session).is_ok()
    }
}
