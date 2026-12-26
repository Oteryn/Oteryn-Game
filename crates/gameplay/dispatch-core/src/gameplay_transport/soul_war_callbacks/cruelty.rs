//! Core part of `gameplay_transport::soul_war_callbacks::cruelty`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod maw;

use super::Digest;
use super::*;

pub const BOSS: &str = "oteryn:creature.goshnar_s_cruelty";

pub const EYE: &str = "oteryn:creature.a_greedy_eye";

#[derive(Debug)]
pub struct CrueltyCallbacks {
    pub boss: ExactActorRef,
    pub eye: ExactActorRef,
    pub content: [u8; 32],
    pub last: Option<ThinkOccurrence>,
    pub disappeared: bool,
}

impl CrueltyCallbacks {
    pub(super) fn initialize(
        runtime: &mut ChannelRuntimeV1,
        native: &NativeGameplayState,
        room: &QualifiedNativeEntryRoom,
        boss: ExactActorRef,
    ) -> Result<Self, ()> {
        use crate::content::bosses::activity_template::PinnedActivitySourceRoom as Role;
        if room.pinned_activity_source_room() != Some(Role::GoshnarsCruelty)
            || !qualifies_source(runtime, native)
            || source_actor(runtime, native, boss).as_deref() != Some(BOSS)
            || runtime.content_pin().frame_binding_digest() != room.frame_binding().digest()
            || runtime.map_revision_digest() != room.map_revision_digest()
            || runtime
                .read_actor_position(boss)
                .map_err(|_| ())?
                .position()
                != (MovementLocalPosition {
                    x: 33856,
                    y: 31866,
                    floor: 7,
                })
        {
            return Err(());
        }
        // BossLever.lua228–229: extended=true, force=true. The requested real
        // source tile exists even when occupied; no free-cell admission is added.
        let at = MovementLocalPosition {
            x: 33856,
            y: 31858,
            floor: 7,
        };
        let eye = runtime
            .spawn_soul_war_child(boss, EYE, at, |_, at| {
                super::super::soul_war_scene::current_ground(room, at).map(|_| true)
            })
            .map_err(|_| ())?;
        if source_actor(runtime, native, eye).as_deref() != Some(EYE) {
            return Err(());
        }
        Ok(Self {
            boss,
            eye,
            content: native.source_digest(),
            last: None,
            disappeared: false,
        })
    }
}
