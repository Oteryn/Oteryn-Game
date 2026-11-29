//! LOOP-TRAIN-1 server composition. Rates, clocks and charges stay server-owned.
mod exercise;
#[cfg(test)]
pub(in crate::gameplay_transport) use exercise::EXERCISE_READBACK_BARRIER;
pub(super) mod wire;
use super::capabilities::OfferedCapability;
use super::connection::{AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, UseCommand};
use super::{AdmissionRetryBudget, ComposedFreshAdmission, item_view::ItemKey};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::exercise_training::ExerciseDummyKey;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::loop_training::{TrainingContext, TrainingLogout};
use crate::foundation::{ExactActorRef, GameSessionId};
use oteryn_gameplay_progression::loop_training::TrainingRates;
use oteryn_protocol_oteryn::loop_training::{
    CAPABILITY_OFFLINE_TRAINING_CHOICE_V1, CAPABILITY_TRAINING_V1, OfflineTrainingSkills,
    TrainingResult,
};
use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, LazyLock},
};
use tokio::sync::Mutex;

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static TRAINING_RELEASE_FENCE_BARRIER:
        Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

pub(in crate::gameplay_transport) struct TrainingRuntime {
    pub config: Option<Arc<TrainingRates>>,
    sessions: Mutex<HashMap<GameSessionId, Session>>,
}
#[derive(Default)]
struct Session {
    selected: Option<(CurrentCharacterItemFence, usize)>,
    exercise_start: Arc<Mutex<()>>,
    exercise: Option<exercise::Run>,
    ready_at_us: u64,
    last_weapon: Option<crate::durability::exercise_training::TrainingWeapon>,
}
impl TrainingRuntime {
    pub(in crate::gameplay_transport) async fn forget(&self, session: GameSessionId) {
        self.sessions.lock().await.remove(&session);
    }
}
static TRAINING_RATES: LazyLock<Option<Arc<TrainingRates>>> = LazyLock::new(|| {
    TrainingRates::from_json(include_bytes!(
        "../../../../../../rulesets/training/crystal-201189f-v1.json"
    ))
    .ok()
    .filter(|rates| rates.enabled)
    .map(Arc::new)
});

pub(super) fn is_exercise_dummy_appearance(appearance: u16) -> bool {
    static DUMMIES: LazyLock<BTreeSet<u16>> = LazyLock::new(|| {
        TRAINING_RATES
            .iter()
            .flat_map(|rates| rates.dummies.keys())
            .map(|key| crate::map::view::appearance_id(key, None))
            .filter(|appearance| *appearance != 0)
            .collect()
    });
    DUMMIES.contains(&appearance)
}

