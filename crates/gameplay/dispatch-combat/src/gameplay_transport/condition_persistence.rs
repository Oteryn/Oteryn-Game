//! General condition logout/login persistence, alongside the existing gourmet save point.

use crate::durability::character_condition_snapshot::CharacterConditionSnapshot;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::item_use::ItemUseError;
use crate::foundation::{ExactActorRef, GameSessionId, RuntimeScopeRefV1};
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::{AdmissionRetryBudget, item_fence_of};
use oteryn_gameplay_domain::domain::condition::ConflictKey;
use oteryn_gameplay_foundation::foundation::condition::ConditionStore;
use std::time::{Duration, Instant};

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static BEFORE_CONDITION_CHECKPOINT: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

pub fn has_world_regeneration(conditions: &ConditionStore<String>) -> bool {
    conditions
        .get(ConflictKey::Recovery)
        .is_some_and(|condition| {
            condition.definition().key() == oteryn_gameplay_dispatch_core::gameplay_transport::cake_event::CAKE_REGENERATION_KEY
        })
        || conditions
            .get(seasonal_regeneration_conflict())
            .is_some_and(|condition| {
                condition.definition().key() == oteryn_gameplay_dispatch_core::gameplay_transport::cake_event::SEASON_REGENERATION_KEY
            })
}

#[derive(Default)]
pub struct PreparedConditions {
    pub conditions: Option<ConditionStore<String>>,
    pub cooldowns: crate::spell::Cooldowns,
}

/// Validate durable data before creating any actor state: a refused retry cannot
/// bypass restore merely because a prior attempt allocated an empty state entry.
pub fn seasonal_regeneration_conflict() -> ConflictKey {
    ConflictKey::SpellRegeneration(
        oteryn_gameplay_dispatch_core::gameplay_transport::cake_event::SEASON_REGENERATION_SUB_ID,
    )
}

pub fn prepare(
    saved: Option<&CharacterConditionSnapshot>,
    lease_generation: u64,
    content_digest: [u8; 32],
    now: u64,
) -> Option<PreparedConditions> {
    let Some(saved) = saved else {
        return Some(PreparedConditions::default());
    };
    if saved.lease_generation >= lease_generation {
        return None;
    }
    // Native source spells advance in whole milliseconds. Keep the fresh store
    // on that same clock so durable food projections can be restored afterwards.
    let mut next =
        ConditionStore::from_persistent_snapshot(&saved.conditions, now / 1000 * 1000).ok()?;
    // Primitive condition values are durable data, not a new content activation.
    // An asset-bearing appearance needs its exact content pin: another release ends the
    // look, never the login. The next save writes the rest under the current pin.
    if saved.content_digest != content_digest {
        next.remove_type(oteryn_gameplay_domain::domain::condition::ConditionType::Outfit);
    }
    Some(PreparedConditions {
        conditions: Some(next),
        cooldowns: prepare_cooldowns(&saved.spell_cooldowns, now, Instant::now())?,
    })
}

/// Rebase durable deadlines onto the admitting runtime's semantic clock.
pub fn prepare_cooldowns(
    saved: &[(String, Instant)],
    owner_now: u64,
    captured_at: Instant,
) -> Option<crate::spell::Cooldowns> {
    use oteryn_gameplay_spell_rules::cast::STAIRHOP_COOLDOWN_KEY;
    use oteryn_simulation_determinism::SemanticTimeMicros;
    let mut cooldowns = crate::spell::Cooldowns::default();
    for (key, deadline) in saved {
        let remaining =
            u64::try_from(deadline.saturating_duration_since(captured_at).as_micros()).ok()?;
        if remaining == 0 {
            continue;
        }
        let deadline = SemanticTimeMicros::from_micros(owner_now.checked_add(remaining)?);
        match key.split_once(':')? {
            ("spell", key) => cooldowns.spells.insert(key.into(), deadline),
            ("group", key) if key != STAIRHOP_COOLDOWN_KEY => {
                cooldowns.groups.insert(key.into(), deadline)
            }
            _ => return None,
        };
    }
    Some(cooldowns)
}

/// Active cooldowns as durable deadlines on this process's clock. The movement
/// stair-hop guard is a transient runtime group and never survives a relog.
pub fn checkpoint_cooldowns(
    cooldowns: &crate::spell::Cooldowns,
    owner_now: u64,
    captured_at: Instant,
) -> Option<Vec<(String, Instant)>> {
    use oteryn_gameplay_spell_rules::cast::STAIRHOP_COOLDOWN_KEY;
    cooldowns
        .canonical_deadlines()
        .into_iter()
        .filter(|(key, deadline)| {
            *deadline > owner_now && key.strip_prefix("group:") != Some(STAIRHOP_COOLDOWN_KEY)
        })
        .map(|(key, deadline)| {
            Some((
                key,
                captured_at.checked_add(Duration::from_micros(deadline - owner_now))?,
            ))
        })
        .collect()
}

