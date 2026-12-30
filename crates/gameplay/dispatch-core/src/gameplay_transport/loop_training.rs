//! Core part of `gameplay_transport::loop_training`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod exercise;
pub mod multi_statue;

use super::connection::AdmissionRefusal;
use super::connection::AdmittedSession;
use super::connection::FirstEntryOutcome;
use super::connection::UseCommand;
use super::connection::join_recovery::retain_entry_refusal;
use super::item_view::ItemKey;
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence,
};
use crate::durability::exercise_training::ExerciseDummyKey;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::loop_training::TrainingContext;
use crate::durability::loop_training::TrainingLogout;
use crate::durability::{DurabilityError, SqlxFailureClass};
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::AdmissionOwners;
use crate::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_progression::loop_training::TrainingRates;
use oteryn_protocol_oteryn::loop_training::OfflineTrainingSkills;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;

pub struct TrainingRuntime {
    pub config: Option<Arc<TrainingRates>>,
    pub sessions: Mutex<HashMap<GameSessionId, Session>>,
}

#[derive(Default)]
pub struct Session {
    pub selected: Option<(CurrentCharacterItemFence, usize)>,
    pub exercise: Arc<Mutex<ExerciseSession>>,
}

#[derive(Default)]
pub struct ExerciseSession {
    pub start: Arc<Mutex<()>>,
    pub run: Option<exercise::Run>,
    pub ready_at_us: u64,
    pub last_weapon: Option<crate::durability::exercise_training::TrainingWeapon>,
    /// The Character revision of the last saved checkpoint of this session's training.
    pub saved_revision: Option<crate::domain::CharacterRevision>,
}

impl TrainingRuntime {
    pub async fn exercise_session(
        &self,
        session: GameSessionId,
    ) -> Option<Arc<Mutex<ExerciseSession>>> {
        self.sessions
            .lock()
            .await
            .get(&session)
            .map(|state| Arc::clone(&state.exercise))
    }

    pub async fn exercise_session_for_start(
        &self,
        session: GameSessionId,
    ) -> Arc<Mutex<ExerciseSession>> {
        let mut sessions = self.sessions.lock().await;
        Arc::clone(&sessions.entry(session).or_default().exercise)
    }

    pub async fn forget(&self, session: GameSessionId) {
        self.sessions.lock().await.remove(&session);
    }
}

