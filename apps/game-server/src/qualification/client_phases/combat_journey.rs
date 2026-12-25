//! Combat observations against the bundle spawn approached by the World journey.
//! Missing qualification setup is a failure, never a missing-content skip.
use super::*;
use oteryn_dev_client::{
    DevClientSession, EntityDetail, EntityKind, SessionEvent, WorldSpatialEntity,
};
use oteryn_protocol_oteryn::attack::{AttackIntentDisposition, ChaseMode, FightMode, FightModes};
use oteryn_protocol_oteryn::presentation::{PresentationEventKind, PresentationValueKind};

/// Keep all verdicts, including prerequisite failures, until the phase ends. The core checks are
/// slices with ids of their own (`C01.core-<case>`): only the row's journey answers for `C01.full`.
pub(super) struct Checks {
    rows: std::collections::BTreeMap<&'static str, [usize; 3]>,
    last: std::time::Instant,
}

impl Default for Checks {
    fn default() -> Self {
        Self {
            rows: std::collections::BTreeMap::new(),
            last: std::time::Instant::now(),
        }
    }
}

impl Checks {
    fn slice(row: &str, case: &str, status: &str, seconds: f64, detail: &str) -> String {
        let detail = detail.replace(char::is_whitespace, "_");
        format!(
            "e2e_all scenario={row}.core-{case} status={status} seconds={seconds:.3} evidence={detail}"
        )
    }

    /// Seconds since the previous check of this phase.
    fn lap(&mut self) -> f64 {
        std::mem::replace(&mut self.last, std::time::Instant::now())
            .elapsed()
            .as_secs_f64()
    }

    pub(super) fn skip(&mut self, row: &'static str, case: &str, missing: &str) {
        self.rows.entry(row).or_default()[2] += 1;
        let seconds = self.lap();
        let detail = format!("content:{missing}");
        evidence(&Self::slice(row, case, "SKIPPED", seconds, &detail));
    }

    pub(super) fn record(&mut self, row: &'static str, case: &str, result: TestResult) {
        let seconds = self.lap();
        let index = match result {
            Ok(()) => {
                let detail = "observed_in_protocol";
                evidence(&Self::slice(row, case, "PASS", seconds, detail));
                0
            }
            Err(error) => {
                let cause = super::client_world::verdict::classify(error.as_ref())
                    .suffix(&format!("{row}/{case}"));
                let line = Self::slice(row, case, "FAIL", seconds, &error.to_string());
                evidence(&format!("{line}{cause}"));
                1
            }
        };
        self.rows.entry(row).or_default()[index] += 1;
    }

    pub(super) fn finish(self) -> TestResult {
        let failures: usize = self
            .rows
            .values()
            .map(|[_, fail, skipped]| fail + skipped)
            .sum();
        if failures == 0 {
            Ok(())
        } else {
            Err(format!("combat journey: {failures} failed checks").into())
        }
    }
}

