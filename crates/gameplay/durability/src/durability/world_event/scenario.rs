//! Shared scenario progress advances in the same transaction as the native quest receipt.
use super::*;
use oteryn_gameplay_world_change::{
    rules::{Catalogue, Definition, RuleError},
    scenario::{Action, Scenario},
};
use std::sync::OnceLock;

pub(crate) struct Binding {
    definition: &'static Definition,
    scenario: &'static Scenario,
    pub action: Action,
}

pub(crate) fn binding(transition: &str) -> Result<Option<Binding>, DurabilityError> {
    static CATALOGUE: OnceLock<Result<Catalogue, RuleError>> = OnceLock::new();
    let catalogue = CATALOGUE
        .get_or_init(Catalogue::embedded)
        .as_ref()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    Ok(catalogue
        .scenario_action(transition)
        .map(|(definition, scenario, action)| Binding {
            definition,
            scenario,
            action,
        }))
}

pub(crate) struct Progress {
    pub epoch: String,
    key: &'static str,
    before: i64,
    after: i64,
}

impl Binding {
    pub fn matches(&self, quest: &str, completes: bool, change: Option<&str>) -> bool {
        self.scenario.quest == quest
            && completes == (self.action == Action::Reward)
            && change.is_none_or(|key| key == self.definition.key)
    }

    pub async fn admit(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        world: WorldId,
        character: &[u8],
    ) -> Result<Option<Progress>, DurabilityError> {
        let epoch: Option<String> = sqlx::query_scalar("SELECT a.reset_epoch::text FROM game_world_reset_active a WHERE a.world_id=encode($1,'hex')::uuid AND NOT EXISTS(SELECT 1 FROM game_world_reset_jobs j WHERE j.world_id=a.world_id AND j.phase='RETIRING') FOR SHARE OF a")
            .bind(world.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
        let Some(epoch) = epoch else { return Ok(None) };
        let row: Option<(i64, Vec<u8>)> = sqlx::query_as("SELECT counter,definition FROM game_world_change_states WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=$2::text::numeric AND change_key=$3 AND active AND kill_goal IS NULL AND definition IS NOT NULL FOR UPDATE")
            .bind(world.as_bytes().as_slice()).bind(&epoch).bind(&self.definition.key)
            .fetch_optional(&mut **tx).await?;
        let Some((before, stored)) = row else {
            return Ok(None);
        };
        let expected =
            serde_json::to_vec(self.definition).map_err(|_| DurabilityError::InvalidStoredState)?;
        if stored != expected {
            return Ok(None);
        }
        let enrolled: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_event_quest_progress WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=$2::text::numeric AND character_id=encode($3,'hex')::uuid AND quest_key=$4 AND transition_key=$5)")
            .bind(world.as_bytes().as_slice()).bind(&epoch).bind(character)
            .bind(&self.scenario.quest).bind(&self.scenario.enrollment)
            .fetch_one(&mut **tx).await?;
        Ok(self
            .scenario
            .advance(before, self.action, enrolled)
            .map(|after| Progress {
                epoch,
                key: &self.definition.key,
                before,
                after,
            }))
    }
}

impl Progress {
    pub async fn write(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        world: WorldId,
    ) -> Result<(), DurabilityError> {
        if self.before != self.after {
            let changed = sqlx::query("UPDATE game_world_change_states SET counter=$4 WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=$2::text::numeric AND change_key=$3 AND counter=$5")
                .bind(world.as_bytes().as_slice()).bind(&self.epoch).bind(self.key).bind(self.after).bind(self.before)
                .execute(&mut **tx).await?;
            if changed.rows_affected() != 1 {
                return Err(DurabilityError::InvalidStoredState);
            }
        }
        Ok(())
    }
}
