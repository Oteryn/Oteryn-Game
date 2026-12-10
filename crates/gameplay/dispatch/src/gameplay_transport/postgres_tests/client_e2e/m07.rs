use super::super::vertical_move_fixtures;
use super::TestResult;
use super::support::{self, runtime::world_interaction as interaction};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
};
use oteryn_session::ActorPosition;

#[test]
fn client_e2e_m07_rope_spot_ascent() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        vertical_move_fixtures::rope_client_scenario(admin, async |h, owner, mut admitted, _| {
            Some(
                async {
                    admitted.first_entry = FirstEntryOutcome::Positioned;
                    admitted.item_fence = Some(
                        super::super::death_ml_loss_composed_fixtures::current_fence(
                            owner,
                            admitted.game_session_id,
                        )
                        .await?
                        .item_fence(),
                    );
                    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                        owner.offered_capabilities(),
                        &[4, 6, 11, 15, 18, 21],
                    )
                    .ok_or("rope capabilities")?;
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
                        session
                            .service_liveness(std::time::Duration::from_millis(50))
                            .await?;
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
