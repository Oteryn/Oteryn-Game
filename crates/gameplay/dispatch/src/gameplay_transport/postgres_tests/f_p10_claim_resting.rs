use super::daily_reward_fixtures::{epoch, results, serve, serve_from};
use super::*;
use crate::content::NativeEntryStart;
use crate::gameplay_transport::actor_spell;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::map::boot::tests::{floor_items, floor_pins, teleport_bundle};
use oteryn_protocol_oteryn::daily_reward as wire;
use std::sync::atomic::Ordering;

#[test]
fn f_p10_wire_claim_walk_and_owner_reload_activate_the_same_resting_tier() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "P10 wire claim thread panicked")??;
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        use crate::foundation::CommandStatus;
        use crate::gameplay_transport::capabilities::{
            PRODUCTION_OFFERED_CAPABILITIES, SelectedCapabilities,
        };
        let h = Harness::create_with_admission_seed(admin, "f_p10_wire", false, false).await?;
        prepare_current_session(&h).await?;
        epoch(&h, 1).await?;
        sqlx::query("INSERT INTO game_character_daily_reward_access (character_id, tokens) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
        let (generation, activation) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let active = generation.active().ok_or("active content")?;
        let room = activation.qualified_room().clone();
        let (bytes, pins) = teleport_bundle();
        let map = crate::map::boot::boot(&bytes, &floor_pins(pins), world, channel, floor_items)
            .map_err(debug)?;
        let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
        let start = NativeEntryStart {
            x: 6,
            y: 1,
            floor: 8,
        };
        let frame = map.frame_binding_digest(world);
        let revision = map.map_revision_digest();
        let pin = ChannelContentPin::from_activation(
            world,
            activation.activation_sequence(),
            active.identity().server_artifact_digest(),
            active.identity().client_artifact_digest(),
            frame,
            revision,
            (start.x, start.y, start.floor),
        );
        let mut deps = Dependencies::with_content(
            pin,
            room.clone(),
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        deps.combat_room = Some(
            room.bundle_view(cells.clone(), frame, revision, start)
                .ok_or("bundle combat view")?,
        );
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        owner
            .states
            .test_owner_time
            .store(1_000_001, Ordering::Relaxed);
        let actor = deps.actor;
        let mut admitted = deps.admitted;
        let session = admitted.game_session_id;
        deps.initialize(&owner).await;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        let current =
            crate::gameplay_transport::character_gameplay_fence::current(&owner, session, false)
                .await
                .ok_or("current fence")?;
        admitted.item_fence = Some(current.item_fence());
        deps.runtime
            .lock()
            .await
            .bind_attacker_lease(
                actor,
                session,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(current.character_id.as_bytes())
                        .map_err(debug)?,
                    current.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let selected = SelectedCapabilities::select(
            &crate::gameplay_transport::daily_reward::offered(
                PRODUCTION_OFFERED_CAPABILITIES,
                owner.daily_reward_available(),
            ),
            &[
                1,
                wire::CAPABILITY_DAILY_REWARD_V2,
                wire::CAPABILITY_DAILY_REWARD_ACCESS_V1,
            ],
        )
        .ok_or("daily capabilities")?;
        admitted.continuity.selected_capabilities = selected;
        {
            let mut runtime = deps.runtime.lock().await;
            assert_eq!(
                actor_spell::qualified_protection_zone(&mut runtime, &cells, actor),
                Some(false)
            );
        }
        assert_eq!(owner.states.resting_areas.streak(session, actor), None);
        let command = (wire::COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM, &[][..]);
        let first = admitted.continuity.next_command_id;
        let (_, output) = serve(&owner, &mut admitted, &[command]).await?;
        let claim = results(&output)?;
        assert_eq!(claim.len(), 1);
        assert_eq!(claim[0].1, CommandStatus::Accepted);
        assert_eq!(&claim[0].2[..2], &[8, 1]);
        assert_eq!(owner.states.resting_areas.streak(session, actor), Some(1));
        assert_eq!(owner.states.resting_areas.tier(session, actor, false), 0);

        // Drop the original reply from the client's point of view and repeat the command ID.
        let (_, output) = serve_from(&owner, &mut admitted, first, &[command]).await?;
        assert_eq!(
            results(&output)?,
            [(first, CommandStatus::DuplicateReplay, claim[0].2.clone())]
        );
        let receipts: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_character_daily_reward_claims")
                .fetch_one(&h.pool)
                .await?;
        let tokens: i64 =
            sqlx::query_scalar("SELECT tokens FROM game_character_daily_reward_access")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!((receipts, tokens), (1, 0));

        // Drive the Channel's committed walk against the qualified bundle cells.
        {
            let mut runtime = deps.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let (moved, _) = actor_spell::actor_movement::step_in_channel(
                &mut runtime,
                &mut states,
                &cells,
                actor,
                session,
                owner.owner_now().get(),
                crate::movement::CardinalStep::West,
                &std::collections::BTreeSet::new(),
                None,
            )
            .map_err(debug)?;
            let position = moved.position();
            assert_eq!((position.x, position.y, position.floor), (5, 1, 8));
            assert_eq!(
                actor_spell::qualified_protection_zone(&mut runtime, &cells, actor),
                Some(true)
            );
        }
        let tier = owner.states.resting_areas.tier(session, actor, true);
        assert_eq!(tier, 7);

        let mut reloaded = deps.owner(&h, &authority);
        reloaded.active_generation = Some(active);
        reloaded.movement_cells = (&cells).into();
        reloaded
            .states
            .test_owner_time
            .store(1_000_001, Ordering::Relaxed);
        deps.initialize(&reloaded).await;
        let mut rejoined = deps.admitted;
        rejoined.continuity.selected_capabilities = selected;
        rejoined.item_fence = admitted.item_fence;
        rejoined.first_entry = FirstEntryOutcome::Positioned;
        assert_eq!(reloaded.states.resting_areas.streak(session, actor), None);
        let (_, output) = serve(
            &reloaded,
            &mut rejoined,
            &[(wire::COMMAND_TYPE_DAILY_REWARD_REMOTE_QUERY, &[])],
        )
        .await?;
        let wall = results(&output)?;
        assert_eq!(wall.len(), 1);
        assert_eq!(wall[0].1, CommandStatus::Accepted);
        let (wall, _) = wire::DailyRewardWall::decode_remote(&wall[0].2).map_err(debug)?;
        assert_eq!(wall.streak, 1);
        assert!(wall.claimed);
        assert_eq!(
            reloaded.states.resting_areas.streak(session, actor),
            Some(1)
        );
        assert_eq!(
            reloaded.states.resting_areas.tier(session, actor, true),
            tier
        );

        // Winter Update 2026 grants the zone bonus independently of the displayed streak.
        // Crystal 201189f8 src/creatures/combat/condition.cpp:1348-1356,1385-1391
        // doubles the awarded vital points in the resting zone.
        for (owner, admitted) in [(&owner, admitted), (&reloaded, rejoined)] {
            {
                let runtime = deps.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                let state = states.get_mut(&runtime, actor, session).ok_or("actor")?;
                state.restore_saved_vitals(100, 10);
                state
                    .restore_bed_rest([5, 0, 0, 0], owner.owner_now().get())
                    .ok_or("soul seed")?;
                state
                    .apply_owner_premium_transition(true, Some(u64::MAX))
                    .map_err(debug)?;
            }
            let mut soul_reply = None;
            for second in 1..=120 {
                owner
                    .states
                    .test_owner_time
                    .store((second + 1) * 1_000_000 + 1, Ordering::Relaxed);
                soul_reply =
                    Box::pin(owner.tick_actor_vitals(actor, session, &admitted.continuity)).await;
            }
            let (_, vitals) = soul_reply.ok_or("resting vitals reply")?;
            assert_eq!((vitals.health, vitals.mana, vitals.soul), (122, 70, 6));
        }
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_p10_wire_claim_walk_and_owner_reload_activate_the_same_resting_tier"
        );
        Ok(())
    })
}