/// The stored form of what `state` and its `native` slot hold at `now`, which is `captured_at` on
/// the clock of this process.
pub fn snapshot<S: Clone>(
    state: &crate::spell::cast::PlayerSpellState,
    native: Option<&ConditionStore<S>>,
    (now, captured_at): (u64, Instant),
    pve_logout_deadline: Option<Instant>,
    lease_generation: u64,
    content_digest: [u8; 32],
) -> Option<CharacterConditionSnapshot> {
    let spell_cooldowns = checkpoint_cooldowns(&state.cooldowns, now, captured_at)?;
    let live = state.owned_conditions();
    // Only the durable world deadline controls how long Cake lasts.
    let personal = has_world_regeneration(live).then(|| {
        let mut personal = live.clone();
        if live.get(ConflictKey::Recovery).is_some_and(|condition| {
            condition.definition().key() == oteryn_gameplay_dispatch_core::gameplay_transport::cake_event::CAKE_REGENERATION_KEY
        }) {
            personal.dispel_key(ConflictKey::Recovery);
        }
        if live
            .get(seasonal_regeneration_conflict())
            .is_some_and(|condition| {
                condition.definition().key() == oteryn_gameplay_dispatch_core::gameplay_transport::cake_event::SEASON_REGENERATION_KEY
            })
        {
            personal.dispel_key(seasonal_regeneration_conflict());
        }
        personal
    });
    Some(CharacterConditionSnapshot {
        lease_generation,
        content_digest,
        conditions: personal
            .as_ref()
            .unwrap_or(live)
            .persistent_snapshot_with_native(native, now)
            .ok()?,
        pve_logout_deadline,
        spell_cooldowns,
    })
}

/// Nothing runs: the next login finds the same as without a snapshot.
pub fn is_bare(saved: &CharacterConditionSnapshot) -> bool {
    saved.pve_logout_deadline.is_none()
        && saved.spell_cooldowns.is_empty()
        && saved
            .conditions
            .get("conditions")
            .and_then(serde_json::Value::as_array)
            .is_some_and(Vec::is_empty)
}

