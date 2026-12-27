//! Death effects for exact actors from one admitted quest encounter.
#[cfg(test)]
#[allow(unused_imports)]
use super::{ChannelRuntimeV1, GameSessionId, MovementLocalPosition};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_entities::OwnerDamageCommand;

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::room_deaths::RoomDeaths;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::room_deaths::local;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foundation::{ChannelId, NodeId, WorldId};
    use std::error::Error;

    fn id(value: u8) -> [u8; 16] {
        [value, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, value]
    }

    #[test]
    fn q115_feaster_link_requires_the_exact_projected_death_and_replays_once()
    -> Result<(), Box<dyn Error>> {
        let debug = |error| format!("{error:?}");
        let callback = oteryn_gameplay_quests::quest::world_callbacks::load()?
            .into_iter()
            .find(|row| row.key == "oteryn:quest-callback/q115-feaster-unwelcome")
            .ok_or("Unwelcome callback")?;
        let encounter = callback
            .effects
            .encounter
            .as_ref()
            .ok_or("Unwelcome encounter")?;
        let world = WorldId::decode(&id(1)).map_err(|error| format!("{error:?}"))?;
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../content/spells.manifest.json");
        let native =
            oteryn_gameplay_content::content::native_gameplay::callback_native_policy_fixture_at(
                &path,
            )
            .map_err(|error| format!("{error:?}"))?;
        let pin = crate::content::channel_content_pin::ChannelContentPin::from_activation(
            world,
            1,
            native.source_digest(),
            [4; 32],
            [5; 32],
            [6; 32],
            (100, 100, 7),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            ChannelId::decode(&id(2)).map_err(|error| format!("{error:?}"))?,
            NodeId::decode(&id(3)).map_err(|error| format!("{error:?}"))?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            16,
            pin,
        )
        .map_err(debug)?;
        runtime
            .install_companion_policies(native.policies().clone())
            .map_err(debug)?;
        let boss = &encounter.monsters[0];
        let worm = &encounter.monsters[1];
        let health = runtime
            .companion_policy(&boss.creature)
            .map_err(debug)?
            .maximum_health;
        let boss_at = local(boss.position);
        let outside_attempt = MovementLocalPosition {
            x: boss_at.x - 1,
            ..boss_at
        };
        let bosses = runtime
            .commit_quest_creature_spawn(&[
                (&boss.creature, health, boss_at),
                (&boss.creature, health, outside_attempt),
            ])
            .map_err(debug)?;
        let session = GameSessionId::decode(&id(4)).map_err(|error| format!("{error:?}"))?;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let player = runtime.commit_fresh_session(reservation).map_err(debug)?;
        let mut room = RoomDeaths::bind(
            &runtime,
            &callback.key,
            encounter,
            &bosses[..1],
            &[(player, session)],
            0,
        )
        .map_err(debug)?;
        let due = u64::from(encounter.delayed_link_ms().ok_or("link delay")?) * 1_000;
        room.spawn_due(&mut runtime, due - 1, |_, _| true)
            .map_err(debug)?;
        assert!(room.link.as_ref().and_then(|link| link.actor).is_none());
        room.spawn_due(&mut runtime, due, |_, _| true)
            .map_err(debug)?;
        let actor = room
            .link
            .as_ref()
            .and_then(|link| link.actor)
            .ok_or("delayed Brother Worm")?;
        assert!(room.projected_death(&mut runtime, actor, due).is_err());
        let health = runtime
            .companion_policy(&worm.creature)
            .map_err(debug)?
            .maximum_health;
        runtime
            .borrow_exact_actor_commit_at_us(due)
            .commit_damage(
                actor,
                OwnerDamageCommand {
                    target: worm.creature.as_bytes(),
                    occurrence: b"q115-worm",
                    // An unattributed commit binds as `occurrence\0...` (damage_ledger).
                    binding: b"q115-worm\0death",
                    damage: health,
                },
            )
            .map_err(debug)?;
        assert!(room.projected_death(&mut runtime, actor, due).is_err());
        let mut owner = runtime.borrow_combat_death();
        let death = owner.committed_lethal_receipt(actor).map_err(debug)?;
        owner.project_committed_lethal(death).map_err(debug)?;
        assert!(
            room.projected_death(&mut runtime, actor, due)
                .map_err(debug)?
        );
        assert_eq!(
            room.apply_linked_death(&mut runtime, due).map_err(debug)?,
            Some(bosses[0])
        );
        assert_eq!(
            room.apply_linked_death(&mut runtime, due).map_err(debug)?,
            None
        );
        assert!(runtime.contains_live_creature(bosses[1]));
        Ok(())
    }
}
