use super::*;
use oteryn_dev_client::{DevClientSession, EntityKind};

const MOVEMENT_LOGOUT_WINDOW: Duration = Duration::from_secs(70);

enum LandingLogoutWait {
    First,
    Busy,
    Combat(Duration),
}

async fn logout_after_combat(
    mut exchange: impl AsyncFnMut(
        LandingLogoutWait,
    ) -> TestResult<oteryn_protocol_oteryn::logout::LogoutResult>,
) -> TestResult {
    use oteryn_protocol_oteryn::logout::LogoutResult;
    let mut release_deadline = None;
    let mut wait = LandingLogoutWait::First;
    loop {
        wait = match exchange(wait).await? {
            LogoutResult::Accepted => return Ok(()),
            // Global refreshes the lock after each hit. The time in combat
            // and the time retrying terminal release have separate owners.
            LogoutResult::InFight { retry_after_ms } => {
                release_deadline = None;
                LandingLogoutWait::Combat(Duration::from_millis(u64::from(retry_after_ms)))
            }
            LogoutResult::Busy => {
                let now = tokio::time::Instant::now();
                let deadline = release_deadline.get_or_insert(now + MOVEMENT_LOGOUT_WINDOW);
                if now >= *deadline {
                    return Err("M07 logout release remained busy".into());
                }
                LandingLogoutWait::Busy
            }
        };
    }
}

async fn shelter_from_rope_combat(
    client: &mut DevClientSession,
    world: &BundleWorld,
    bundle: &[u8],
    landing: ActorPosition,
    fight_wait: Duration,
) -> TestResult {
    let ready = tokio::time::Instant::now() + fight_wait;
    let landing = tile(landing)?;
    let spawns = crate::qualification::client_world::served_walk(bundle)?.spawns;
    let spiders: Vec<_> = spawns
        .sources
        .iter()
        .filter(|source| source.floor == landing.floor)
        .flat_map(|source| &source.points)
        .filter(|point| {
            spawns
                .creatures
                .get(point.creature as usize)
                .is_some_and(|creature| creature.key.ends_with("spider"))
        })
        .collect();
    // The shortest route crosses two authored Spider spawn cells. Use the
    // same-floor path that keeps the widest distance from them the map allows.
    let step = |clearance: u16| {
        let spiders = &spiders;
        move |at, direction| {
            destination(world, at, direction).filter(|next| {
                next.floor == landing.floor
                    && spiders.iter().all(|spider| {
                        spider.x.abs_diff(next.x).max(spider.y.abs_diff(next.y)) >= clearance
                    })
            })
        }
    };
    let (clearance, shelter) = [3, 2, 1, 0]
        .into_iter()
        .find_map(|clearance| {
            route_with_landings(
                landing,
                |at| is_logout_rest_tile(world, at),
                |_| true,
                step(clearance),
            )
            .map(|path| (clearance, path))
        })
        .ok_or("M07 landing has no route to protection")?;
    let step = step(clearance);
    evidence(&format!(
        "E2EF1_LOGOUT_SHELTER row=M07 from={landing:?} clearance={clearance} steps={}",
        shelter.len()
    ));
    walk_with_landings(client, &shelter, step).await?;
    let protected = tile(client.world_spatial().actor_position)?;
    if !is_logout_rest_tile(world, protected) {
        return Err("M07 shelter route missed protection".into());
    }

    // A hit while retreating may extend the last advertised expiry. The live
    // combat state keeps updating in protection, where enemies cannot prolong it.
    let deadline = tokio::time::Instant::now() + MOVEMENT_LOGOUT_WINDOW;
    loop {
        let combat = client
            .session_mut()
            .combat_state()
            .ok_or("M07 combat state absent")?;
        let now = tokio::time::Instant::now();
        if now >= ready && !combat.in_fight {
            break;
        }
        if now >= deadline {
            return Err(
                format!("M07 combat lock did not clear in protection at {protected:?}").into(),
            );
        }
        client
            .session_mut()
            .service_liveness_discarding_events(Duration::from_millis(250))
            .await?;
    }

    let back = route_with_landings(protected, |at| at == landing, |_| true, step)
        .ok_or("M07 shelter has no return route to the exact landing")?;
    walk_with_landings(client, &back, step).await
}

