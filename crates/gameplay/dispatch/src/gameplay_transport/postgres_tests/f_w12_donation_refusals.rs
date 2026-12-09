use super::antidup::totals;
use super::cyclopedia_fixtures::support;
use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition, NodeId};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::guild_intent::GuildReply;
use oteryn_protocol_oteryn::{CommandStatus, cyclopedia as wire};

#[test]
fn invalid_outside_stale_and_overflowing_donations_preserve_durable_value() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("f_w12_donation_refusals", scenario)
}

fn donation(amount: u32) -> [u8; 9] {
    let mut payload = [4, 1, 0, 0, 0, 0, 0, 0, 0];
    payload[5..].copy_from_slice(&amount.to_le_bytes());
    payload
}

async fn pool(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT pool FROM game_world_cyclopedia WHERE area_id=1")
            .fetch_one(&h.pool)
            .await?,
    )
}

fn scenario() -> TestResult {
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "f_w12_donation_refusals", true, false)
            .await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, activation_pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let generation = controller.active().ok_or("active generation")?;
        let world = support::world(&deps, generation)?;
        let cells = world
            .movement_cells(activation_pin.qualified_room().movement_cells())
            .map_err(debug)?;
        support::seed(&h, world.base().digest()).await?;
        // Map-only seed digests are replaced by the actual runtime's artifacts for STEP.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE game_world_reset_epochs SET server_digest=$1,client_digest=$2,frame_digest=$3",
        )
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(activation_pin.frame_binding().digest().as_slice())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        let combat_room = activation_pin
            .qualified_room()
            .bundle_view(
                cells.clone(),
                activation_pin.frame_binding().digest(),
                world.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: 1,
                    y: 0,
                    floor: 7,
                },
            )
            .ok_or("Cyclopedia combat room")?;
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            activation_pin.frame_binding().digest(),
            world.map_revision_digest(),
            (1, 0, 7),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            NodeId::decode(&super::fixture::id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            4,
            pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&h, &authority);
        owner.movement_cells = (&cells).into();
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&combat_room));
        owner.active_generation = Some(generation);
        deps.initialize(&owner).await;
        assert!(
            owner.cyclopedia_available(),
            "authored area must be admitted"
        );
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?
                .0;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        let offers = crate::gameplay_transport::cyclopedia::offered(
            owner.offered_capabilities(),
            owner.cyclopedia_available(),
        );
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(&offers, &[4, 6, 57]).ok_or("capability selection")?;

        let (status, _) = support::exchange(
            &owner,
            &mut admitted,
            1,
            wire::COMMAND_TYPE_CYCLOPEDIA_QUERY,
            &[],
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        let original = totals(&h.pool).await?;
        assert_eq!(pool(&h).await?, 0);
        for amount in [0, 10_000_001, u32::MAX] {
            let command = admitted.continuity.next_command_id;
            let refused = support::exchange(
                &owner,
                &mut admitted,
                command,
                wire::COMMAND_TYPE_CYCLOPEDIA_INTENT,
                &donation(amount),
            )
            .await?;
            assert_eq!(
                refused,
                (CommandStatus::Rejected, vec![]),
                "amount {amount}"
            );
            assert_eq!(totals(&h.pool).await?, original);
            assert_eq!(pool(&h).await?, 0);
        }

        // The fixture's row 8 has walkable tiles outside the admitted area mask.
        for destination in [8, 0] {
            {
                let mut runtime = owner.runtime.lock().await;
                let mut movement = runtime.borrow_movement_position();
                let mut position = movement.read(deps.actor).map_err(debug)?;
                let target = MovementLocalPosition {
                    x: 20,
                    y: destination,
                    floor: 7,
                };
                while position.position() != target {
                    let at = position.position();
                    let next = if at.x != target.x {
                        MovementLocalPosition {
                            x: at.x + (target.x - at.x).signum(),
                            ..at
                        }
                    } else {
                        MovementLocalPosition {
                            y: at.y + (target.y - at.y).signum(),
                            ..at
                        }
                    };
                    position = movement.commit_cardinal(position, next).map_err(debug)?;
                }
            }
            if destination == 8 {
                let command = admitted.continuity.next_command_id;
                let refused = support::exchange(
                    &owner,
                    &mut admitted,
                    command,
                    wire::COMMAND_TYPE_CYCLOPEDIA_INTENT,
                    &donation(15),
                )
                .await?;
                assert_eq!(refused, (CommandStatus::Rejected, vec![]), "outside area");
                assert_eq!(totals(&h.pool).await?, original);
                assert_eq!(pool(&h).await?, 0);
            }
        }

        // Seed an already selected epoch so the next valid fee would overflow the pool.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE game_world_cyclopedia SET pool=$1 WHERE area_id=1")
            .bind(i64::MAX)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        assert!(
            matches!(
                owner
                    .cyclopedia_command(
                        admitted,
                        admitted.continuity.next_command_id,
                        wire::COMMAND_TYPE_CYCLOPEDIA_INTENT,
                        &donation(15)
                    )
                    .await,
                GuildReply::Unavailable
            ),
            "overflow must never acknowledge a fee"
        );
        assert_eq!(totals(&h.pool).await?, original);
        assert_eq!(pool(&h).await?, i64::MAX);

        sqlx::query("INSERT INTO game_world_reset_epochs SELECT world_id,1,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month FROM game_world_reset_epochs WHERE reset_epoch=0").execute(&h.pool).await?;
        sqlx::query("UPDATE game_world_reset_active SET reset_epoch=1")
            .execute(&h.pool)
            .await?;
        let command = admitted.continuity.next_command_id;
        let refused = support::exchange(
            &owner,
            &mut admitted,
            command,
            wire::COMMAND_TYPE_CYCLOPEDIA_INTENT,
            &donation(15),
        )
        .await?;
        assert_eq!(refused, (CommandStatus::Rejected, vec![]), "stale epoch");
        assert_eq!(totals(&h.pool).await?, original);
        assert_eq!(pool(&h).await?, i64::MAX);
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM game_item_fee_burns WHERE cause_kind=4"
            )
            .fetch_one(&h.pool)
            .await?,
            0
        );
        eprintln!(
            "POSTGRES_CASE_COMPLETED invalid_outside_stale_and_overflowing_donations_preserve_durable_value"
        );
        Ok(())
    })
}
