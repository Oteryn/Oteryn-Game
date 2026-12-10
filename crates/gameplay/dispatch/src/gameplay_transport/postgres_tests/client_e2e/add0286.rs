use super::super::fixture::{Harness, debug, id};
use super::super::kill_reward_e2e_fixtures::scenario_thread;
use super::super::{TestResult, loop_monster_fixtures, prepare_current_session};
use super::support;
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
};
use oteryn_client_runtime::WorldSpatialEntity;
use oteryn_protocol_oteryn::world_spatial_entities::EntityKind;

#[test]
fn client_e2e_add0286_visible_player_and_rat_names_are_capability_gated() -> TestResult {
    scenario_thread::run_async(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "client_entity_names", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_loop_monster(world, false);
        let active = controller.active().ok_or("active generation")?;
        let (deps, rat) = loop_monster_fixtures::fixture::dependencies(active, &pin)?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        deps.initialize(&owner).await;
        deps.bind_current_lease(&owner).await?;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let name: String = sqlx::query_scalar(
            "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(name, "Fixture Hero");
        for requested in [&[6, 286][..], &[6][..]] {
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(owner.offered_capabilities(), requested)
                    .ok_or("entity capabilities")?;
            assert_eq!(
                admitted.continuity.selected_capabilities.as_slice(),
                requested
            );
            let named = requested.contains(&286);
            support::play_selected(&owner, admitted, async |session| {
                let entities = session.world_entities().ok_or("visible entities")?;
                for (identity, kind, label) in [
                    (
                        deps.actor.placement_identity(),
                        EntityKind::Player,
                        name.as_str(),
                    ),
                    (rat.placement_identity(), EntityKind::Creature, "Rat"),
                ] {
                    let entity: &WorldSpatialEntity = entities
                        .iter()
                        .find(|entity| entity.entity.identity == identity)
                        .ok_or("visible entity")?;
                    assert_eq!(entity.kind, kind);
                    match entity.display_name {
                        Some(value) => {
                            assert!(named);
                            assert_eq!(value.as_str().map_err(debug)?, label);
                        }
                        None => assert!(!named, "missing name for {label}"),
                    }
                }
                Ok(())
            })
            .await?;
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
