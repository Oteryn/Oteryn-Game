//! Core part of `gameplay_transport::condition_status`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::actor_spell::ChannelSpellStates;
use super::connection::AdmittedSession;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_gameplay_domain::domain::condition::ConditionGate;
use oteryn_gameplay_domain::domain::condition::ConditionType;
use oteryn_gameplay_domain::domain::condition::DotElement;
use oteryn_gameplay_domain::domain::condition::StatusKind;
use oteryn_gameplay_foundation::foundation::condition::ConditionStore;
use oteryn_protocol_oteryn::condition_status::ActiveCondition;
use oteryn_protocol_oteryn::condition_status::CAPABILITY_CONDITION_STATUS_V1;
use oteryn_protocol_oteryn::condition_status::ConditionStatus;
use oteryn_protocol_oteryn::condition_status::MAX_CONDITION_STATUS_COUNT;

pub fn catalogue(kind: ConditionType) -> Option<(u8, u8)> {
    Some(match kind {
        ConditionType::DamageOverTime(element) => (
            match element {
                DotElement::Poison => 1,
                DotElement::Fire => 2,
                DotElement::Energy => 3,
                DotElement::Bleeding => 4,
                DotElement::Drown => 5,
                DotElement::Freezing => 6,
                DotElement::Dazzled => 7,
                DotElement::Cursed => 8,
            },
            0,
        ),
        ConditionType::Status(status) => (
            match status {
                StatusKind::Invisible => 9,
                StatusKind::Drunk => 10,
                StatusKind::Rooted => 11,
                StatusKind::Feared => 12,
            },
            0,
        ),
        ConditionType::Invisible => (9, 0),
        ConditionType::Haste => (13, 0),
        ConditionType::Paralysis => (14, 0),
        ConditionType::FoodRegeneration => (15, 0),
        ConditionType::Recovery => (16, 0),
        ConditionType::ManaShield => (17, 0),
        ConditionType::Light => (18, 0),
        ConditionType::Attributes => (19, 0),
        ConditionType::SpellSkills(id) => (20, id),
        ConditionType::SpellRegeneration(id) => (21, u8::try_from(id).ok()?),
        ConditionType::Outfit => (22, 0),
        ConditionType::IntenseHex => (23, 0),
        ConditionType::Gate(gate) => (
            match gate {
                ConditionGate::Muted => 24,
                ConditionGate::Pacified => 25,
                ConditionGate::Powerless => 26,
            },
            0,
        ),
        ConditionType::Agony => (27, 0),
    })
}

pub fn merge(
    conditions: &mut std::collections::BTreeMap<(u8, u8), i64>,
    key: (u8, u8),
    remaining: i64,
) {
    conditions
        .entry(key)
        .and_modify(|current| {
            *current = if *current == -1 || remaining == -1 {
                -1
            } else {
                (*current).max(remaining)
            };
        })
        .or_insert(remaining);
}

pub fn append<S: Clone>(
    conditions: &mut std::collections::BTreeMap<(u8, u8), i64>,
    store: &ConditionStore<S>,
    now: u64,
) -> Option<()> {
    for (kind, remaining) in store.visible_statuses(now) {
        // The monster-only source marker is not a byte-sized player icon.
        // Refuse an unrepresentable player snapshot instead of truncating it.
        let key = catalogue(kind)?;
        merge(conditions, key, remaining);
    }
    Some(())
}

pub fn snapshot(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    now: u64,
) -> Option<ConditionStatus> {
    if runtime
        .player_control_facts(actor, session)
        .ok()?
        .control_loss
        .is_some()
    {
        return None;
    }
    let state = states.get(runtime, actor, session)?;
    let native = runtime
        .actor_conditions_at(actor, Some(session), now)
        .ok()?;
    project(state, native, now)
}

fn project(
    state: &crate::spell::cast::PlayerSpellState,
    native: &ConditionStore<ExactActorRef>,
    now: u64,
) -> Option<ConditionStatus> {
    if !state.owned_conditions().accepts_time(now) {
        return None;
    }
    let mut conditions = std::collections::BTreeMap::new();
    append(&mut conditions, state.owned_conditions(), now)?;
    append(&mut conditions, native, now)?;
    let equipment = [
        (
            catalogue(ConditionType::Invisible)?,
            state
                .equipped_invisibility_sources()
                .iter()
                .filter_map(|item| state.equipped_remaining_ms(item, now))
                .max(),
        ),
        (
            // Sub-id zero denotes native equipment regeneration.
            catalogue(ConditionType::SpellRegeneration(0))?,
            state
                .equipped_regeneration()
                .iter()
                .filter_map(|clock| state.equipped_remaining_ms(&clock.worn.item, now))
                .max(),
        ),
    ];
    for (key, remaining) in equipment {
        let Some(remaining) = remaining else { continue };
        if conditions.len() == MAX_CONDITION_STATUS_COUNT && !conditions.contains_key(&key) {
            // Keep the worn entries and the existing wire bound at a full snapshot.
            let last_unworn = conditions
                .keys()
                .rev()
                .find(|key| {
                    !equipment
                        .iter()
                        .any(|(worn, time)| worn == *key && time.is_some())
                })
                .copied()?;
            conditions.remove(&last_unworn);
        }
        merge(&mut conditions, key, remaining);
    }
    Some(ConditionStatus {
        conditions: conditions
            .into_iter()
            .map(|((icon, sub_id), remaining_ms)| ActiveCondition {
                icon,
                sub_id,
                remaining_ms,
            })
            .collect(),
    })
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn condition_status_page(&self, admitted: AdmittedSession) -> Option<Vec<u8>> {
        if !admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_CONDITION_STATUS_V1)
        {
            return None;
        }
        let fence = admitted.item_fence?;
        if fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            return None;
        }
        let actor = admitted.runtime_actor?;
        let runtime = self.runtime.lock().await;
        if fence.runtime_scope != actor.runtime_scope() {
            let states = self.states.spell_states.try_lock().ok()?;
            let state =
                states.house_spell_state(&runtime, actor, admitted.game_session_id, fence)?;
            let now = self.owner_now().get();
            let native = runtime
                .house_actor_conditions_at(actor, admitted.game_session_id, now)
                .ok()?;
            return project(state, native, now)?.encode();
        }
        let lease = runtime
            .bound_attacker_lease(actor, admitted.game_session_id)
            .ok()?;
        if lease.character_id().as_bytes() != fence.character_id.as_bytes()
            || lease.generation() != fence.character_lease_generation
        {
            return None;
        }
        let states = self.states.spell_states.try_lock().ok()?;
        snapshot(
            &runtime,
            &states,
            actor,
            admitted.game_session_id,
            self.owner_now().get(),
        )?
        .encode()
    }
}
