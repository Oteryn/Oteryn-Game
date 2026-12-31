//! Ordinary server answers that must not end the session of the shipped client.
use super::*;
use crate::combat_input::CombatCommand;
use oteryn_client_runtime::world_interaction::{Action, Command, Target};
use wire::{attack, world_object};

struct Peer {
    stream: DuplexStream,
    sequence: u64,
    combat_revision: u64,
}

impl Peer {
    async fn request(&mut self, kind: u32) -> Result<u64, WireError> {
        let frame = tokio::time::timeout(
            Duration::from_secs(20),
            oteryn_session::read_frame(&mut self.stream),
        )
        .await??;
        let request = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(request.command_type, kind, "next wire command");
        Ok(request.command_id)
    }

    async fn reply(
        &mut self,
        id: u64,
        status: CommandStatus,
        payload: &[u8],
    ) -> Result<(), WireError> {
        self.sequence += 1;
        let frame = wire::encode_command_result(1, self.sequence, id, status, payload)?;
        oteryn_session::write_frame(&mut self.stream, &frame).await?;
        Ok(())
    }

    async fn combat(&mut self, target: Option<EntityRef>) -> Result<(), WireError> {
        self.sequence += 1;
        let payload = attack::encode_actor_combat_state(&attack::ActorCombatState {
            target,
            modes: attack::FightModes::DEFAULT,
            in_fight: true,
        })
        .map_err(SessionError::Attack)?;
        let frame = wire::encode_state_delta(
            1,
            self.sequence,
            attack::STATE_DOMAIN_ACTOR_COMBAT_STATE,
            self.combat_revision,
            self.combat_revision + 1,
            attack::DELTA_TYPE_ACTOR_COMBAT_STATE_V1,
            &payload,
        )?;
        self.combat_revision += 1;
        oteryn_session::write_frame(&mut self.stream, &frame).await?;
        Ok(())
    }
}

async fn start(caps: &[u32]) -> Result<(PlayLink, Peer), WireError> {
    let (session, stream) = wire_admission(1, caps, None).await?;
    let (link, commands, outbox) = play_channel();
    tokio::spawn(run_session(session?, commands, outbox));
    Ok((
        link,
        Peer {
            stream,
            sequence: 40,
            combat_revision: 1,
        },
    ))
}

fn ended(link: &PlayLink) -> bool {
    std::iter::from_fn(|| link.poll()).any(|event| matches!(event, PlayEvent::Ended(_)))
}

/// The server keeps one whole combat state, so a target that dies at once is announced
/// together with its removal, as a removal only, or not at all.
#[test]
fn an_attack_on_a_creature_that_dies_at_once_keeps_the_session() -> Result<(), WireError> {
    wire_test(async {
        let own = EntityRef {
            identity: crate::play::feature_0011_world_interaction::protocol::use_receipts::identity(
                4,
            ),
            generation: 1,
        };
        let gone = EntityRef {
            identity: [9; 16],
            generation: 3,
        };
        let mut failures = Vec::new();
        let cases: [(&str, EntityRef, &[Option<EntityRef>]); 5] = [
            ("target gone, nothing announced", gone, &[]),
            ("set and cleared", own, &[Some(own), None]),
            ("cleared only", own, &[None]),
            ("announced", own, &[Some(own)]),
            ("visible, never announced", own, &[]),
        ];
        for (name, target, announced) in cases {
            let (link, mut peer) = start(&[6, 17]).await?;
            link.commands
                .send(PlayCommand::Combat(CombatCommand::Attack(target)))?;
            let id = peer
                .request(attack::COMMAND_TYPE_ATTACK_TARGET_INTENT)
                .await?;
            peer.reply(
                id,
                CommandStatus::Accepted,
                &attack::encode_attack_intent_result(AttackIntentDisposition::Ok),
            )
            .await?;
            for target in announced {
                peer.combat(*target).await?;
            }
            // The next command proves that the player still plays.
            link.commands
                .send(PlayCommand::Combat(CombatCommand::Attack(gone)))?;
            if let Err(error) = peer
                .request(attack::COMMAND_TYPE_ATTACK_TARGET_INTENT)
                .await
            {
                failures.push(format!("{name}: {error}"));
            }
            if ended(&link) {
                failures.push(format!("{name}: the session ended"));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        Ok(())
    })
}

#[test]
fn a_busy_answer_to_use_keeps_the_session() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = start(&[4, 6, 15]).await?;
        let rune = || {
            Ok::<_, WireError>(PlayCommand::WorldContext(Command {
                target: Target::Definition(std::num::NonZeroU32::new(3031).ok_or("definition")?),
                action: Action::Use,
                selection: None,
            }))
        };
        link.commands.send(rune()?)?;
        let id = peer.request(world_object::COMMAND_TYPE_USE_INTENT).await?;
        peer.reply(id, CommandStatus::Rejected, wire::COMMAND_BUSY_REFUSAL)
            .await?;
        link.commands.send(rune()?)?;
        let next = peer.request(world_object::COMMAND_TYPE_USE_INTENT).await;
        assert!(!ended(&link), "a busy answer ended the session");
        next?;
        Ok(())
    })
}
