//! Ordered Library breaches. Room admission and settlement use the shared phase owner.
use super::{NativePhaseOwner, Plan, Role};
use oteryn_gameplay_entities::{
    CarrierError, ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition,
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RoleRow<'a> {
    creature: &'a str,
    after: u64,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue<'a> {
    #[serde(rename = "source")]
    _source: String,
    #[serde(borrow)]
    roles: [RoleRow<'a>; 6],
    positions: [(i32, i32); 6],
    #[serde(borrow)]
    raid: [&'a str; 6],
    central_wave: [(i32, i32); 6],
    breach: (i32, i32),
}

// Malformed embedded data is a build defect.
#[allow(clippy::expect_used)]
static DATA: std::sync::LazyLock<Catalogue<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/encounters/bosses/library-finale.json"
    ))
    .expect("invalid embedded library-finale")
});
static ROLES: std::sync::LazyLock<[Role; 6]> = std::sync::LazyLock::new(|| {
    DATA.roles.each_ref().map(|row| Role {
        creature: row.creature,
        after: row.after,
    })
});
static POSITIONS: std::sync::LazyLock<[MovementLocalPosition; 6]> =
    std::sync::LazyLock::new(|| DATA.positions.map(|(x, y)| room(x, y)));
static CENTRAL_WAVE: std::sync::LazyLock<[MovementLocalPosition; 6]> =
    std::sync::LazyLock::new(|| DATA.central_wave.map(|(x, y)| room(x, y)));

#[test]
fn embedded_rows_preserve_source_invariants() {
    assert_eq!(DATA.roles.len(), 6);
    assert!(DATA.roles.iter().enumerate().all(|(i, row)| {
        !DATA.roles[..i]
            .iter()
            .any(|other| other.creature == row.creature)
    }));
    assert_eq!(DATA.positions.len(), 6);
    assert!(
        DATA.positions
            .iter()
            .enumerate()
            .all(|(i, row)| !DATA.positions[..i].iter().any(|other| other == row))
    );
    assert_eq!(DATA.raid.len(), 6);
    assert!(
        DATA.raid
            .iter()
            .enumerate()
            .all(|(i, row)| !DATA.raid[..i].iter().any(|other| other == row))
    );
    assert_eq!(DATA.central_wave.len(), 6);
    assert!(
        DATA.central_wave
            .iter()
            .enumerate()
            .all(|(i, row)| !DATA.central_wave[..i].iter().any(|other| other == row))
    );
}

const RAID_DELAY_US: u64 = 30_000_000;
const BREACH_DELAY_US: u64 = 60_000_000;

const fn room(x: i32, y: i32) -> MovementLocalPosition {
    MovementLocalPosition { x, y, floor: 11 }
}

#[derive(Clone, Copy, Debug)]
enum ScourgeForm {
    Vulnerable,
    Reflective,
    Charging,
}

impl ScourgeForm {
    fn next(self) -> (Self, u64) {
        match self {
            Self::Vulnerable => (Self::Reflective, 8_000_000),
            Self::Reflective => (Self::Charging, 8_000_000),
            Self::Charging => (Self::Vulnerable, 20_000_000),
        }
    }
}

#[derive(Debug)]
pub(super) struct Finale {
    gate: u64,
    raid_at: Option<u64>,
    breach_at: Option<u64>,
    raids: Vec<ExactActorRef>,
    scourge_form: Option<(ScourgeForm, u64)>,
}

impl Finale {
    pub(super) fn bind(
        runtime: &ChannelRuntimeV1,
        players: &[(ExactActorRef, GameSessionId)],
        admitted_at: u64,
    ) -> Result<(NativePhaseOwner, Self), CarrierError> {
        for creature in ROLES
            .iter()
            .map(|role| role.creature)
            .chain(DATA.raid.iter().copied())
        {
            runtime.companion_policy(creature)?;
        }
        let phase = NativePhaseOwner::bind(
            runtime,
            Plan {
                roles: &*ROLES,
                terminal: 1 << 5,
            },
            players,
        )?;
        Ok((
            phase,
            Self {
                gate: 0,
                raid_at: Some(admitted_at.saturating_add(RAID_DELAY_US)),
                breach_at: None,
                raids: Vec::with_capacity(DATA.raid.len()),
                scourge_form: None,
            },
        ))
    }