impl Default for TrainingRuntime {
    fn default() -> Self {
        let config = TrainingRates::from_json(include_bytes!(
            "../../../../../rulesets/training/crystal-201189f-v1.json"
        ))
        .ok()
        .filter(|rates| rates.enabled)
        .map(Arc::new);
        Self {
            config,
            sessions: Mutex::new(HashMap::new()),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static TRAINING_RELEASE_FENCE_BARRIER:
        Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static LOGOUT_TRAINING_FENCE_BARRIER:
        Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

impl AdmissionOwners<'_, '_, '_> {
    pub fn training_context(&self) -> Option<TrainingContext> {
        let rates = self.states.training.config.as_ref()?.clone();
        if !rates.enabled {
            return None;
        }
        let native = self.active_generation?.native_gameplay()?;
        let index = native.item_index()?;
        if !rates
            .weapons
            .keys()
            .any(|key| native.item_policy(key, "definition-r1").is_some())
            || !rates
                .statues
                .keys()
                .any(|key| index.definition_ref("Item", key, "definition-r1").is_some())
            || !rates
                .dummies
                .keys()
                .any(|key| index.definition_ref("Item", key, "definition-r1").is_some())
        {
            return None;
        }
        let formula = native.training_formula()?.clone();
        Some(TrainingContext {
            rates,
            formula,
            progression: self
                .active_generation
                .and_then(|active| active.progression())
                .cloned(),
        })
    }

    pub async fn training_fence(
        &self,
        expected: CurrentCharacterItemFence,
    ) -> Option<CurrentCharacterGameplayFence> {
        self.training_fence_durable(expected).await.ok().flatten()
    }

    /// Only a successfully read different authority proves this trainer stale.
    /// Holder contention and failed reads leave its retained work uncertain.
    pub async fn training_fence_durable(
        &self,
        expected: CurrentCharacterItemFence,
    ) -> Result<Option<CurrentCharacterGameplayFence>, crate::durability::DurabilityError> {
        let current = self
            .current_quest_fence_durable(expected.game_session_id)
            .await?;
        Ok(current.filter(|fence| fence.item_fence() == expected))
    }

    pub async fn admit_loop_training(&self, admitted: &mut AdmittedSession) {
        let Some(context) = self.training_context() else {
            return;
        };
        let Some(item) = admitted.item_fence else {
            retain_entry_refusal("loop_training", "item_fence_missing");
            admitted.first_entry = FirstEntryOutcome::RefusedUnavailable;
            return;
        };
        let mut slot = self.revision_sequencer.acquire(item.character_id).await;
        let Some(settled) = self.settle_training_admission(item, context).await else {
            retain_entry_refusal("loop_training", "training_fence_unavailable");
            admitted.first_entry = FirstEntryOutcome::RefusedUnavailable;
            return;
        };
        slot.observe_loop_training();
        if !settled {
            admitted.first_entry = FirstEntryOutcome::RefusedUnavailable;
            return;
        }
        // The projection only reads, so a busy database is asked again: one refused pass here
        // ended the whole login.
        let budget = AdmissionRetryBudget::for_root(&admitted.game_session_id, self.root);
        let (build, stamina) = loop {
            match self
                .root
                .read_training_admission_projection(self.character, item.character_id)
                .await
            {
                Ok(value) => break value,
                Err((_, CharacterProgressionError::Unavailable(error)))
                    if (error.is_holder_unavailable()
                        || matches!(
                            error,
                            DurabilityError::RootPassDeadlineExceeded
                                | DurabilityError::Database(SqlxFailureClass::RetryableStatement)
                        ))
                        && budget
                            .retries_unavailable(AdmissionRefusal::Unavailable)
                            .await => {}
                Err((step, error)) => {
                    retain_entry_refusal(step, format_args!("{error:?}"));
                    admitted.first_entry = FirstEntryOutcome::RefusedUnavailable;
                    return;
                }
            }
        };
        if let Some(actor) = admitted.runtime_actor {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            if let Some(state) = states.get_mut(&runtime, actor, admitted.game_session_id) {
                state.rebase_after_death(&build);
            }
            states.load_stamina(&runtime, actor, admitted.game_session_id, stamina);
        }
    }

    /// A genuine fresh Channel source settles before its native House handoff.
    /// This performs no placement and does not invent a first-entry outcome.
    pub async fn settle_channel_source_training(&self, item: CurrentCharacterItemFence) -> bool {
        if item.runtime_scope
            != crate::foundation::RuntimeScopeRefV1::channel(self.world_id, self.channel_id)
        {
            return false;
        }
        let Some(context) = self.training_context() else {
            return true;
        };
        let mut slot = self.revision_sequencer.acquire(item.character_id).await;
        let Some(settled) = self.settle_training_admission(item, context).await else {
            return false;
        };
        slot.observe_loop_training();
        settled
    }

    async fn settle_training_admission(
        &self,
        item: CurrentCharacterItemFence,
        context: TrainingContext,
    ) -> Option<bool> {
        let fence = self.training_fence(item).await?;
        let result = self
            .root
            .settle_offline_training(self.character, self.holder, fence, context)
            .await;
        #[cfg(any(test, feature = "test-support"))]
        if let Err(error) = &result {
            eprintln!("LOOP-TRAIN-1 admission: {error:?}");
        }
        if let Err(error) = &result {
            retain_entry_refusal("settle_training", format_args!("{error:?}"));
        }
        Some(result.is_ok())
    }

    pub async fn training_release_store(
        &self,
        store: FreshAdmissionStore,
        admitted: &AdmittedSession,
        graceful: bool,
    ) -> Option<FreshAdmissionStore> {
        let Some(context) = self.training_context() else {
            return Some(store);
        };
        if !graceful {
            return Some(store);
        }
        let item = admitted.item_fence?;
        let selected = self
            .states
            .training
            .sessions
            .lock()
            .await
            .get(&admitted.game_session_id)
            .and_then(|state| state.selected);
        if selected.is_some_and(|(bound, _)| bound != item) {
            return None;
        }
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(barrier) = TRAINING_RELEASE_FENCE_BARRIER.try_with(Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(barrier) = LOGOUT_TRAINING_FENCE_BARRIER.try_with(Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let selected = selected.map(|(_, skill)| skill);
        let house = if let Some(actor) = admitted.runtime_actor {
            let runtime = self.runtime.lock().await;
            if let Ok(house) = runtime.house_actor_state(actor, admitted.game_session_id) {
                if house.scope != item.runtime_scope
                    || house.generation != item.scope_ownership_generation
                    || house.lease.character_id().as_bytes() != item.character_id.as_bytes()
                    || house.lease.generation() != item.character_lease_generation
                {
                    return None;
                }
                true
            } else {
                false
            }
        } else {
            false
        };
        let training = if house {
            TrainingLogout::new_house(
                self.root,
                self.character,
                self.holder,
                item,
                context,
                selected,
                admitted.channel_id,
            )
        } else {
            TrainingLogout::new(
                self.root,
                self.character,
                self.holder,
                item,
                context,
                selected,
            )
        }
        .ok()?;
        Some(store.with_training_logout(training))
    }
}

impl AdmissionOwners<'_, '_, '_> {
    /// Read the existing exercise owner; offline training already ends the online session
    /// through ordinary logout and therefore cannot accrue online idle time.
    pub async fn idle_training(&self, admitted: AdmittedSession) -> Option<bool> {
        let Some(exercise) = self
            .states
            .training
            .exercise_session(admitted.game_session_id)
            .await
        else {
            return Some(false);
        };
        match &exercise.lock().await.run {
            Some(run) => run.matches_session(admitted),
            None => Some(false),
        }
    }
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn offline_training_skills(
        &self,
        admitted: AdmittedSession,
    ) -> Option<OfflineTrainingSkills> {
        use oteryn_protocol_oteryn::character_info::PageRequest;
        use oteryn_protocol_oteryn::cyclopedia_character::{CharacterTab, TabView};
        self.bundle_map()?;
        self.training_context()?;
        let fence = admitted.item_fence?;
        if admitted.controller.is_none()
            || fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            return None;
        }
        let TabView::GeneralStats(stats) = self
            .root
            .read_cyclopedia_character_tab(
                self.character,
                self.holder,
                fence,
                fence.character_id,
                CharacterTab::GeneralStats,
                PageRequest::new(0, 1)?,
                super::character_info::unix_now_ms(),
            )
            .await
            .ok()?
        else {
            return None;
        };
        let [fist, club, sword, axe, distance, ..] = stats.skills;
        Some(OfflineTrainingSkills {
            levels: [stats.magic_level, fist, club, sword, axe, distance],
            pool_minutes: stats.offline_training_minutes,
        })
    }
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn training_target(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        key: ItemKey,
        range: u32,
    ) -> Option<TrainingTarget> {
        use crate::map::view::MapFacts;
        let fence = command.item_fence?;
        let mut runtime = self.runtime.lock().await;
        runtime.owner_fence().ok()?;
        if fence.runtime_scope
            != crate::foundation::RuntimeScopeRefV1::channel(self.world_id, self.channel_id)
            || fence.scope_ownership_generation.get() != runtime.binding().scope_generation().get()
        {
            return None;
        }
        let states = self.states.spell_states.lock().await;
        if !runtime
            .player_control_facts(actor, command.game_session_id)
            .is_ok_and(|facts| facts.control_loss.is_none())
            || states.is_dead(actor)
            || states.has_pending_spell_commit(actor, command.game_session_id)
            || fence.game_session_id != command.game_session_id
        {
            return None;
        }
        let index = super::item_ref_admission::pinned_index(&runtime, self.active_generation)?;
        let at = super::bundle_map_position::bundle_map_position(
            &mut runtime,
            self.movement_cells(),
            actor,
        )?;
        let ItemKey::MapBase {
            bundle_digest,
            placement_key,
            reset_epoch,
        } = key
        else {
            return None;
        };
        let map = super::world_map::MapViewSource {
            overlay: &at.map.overlay,
            facts: &at.map.facts,
            content_generation: at.content_generation,
            reset_epoch: self.reset_epoch,
        };
        let super::world_map::MapHandleTarget::Base { pos, ordinal, .. } =
            super::world_map::resolve_map_handle(&map, key).ok()?
        else {
            return None;
        };
        let player = crate::map::overlay::TilePos {
            x: u16::try_from(at.at.x).ok()?,
            y: u16::try_from(at.at.y).ok()?,
            floor: i8::try_from(at.at.floor).ok()?,
        };
        // Crystal 201189f exercise_training_weapons.lua:177-185 permits a house
        // dummy only while the player and dummy are in that same house scope.
        let house_at = |tile: crate::map::overlay::TilePos| {
            self.movement_cells()
                .house_tiles()
                .house_at(
                    self.movement_cells().scope(),
                    crate::content::LogicalCell {
                        x: i32::from(tile.x),
                        y: i32::from(tile.y),
                        z: -i32::from(tile.floor),
                    },
                )
                .ok()
                .flatten()
                .map(|placement| placement.house().key.as_str())
        };
        let dummy_house = house_at(pos);
        if !same_training_house(house_at(player), dummy_house) {
            return None;
        }
        if player.floor != pos.floor
            || u32::from(player.x.abs_diff(pos.x).max(player.y.abs_diff(pos.y))) > range
        {
            return None;
        }
        for (cell, exempt) in crate::spell::world_execution::source_sight_steps(
            crate::foundation::MovementLocalPosition {
                x: i32::from(player.x),
                y: i32::from(player.y),
                floor: -i16::from(player.floor),
            },
            crate::foundation::MovementLocalPosition {
                x: i32::from(pos.x),
                y: i32::from(pos.y),
                floor: -i16::from(pos.floor),
            },
        )
        .ok()?
        {
            if exempt {
                continue;
            }
            let ray = crate::map::overlay::TilePos {
                x: u16::try_from(cell.x).ok()?,
                y: u16::try_from(cell.y).ok()?,
                floor: i8::try_from(-cell.floor).ok()?,
            };
            let tile = at.map.overlay.base().tile(ray.x, ray.y, ray.floor)?;
            for (ordinal, id) in tile
                .ids()
                .iter()
                .zip(tile.depths())
                .filter(|(_, depth)| **depth == 0)
                .map(|(id, _)| id)
                .enumerate()
            {
                let fact = at
                    .map
                    .facts
                    .base_entry(ray, u8::try_from(ordinal).ok()?, *id)?;
                if fact.blocks_projectile {
                    return None;
                }
            }
        }
        let tile = at.map.overlay.base().tile(pos.x, pos.y, pos.floor)?;
        let id = tile
            .ids()
            .iter()
            .zip(tile.depths())
            .filter(|(_, depth)| **depth == 0)
            .nth(usize::from(ordinal))
            .map(|(id, _)| *id)?;
        let fact = at.map.facts.base_entry(pos, ordinal, id)?;
        let oteryn_protocol_oteryn::world_map::MapDefinition::Item(reference) = fact.definition
        else {
            return None;
        };
        let definition = super::item_look::typed_definition(index, reference)?;
        // Both actor and target are server-qualified PZ cells. Unknown tile facts fail closed.
        let scope = self.movement_cells().scope();
        for cell in [
            crate::content::LogicalCell {
                x: at.at.x,
                y: at.at.y,
                z: -i32::from(at.at.floor),
            },
            crate::content::LogicalCell {
                x: i32::from(pos.x),
                y: i32::from(pos.y),
                z: -i32::from(pos.floor),
            },
        ] {
            if !self
                .movement_cells()
                .spell_tiles()
                .lookup(scope, cell)
                .ok()?
                .flags()
                .protection_zone
            {
                return None;
            }
        }
        Some(TrainingTarget {
            production_key: definition.production_key,
            house_dummy: house_dummy_key(
                dummy_house,
                self.world_id,
                bundle_digest,
                placement_key,
                reset_epoch,
            ),
        })
    }
}

pub struct TrainingTarget {
    pub production_key: String,
    pub house_dummy: Option<ExerciseDummyKey>,
}

pub fn house_dummy_key(
    house: Option<&str>,
    world_id: crate::foundation::WorldId,
    bundle_digest: [u8; 32],
    placement_key: u64,
    reset_epoch: u64,
) -> Option<ExerciseDummyKey> {
    house.map(|_| ExerciseDummyKey {
        world_id,
        bundle_digest,
        placement_key,
        reset_epoch,
    })
}

pub fn same_training_house(player_house: Option<&str>, dummy_house: Option<&str>) -> bool {
    player_house == dummy_house
}
