use super::full_world_support::*;
use oteryn_protocol_oteryn::attack::{FightMode, FightModes};

#[test]
fn p11_due_melee_swing_lands_with_busy_bounty_holder() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("p11-melee-cadence", scenario)
}

fn scenario() -> TestResult {
    world_scenario!(
        "p11_melee_cadence",
        |h,
         request,
         seal,
         authority,
         world_id,
         native,
         world,
         cells,
         room,
         pin,
         deps,
         actor,
         session,
         owner,
         fence,
         admitted| {
            let _ = (&request, &admitted);
            let (target, entity, before) = {
                let mut runtime = owner.runtime.lock().await;
                let target = runtime
                    .realize_native_qualification_spawn(
                        pin.clone(),
                        "oteryn:creature.rat",
                        MovementLocalPosition {
                            x: ENTRY.0 - 1,
                            y: ENTRY.1 + 1,
                            floor: 7,
                        },
                    )
                    .map_err(debug)?
                    .actor;
                let entity = EntityRef {
                    identity: target.placement_identity(),
                    generation: target.actor_local_generation(),
                };
                let before = runtime
                    .live_creature_health(target)
                    .ok_or("initial health")?;
                (target, entity, before)
            };
            assert_eq!(
                owner
                    .set_fight_modes(
                        actor,
                        session,
                        FightModes {
                            fight_mode: FightMode::Offensive,
                            ..FightModes::DEFAULT
                        }
                    )
                    .await,
                AttackIntentDisposition::Ok
            );
            assert_eq!(
                owner
                    .select_attack_target(actor, session, 1, Some(entity))
                    .await,
                AttackIntentDisposition::Ok
            );
            owner.refresh_attack_weapon(actor, session).await;
            h.root.await_ready().await?;
            let holder =
                crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
            owner.drain_auto_attacks_at(owner.owner_now()).await;
            let after = owner
                .runtime
                .lock()
                .await
                .live_creature_health(target)
                .unwrap_or(0);
            assert!(
                after < before,
                "the due swing missed its tick: {before} HP to {after} HP"
            );
            drop(holder);
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        }
    )
}

#[test]
fn p11_fight_locked_step_reports_protection_zone() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("p11-step-pz", || {
        let mut result = Ok(());
        let events = oteryn_error_codes::capture(|| {
            result = fight_locked_step();
        });
        result?;
        assert!(
            events.iter().any(|line| {
                line.contains("event=step_blocked") && line.contains("cause=protection_zone")
            }),
            "{events:?}"
        );
        Ok(())
    })
}

fn fight_locked_step() -> TestResult {
    world_scenario!(
        "p11_step_pz",
        configure = |sector: &mut oteryn_world_bundle::bundle::Sector| {
            for tile in &mut sector.tiles {
                if (i32::from(tile.x), i32::from(tile.y)) == (ENTRY.0 + 1, ENTRY.1) {
                    tile.flags |= 1;
                }
            }
        },
        |h,
         request,
         seal,
         authority,
         world_id,
         native,
         world,
         cells,
         room,
         pin,
         deps,
         actor,
         session,
         owner,
         fence,
         admitted| {
            let _ = (&request, &admitted);
            let now = owner.owner_now();
            {
                let mut states = owner.states.spell_states.lock().await;
                let lock =
                    crate::gameplay_transport::pvp_live::lock_mut(&mut states, actor, session);
                lock.on_aggression(now);
                assert!(lock.blocks_pz_entry(now));
            }
            let cell = crate::content::LogicalCell {
                x: ENTRY.0 + 1,
                y: ENTRY.1,
                z: 7,
            };
            let tile = cells
                .spell_tiles()
                .lookup(cells.scope(), cell)
                .map_err(debug)?;
            assert!(tile.flags().protection_zone);
            let before = position(&owner, actor).await?;
            let (reply, _) = owner.paced_step(actor, session, StepDirection::East).await;
            assert_eq!(reply.disposition, StepDisposition::Blocked);
            assert_eq!(position(&owner, actor).await?, before);
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        }
    )
}
