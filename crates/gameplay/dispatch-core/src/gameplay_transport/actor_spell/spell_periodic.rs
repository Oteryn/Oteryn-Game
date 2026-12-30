//! Core part of `gameplay_transport::actor_spell::spell_periodic`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::ChannelSpellStates;
use super::qualified_protection_zone;
use crate::content::ReferenceItemField;
use crate::content::ReferenceItemType;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::spell_item_transaction::StandingTileRead;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use oteryn_gameplay_domain::domain::condition::DotElement;
use oteryn_gameplay_durability::durability::native_world_items::SpellGroundTarget;
use oteryn_gameplay_foundation::foundation::condition::TickFacts;
use oteryn_protocol_oteryn::actor_spell::ActorVitals;

pub fn standing_element(
    read: &StandingTileRead,
    source: &NativeGameplayState,
) -> Option<Option<DotElement>> {
    for item in read.items() {
        let policy = source.item_policy(
            &item.definition.production_key,
            &item.definition.revision_ref,
        )?;
        let record = policy.record();
        let ReferenceItemField::Known(classification) = &record.semantics.classification else {
            return None;
        };
        match classification.item_type {
            ReferenceItemField::Known(ReferenceItemType::MagicField) => {
                return record.attributes.field_condition.as_ref()?.element().ok();
            }
            ReferenceItemField::Known(_) | ReferenceItemField::NotApplicable => {}
            ReferenceItemField::Unknown | ReferenceItemField::Conflict => return None,
        }
    }
    Some(None)
}

/// What one static top Item says about a standing field (COND-1c).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StaticItemFact {
    /// The Item has no qualified policy: its field semantics are missing, so Unknown.
    NoPolicy,
    /// A known Item that is not a field.
    Plain,
    /// A known field Item; `None` when its element is not resolvable.
    Field(Option<Option<DotElement>>),
    /// A classification that is not known.
    Unknown,
}

pub fn fold_static(facts: impl IntoIterator<Item = StaticItemFact>) -> Option<Option<DotElement>> {
    // The first field wins, but every later Item is still checked: one without qualified
    // semantics could be the matching field, so it makes the whole tile Unknown.
    let mut field = Some(None);
    let mut seen_field = false;
    for fact in facts {
        match fact {
            StaticItemFact::NoPolicy | StaticItemFact::Unknown => return None,
            StaticItemFact::Plain => {}
            StaticItemFact::Field(element) => {
                if !seen_field {
                    seen_field = true;
                    field = element;
                }
            }
        }
    }
    field
}

/// The field a bundle tile carries as a static top Item: the bundle's fields are not
/// `game_item_ground_locations` rows. Missing metadata is Unknown, so no damage is consumed.
pub fn static_element(
    tile: &crate::content::QualifiedSpellTile,
    source: &NativeGameplayState,
) -> Option<Option<DotElement>> {
    fold_static(tile.top_source_ids().iter().map(|id| {
        let Some(policy) = source.item_policy_for_source_id(*id) else {
            return StaticItemFact::NoPolicy;
        };
        let record = policy.record();
        let ReferenceItemField::Known(classification) = &record.semantics.classification else {
            return StaticItemFact::Unknown;
        };
        match classification.item_type {
            ReferenceItemField::Known(ReferenceItemType::MagicField) => StaticItemFact::Field(
                record
                    .attributes
                    .field_condition
                    .as_ref()
                    .and_then(|f| f.element().ok()),
            ),
            ReferenceItemField::Known(_) | ReferenceItemField::NotApplicable => {
                StaticItemFact::Plain
            }
            ReferenceItemField::Unknown | ReferenceItemField::Conflict => StaticItemFact::Unknown,
        }
    }))
}

/// Ground Items and static bundle Items are two sources of the one standing fact: a known field
/// wins, Unknown on either side stays Unknown (no damage consumed).
pub fn combine_elements(
    dynamic: Option<Option<DotElement>>,
    fixed: Option<Option<DotElement>>,
) -> Option<Option<DotElement>> {
    match (dynamic?, fixed?) {
        (Some(element), _) | (None, Some(element)) => Some(Some(element)),
        (None, None) => Some(None),
    }
}