pub(super) async fn combat_journey(
    client: &mut DevClientSession,
    world: &crate::map::boot::BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult {
    let mut checks = Checks::default();
    for (name, fight_mode) in [
        ("offensive", FightMode::Offensive),
        ("balanced", FightMode::Balanced),
        ("defensive", FightMode::Defensive),
    ] {
        for (chase_name, chase) in [("stand", ChaseMode::Stand), ("chase", ChaseMode::Chase)] {
            let modes = FightModes {
                fight_mode,
                chase,
                secure: true,
            };
            // The previous case can have killed the only creature beside the player.
            let approached = match adjacent_creature(client) {
                Some(_) => Ok(()),
                None => {
                    client_world::travel_to_spawn(client, world, spawns, "oteryn:creature.rat")
                        .await
                }
            };
            let result = match approached {
                Ok(()) => melee_damage(client, modes).await,
                Err(error) => Err(error),
            };
            checks.record("C01", &format!("{name}-{chase_name}"), result);
        }
    }
    checks.finish()
}

fn health(entry: &WorldSpatialEntity) -> Option<u8> {
    match entry.detail {
        EntityDetail::Actor { health_percent, .. }
        | EntityDetail::ActorWithIcons { health_percent, .. } => Some(health_percent),
        _ => None,
    }
}

fn adjacent_creature(client: &DevClientSession) -> Option<WorldSpatialEntity> {
    let here = client.world_spatial().actor_position;
    client
        .world_entities()?
        .iter()
        .find(|entity| {
            entity.kind == EntityKind::Creature
                && entity.position.floor == here.floor
                && entity
                    .position
                    .x
                    .abs_diff(here.x)
                    .max(entity.position.y.abs_diff(here.y))
                    <= 1
        })
        .copied()
}

async fn melee_damage(client: &mut DevClientSession, modes: FightModes) -> TestResult {
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;
    if client.inventory().is_none_or(|inventory| {
        !inventory.equipment.iter().any(|entry| {
            matches!(
                entry.slot,
                EquipmentSlot::RightHand | EquipmentSlot::LeftHand
            )
        })
    }) {
        return Err("qualification bootstrap has no equipped melee weapon".into());
    }
    let outcome = client.session_mut().set_fight_modes(&modes).await?;
    if outcome.disposition != AttackIntentDisposition::Ok {
        return Err(format!("fight modes refused: {outcome:?}").into());
    }
    let own = client
        .world_entities()
        .and_then(|view| {
            view.iter()
                .find(|entry| &entry.entity.identity == view.own_identity())
        })
        .ok_or("own entity absent")?
        .entity;
    let target = adjacent_creature(client).ok_or("bundle spawn has no adjacent live monster")?;
    let before = health(&target).ok_or("monster has no protocol health")?;
    client.take_events();
    let outcome = client
        .session_mut()
        .attack_target(Some(&target.entity))
        .await?;
    if outcome.disposition != AttackIntentDisposition::Ok {
        return Err(format!("attack refused: {outcome:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    // A first hit can kill: the target is then removed and never shown with lower health. The
    // removal counts only with the damage this player dealt to this target; a creature that
    // walks out of view leaves no such value.
    let mut dealt = 0_u64;
    let mut present;
    let observed = loop {
        client.service_liveness(Duration::from_millis(50)).await?;
        let mut lowered = false;
        for event in client.take_events() {
            match event {
                SessionEvent::WorldSpatialEntities(delta) => {
                    lowered |= delta.value.update.iter().any(|entry| {
                        entry.entity == target.entity
                            && health(entry).is_some_and(|health| health < before)
                    });
                }
                SessionEvent::Presentation(delta) => {
                    for shown in &delta.value {
                        if let PresentationEventKind::ValueText {
                            kind: PresentationValueKind::DamageDealt,
                            target: hit,
                            attacker: Some(by),
                            primary,
                            ..
                        } = &shown.kind
                            && *hit == target.entity
                            && *by == own
                        {
                            dealt = dealt.saturating_add(primary.value);
                        }
                    }
                }
                _ => {}
            }
        }
        present = client
            .world_entities()
            .is_none_or(|view| view.get(&target.entity).is_some());
        if lowered || (dealt > 0 && !present) {
            break true;
        }
        if tokio::time::Instant::now() >= deadline {
            break false;
        }
    };
    let stopped = client.session_mut().attack_target(None).await?;
    if stopped.disposition != AttackIntentDisposition::Ok || !observed {
        return Err(format!(
            "attack did not lower monster HP or failed to stop: stopped={stopped:?} observed={observed} health_before={before} own_damage={dealt} target_in_view={present}"
        )
        .into());
    }
    if client
        .session_mut()
        .combat_state()
        .is_none_or(|state| state.modes != modes)
    {
        return Err("server combat state does not retain the requested modes".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combat_journey_accumulates_failures_and_does_not_qualify_skips() {
        let mut checks = Checks::default();
        checks.record("C01", "offensive-stand", Err("first failed check".into()));
        checks.record("C01", "balanced-stand", Ok(()));
        checks.record("C02", "bow-ammo", Err("second failed check".into()));
        assert_eq!(checks.rows["C01"], [1, 1, 0]);
        assert!(checks.finish().is_err());
        let mut skipped = Checks::default();
        skipped.skip("C02", "bow-ammo", "oteryn:item.tibia.i3350");
        assert!(skipped.finish().is_err());
    }

    #[test]
    fn core_checks_never_answer_for_the_full_row() {
        assert_eq!(
            Checks::slice("C01", "offensive-stand", "FAIL", 1.5, "no hit\nin 5 s"),
            "e2e_all scenario=C01.core-offensive-stand status=FAIL seconds=1.500 \
             evidence=no_hit_in_5_s"
        );
    }
}
