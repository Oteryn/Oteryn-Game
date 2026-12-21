use crate::foundation::{CommandRef, ExactActorRef};

#[derive(Debug)]
pub(super) enum Reason {
    NoTarget,
    AttackerUnavailable,
    HiddenTarget,
    DeadAttacker,
    Pacified,
    StairhopCooldown,
    SpellPending,
    WeaponUnavailable,
    SkillUnavailable,
    PositionUnavailable,
    ProjectileLevel,
    Cooldown,
    Cleared(oteryn_gameplay_combat_rules::attack::target::TargetCleared),
    Waiting(oteryn_gameplay_combat_rules::attack::target::SwingWait),
    Ranged(super::super::ranged::ShotRefusal),
}

pub(super) fn report(
    attacker: ExactActorRef,
    target: ExactActorRef,
    command: CommandRef,
    reason: Reason,
) {
    use crate::gameplay_transport::{format_connection_trace, operator_event};
    let reason = match reason {
        Reason::Cleared(detail) => format!("Cleared.{detail:?}"),
        Reason::Waiting(detail) => format!("Waiting.{detail:?}"),
        Reason::Ranged(detail) => format!("Ranged.{detail:?}"),
        reason => format!("{reason:?}"),
    };
    operator_event(&format!(
        "event=auto_attack_swing_skipped command_id={} attacker={} target={} reason={reason}",
        command.command_id().get(),
        format_connection_trace(attacker.placement_identity()),
        format_connection_trace(target.placement_identity()),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foundation::{ChannelId, CommandId, GameSessionId, WorldId};
    use crate::gameplay_transport::format_connection_trace;

    #[test]
    fn swing_skip_reports_the_held_command_and_exact_actor_identities() -> Result<(), &'static str>
    {
        let uuid = |tag| {
            let mut id = [tag; 16];
            id[6] = 0x70;
            id[8] = 0x80;
            id
        };
        let world = WorldId::decode(&uuid(0x20)).map_err(|_| "world")?;
        let channel = ChannelId::decode(&uuid(0x21)).map_err(|_| "channel")?;
        let attacker = ExactActorRef::transport_fixture(world, channel);
        let mut target = attacker;
        target.0.actor_local_generation.0 += 1;
        let session = GameSessionId::decode(&uuid(0x22)).map_err(|_| "session")?;
        let command = CommandRef::new(session, CommandId::new(37).map_err(|_| "command")?);
        let lines = oteryn_error_codes::capture(|| {
            report(attacker, target, command, Reason::SpellPending);
        });
        assert_eq!(lines.len(), 1);
        let line = &lines[0];
        assert!(line.contains("event=auto_attack_swing_skipped"));
        assert!(line.contains("command_id=37"));
        assert!(line.contains("reason=SpellPending"));
        assert!(line.contains(&format!(
            "attacker={}",
            format_connection_trace(attacker.placement_identity())
        )));
        assert!(line.contains(&format!(
            "target={}",
            format_connection_trace(target.placement_identity())
        )));
        Ok(())
    }
}