async fn fight_beside_landing(
    client: &mut DevClientSession,
    landing: ActorPosition,
    wait: Duration,
) -> TestResult {
    use oteryn_protocol_oteryn::attack::AttackIntentDisposition;

    let until = tokio::time::Instant::now() + wait;
    let at = tile(landing)?;
    let mut attacked = None;
    while tokio::time::Instant::now() < until {
        if client
            .actor_vitals()
            .is_some_and(|vitals| vitals.health == 0)
        {
            break;
        }
        // Several creatures beside a level 1 character outlast its 150 health.
        creature_sweep::restore_fixture_health(client).await?;
        let beside = client.world_entities().and_then(|entities| {
            entities
                .iter()
                .filter(|entity| entity.kind == EntityKind::Creature)
                .find(|entity| {
                    tile(entity.position).is_ok_and(|enemy| {
                        enemy.floor == at.floor
                            && enemy.x.abs_diff(at.x).max(enemy.y.abs_diff(at.y)) <= 1
                    })
                })
                .map(|entity| entity.entity)
        });
        if let Some(target) = beside
            && attacked != Some(target)
        {
            let outcome = client.session_mut().attack_target(Some(&target)).await?;
            evidence(&format!(
                "E2EF1_LOGOUT_DEFEND row=M07 target={target:?} outcome={outcome:?}"
            ));
            if outcome.disposition == AttackIntentDisposition::Ok {
                attacked = Some(target);
            }
        }
        client
            .session_mut()
            .service_liveness_discarding_events(Duration::from_millis(250))
            .await?;
    }
    if attacked.is_some() {
        client.session_mut().attack_target(None).await?;
    }
    Ok(())
}

pub(super) async fn logout_on_rope_landing(
    client: &mut DevClientSession,
    world: &BundleWorld,
    bundle: &[u8],
    landing: ActorPosition,
) -> TestResult {
    use oteryn_protocol_oteryn::logout::LogoutResult;

    let mut used_shelter = false;
    tokio::time::timeout(MOVEMENT_LOGOUT_WINDOW * 3, logout_after_combat(async |wait| {
        match wait {
            LandingLogoutWait::First => {}
            LandingLogoutWait::Busy => {
                client.session_mut().service_liveness_discarding_events(Duration::from_millis(250)).await?;
            }
            LandingLogoutWait::Combat(wait) if !used_shelter => {
                shelter_from_rope_combat(client, world, bundle, landing, wait).await?;
                used_shelter = true;
            }
            // Back on the landing and hit again: standing still there is death. The player
            // fights whatever is beside them while the lock runs.
            LandingLogoutWait::Combat(wait) => {
                fight_beside_landing(client, landing, wait).await?;
            }
        }
        let position = client.world_spatial().actor_position;
        let vitals = client.actor_vitals();
        if position != landing || vitals.is_some_and(|vitals| vitals.health == 0) {
            return Err(format!("M07 actor lost the rope landing while awaiting logout: landing={landing:?} actual={position:?} vitals={vitals:?}").into());
        }
        let logout = client.session_mut().logout().await?;
        if let Some(LogoutResult::InFight { retry_after_ms }) = logout.result {
            let nearby: Vec<_> = client
                .world_entities()
                .into_iter()
                .flat_map(|entities| entities.iter())
                .filter(|entity| {
                    entity.kind == EntityKind::Creature && entity.position.floor == landing.floor
                })
                .map(|entity| (entity.display_name.as_ref().and_then(|name| name.as_str().ok()), entity.position))
                .collect();
            evidence(&format!(
                "E2EF1_LOGOUT_FIGHT row=M07 position={landing:?} retry_after_ms={retry_after_ms} vitals={:?} creatures={nearby:?}",
                client.actor_vitals(),
            ));
        }
        logout.result.ok_or_else(|| format!("M07 landing logout refused: {logout:?}").into())
    }))
    .await
    .map_err(|_| "M07 rope landing logout exceeded its deadline")?
}

#[tokio::test(start_paused = true)]
async fn qualification_m07_logout_follows_refreshed_combat_expiry() -> TestResult {
    use oteryn_protocol_oteryn::logout::LogoutResult;

    let start = tokio::time::Instant::now();
    let mut attempts = Vec::new();
    logout_after_combat(async |wait| {
        let wait = match wait {
            LandingLogoutWait::First => Duration::ZERO,
            LandingLogoutWait::Combat(wait) => wait,
            LandingLogoutWait::Busy => Duration::from_millis(250),
        };
        tokio::time::advance(wait).await;
        let elapsed = start.elapsed().as_millis();
        attempts.push(elapsed);
        Ok(match elapsed {
            0 => LogoutResult::Busy,
            250 => LogoutResult::InFight {
                retry_after_ms: 60_000,
            },
            // A hit 55 seconds into the lock renews it through the second wait.
            60_250 => LogoutResult::InFight {
                retry_after_ms: 55_000,
            },
            115_250 => LogoutResult::Busy,
            115_500 => LogoutResult::Accepted,
            _ => return Err(format!("unexpected logout attempt at {elapsed} ms").into()),
        })
    })
    .await?;
    assert_eq!(attempts, [0, 250, 60_250, 115_250, 115_500]);
    Ok(())
}
