//! Source-qualified Primal lever admission through the shared W02 handoff owner.

use crate::content::bosses::activity_template::QualifiedActivityRoomTemplate;
use crate::content::bosses::activity_template::{PinnedActivitySourceRoom, primal};
use crate::durability::activity_handoff::boss_room::BossRoomDefinition;
use crate::durability::activity_handoff::{ActivityHandoffOwner, ActivityRefusal};
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;

pub const BOSS: &str = primal::BOSS_KEY;

pub fn is_primal(key: &str) -> bool {
    key == BOSS || key == primal::PRIMAL_CREATURE
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn prepare_primal_catalogue(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
    ) -> Result<(), ActivityRefusal> {
        let template = self.primal_template()?;
        let active = self
            .active_generation
            .ok_or(ActivityRefusal::ContentUnavailable)?;
        let origin = self
            .effective_rooms()
            .gate_field_step_ingress()
            .ok_or(ActivityRefusal::ContentUnavailable)
            .inspect_err(|_| {
                #[cfg(any(test, feature = "test-support"))]
                eprintln!("PR3056_PRIMAL_ENTRY stage=source_lobby_room refusal=ContentUnavailable");
            })?;
        let origin_pin = {
            let runtime = self.runtime.lock().await;
            let pin = runtime.content_pin();
            let start = pin.entry_start();
            crate::foundation::ChannelContentPin::from_activation(
                pin.world_id(),
                pin.activation_sequence(),
                pin.server_artifact_digest(),
                pin.client_artifact_digest(),
                pin.frame_binding_digest(),
                pin.map_revision_digest(),
                (start.x, start.y, start.floor),
            )
        };
        let world_origin = active
            .qualify_published_world_context(origin, &origin_pin)
            .map(|_| (origin, &origin_pin));
        // The published World has its own pinned bundle. Only private lobbies
        // use the captured source cells as their origin proof.
        if world_origin.is_none() && !active.qualifies_primal_source_lobby(origin, &template) {
            #[cfg(any(test, feature = "test-support"))]
            eprintln!(
                "PR3056_PRIMAL_ENTRY stage=source_lobby_qualification refusal=ContentUnavailable"
            );
            return Err(ActivityRefusal::ContentUnavailable);
        }
        let fence = admitted
            .item_fence
            .ok_or(ActivityRefusal::AuthorityRejected)?;
        let owner = ActivityHandoffOwner::new(self.root.clone());
        let budget = AdmissionRetryBudget::for_root(&admitted.game_session_id, self.root);
        let activated = budget
            .retry_preparation(async || {
                owner.activate_primal_boss_catalogue(self.character, self.holder, fence, active, &template, origin, world_origin).await
            })
            .await
            .map_err(|error| {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                    "event=boss_activity_refused phase=primal_catalogue error={error:?} command_id={command_id}",
                ));
                if oteryn_gameplay_dispatch_core::gameplay_transport::transient_preparation(&error) {
                    ActivityRefusal::ContentUnavailable
                } else {
                    ActivityRefusal::AuthorityRejected
                }
            })?;
        if !activated {
            #[cfg(any(test, feature = "test-support"))]
            eprintln!("PR3056_PRIMAL_ENTRY stage=catalogue_activation refusal=ContentChanged");
            return Err(ActivityRefusal::ContentChanged);
        }
        #[cfg(any(test, feature = "test-support"))]
        eprintln!("PR3056_PRIMAL_ENTRY stage=catalogue_activation accepted");
        Ok(())
    }

    pub async fn ensure_primal_definition_runtime(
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
            || definition.policy.minimum_players != primal::MINIMUM_PLAYERS as usize
            || definition.policy.maximum_players != primal::PRIMAL_SLOTS
            || definition.policy.minimum_level != primal::MINIMUM_LEVEL
            || definition.policy.cooldown_ms != u64::from(template.cooldown_seconds()) * 1000
            || definition.policy.time_limit_ms != u64::from(primal::TIME_LIMIT_SECONDS) * 1000
            || definition.after_kill_ms != u64::from(primal::AFTER_KILL_SECONDS) * 1000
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
        self.host
            .ensure_pinned_source_runtime(
                PinnedActivitySourceRoom::Primal,
                Some((
                    primal::PRIMAL_CREATURE,
                    MovementLocalPosition {
                        x: boss.x,
                        y: boss.y,
                        floor: boss.floor,
                    },
                )),
                768,
            )
            .await
            .inspect_err(|_error| {
                #[cfg(any(test, feature = "test-support"))]
                eprintln!("PR3056_PRIMAL_ENTRY stage=pinned_runtime refusal={_error:?}");
            })?;
        #[cfg(any(test, feature = "test-support"))]
        eprintln!("PR3056_PRIMAL_ENTRY stage=pinned_runtime accepted");
        Ok(())
    }
}

#[test]
pub fn loads_primal_entry() {
    assert!(primal::PRIMAL_CREATURE.starts_with("oteryn:creature."));
    assert!(primal::MINIMUM_PLAYERS as usize <= primal::PRIMAL_SLOTS);
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub fn primal_template(&self) -> Result<QualifiedActivityRoomTemplate, ActivityRefusal> {
        let active = self
            .active_generation
            .ok_or(ActivityRefusal::ContentUnavailable)
            .inspect_err(|_| {
                #[cfg(any(test, feature = "test-support"))]
                eprintln!("PR3056_PRIMAL_ENTRY stage=active_generation refusal=ContentUnavailable");
            })?;
        let room = self
            .host
            .activity_source_room(PinnedActivitySourceRoom::Primal)
            .ok_or(ActivityRefusal::ContentUnavailable)
            .inspect_err(|_| {
                #[cfg(any(test, feature = "test-support"))]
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
                #[cfg(any(test, feature = "test-support"))]
                eprintln!("PR3056_PRIMAL_ENTRY stage=training_revision refusal=ContentUnavailable");
            })?;
        active
            .qualify_primal_activity_template(room, revision)
            .map_err(|_error| {
                #[cfg(any(test, feature = "test-support"))]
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
}