impl ChannelSpellStates {
    /// A preview is read-only. Creature-origin and self-inflicted damage use
    /// the existing HP, conditions and death owner.
    /// Player/unknown provenance continues through the independent PvP path.
    pub fn tick_current_creature_field_damage(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        now: oteryn_simulation_determinism::SemanticTimeMicros,
        facts: TickFacts,
        native: Option<&NativeGameplayState>,
    ) -> Option<Option<(u64, ActorVitals)>> {
        use oteryn_gameplay_foundation::foundation::condition::{ConditionSourceKind, TickKind};
        let before = self.get(runtime, actor, session)?;
        let preview = crate::spell::actor_conditions::stage_source_owner_cycle(
            before,
            now,
            Some(facts),
            None,
        )
        .ok()??;
        // CONDITIONS-0 §3.5: an agony hit the cycle could not deal (lethal) is a creature hit
        // for this death-capable owner as well.
        let hit = |kind: TickKind| matches!(kind, TickKind::Damage { .. } | TickKind::Agony { .. });
        // Drowning and self-inflicted damage carry no attack authority.
        let environment = |t: &oteryn_gameplay_foundation::foundation::condition::ConditionTick<
            String,
        >| {
            t.provenance.is_unattributed() || t.provenance.is_self_inflicted() || (matches!(t.kind, TickKind::Damage { .. })
                && (crate::gameplay_transport::paced_movement::underwater_drown::is_environment_drown(
                    &t.provenance,
                ) || crate::gameplay_transport::quest_tool_use::corpse_transform::is_corpse_damage(&t.provenance)
                    || super::npc_hazard::is_greeting_damage(&t.provenance)
                    || crate::gameplay_transport::encounter_phases::is_curse(&t.provenance)))
        };
        if !preview.combat_ticks.iter().any(|t| {
            hit(t.kind)
                && (t.provenance.source_kind == ConditionSourceKind::Creature || environment(t))
        }) {
            return None;
        }
        if preview.combat_ticks.iter().any(|t| {
            hit(t.kind)
                && !environment(t)
                && (t.provenance.source_kind != ConditionSourceKind::Creature
                    || !t
                        .provenance
                        .source
                        .as_deref()
                        .is_some_and(|s| s.starts_with("creature:")))
        }) {
            return Some(None);
        }
        // Immutable Creature field provenance remains historical after caster
        // retirement, but never survives a foreign/current content generation.
        for tick in &preview.combat_ticks {
            if let Some(key) = tick
                .provenance
                .source
                .as_deref()
                .filter(|key| key.starts_with("creature:field:"))
            {
                let Some(origin)=crate::durability::spell_items_abi::DurableCreatureFieldOrigin::from_condition_source(key) else{return Some(None);};
                if !native.is_some_and(|content| origin.matches_current_content(runtime, content)) {
                    return Some(None);
                }
            }
        }
        // This ID scopes the owner pass only; actual DOT occurrence/provenance
        // is issued by the retained canonical ConditionStore, not this value.
        let mut bytes = actor.placement_identity();
        for (i, b) in now.get().to_be_bytes().iter().enumerate() {
            bytes[i] ^= *b;
        }
        let receipt = self.tick_source_player_conditions(
            runtime,
            actor,
            session,
            oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(bytes),
            facts,
            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now.get()),
        );
        Some(receipt.and_then(|r| {
            self.get(runtime, actor, session)
                .map(|s| (r.revision, s.vitals()))
        }))
    }

    /// The sealed read came from the real current DB owner. The caller keeps
    /// runtime/state locked; current physical position/pin are compared again.
    #[allow(
        clippy::too_many_arguments,
        reason = "the owner turn binds every independently resolved fact explicitly"
    )]
    pub fn tick_with_standing_read(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        cells: &crate::content::NativeEntryMovementCells,
        room: &crate::content::QualifiedNativeEntryRoom,
        source: &NativeGameplayState,
        actor: ExactActorRef,
        session: GameSessionId,
        now: oteryn_simulation_determinism::SemanticTimeMicros,
        read: &StandingTileRead,
    ) -> Option<(u64, ActorVitals)> {
        if read.fence().game_session_id != session
            || read.fence().runtime_scope != runtime.binding().runtime_scope()
            || read.fence().scope_ownership_generation != runtime.binding().scope_generation()
            || read.content_digest() != runtime.content_pin().server_artifact_digest()
            || !runtime
                .player_control_facts(actor, session)
                .is_ok_and(|f| f.control_loss.is_none())
        {
            return None;
        }
        let snapshot = runtime.borrow_movement_position().read(actor).ok()?;
        if snapshot.context() != runtime.pinned_movement_context()
            || SpellGroundTarget::from_native_owner(room, runtime, snapshot.position())
                .ok()?
                .ne(read.target())
        {
            return None;
        }
        let in_protection_zone = qualified_protection_zone(runtime, cells, actor)?;
        let standing_on_field = if in_protection_zone {
            None
        } else {
            let static_tile = cells
                .spell_tiles()
                .lookup(
                    cells.scope(),
                    crate::content::LogicalCell {
                        x: snapshot.position().x,
                        y: snapshot.position().y,
                        z: i32::from(snapshot.position().floor),
                    },
                )
                .ok();
            let dynamic = standing_element(read, source);
            let fixed = match static_tile {
                Some(tile) => static_element(&tile, source),
                None => Some(None),
            };
            let element = combine_elements(dynamic, fixed);
            let Some(element) = element else {
                // Missing field semantics cannot consume damage. Non-damage
                // ticks depend on the independently qualified PZ, however.
                return self.tick_in_environment(runtime, cells, actor, session, now);
            };
            element
        };
        if let Some(source_result) = self.tick_current_creature_field_damage(
            runtime,
            actor,
            session,
            now,
            TickFacts {
                in_protection_zone,
                standing_on_field,
            },
            Some(source),
        ) {
            return source_result;
        }
        let stamp = runtime.issue_owner_work().ok()?;
        let before = self.get(runtime, actor, session)?;
        let prepared_result = crate::spell::periodic_execution::stage_player_periodic_turn(
            runtime,
            before,
            actor,
            session,
            stamp,
            now,
            TickFacts {
                in_protection_zone,
                standing_on_field,
            },
            // Player fields use the fenced transaction below. Other player
            // conditions still need their own current PvP authorization here;
            // a source receipt/session string cannot grant it.
            |_| false,
        );
        let prepared = match prepared_result {
            Ok(Some(prepared)) => prepared,
            Ok(None) => return None,
            Err(_) => {
                // An unknown PvP grant leaves DOT pending; independently
                // qualified expiry, Serene and regeneration may still commit.
                let cycle =
                    crate::spell::actor_conditions::stage_source_owner_cycle_without_damage(
                        before,
                        now,
                        TickFacts {
                            in_protection_zone,
                            standing_on_field,
                        },
                        None,
                    )
                    .ok()??;
                if !cycle.combat_ticks.is_empty() {
                    return None;
                }
                let state = self.get_mut(runtime, actor, session)?;
                *state = cycle.next;
                return cycle
                    .publish_vitals
                    .then(|| (state.revision(), state.vitals()));
            }
        };
        if !runtime.owner_fence().ok()?.accepts_stamp(prepared.stamp())
            || prepared.actor() != actor
            || prepared.session() != session
            || self.get(runtime, actor, session)? != prepared.predecessor()
        {
            return None;
        }
        let (next, publish) = prepared.into_successor();
        let state = self.get_mut(runtime, actor, session)?;
        let before = std::mem::replace(state, next);
        let state = self.get(runtime, actor, session)?;
        self.committed_cooldowns(runtime, actor, session, &before, state, None);
        publish.then(|| (state.revision(), state.vitals()))
    }
}