impl Default for TrainingRuntime {
    fn default() -> Self {
        Self {
            config: TRAINING_RATES.clone(),
            sessions: Mutex::new(HashMap::new()),
        }
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Read the existing exercise owner; offline training already ends the online session
    /// through ordinary logout and therefore cannot accrue online idle time.
    pub(in crate::gameplay_transport) async fn idle_training(
        &self,
        admitted: AdmittedSession,
    ) -> Option<bool> {
        let sessions = self.states.training.sessions.lock().await;
        let run = sessions
            .get(&admitted.game_session_id)
            .and_then(|state| state.exercise.as_ref());
        match run {
            Some(run) => run.matches_session(admitted),
            None => Some(false),
        }
    }

    fn training_context(&self) -> Option<TrainingContext> {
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
    async fn training_fence(
        &self,
        expected: CurrentCharacterItemFence,
    ) -> Option<CurrentCharacterGameplayFence> {
        self.training_fence_durable(expected).await.ok().flatten()
    }
    /// Only a successfully read different authority proves this trainer stale.
    /// Holder contention and failed reads leave its retained work uncertain.
    async fn training_fence_durable(
        &self,
        expected: CurrentCharacterItemFence,
    ) -> Result<Option<CurrentCharacterGameplayFence>, crate::durability::DurabilityError> {
        self.read_training_fence(expected, false).await
    }

    async fn read_training_fence(
        &self,
        expected: CurrentCharacterItemFence,
        logout: bool,
    ) -> Result<Option<CurrentCharacterGameplayFence>, crate::durability::DurabilityError> {
        use crate::durability::character_authority::CharacterAuthorityError;
        let session = expected.game_session_id;
        let store = FreshAdmissionStore::from_root(self.root.clone());
        let read_session = || store.current_session(session);
        let current = if logout {
            AdmissionRetryBudget::for_root(&session, self.root)
                .retry_durability("offline_training", read_session)
                .await?
        } else {
            read_session().await?
        };
        if current.session_state() == crate::foundation::GameSessionState::Terminal
            || super::item_fence_of(current) != Some(expected)
        {
            return Ok(None);
        }
        let read_character = async || {
            self.root
                .read_current_character(self.character, expected.character_id)
                .await
                .map_err(|error| match error {
                    CharacterAuthorityError::Unavailable(error) => error,
                    CharacterAuthorityError::Rejected
                    | CharacterAuthorityError::Conflict
                    | CharacterAuthorityError::NameUnavailable => {
                        crate::durability::DurabilityError::CommitRejected
                    }
                })
        };
        let character = if logout {
            #[cfg(test)]
            super::logout::pause_logout_checkout("offline_training_revision").await;
            // A busy second checkout must not replay the session read or spend
            // only the time left by that earlier read's retry window.
            AdmissionRetryBudget::for_root(&session, self.root)
                .retry_durability("offline_training", read_character)
                .await?
        } else {
            read_character().await?
        };
        Ok(Some(CurrentCharacterGameplayFence {
            expected_character_revision: character.revision,
            character_id: expected.character_id,
            game_session_id: expected.game_session_id,
            connection_generation: expected.connection_generation,
            character_lease_generation: expected.character_lease_generation,
            runtime_scope: expected.runtime_scope,
            scope_ownership_generation: expected.scope_ownership_generation,
        }))
    }
    pub(in crate::gameplay_transport) async fn admit_loop_training(
        &self,
        admitted: &mut AdmittedSession,
    ) {
        let Some(context) = self.training_context() else {
            return;
        };
        let Some(item) = admitted.item_fence else {
            admitted.first_entry = FirstEntryOutcome::RefusedUnavailable;
            return;
        };
        let mut slot = self.revision_sequencer.acquire(item.character_id).await;
        let Some(settled) = self.settle_training_admission(item, context).await else {
            admitted.first_entry = FirstEntryOutcome::RefusedUnavailable;
            return;
        };
        slot.observe_loop_training();
        if !settled {
            admitted.first_entry = FirstEntryOutcome::RefusedUnavailable;
            return;
        }
        let Ok(build) = self
            .root
            .read_character_build_state(self.character, item.character_id)
            .await
        else {
            admitted.first_entry = FirstEntryOutcome::RefusedUnavailable;
            return;
        };
        let Ok(stamina) = self
            .root
            .read_hunting_stamina(self.character, item.character_id)
            .await
        else {
            admitted.first_entry = FirstEntryOutcome::RefusedUnavailable;
            return;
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
    pub(in crate::gameplay_transport) async fn settle_channel_source_training(
        &self,
        item: CurrentCharacterItemFence,
    ) -> bool {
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
        #[cfg(test)]
        if let Err(error) = &result {
            eprintln!("LOOP-TRAIN-1 admission: {error:?}");
        }
        Some(result.is_ok())
    }
    pub(in crate::gameplay_transport) async fn training_release_store(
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
        #[cfg(test)]
        if let Ok(barrier) = TRAINING_RELEASE_FENCE_BARRIER.try_with(Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        #[cfg(test)]
        super::logout::pause_logout_checkout("offline_training").await;
        // These reads prepare the release but write nothing. A busy holder
        // can recover within the command budget without repeating any save.
        let fence = self.read_training_fence(item, true).await.ok().flatten()?;
        let selected = selected.map(|(_, skill)| skill);
        let house = if let Some(actor) = admitted.runtime_actor {
            let runtime = self.runtime.lock().await;
            if let Ok(house) = runtime.house_actor_state(actor, admitted.game_session_id) {
                if house.scope != fence.runtime_scope
                    || house.generation != fence.scope_ownership_generation
                    || house.lease.character_id().as_bytes() != fence.character_id.as_bytes()
                    || house.lease.generation() != fence.character_lease_generation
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
                fence,
                context,
                selected,
                admitted.channel_id,
            )
        } else {
            TrainingLogout::new(
                self.root,
                self.character,
                self.holder,
                fence,
                context,
                selected,
            )
        }
        .ok()?;
        Some(store.with_training_logout(training))
    }

    async fn training_target(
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
        let at = super::bundle_map_position(&mut runtime, self.movement_cells(), actor)?;
        let source = super::world_map::MapViewSource {
            overlay: &at.map.overlay,
            facts: &at.map.facts,
            content_generation: at.content_generation,
            reset_epoch: self.reset_epoch,
        };
        let super::world_map::MapHandleTarget::Base {
            pos,
            ordinal,
            placement_key,
        } = super::world_map::resolve_map_handle(&source, key).ok()?
        else {
            return None;
        };
        let bundle_digest = at.map.overlay.base().digest();
        let reset_epoch = self.reset_epoch;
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

    pub(in crate::gameplay_transport) async fn offline_training_skills(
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

    pub(in crate::gameplay_transport) async fn choose_offline_training(
        &self,
        admitted: AdmittedSession,
        family: usize,
    ) -> Option<TrainingResult> {
        let Some(actor) = admitted.runtime_actor else {
            return Some(TrainingResult::REFUSED);
        };
        if self.bundle_map().is_none()
            || self.training_context().is_none()
            || !self.turn_actor_valid(actor, admitted.game_session_id).await
        {
            return Some(TrainingResult::REFUSED);
        }
        self.start_offline_training(admitted, family).await
    }

    pub(in crate::gameplay_transport) async fn offline_training(
        &self,
        admitted: AdmittedSession,
        command: UseCommand,
        target: ItemKey,
    ) -> Option<TrainingResult> {
        let Some(context) = self.training_context() else {
            return Some(TrainingResult::REFUSED);
        };
        let Some(actor) = admitted.runtime_actor else {
            return Some(TrainingResult::REFUSED);
        };
        if command.item_fence != admitted.item_fence {
            return Some(TrainingResult::REFUSED);
        }
        let Some(target) = self.training_target(actor, command, target, 1).await else {
            return Some(TrainingResult::REFUSED);
        };
        let Some(family) = context.rates.statues.get(&target.production_key).copied() else {
            return Some(TrainingResult::REFUSED);
        };
        self.start_offline_training(admitted, family).await
    }

    async fn start_offline_training(
        &self,
        admitted: AdmittedSession,
        family: usize,
    ) -> Option<TrainingResult> {
        let (Some(actor), Some(controller), Some(fence)) = (
            admitted.runtime_actor,
            admitted.controller,
            admitted.item_fence,
        ) else {
            return Some(TrainingResult::REFUSED);
        };
        if fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            return Some(TrainingResult::REFUSED);
        }
        let Some(premium) = self.premium_coordinator else {
            return Some(TrainingResult::REFUSED);
        };
        let current = premium
            .with_premium_gate(controller.account_id, |status, _| {
                Box::pin(
                    async move { matches!(status, crate::domain::premium::PremiumStatus::Current) },
                )
            })
            .await
            .ok()?;
        let Some(gameplay) = self.training_fence(fence).await else {
            return Some(TrainingResult::REFUSED);
        };
        let pvp = self
            .root
            .read_pvp_state(self.character, self.holder, gameplay)
            .await
            .ok()?;
        if pvp.is_some_and(|state| state.readmission_clock.has_running_lock()) {
            return Some(TrainingResult::REFUSED);
        }
        // NotActivated is never Premium for statues; the marker transaction rechecks durable PvP locks.
        if !current
            || self
                .combat_lock_fact(actor, admitted.game_session_id)
                .await
                .pve_in_fight_until
                .is_some()
        {
            return Some(TrainingResult::REFUSED);
        }
        if !self.states.world_gate.lock().ok()?.admit(
            actor,
            std::time::Duration::from_micros(self.owner_now().get()),
        ) {
            return Some(TrainingResult::REFUSED);
        }
        self.states
            .training
            .sessions
            .lock()
            .await
            .entry(admitted.game_session_id)
            .or_default()
            .selected = Some((fence, family));
        let reply = self.logout_session(admitted).await;
        match reply {
            super::logout::LogoutReply::Result(
                oteryn_protocol_oteryn::logout::LogoutResult::Accepted,
            ) => {
                let marker = self
                    .root
                    .read_training_logout(self.character, gameplay)
                    .await
                    .ok()??;
                Some(TrainingResult {
                    disposition: 3,
                    revision: marker.revision.get(),
                    pool_seconds: marker.offline.pool_seconds,
                    charges: 0,
                })
            }
            super::logout::LogoutReply::Result(_) | super::logout::LogoutReply::NoLogout => {
                if let Some(state) = self
                    .states
                    .training
                    .sessions
                    .lock()
                    .await
                    .get_mut(&admitted.game_session_id)
                {
                    state.selected = None;
                }
                Some(TrainingResult::REFUSED)
            }
            super::logout::LogoutReply::Unknown => None,
        }
    }
}

struct TrainingTarget {
    production_key: String,
    house_dummy: Option<ExerciseDummyKey>,
}

fn house_dummy_key(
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

fn same_training_house(player_house: Option<&str>, dummy_house: Option<&str>) -> bool {
    player_house == dummy_house
}

#[cfg(test)]
mod donor_house_tests {
    use crate::foundation::WorldId;

    #[test]
    fn exercise_dummy_requires_player_and_dummy_in_the_same_house_class() {
        assert!(super::same_training_house(None, None));
        assert!(super::same_training_house(Some("house-a"), Some("house-a")));
        assert!(!super::same_training_house(None, Some("house-a")));
        assert!(!super::same_training_house(Some("house-a"), None));
        assert!(!super::same_training_house(
            Some("house-a"),
            Some("house-b")
        ));
    }

    #[test]
    fn training_target_house_dummy_key_only_for_house_tiles() -> Result<(), &'static str> {
        let world_id = WorldId::decode(&[1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
            .map_err(|_| "world")?;
        assert_eq!(super::house_dummy_key(None, world_id, [2; 32], 3, 4), None);
        let key =
            super::house_dummy_key(Some("house"), world_id, [2; 32], 3, 4).ok_or("house key")?;
        assert_eq!(key.world_id, world_id);
        assert_eq!(key.bundle_digest, [2; 32]);
        assert_eq!(key.placement_key, 3);
        assert_eq!(key.reset_epoch, 4);
        Ok(())
    }
}

pub(super) fn offer(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    base: &'static [OfferedCapability],
) -> &'static [OfferedCapability] {
    if owner.bundle_map().is_none() || owner.training_context().is_none() {
        return base;
    }
    with_training_offer(base)
}

fn with_training_offer(base: &'static [OfferedCapability]) -> &'static [OfferedCapability] {
    type Cache = Vec<(&'static [OfferedCapability], &'static [OfferedCapability])>;
    static CACHE: std::sync::Mutex<Cache> = std::sync::Mutex::new(Vec::new());
    let Ok(mut cache) = CACHE.lock() else {
        return base;
    };
    if let Some((_, offer)) = cache.iter().find(|(key, _)| *key == base) {
        return offer;
    }
    let mut offer = base.to_vec();
    offer.extend([
        OfferedCapability {
            id: CAPABILITY_TRAINING_V1,
            requires: &[4, 18, 21],
        },
        OfferedCapability {
            id: CAPABILITY_OFFLINE_TRAINING_CHOICE_V1,
            requires: &[CAPABILITY_TRAINING_V1],
        },
    ]);
    offer.sort_unstable_by_key(|entry| entry.id);
    let offer = Box::leak(offer.into_boxed_slice());
    cache.push((base, offer));
    offer
}

#[cfg(test)]
mod tests {
    use super::TrainingRuntime;

    #[test]
    fn fully_offered_bundle_can_negotiate_its_panel_capabilities() -> Result<(), String> {
        use crate::foundation::{ChannelId, RuntimeScopeRefV1, WorldId};
        use crate::gameplay_transport::{
            capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES, store::with_store_offer,
            world_required_capabilities::BoundRequiredCapabilities,
        };
        let id = [1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16];
        let scope = RuntimeScopeRefV1::channel(
            WorldId::decode(&id).map_err(|error| format!("{error:?}"))?,
            ChannelId::decode(&id).map_err(|error| format!("{error:?}"))?,
        );
        let offers = with_store_offer(
            super::with_training_offer(BUNDLE_WORLD_OFFERED_CAPABILITIES),
            true,
        );
        // A bundle channel declares its mandatory capability floor before panel negotiation.
        let requirements = BoundRequiredCapabilities::for_channel_boot(
            &[11, 18, 30],
            scope,
            1,
            "policy-1",
            offers,
        )
        .map_err(|error| format!("{error:?}"))?;
        let supported: Vec<u32> = offers.iter().map(|offer| offer.id).collect();
        let authenticated = requirements
            .authenticate_support(&supported)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(authenticated.selected().as_slice(), supported);
        Ok(())
    }

    #[test]
    fn shipped_training_is_enabled_without_environment_opt_in() -> Result<(), &'static str> {
        let runtime = TrainingRuntime::default();
        let rates = runtime
            .config
            .as_ref()
            .ok_or("shipped training unavailable")?;
        assert!(rates.enabled);
        // Exercise gains and integer conversion are pinned to the Crystal donor.
        assert_eq!(
            rates.donor_revision,
            "201189f871d23597b82caf88fd611454a2ddefb8"
        );
        assert_eq!(rates.exercise_gains, [600, 7, 7, 7, 7, 7, 7, 0]);
        assert_eq!(rates.percent_scale, 100);
        assert_eq!(rates.offline_divisors, [1, 2, 2, 2, 2, 5, 4, 0]);
        let vocations = [
            ("none", 6000),
            ("sorcerer", 2000),
            ("druid", 2000),
            ("paladin", 3000),
            ("knight", 6000),
            ("master_sorcerer", 2000),
            ("elder_druid", 2000),
            ("royal_paladin", 3000),
            ("elite_knight", 6000),
            ("monk", 3000),
            ("exalted_monk", 3000),
        ];
        assert_eq!(rates.vocations.len(), vocations.len());
        for (rate, (name, mana_ticks)) in rates.vocations.iter().zip(vocations) {
            assert_eq!(rate.vocation, name);
            assert_eq!(rate.top_attack_ms, 2000);
            assert_eq!(rate.mana_amount, 2);
            assert_eq!(rate.top_mana_ticks_ms, mana_ticks);
        }
        assert_eq!(rates.offline_gain("knight", 3, 3600), Ok(900));
        assert_eq!(rates.offline_gain("paladin", 5, 3600), Ok(720));
        assert_eq!(rates.offline_gain("sorcerer", 0, 3600), Ok(1800));
        Ok(())
    }
}
