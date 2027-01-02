//! Ctrl+R mounts, and after the server's answer the same keys dismount.
use super::{
    gestures::{actor, sent_at_once},
    *,
};
use oteryn_input_actions::{Modifier, Modifiers};
use oteryn_session::{
    EntityKind, WorldSpatialEntity,
    actor_motion::{ActorMotion, encode_mount},
};

const R: u16 = 21;
/// Any mount look: the player rides when it is not zero.
const MOUNT: u32 = 139;

fn own(mount_look_type: u32) -> WorldSpatialEntity {
    WorldSpatialEntity {
        motion: Some(ActorMotion {
            mount_look_type,
            ..ActorMotion::default()
        }),
        ..actor(EntityKind::Player, 100, 100)
    }
}

/// Presses and releases Ctrl+R and returns the ride requests of it.
fn ctrl_r(f: &mut Fixture) -> Result<Vec<Vec<u8>>, Box<dyn std::error::Error>> {
    for pressed in [true, false] {
        press_key(
            f,
            chord(R, Modifiers::one(Modifier::Control), pressed, false),
        )?;
    }
    sent_at_once(f)
        .into_iter()
        .map(|command| match command {
            PlayCommand::Feature(command) if (command.capability, command.kind) == (502, 6242) => {
                Ok(command.payload)
            }
            other => Err(format!("not a ride request: {other:?}").into()),
        })
        .collect()
}

#[test]
fn ctrl_r_mounts_and_after_the_answer_dismounts() -> TestResult {
    let mut f = fixture_with(1., false, false, |outbox, _, _| {
        outbox.bevy_mount_test_actor(own(0));
        Ok(())
    })?;
    assert_eq!(ctrl_r(&mut f)?, [encode_mount(true)]);
    assert!(
        ctrl_r(&mut f)?.is_empty(),
        "the first request has no answer yet"
    );
    f.outbox.bevy_mount_answered(own(MOUNT));
    assert_eq!(ctrl_r(&mut f)?, [encode_mount(false)]);
    f.outbox.bevy_mount_answered(own(0));
    assert_eq!(ctrl_r(&mut f)?, [encode_mount(true)]);
    Ok(())
}
