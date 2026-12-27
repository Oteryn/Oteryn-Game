//! Source-qualified Primal lever admission through the shared W02 handoff owner.
#[cfg(test)]
use crate::content::bosses::activity_template::primal;

use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use crate::content::bosses::activity_template::{
    PinnedActivitySourceRoom, QualifiedActivityRoomTemplate,
};
use crate::durability::activity_handoff::ActivityRefusal;
use crate::durability::activity_handoff::boss_room::BossRoomDefinition;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::primal_entry::{
    BOSS, is_primal,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn primal_template(&self) -> Result<QualifiedActivityRoomTemplate, ActivityRefusal> {
        let active = self
            .active_generation
            .ok_or(ActivityRefusal::ContentUnavailable)
            .inspect_err(|_| {
                #[cfg(test)]
                eprintln!("PR3056_PRIMAL_ENTRY stage=active_generation refusal=ContentUnavailable");
            })?;
        let room = self
            .activity_runtimes
            .source_room(PinnedActivitySourceRoom::Primal)
            .ok_or(ActivityRefusal::ContentUnavailable)
            .inspect_err(|_| {
                #[cfg(test)]
                eprintln!(
                    "PR3056_PRIMAL_ENTRY stage=registered_source_room refusal=ContentUnavailable"
                );
            })?;
        let revision = active
            .native_gameplay()
            .and_then(|native| native.training_formula())
            .map(|formula| formula.content_revision())
            .ok_or(ActivityRefusal::ContentUnavailable)
            .inspect_err(|_| {
                #[cfg(test)]
                eprintln!("PR3056_PRIMAL_ENTRY stage=training_revision refusal=ContentUnavailable");
            })?;
        active
            .qualify_primal_activity_template(room, revision)
            .map_err(|_error| {
                #[cfg(test)]
                {
                    let native = active.native_gameplay();
                    eprintln!(
                        "PR3056_PRIMAL_ENTRY stage=qualified_template refusal={_error:?} closure={} callbacks={} pod_present={} corpse_present={}",
                        native.is_some_and(|native| crate::content::bosses::primal_closure::qualify(native).is_some()),
                        native.is_some_and(|native| native.qualifies_primal_callbacks(active.identity().server_artifact_digest())),
                        native.is_some_and(|native| native.item_policy(primal::PRIMAL_POD, "definition-r1").is_some()),
                        native.is_some_and(|native| native.reward_table().row(primal::PRIMAL_CREATURE).ok().is_some_and(|reward| reward.corpse_item.is_some())),
                    );
                }
                ActivityRefusal::ContentUnavailable
            })
    }
    pub(super) async fn prepare_primal_catalogue(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
    ) -> Result<(), ActivityRefusal> {
        self.quests()
            .prepare_primal_catalogue(admitted, command_id)
            .await
    }
    pub(super) async fn ensure_primal_definition_runtime(
        &self,
        definition: &BossRoomDefinition,
    ) -> Result<(), ActivityRefusal> {
        self.quests()
            .ensure_primal_definition_runtime(definition)
            .await
    }
}