    pub(super) fn terminal(phase: &NativePhaseOwner, actor: ExactActorRef) -> bool {
        phase.actors[5] == Some(actor)
    }

    pub(super) fn advance(
        &mut self,
        phase: &mut NativePhaseOwner,
        runtime: &mut ChannelRuntimeV1,
        now: u64,
        map_admits: impl Fn(&ChannelRuntimeV1, MovementLocalPosition) -> bool,
    ) -> Result<(), CarrierError> {
        if let Some(scourge) = phase.actors[5] {
            let (form, until) = *self
                .scourge_form
                .get_or_insert((ScourgeForm::Vulnerable, now.saturating_add(20_000_000)));
            if now >= until {
                let (next, duration) = form.next();
                let floor = if matches!(next, ScourgeForm::Charging) {
                    Some(runtime.companion_policy(ROLES[5].creature)?.maximum_health)
                } else {
                    None
                };
                runtime.set_encounter_damage_floor(scourge, floor)?;
                runtime.set_encounter_reflection(
                    scourge,
                    if matches!(next, ScourgeForm::Reflective) {
                        100
                    } else {
                        0
                    },
                )?;
                self.scourge_form = Some((next, now.saturating_add(duration)));
            }
            return Ok(());
        }
        let gate = phase.progress.dead();
        if gate != self.gate && gate != 7 && gate != 11 {
            self.gate = gate;
            self.raid_at = Some(now);
            self.breach_at = None;
        }
        if self.raid_at.is_some_and(|due| now >= due) {
            // The Invading Demon joins the raid after the first wing falls.
            let count = DATA.raid.len() - usize::from(self.gate == 0);
            let creatures: Vec<_> = DATA.raid[..count]
                .iter()
                .enumerate()
                .map(|(i, &key)| {
                    let at = CENTRAL_WAVE[i];
                    if !map_admits(runtime, at) {
                        return Err(CarrierError::PlanConflict);
                    }
                    Ok((key, runtime.companion_policy(key)?.maximum_health, at))
                })
                .collect::<Result<_, CarrierError>>()?;
            let carrier = runtime.encounter_parts().0.clone();
            let next = self
                .retire_raids(runtime)
                .and_then(|()| runtime.commit_quest_creature_spawn(&creatures));
            self.raids = match next {
                Ok(next) => next,
                Err(error) => {
                    *runtime.encounter_parts_mut().0 = carrier;
                    return Err(error);
                }
            };
            self.raid_at = None;
            self.breach_at = Some(now.saturating_add(BREACH_DELAY_US));
        }
        if self.breach_at.is_some_and(|due| now >= due) {
            let roles: Vec<_> = phase.pending().map(|(index, _)| index).collect();
            for index in roles {
                let preferred = POSITIONS[index];
                let at = if index == 5 && !map_admits(runtime, preferred) {
                    room(DATA.breach.0, DATA.breach.1)
                } else {
                    preferred
                };
                phase.spawn_role(runtime, index, at, &[], None, &map_admits)?;
            }
            self.breach_at = None;
        }
        Ok(())
    }

    pub(super) fn retire_raids(&self, runtime: &mut ChannelRuntimeV1) -> Result<(), CarrierError> {
        for &actor in &self.raids {
            if runtime.contains_live_creature(actor) {
                runtime.remove_encounter_actor(actor)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bosses::phase_controller::Progress;

    #[test]
    fn secret_library_finale_joins_both_brothers_before_the_last_wing() -> Result<(), CarrierError>
    {
        let mut progress = Progress::new(Plan {
            roles: &*ROLES,
            terminal: 1 << 5,
        })?;
        assert!(progress.record_death(5).is_err());
        for index in [0, 1, 3] {
            assert!(progress.record_death(index)?);
        }
        assert!(!progress.ready(4));
        assert!(progress.record_death(2)?);
        assert!(progress.record_death(4)?);
        assert!(progress.record_death(5)?);
        assert!(progress.completed());
        Ok(())
    }
}
