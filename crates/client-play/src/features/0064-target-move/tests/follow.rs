//! What the player is told about a refused follow, and how the follow key ends one.
use super::*;

#[cfg(bevy_shell)]
#[test]
fn a_refused_follow_tells_the_player_why() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::server_mechanic::{ServerMechanicCommand, ServerMechanicResponse};
    use oteryn_session::target_move::{TargetMoveIntent, encode_target_move_intent};
    let (link, _commands, outbox) = play_channel();
    let follow = TargetMoveIntent::Follow(EntityRef {
        identity: [3; 16],
        generation: 7,
    });
    for (intent, payload, expected) in [
        (follow, &[8, 1][..], None),
        (follow, &[8, 2], Some("There is no way.")),
        (follow, &[8, 3], Some("Movement refused")),
        // The reference client says nothing about these.
        (TargetMoveIntent::Stop, &[8, 3], None),
    ] {
        outbox.target_move_result(
            &ServerMechanicCommand {
                capability: 64,
                command_type: 81,
                payload: encode_target_move_intent(intent).map_err(|error| format!("{error:?}"))?,
            },
            &ServerMechanicResponse {
                command_id: 1,
                status: CommandStatus::Accepted,
                server_sequence: 1,
                payload: payload.to_vec(),
            },
        );
        let shown = link.take_window_notices().pop_back();
        assert_eq!(shown.as_ref().map(|notice| notice.text.as_str()), expected);
    }
    Ok(())
}

#[test]
fn the_follow_key_ends_the_following_of_the_same_creature() -> Result<(), Box<dyn std::error::Error>>
{
    use oteryn_session::target_move::{TargetMoveIntent, decode_target_move_intent};
    let mut other = own_stepping(101, 0);
    other.entity.identity = [3; 16];
    let followed_one = other.entity;
    let mut view = view()?.with_entities(vec![other])?;
    view.click(TileCoord::new(101, 200))?;
    view.inputs.clear();
    let (link, mut commands, outbox) = play_channel();
    outbox.target_move_initialize(true);
    enable_combat(&link);
    let key = NormalizedInputEvent::Key {
        code: KeyCode::new(9)?,
        modifiers: Modifiers::one(Modifier::Control),
        state: ButtonState::Pressed,
        repeat: false,
    };
    for (followed, expected) in [
        (None, TargetMoveIntent::Follow(followed_one)),
        (Some(followed_one), TargetMoveIntent::Stop),
    ] {
        view.combat_target.follow = followed;
        assert!(view.target_move_input(&link, std::slice::from_ref(&key)));
        let crate::combat_input::PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
            return Err("the follow key sent no movement".into());
        };
        assert_eq!(decode_target_move_intent(&command.payload), Ok(expected));
        assert!(commands.try_recv().is_err(), "the attack goes on");
    }
    Ok(())
}

#[test]
fn an_attack_ends_the_following_that_the_server_ends_with_it() {
    let (link, _commands, _) = play_channel();
    enable_combat(&link);
    let followed = EntityRef {
        identity: [3; 16],
        generation: 7,
    };
    for attack in [true, false] {
        crate::play::mailbox::lock(&link.mailbox)
            .actor_live_state
            .follow = Some(Ok(Some(followed)));
        link.request_combat(if attack {
            crate::combat_input::CombatCommand::Attack(EntityRef {
                identity: [4; 16],
                generation: 1,
            })
        } else {
            crate::combat_input::CombatCommand::Modes(oteryn_session::FightModes::DEFAULT)
        });
        assert_eq!(
            crate::play::mailbox::lock(&link.mailbox)
                .actor_live_state
                .follow_target(),
            (!attack).then_some(followed)
        );
    }
}
