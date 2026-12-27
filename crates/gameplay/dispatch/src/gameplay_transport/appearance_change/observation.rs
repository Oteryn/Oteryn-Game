//! Current owner observations. Visibility supplies the exact player identities to read.
use super::*;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::appearance_change::Observation;
#[path = "observation/house.rs"]
mod house;
#[cfg(test)]
use oteryn_gameplay_dispatch_items::gameplay_transport::appearance_change::observation::{shown_or_base, spell_temporary};
pub use oteryn_gameplay_dispatch_items::gameplay_transport::appearance_change::observation::{ObservationError};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_items::gameplay_transport::appearance_change::observation::with_join_deadline;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_items::gameplay_transport::appearance_change::observation::{APPEARANCE_HOUSE_READ_BUSY, APPEARANCE_PEER_READ};
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::appearance_change::observation::ReadFailure;

pub(in crate::gameplay_transport) async fn observe(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    observer: ExactActorRef,
    session: GameSessionId,
    empty_outfit: bool,
    entities: Vec<wire::EntityRef>,
) -> Option<Observation> {
    oteryn_gameplay_dispatch_items::gameplay_transport::appearance_change::observation::observe(
        &admission.items(),
        observer,
        session,
        empty_outfit,
        entities,
    )
    .await
}

pub(in crate::gameplay_transport) async fn observe_result(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    observer: ExactActorRef,
    session: GameSessionId,
    empty_outfit: bool,
    entities: Vec<wire::EntityRef>,
    periodic: bool,
) -> Result<Observation, ObservationError> {
    oteryn_gameplay_dispatch_items::gameplay_transport::appearance_change::observation::observe_result(&admission.items(), observer, session, empty_outfit, entities, periodic).await
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use crate::content::native_gameplay::test_support::cosmetics_fixture::{
        activated_with_optional_cosmetics, cosmetics_test_packet,
    };
    use crate::spell::Vocation;
    use crate::spell::cast::{CharacterCastFacts, PlayerSpellState};
    use crate::spell::combat_batch::{AvatarState, OwnerCombatChange};
    use oteryn_gameplay_foundation::foundation::condition::ConditionStore;

    fn store_with(
        definition: &oteryn_gameplay_foundation::foundation::condition::ConditionDefinition,
    ) -> Result<ConditionStore<String>, String> {
        use oteryn_gameplay_foundation::foundation::condition::{
            ApplicationFacts, ConditionSourceKind,
        };
        let root = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes([4; 32]);
        let mut store = ConditionStore::default();
        store
            .apply(
                definition,
                Some("rune".to_owned()),
                ConditionSourceKind::SelfUse,
                &[],
                &ApplicationFacts {
                    now: 1,
                    base_speed: 220,
                    mana_shield_capacity: 0,
                    target_reentry_protected: false,
                    source_reentry_protected: false,
                    target_is_player: true,
                    decision_root: &root,
                    occurrence: oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(
                        [5; 16],
                    ),
                },
            )
            .map_err(|error| format!("{error:?}"))?;
        Ok(store)
    }

    #[test]
    fn a_chameleon_shows_any_known_item_and_an_unknown_one_leaves_the_base_look()
    -> Result<(), String> {
        use oteryn_gameplay_domain::domain::condition::ConditionValues;
        use oteryn_gameplay_foundation::foundation::condition::ConditionDefinition;
        let mut world = [0; 16];
        world[6] = 0x70;
        world[8] = 0x80;
        world[15] = 42;
        let world = crate::foundation::WorldId::decode(&world).map_err(|e| format!("{e:?}"))?;
        let mut packet = cosmetics_test_packet();
        packet["authoring"]["document"]["content_revision"] = "content-1".into();
        let packet = serde_json::to_vec(&packet).map_err(|e| e.to_string())?;
        let (controller, _) = activated_with_optional_cosmetics(world, None, Some(&packet));
        let generation = controller.active().ok_or("active generation")?;
        let native = generation.native_gameplay().ok_or("native gameplay")?;
        let content = native.cosmetics().ok_or("cosmetics")?;
        let index = native.item_index().ok_or("Item index")?;
        // Gold coins have no row in the spell appearance registry.
        let known = "oteryn:item.tibia.i3031";
        let registry = native.spell_appearances().ok_or("appearances")?;
        assert!(registry.for_item(known, "definition-r1").is_none());
        let reference = index
            .definition_ref("Item", known, "definition-r1")
            .ok_or("Item reference")?
            .get();
        let rune = |key: &str| {
            ConditionDefinition::new(
                "spell.chameleon",
                0,
                ConditionValues::ItemOutfit {
                    duration_ms: 200_000,
                },
            )
            .and_then(|definition| definition.with_item_appearance(key, "definition-r1", [3; 32]))
            .ok_or("rune condition")
        };
        let shown = store_with(&rune(known)?)?;
        assert_eq!(
            shown_or_base(&shown, 2, content, generation),
            Some(wire::Look::Item {
                definition_ref: reference
            })
        );
        let unknown = store_with(&rune("oteryn:item.tibia.i65000")?)?;
        assert_eq!(shown_or_base(&unknown, 2, content, generation), None);
        Ok(())
    }

    #[test]
    fn a_cast_avatar_shows_its_pinned_outfit_to_observers() -> Result<(), String> {
        let mut world = [0; 16];
        world[6] = 0x70;
        world[8] = 0x80;
        world[15] = 42;
        let world = crate::foundation::WorldId::decode(&world).map_err(|e| format!("{e:?}"))?;
        let mut packet = cosmetics_test_packet();
        packet["authoring"]["document"]["content_revision"] = "content-1".into();
        let packet = serde_json::to_vec(&packet).map_err(|e| e.to_string())?;
        let (controller, _) = activated_with_optional_cosmetics(world, None, Some(&packet));
        let generation = controller.active().ok_or("active generation")?;
        let native = generation.native_gameplay().ok_or("native gameplay")?;
        let content = native.cosmetics().ok_or("cosmetics")?;
        let pinned = native
            .spell_appearances()
            .and_then(|registry| registry.for_look_type(1593))
            .ok_or("pinned Avatar appearance")?
            .selection();

        let mut state = PlayerSpellState::new(
            CharacterCastFacts {
                vocation: Vocation::Knight,
                level: 300,
                magic_level: 10,
                max_health: 1000,
                max_mana: 500,
                max_soul: 100,
            },
            0,
            0,
        )
        .ok_or("cast state")?;
        crate::spell::actor_conditions::apply_combat_change(
            &mut state,
            &OwnerCombatChange::Avatar(AvatarState {
                expires_ms: 15_000,
                outfit_look_type: 1593,
                incoming_reduction_percent: 5,
                critical_chance_percent: 100,
                critical_extra_percentage_points: 15,
            }),
            0,
        )
        .map_err(|e| format!("{e:?}"))?;
        let conditions = state.owned_conditions();
        assert!(
            conditions
                .displayed_temporary_appearance_at(1_000)
                .is_none()
        );

        assert_eq!(
            spell_temporary(conditions, 1_000, content, generation),
            Some(Some(wire::Look::Outfit {
                look_type: 1593,
                colours: pinned.colours,
                addons: pinned.addons,
            }))
        );
        assert_eq!(
            spell_temporary(conditions, 15_000_000, content, generation),
            Some(None)
        );
        Ok(())
    }
}
