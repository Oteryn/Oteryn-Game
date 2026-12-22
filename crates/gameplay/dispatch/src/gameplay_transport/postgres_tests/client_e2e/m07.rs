use super::super::{
    kill_reward_e2e_fixtures::scenario_thread::{LARGE_STACK_BYTES, run_async_with_stack},
    vertical_move_fixtures,
};
use super::TestResult;
use super::support::{self, runtime::world_interaction as interaction};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
};
use oteryn_protocol_oteryn::{item_view, logout, world_interaction, world_map, world_object, world_spatial_entities};
use oteryn_session::{ActorPosition, SessionError};
use std::time::Duration;

#[test]
fn client_e2e_m07_rope_spot_ascent() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async_with_stack(LARGE_STACK_BYTES, async |admin| {
        vertical_move_fixtures::rope_client_scenario(admin, async |h, owner, mut admitted, _| {
            Some(
                async {
                    admitted.first_entry = FirstEntryOutcome::Positioned;
                    let fence =
                        super::super::death_ml_loss_composed_fixtures::current_fence(
                            owner,
                            admitted.game_session_id,
                        )
                        .await?;
                    admitted.item_fence = Some(fence.item_fence());
                    assert!(owner.track_restored(
                        admitted.game_session_id,
                        admitted.runtime_actor.ok_or("rope actor")?,
                        &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
                        fence,
                    ));
                    let supported = [
                        item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
                        world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
                        world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
                        world_object::CAPABILITY_ITEM_USE_V1,
                        world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
                        logout::CAPABILITY_LOGOUT_V1,
                        item_view::CAPABILITY_ITEM_APPEARANCE_V1,
                    ];
                    admitted.continuity.selected_capabilities =
                        SelectedCapabilities::select(owner.offered_capabilities(), &supported)
                            .ok_or("rope capabilities")?;
                    assert_eq!(
                        admitted.continuity.selected_capabilities.as_slice(),
                        &supported
                    );
                    support::with_step_peer(owner, admitted, async |mut session| {
                        let before = session.world_spatial().actor_position;
                        let map = session.world_map_snapshot().ok_or("rope map")?;
                        let spot = oteryn_world_bundle::bundle::placement_key(-8, 10, 10, 0)
                            .ok_or("rope spot placement")?;
                        let mut placement = map.header.bundle_digest.to_vec();
                        placement.extend(spot.to_be_bytes());
                        let mut command = interaction::Command {
                            target: interaction::Target::Object(
                                interaction::world_object::WorldObjectTarget {
                                    placement,
                                    expected_revision: 0,
                                },
                            ),
                            action: interaction::Action::Use,
                            selection: Some(interaction::Selection {
                                position: ActorPosition {
                                    x: 10,
                                    y: 10,
                                    floor: 8,
                                },
                                binding: Some((
                                    map.header.content_generation,
                                    map.header.bundle_digest,
                                    map.header.reset_epoch,
                                )),
                            }),
                        };
                        assert_eq!(
                            interaction::send(&mut session, &command).await?,
                            "Use: nothing to use here"
                        );
                        assert_eq!(session.world_spatial().actor_position, before);

                        command.action = interaction::Action::UseOn(
                            support::carried_handle_by_appearance(&session, 3003)?,
                        );
                        assert_eq!(
                            interaction::send(&mut session, &command).await?,
                            "Use with: completed"
                        );
                        tokio::time::timeout(Duration::from_secs(20), async {
                            while session.world_spatial().actor_position == before {
                                session.wait_for_events(Duration::from_secs(20)).await?;
                            }
                            Ok::<_, SessionError>(())
                        })
                        .await??;
                        assert_eq!(
                            session.world_spatial().actor_position,
                            ActorPosition {
                                x: 10,
                                y: 11,
                                floor: 7
                            }
                        );
                        support::logout_position(h, &mut session, (10, 11, 7)).await
                    })
                    .await
                }
                .await,
            )
        })
        .await
    })
}
