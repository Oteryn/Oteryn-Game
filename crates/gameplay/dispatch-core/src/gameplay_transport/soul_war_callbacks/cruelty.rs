//! Core part of `gameplay_transport::soul_war_callbacks::cruelty`, moved unchanged from `oteryn-gameplay-dispatch`.

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrueltyRules<'a> {
    pub boss: &'a str,
    pub boss_spawn: (i32, i32, i16),
    pub eye_spawn: (i32, i32, i16),
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static CRUELTY_RULES: std::sync::LazyLock<CrueltyRules<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/encounters/soul-war-cruelty.json"
        ))
        .expect("invalid soul-war-cruelty content")
    });

#[test]
fn loads_cruelty_rules() {
    assert!(CRUELTY_RULES.boss_spawn != CRUELTY_RULES.eye_spawn);
}

pub mod maw;

use super::Digest;
use super::*;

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
            || source_actor(runtime, native, boss).as_deref() != Some(CRUELTY_RULES.boss)
            || runtime.content_pin().frame_binding_digest() != room.frame_binding().digest()
            || runtime.map_revision_digest() != room.map_revision_digest()
            || runtime
                .read_actor_position(boss)
                .map_err(|_| ())?
                .position()
                != (MovementLocalPosition {
                    x: CRUELTY_RULES.boss_spawn.0,
                    y: CRUELTY_RULES.boss_spawn.1,
                    floor: CRUELTY_RULES.boss_spawn.2,
                })
        {
            return Err(());
        }
        // BossLever.lua228–229: extended=true, force=true. The requested real
        // source tile exists even when occupied; no free-cell admission is added.
        let at = MovementLocalPosition {
            x: CRUELTY_RULES.eye_spawn.0,
            y: CRUELTY_RULES.eye_spawn.1,
            floor: CRUELTY_RULES.eye_spawn.2,
        };
        let eye = runtime
            .spawn_soul_war_child(boss, SOUL_ROOMS.eye, at, |_, at| {
                super::super::soul_war_scene::current_ground(room, at).map(|_| true)
            })
            .map_err(|_| ())?;
        if source_actor(runtime, native, eye).as_deref() != Some(SOUL_ROOMS.eye) {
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
