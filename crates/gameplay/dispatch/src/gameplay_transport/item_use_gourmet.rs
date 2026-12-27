//! Closed gourmet actions composed with the existing native USE, condition and
//! vitals owners. A House observation proves actual named custody; its origin
//! Channel is never substituted for the admitted inventory fence.
use super::*;
use crate::foundation::RuntimeScopeRefV1;
#[cfg(test)]
use crate::spell::actor_conditions::stage_gourmet_food;
#[path = "item_use_gourmet/recovery.rs"]
pub(in crate::gameplay_transport) mod recovery;
pub(in crate::gameplay_transport) use recovery::restore_house;
#[path = "item_use_gourmet/pending.rs"]
pub(in crate::gameplay_transport) mod pending;
#[cfg(test)]
pub(in crate::gameplay_transport) use pending::PendingUse;
pub(in crate::gameplay_transport) use pending::resolve;
use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::gourmet::current;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::gourmet::{remember};

#[cfg(test)]
pub(super) async fn use_gourmet(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    source: &UseSource,
) -> Option<Result<UseDisposition, UseDisposition>> {
    oteryn_gameplay_dispatch_items::gameplay_transport::item_use::gourmet::use_gourmet(
        &owner.items(),
        actor,
        command,
        source,
    )
    .await
}

pub(in crate::gameplay_transport) async fn checkpoint(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    force: bool,
) -> bool {
    oteryn_gameplay_dispatch_items::gameplay_transport::item_use::gourmet::checkpoint(
        &owner.items(),
        actor,
        session,
        force,
    )
    .await
}

pub(in crate::gameplay_transport) async fn checkpoint_for_house_transport(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
) -> bool {
    oteryn_gameplay_dispatch_items::gameplay_transport::item_use::gourmet::checkpoint_for_house_transport(&owner.items(), actor, fence).await
}

pub(in crate::gameplay_transport) async fn checkpoint_at_actor_end(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
) -> bool {
    oteryn_gameplay_dispatch_items::gameplay_transport::item_use::gourmet::checkpoint_at_actor_end(
        &owner.items(),
        actor,
        session,
    )
    .await
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    #[test]
    fn fishing_food_reaches_the_actual_live_skill_and_catch_consumer() {
        let mut actor = crate::spell::cast::PlayerSpellState::new(
            CharacterCastFacts {
                vocation: crate::spell::Vocation::Knight,
                level: 8,
                magic_level: 10,
                max_health: 185,
                max_mana: 90,
                max_soul: 100,
            },
            0,
            0,
        )
        .unwrap();
        let build = crate::durability::character_build::DurableBuildState::new(
            "knight",
            (10, 0),
            [(10, 0); 7],
        )
        .unwrap();
        actor.load_owned_build(&build).unwrap();
        let next = stage_gourmet_food(&actor, 29413, 0).unwrap();
        let original = u16::try_from(actor.live_skill(6, 0).unwrap()).unwrap();
        let boosted = u16::try_from(next.live_skill(6, 0).unwrap()).unwrap();
        assert_eq!((original, boosted), (10, 40));
        assert!((1..=100_000).any(
            |roll| oteryn_gameplay_items::fishing::catches(boosted, roll)
                && !oteryn_gameplay_items::fishing::catches(original, roll)
        ));
        assert_eq!(next.live_skill(6, 3_600_000_000), Some(10));
    }

    #[test]
    fn chilli_food_changes_native_step_duration_then_expires() {
        let actor = crate::spell::cast::PlayerSpellState::new(
            CharacterCastFacts {
                vocation: crate::spell::Vocation::Knight,
                level: 8,
                magic_level: 10,
                max_health: 185,
                max_mana: 90,
                max_soul: 100,
            },
            0,
            0,
        )
        .unwrap();
        let next = stage_gourmet_food(&actor, 29412, 0).unwrap();
        let speed =
            |state, now| crate::spell::actor_conditions::movement_speed_with(state, now, 0, 0);
        let base = speed(&actor, 0);
        let boosted = speed(&next, 0);
        assert_eq!(boosted, base + 80);
        let cell = crate::content::LogicalCell {
            x: 100,
            y: 100,
            z: 7,
        };
        let duration = |speed| {
            crate::movement::speed::player_step_duration(
                &crate::movement::speed::EngineeringGroundSpeed,
                cell,
                speed,
            )
            .unwrap()
        };
        assert!(duration(boosted) < duration(base));
        assert_eq!(speed(&next, 3_600_000_000), base);
        assert_eq!(duration(speed(&next, 3_600_000_000)), duration(base));
    }
}
