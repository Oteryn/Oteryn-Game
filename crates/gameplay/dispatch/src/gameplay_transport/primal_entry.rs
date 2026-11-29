//! Source-qualified Primal lever admission through the shared W02 handoff owner.
use super::{
    AdmissionRetryBudget, ComposedFreshAdmission, boss_activity::BossCatalogueError,
    connection::AdmittedSession,
};
use crate::content::bosses::activity_template::{
    PinnedActivitySourceRoom, QualifiedActivityRoomTemplate,
};
use crate::durability::activity_handoff::boss_room::BossRoomDefinition;
use crate::durability::activity_handoff::{ActivityHandoffOwner, ActivityRefusal};
use crate::foundation::{ChannelContentPin, MovementLocalPosition};

pub(super) const BOSS: &str = "oteryn:boss.the_primal_menace";
const CREATURE: &str = "oteryn:creature.the_primal_menace";
pub(super) fn is_primal(key: &str) -> bool {
    matches!(key, BOSS | CREATURE)
}

impl ComposedFreshAdmission<'_, '_, '_> {
    fn primal_template(&self) -> Result<QualifiedActivityRoomTemplate, ActivityRefusal> {
        let active = self
            .active_generation
            .ok_or(ActivityRefusal::ContentUnavailable)?;
        let room = self
            .activity_runtimes
            .source_room(PinnedActivitySourceRoom::Primal)
            .ok_or(ActivityRefusal::ContentUnavailable)?;
        let revision = active
            .native_gameplay()
            .and_then(|native| native.training_formula())
            .map(|formula| formula.content_revision())
            .ok_or(ActivityRefusal::ContentUnavailable)?;
        active
            .qualify_primal_activity_template(room, revision)
            .map_err(|_| ActivityRefusal::ContentUnavailable)
    }

    pub(super) async fn prepare_primal_catalogue(
        &self,
        admitted: AdmittedSession,
    ) -> Result<(), BossCatalogueError> {
        let template = self.primal_template()?;
        let active = self
            .active_generation
            .ok_or(ActivityRefusal::ContentUnavailable)?;
        let origin = self
            .effective_rooms()
            .gate_field_step_ingress()
            .ok_or(ActivityRefusal::ContentUnavailable)?;
        let fence = admitted
            .item_fence
            .ok_or(ActivityRefusal::AuthorityRejected)?;
        let actor = admitted
            .runtime_actor
            .ok_or(ActivityRefusal::AuthorityRejected)?;
        let origin_pin = {
            let runtime = self.runtime.lock().await;
            let position = runtime
                .read_actor_position(actor)
                .map_err(|_| ActivityRefusal::AuthorityRejected)?
                .position();
            if !template.lever_positions().iter().any(|cell| {
                (cell.x, cell.y, cell.z) == (position.x, position.y, i32::from(position.floor))
            }) {
                return Err(ActivityRefusal::Position.into());
            }
            let pin = runtime.content_pin();
            let start = pin.entry_start();
            ChannelContentPin::from_activation(
                pin.world_id(),
                pin.activation_sequence(),
                pin.server_artifact_digest(),
                pin.client_artifact_digest(),
                pin.frame_binding_digest(),
                pin.map_revision_digest(),
                (start.x, start.y, start.floor),
            )
        };
        if !active.qualifies_primal_source_lobby(origin, &template) {
            return Err(ActivityRefusal::ContentUnavailable.into());
        }
        let owner = ActivityHandoffOwner::new(self.root.clone());
        let budget = AdmissionRetryBudget::for_root(&admitted.game_session_id, self.root);
        let activated = budget
            .retry_preparation(async || {
                owner
                    .activate_primal_boss_catalogue(
                        self.character,
                        self.holder,
                        fence,
                        active,
                        &template,
                        (origin, &origin_pin),
                    )
                    .await
            })
            .await?;
        if !activated {
            return Err(ActivityRefusal::ContentChanged.into());
        }
        Ok(())
    }

    pub(super) async fn ensure_primal_definition_runtime(
        &self,
        definition: &BossRoomDefinition,
    ) -> Result<(), ActivityRefusal> {
        let template = self.primal_template()?;
        let cell = |p: crate::content::LogicalCell| {
            crate::durability::character_last_position::LastPositionCell {
                x: p.x,
                y: p.y,
                floor: p.z as i16,
            }
        };
        if definition.boss_key != template.boss_key()
            || definition.boss_creature_key != template.creature_key()
            || definition.content_revision != template.content_revision()
            || definition.room_template_key != template.template_key()
            || definition.template_revision != template.template_revision()
            || definition.policy.minimum_players != 1
            || definition.policy.maximum_players != 5
            || definition.policy.minimum_level != 500
            || definition.policy.cooldown_ms != 72_000_000
            || definition.policy.time_limit_ms != 1_200_000
            || definition.after_kill_ms != 60_000
            || definition.lever_positions
                != template
                    .lever_positions()
                    .iter()
                    .copied()
                    .map(cell)
                    .collect::<Vec<_>>()
            || definition.entry_positions
                != template
                    .entry_positions()
                    .iter()
                    .copied()
                    .map(cell)
                    .collect::<Vec<_>>()
            || definition.boss_position != cell(template.boss_position())
            || definition.exit_position != cell(template.exit_position())
        {
            return Err(ActivityRefusal::ContentChanged);
        }
        let boss = definition.boss_position;
        // At12hazard and maximum missingHP, the source's minimum interval is
        // >20s. Twenty minutes admits at most60 waves of6beasts+4Pods. A
        // generous768 fixed slots includes those surviving Fungosaurus and5players.
        self.ensure_pinned_source_runtime(
            PinnedActivitySourceRoom::Primal,
            Some((
                CREATURE,
                MovementLocalPosition {
                    x: boss.x,
                    y: boss.y,
                    floor: boss.floor,
                },
            )),
            768,
        )
        .await?;
        Ok(())
    }
}
