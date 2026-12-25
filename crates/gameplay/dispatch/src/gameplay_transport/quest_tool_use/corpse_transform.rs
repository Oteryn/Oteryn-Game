use super::ComposedFreshAdmission;
use crate::durability::spell_items_abi::SpellItemCell;
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, MovementLocalPosition};
use oteryn_gameplay_domain::domain::condition::{ConditionValues, DotElement};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_foundation::foundation::condition::{
    ApplicationFacts, ConditionDefinition, ConditionProvenance, ConditionSourceKind,
};
use oteryn_gameplay_quests::quest::world_callbacks::{CorpseOutcomeEffect, CorpseTransform};
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
use sha2::{Digest, Sha256};

const SOURCE: &str = "environment:quest-corpse";
const DEFINITION: &str = "environment.quest-corpse-energy";

pub(in crate::gameplay_transport) fn is_corpse_damage(
    provenance: &ConditionProvenance<String>,
) -> bool {
    provenance.source_kind == ConditionSourceKind::Field
        && provenance.source.as_deref() == Some(SOURCE)
        && provenance.definition_key == DEFINITION
        && provenance.lineage.is_none()
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn project_corpse_outcome(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        command: CommandRef,
        rule: &CorpseTransform,
        draw: u8,
        cell: SpellItemCell,
    ) -> Result<(), ()> {
        let selected = rule.outcome(draw).ok_or(())?;
        let at = MovementLocalPosition {
            x: cell.x,
            y: cell.y,
            floor: cell.z.try_into().map_err(|_| ())?,
        };
        let session = command.game_session_id();
        let position = runtime
            .read_actor_position(actor)
            .map_err(|_| ())?
            .position();
        if let Some(map) = self.bundle_map() {
            if let Some(cell) = super::super::quest_callbacks::native(at) {
                map.facts.emit_movement_effect(cell, rule.magic_effect);
            }
            if let Some(cell) = super::super::quest_callbacks::native(position) {
                map.facts
                    .emit_movement_speech(crate::map::facts::MovementSpeech {
                        speaker: actor,
                        position: cell,
                        talk_type: 36,
                        text: selected.message.clone(),
                        captured_name: None,
                    });
            }
        }
        match &selected.effect {
            CorpseOutcomeEffect::None {} | CorpseOutcomeEffect::Item { .. } => {}
            CorpseOutcomeEffect::Spawn { creature } => {
                let native = self
                    .active_generation
                    .and_then(|g| g.native_gameplay())
                    .ok_or(())?;
                native.install_companion_policies(runtime).map_err(|_| ())?;
                let health = runtime
                    .companion_policy(creature)
                    .map_err(|_| ())?
                    .maximum_health;
                // Crystal's extended placement first tries the clicked cell.
                for (dx, dy) in [
                    (0, 0),
                    (-1, 0),
                    (1, 0),
                    (0, -1),
                    (0, 1),
                    (-1, -1),
                    (-1, 1),
                    (1, -1),
                    (1, 1),
                ] {
                    let Some(x) = at.x.checked_add(dx) else {
                        continue;
                    };
                    let Some(y) = at.y.checked_add(dy) else {
                        continue;
                    };
                    if runtime
                        .commit_quest_creature_spawn(&[(
                            creature,
                            health,
                            MovementLocalPosition {
                                x,
                                y,
                                floor: at.floor,
                            },
                        )])
                        .is_ok()
                    {
                        break;
                    }
                }
            }
            CorpseOutcomeEffect::EnergyDamage {
                ticks,
                damage,
                interval_ms,
            } => {
                let damage = u32::from(*damage);
                let total = damage * u32::from(*ticks);
                let definition = ConditionDefinition::new(
                    DEFINITION,
                    1,
                    ConditionValues::DamageOverTime {
                        element: DotElement::Energy,
                        total_min: total,
                        total_max: total,
                        per_tick: damage,
                        interval_ms: u32::from(*interval_ms),
                        delayed: true,
                    },
                )
                .ok_or(())?;
                let digest = Sha256::new()
                    .chain_update(SOURCE)
                    .chain_update(session.as_bytes())
                    .chain_update(command.command_id().get().to_be_bytes())
                    .finalize();
                let mut occurrence = [0; 16];
                occurrence.copy_from_slice(&digest[..16]);
                let root = GameplayDecisionRoot::from_bytes(
                    runtime.content_pin().server_artifact_digest(),
                );
                let now = self.owner_now().get();
                let facts = ApplicationFacts {
                    now,
                    base_speed: 1,
                    mana_shield_capacity: 0,
                    target_reentry_protected: runtime
                        .current_player_reentry_protection(actor, session, now)
                        .map_err(|_| ())?,
                    source_reentry_protected: false,
                    target_is_player: true,
                    decision_root: &root,
                    occurrence: DecisionOccurrenceId::from_bytes(occurrence),
                };
                let mut states = self.states.spell_states.lock().await;
                let current = states.get(runtime, actor, session).ok_or(())?;
                if let Some((mut next, _)) = current.stage_environment_field_contact(
                    SOURCE.into(),
                    &definition,
                    &facts,
                    DotElement::Energy,
                    |_, _, _, _| None,
                ) {
                    next.advance_batch_revision().map_err(|_| ())?;
                    if !states.commit(runtime, actor, session, next) {
                        return Err(());
                    }
                    states.owner_wake.notify_one();
                }
            }
        }
        Ok(())
    }
}
