//! Crystal 9f5a72c: cults_of_tibia/creaturescripts_destroyed_pillar.lua and
//! creaturescripts_essence_of_malice.lua. Five independent pillar/guardian branches
//! join before Essence. Spawn/removal positions remain with the source map hook.
use super::{Plan, Role};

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
    roles: [RoleRow<'a>; 11],
    #[serde(borrow)]
    stops: [&'a str; 5],
}

// Malformed embedded data is a build defect.
#[allow(clippy::expect_used)]
static DATA: std::sync::LazyLock<Catalogue<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/encounters/bosses/cults.json"
    ))
    .expect("invalid embedded cults")
});
static ROLES: std::sync::LazyLock<[Role; 11]> = std::sync::LazyLock::new(|| {
    DATA.roles.each_ref().map(|row| Role {
        creature: row.creature,
        after: row.after,
    })
});

#[test]
fn embedded_rows_preserve_source_invariants() {
    assert_eq!(DATA.roles.len(), 11);
    assert!(DATA.roles.iter().enumerate().all(|(i, row)| {
        !DATA.roles[..i]
            .iter()
            .any(|other| other.creature == row.creature)
    }));
    assert_eq!(DATA.stops.len(), 5);
    assert!(
        DATA.stops
            .iter()
            .enumerate()
            .all(|(i, row)| !DATA.stops[..i].iter().any(|other| other == row))
    );
}

pub fn plan() -> Plan {
    Plan {
        roles: &*ROLES,
        terminal: 1 << 10,
    }
}

use super::NativePhaseOwner;
use oteryn_gameplay_entities::{
    CarrierError, ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition,
};

/// Small source hook on the shared phase owner: destroyed pillars replace the five
/// stationary guardians; only those five exact replacement deaths release Essence.
#[derive(Debug)]
pub struct CultsEncounter {
    phase: NativePhaseOwner,
    stops: [ExactActorRef; 5],
    pillars_at: [MovementLocalPosition; 5],
    guardians_at: [MovementLocalPosition; 5],
    essence_at: MovementLocalPosition,
}
impl CultsEncounter {
    pub fn bind(
        runtime: &mut ChannelRuntimeV1,
        participants: &[(ExactActorRef, GameSessionId)],
        pillars: [ExactActorRef; 5],
        stops: [ExactActorRef; 5],
        essence_at: MovementLocalPosition,
    ) -> Result<Self, CarrierError> {
        let mut phase = NativePhaseOwner::bind(runtime, plan(), participants)?;
        let mut pillars_at = [essence_at; 5];
        let mut guardians_at = [essence_at; 5];
        for i in 0..5 {
            phase.attach(runtime, i, pillars[i])?;
            if !runtime.matches_live_creature_identity(stops[i], DATA.stops[i].as_bytes())
                || stops[..i].contains(&stops[i])
                || pillars.contains(&stops[i])
            {
                return Err(CarrierError::CreatureTargetMismatch);
            }
            pillars_at[i] = runtime.read_actor_position(pillars[i])?.position();
            guardians_at[i] = runtime.read_actor_position(stops[i])?.position();
        }
        super::gates::protect(runtime, &stops)?;
        Ok(Self {
            phase,
            stops,
            pillars_at,
            guardians_at,
            essence_at,
        })
    }
    pub fn is_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.phase.current(runtime).is_ok()
    }
    pub fn contains(&self, actor: ExactActorRef) -> bool {
        self.phase.actors.contains(&Some(actor))
    }
    pub fn contains_terminal(&self, actor: ExactActorRef) -> bool {
        self.phase.actors[10] == Some(actor)
    }
    pub fn projected_death(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
    ) -> Result<bool, CarrierError> {
        self.phase.projected_death(runtime, actor)
    }
    /// The caller keeps the current map/owner turn across this operation. Failed
    /// replacements remain pending and can retry without recounting any death.
    pub fn advance(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        map_admits: impl Fn(&ChannelRuntimeV1, MovementLocalPosition) -> bool,
    ) -> Result<(), CarrierError> {
        self.phase.current(runtime)?;
        if self.phase.progress.completed() {
            // Retire only this encounter's exact decorations, including on a retry.
            for decoration in &mut self.phase.decorations {
                if let Some(actor) = *decoration {
                    if runtime.contains_live_creature(actor) {
                        runtime.remove_encounter_actor(actor)?;
                    }
                    *decoration = None;
                }
            }
        }
        let pending: Vec<_> = self.phase.pending().map(|(role, _)| role).collect();
        for role in pending {
            match role {
                5..=9 => {
                    let i = role - 5;
                    // A recycled or unrelated actor must never be removed as the guardian.
                    if !runtime
                        .matches_live_creature_identity(self.stops[i], DATA.stops[i].as_bytes())
                    {
                        return Err(CarrierError::StaleActorGeneration);
                    }
                    self.phase.spawn_role(
                        runtime,
                        role,
                        self.guardians_at[i],
                        &[self.stops[i]],
                        Some(("oteryn:creature.destroyed_pillar", self.pillars_at[i])),
                        &map_admits,
                    )?;
                }
                10 => {
                    if !runtime.native_summon_cell_free(self.essence_at) {
                        return Err(CarrierError::PlanConflict);
                    }
                    self.phase.spawn_role(
                        runtime,
                        role,
                        self.essence_at,
                        &[],
                        None,
                        &map_admits,
                    )?;
                }
                _ => return Err(CarrierError::PlanConflict),
            }
        }
        Ok(())
    }
    pub fn victors(
        &self,
        runtime: &ChannelRuntimeV1,
    ) -> Result<Option<&[(ExactActorRef, GameSessionId)]>, CarrierError> {
        self.phase.victors(runtime)
    }
}