pub fn restore(
    state: &mut crate::spell::cast::PlayerSpellState,
    prepared: PreparedConditions,
    gourmet: oteryn_gameplay_domain::domain::hireling::food::GourmetConditions,
    now_us: u64,
    bed_rest: Option<[u32; 4]>,
) -> Option<()> {
    use oteryn_gameplay_domain::domain::condition::ConditionType;
    if let Some(mut next) = prepared.conditions {
        // These two families already have a durable native USE/checkpoint owner.
        // A prior logout snapshot cannot resurrect or refresh their source rows.
        for key in [ConflictKey::Attributes, ConflictKey::Speed] {
            if let Some(kind) = next
                .get(key)
                .filter(|i| i.definition().key().starts_with("item.hireling.gourmet.i"))
                .map(|i| i.definition().condition_type())
            {
                next.remove_type(kind);
            }
        }
        // The world clock continues during logout. Refresh this condition from
        // its authoritative remaining interval on the next live condition turn.
        if has_world_regeneration(&next) {
            next.dispel_key(ConflictKey::Recovery);
        }
        // A qualified bed rest may have consumed food while the actor was offline.
        if bed_rest.is_some() {
            next.remove_type(ConditionType::FoodRegeneration);
        }
        let before = state.owned_conditions().clone();
        state.apply_batch_conditions(&before, &next).ok()?;
        if let Some(rest) = bed_rest {
            state.restore_bed_rest(rest, now_us)?;
        }
    }
    crate::spell::actor_conditions::restore_gourmet_food(state, gourmet, now_us / 1000).ok()?;
    state.cooldowns = prepared.cooldowns;
    Some(())
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    pub async fn restore_pve_logout_block(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        saved: Option<&CharacterConditionSnapshot>,
    ) -> bool {
        let Some(deadline) = saved.and_then(|saved| saved.pve_logout_deadline) else {
            return true;
        };
        let mut attack = self.states.attack.lock().await;
        let remaining = deadline.saturating_duration_since(Instant::now());
        let Ok(remaining_us) = u64::try_from(remaining.as_micros()) else {
            return false;
        };
        remaining_us == 0
            || attack.restore_in_fight(runtime, actor, session, self.host.owner_now(), remaining_us)
    }

    /// The conditions, cooldowns and logout block of a living player of this Channel, for its list.
    /// `None` for a dead one: its death and its respawn write what is left of them.
    pub async fn present_conditions(
        &self,
        actor: ExactActorRef,
        session: crate::durability::channel_batch::SaveSession,
    ) -> Option<crate::durability::channel_batch::ConditionValue> {
        let runtime = self.runtime.lock().await;
        runtime
            .player_control_facts(actor, session.game_session)
            .ok()?;
        let in_fight = {
            let attack = self.states.attack.lock().await;
            attack.in_fight_until(actor, session.game_session, self.host.owner_now())
        };
        let states = self.states.spell_states.lock().await;
        if states.is_dead(actor) {
            return None;
        }
        let state = states.get(&runtime, actor, session.game_session)?;
        let (now, taken_at) = (self.host.owner_now().get(), Instant::now());
        let pve_logout_deadline = in_fight.and_then(|until| {
            taken_at.checked_add(Duration::from_micros(until.get().checked_sub(now)?))
        });
        let native = runtime
            .actor_conditions_at(actor, Some(session.game_session), now)
            .ok()?;
        let snapshot = snapshot(
            state,
            Some(native),
            (now, taken_at),
            pve_logout_deadline,
            session.lease_generation,
            runtime.content_pin().server_artifact_digest(),
        )?;
        Some(crate::durability::channel_batch::ConditionValue { taken_at, snapshot })
    }

    /// Called only after the release fence stops this actor's mutation lanes.
    pub async fn save_conditions_at_actor_end(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(barrier) = BEFORE_CONDITION_CHECKPOINT.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let store = FreshAdmissionStore::from_root(self.root.clone());
        let budget = AdmissionRetryBudget::for_command(self.root);
        let Ok((current, _)) = budget
            .retry_durability("condition_session", || store.current_session_at(session))
            .await
        else {
            return false;
        };
        let Some(fence) = item_fence_of(current) else {
            return false;
        };
        let saved = {
            let runtime = self.runtime.lock().await;
            let valid = match fence.runtime_scope {
                RuntimeScopeRefV1::Channel {
                    world_id,
                    channel_id,
                } => {
                    let binding = runtime.binding();
                    binding.world_id() == world_id
                        && binding.channel_id() == Some(channel_id)
                        && binding.scope_generation() == fence.scope_ownership_generation
                        && runtime.player_control_facts(actor, session).is_ok()
                }
                RuntimeScopeRefV1::Instance { .. } => {
                    runtime.house_actor_state(actor, session).is_ok_and(|h| {
                        h.scope == fence.runtime_scope
                            && h.generation == fence.scope_ownership_generation
                    })
                }
            };
            if !valid {
                return true;
            }
            let Ok(states) = self.states.spell_states.try_lock() else {
                return false;
            };
            let Some((_, _, state)) = states
                .actors
                .iter()
                .find(|(a, s, _)| *a == actor && *s == session)
            else {
                return true;
            };
            let dead = states.is_dead(actor);
            let Ok(attack) = self.states.attack.try_lock() else {
                return false;
            };
            let now = self.host.owner_now();
            let captured_at = Instant::now();
            let pve_logout_deadline = if dead {
                None
            } else {
                attack
                    .in_fight_until(actor, session, now)
                    .and_then(|until| {
                        captured_at.checked_add(Duration::from_micros(until.get() - now.get()))
                    })
            };
            drop(attack);
            let now = now.get();
            let native = if dead {
                // The spell owner has settled death. The native slot may still
                // hold pre-death conditions until its respawn step clears them.
                None
            } else {
                let native = match fence.runtime_scope {
                    RuntimeScopeRefV1::Channel { .. } => {
                        runtime.actor_conditions_at(actor, Some(session), now)
                    }
                    RuntimeScopeRefV1::Instance { .. } => {
                        runtime.house_actor_conditions_at(actor, session, now)
                    }
                };
                let Ok(native) = native else {
                    return false;
                };
                Some(native)
            };
            let Some(saved) = snapshot(
                state,
                native,
                (now, captured_at),
                pve_logout_deadline,
                fence.character_lease_generation,
                runtime.content_pin().server_artifact_digest(),
            ) else {
                return false;
            };
            saved
        };
        // Never retain runtime/player locks across the database await. The release
        // fence remains held, and SQL independently locks and proves the live lease.
        let result = budget
            .retry_durability("condition_save", async || {
                match self
                    .root
                    .save_character_conditions(
                        self.character,
                        self.holder,
                        fence,
                        *self.channel_id.as_bytes(),
                        saved.clone(),
                    )
                    .await
                {
                    Err(ItemUseError::Unavailable(error)) => Err(error),
                    result => Ok(result),
                }
            })
            .await;
        matches!(result, Ok(Ok(()) | Err(ItemUseError::AuthorityRejected)))
    }
}
