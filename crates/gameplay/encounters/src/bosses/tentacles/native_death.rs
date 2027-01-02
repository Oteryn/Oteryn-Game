use oteryn_gameplay_entities::*;
pub trait TentacleCarrierExt {
    #[allow(clippy::too_many_arguments)]
    fn commit_tentacle_next(
        &mut self,
        ledger: &mut TentacleDeathLedger,
        actor: ExactActorRef,
    ) -> Result<TentacleNextResult, CarrierError>;
}
// Append beside native physical carrier. Ten exact source callbacks, not an Encounter interpreter.
#[derive(Debug, Default)]
pub struct TentacleDeathLedger {
    entries: Vec<(CreatureDeathOccurrenceKey, Option<ExactActorRef>)>,
}
#[derive(Debug, Clone, Copy)]
pub struct TentacleNextResult {
    pub newly_committed: bool,
    pub spawned: Option<ExactActorRef>,
    pub position: Option<MovementLocalPosition>,
}
fn crystal_tentacle_line(key: &[u8]) -> Result<&'static [MovementLocalPosition], CarrierError> {
    use oteryn_gameplay_content::content::bosses::tentacles::TENTACLE_SOURCE_MAP_ROWS;
    type Line = (&'static str, Vec<MovementLocalPosition>);
    static LINES: std::sync::LazyLock<Vec<Line>> = std::sync::LazyLock::new(|| {
        TENTACLE_SOURCE_MAP_ROWS
            .iter()
            .map(|row| {
                (
                    row.0,
                    row.1
                        .iter()
                        .map(|&(x, y, floor)| MovementLocalPosition { x, y, floor })
                        .collect(),
                )
            })
            .collect()
    });
    LINES
        .iter()
        .find(|(name, _)| name.as_bytes() == key)
        .map(|(_, line)| line.as_slice())
        .ok_or(CarrierError::CreatureTargetMismatch)
}
impl TentacleCarrierExt for ChannelRuntimeV1 {
    /// Callable only after the root source-specific Map owner removes the line prop.
    /// Data-loader caller must qualify current exact source profile health2500 and map frame.
    /// Creates the existing same species through native admission+initialize; no synthetic identity.
    /// Final-tile transform/removal and ENERGYHIT remain independent WorldObject/presentation work.
    fn commit_tentacle_next(
        &mut self,
        ledger: &mut TentacleDeathLedger,
        actor: ExactActorRef,
    ) -> Result<TentacleNextResult, CarrierError> {
        let owner = self.borrow_combat_death();
        let key = owner.creature_target_identity(actor)?;
        let line = crystal_tentacle_line(key)?;
        let identity = std::str::from_utf8(key)
            .map_err(|_| CarrierError::CreatureTargetMismatch)?
            .to_owned();
        let (death, position) = owner.projected_death(actor)?;
        let next = line
            .iter()
            .position(|p| *p == position)
            .map_or(0, |index| index + 1);
        let at = line.get(next).copied();
        ledger
            .entries
            .retain(|(key, _)| self.encounter_death_is_current(*key));
        if let Some((_, spawned)) = ledger.entries.iter().find(|(key, _)| *key == death) {
            return Ok(TentacleNextResult {
                newly_committed: false,
                spawned: *spawned,
                position: at,
            });
        }
        ledger
            .entries
            .try_reserve(1)
            .map_err(|_| CarrierError::AllocationFailed)?;
        let spawned = if let Some(at) = at {
            Some(self.admit_encounter_actor(&identity, tentacle_health(&identity)?, at)?)
        } else {
            None
        };
        ledger.entries.push((death, spawned));
        Ok(TentacleNextResult {
            newly_committed: true,
            spawned,
            position: at,
        })
    }
}

#[cfg(test)]
#[path = "native_death_tests.rs"]
mod tests;

// Read the existing Creature profiles once, keeping the callback's exact identity check.
#[allow(clippy::expect_used)] // Malformed embedded creature definitions are a build defect.
static HEALTH: std::sync::LazyLock<std::collections::HashMap<String, i64>> =
    std::sync::LazyLock::new(|| {
        let shard: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../../content/creatures/definitions/creatures-01500-01999.json"
        ))
        .expect("creature definitions");
        shard["records"]
            .as_array()
            .expect("creature records")
            .iter()
            .filter_map(|record| {
                let key = record["definition"]["identity"]["key"].as_str()?;
                crystal_tentacle_line(key.as_bytes()).ok()?;
                Some((
                    key.to_owned(),
                    record["authoring"]["profile"]["health"].as_i64()?,
                ))
            })
            .collect()
    });
fn tentacle_health(key: &str) -> Result<i64, CarrierError> {
    HEALTH
        .get(key)
        .copied()
        .ok_or(CarrierError::CreatureTargetMismatch)
}
/// Parses the large embedded content of this module before the node serves.
pub fn preload_content() {
    assert!(!HEALTH.is_empty(), "no embedded tentacle health");
}
