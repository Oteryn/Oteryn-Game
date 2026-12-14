//! A linear native journey uses ordinary dialogue, item USE and death settlement
//! with controlled actors. Geometry-dependent routes use the pinned-map driver.
use super::fixture::{self, Harness, debug, id};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::starter_grant::StarterTemplate;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    QuestStateCatalogue,
    authored_bindings::{BoundQuest, Trigger},
    loader::load_embedded_quest_state,
    reward_callbacks::RewardCallback,
};
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition,
    world_object::{UseDisposition, UseIntent, UseTarget, encode_item_use_intent},
    world_spatial_entities::EntityRef,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub(super) fn can_play(quest: &BoundQuest) -> bool {
    quest.occurrence.is_none()
        && quest
            .admission
            .as_ref()
            .is_none_or(|gate| gate.minimum_level <= 1 && gate.prerequisites.is_empty())
        && quest.stages.last().is_some_and(|stage| {
            stage.completes && matches!(stage.trigger, Trigger::NpcDialogue { .. })
        })
        && quest.stages.iter().filter(|stage| stage.completes).count() == 1
        && quest.stages.iter().all(|stage| match &stage.trigger {
            Trigger::NpcDialogue {
                callback,
                alternatives,
            } => {
                alternatives.is_empty()
                    && callback.topic == 0
                    && callback.npc_area.is_none()
                    && !callback.keywords.is_empty()
                    && straightforward_reward(callback)
            }
            Trigger::CarriedUse { callback } => {
                callback.carried_item.is_some()
                    && callback.creature_target.is_some()
                    && callback.corpse_target.is_none()
                    && callback.carried_target.is_none()
                    && straightforward_reward(callback)
            }
            Trigger::Kill { counter } => {
                counter.encounter_source.is_none()
                    && counter.world_change.is_none()
                    && (1..=30).contains(&(counter.maximum - counter.minimum))
            }
            _ => false,
        })
}

fn straightforward_reward(callback: &RewardCallback) -> bool {
    !callback.repeatable
        && callback.requirements.is_none()
        && callback.required_claims.is_empty()
        && callback.required_receipts.is_empty()
        && callback.minimum_level.is_none_or(|level| level <= 1)
        && callback.requires_completed_quests.is_empty()
        && callback.fee.is_none()
        && callback.experience.is_none()
        && callback.achievement.is_none()
        && callback.outfit.is_none()
        && callback.outfits.is_empty()
        && callback.mount.is_none()
        && callback.weighted_rewards.is_empty()
        && callback
            .give
            .as_ref()
            .is_none_or(|reward| reward.contents.is_empty())
}

pub(super) fn run(filter: Option<&str>, sample: Option<usize>) -> TestResult {
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = Arc::new(lowered.catalogue().clone());
    let mut quests: Vec<_> = catalogue
        .authored_bindings()
        .ok_or("compiled authored bindings")?
        .quests
        .iter()
        .filter(|quest| can_play(quest))
        .filter(|quest| {
            filter.is_none_or(|filter| {
                quest.quest == filter || quest.quest.strip_prefix("oteryn:quest.") == Some(filter)
            })
        })
        .collect();
    quests.sort_by_key(|quest| super::quest_data_journey_fixtures::sample_key(&quest.quest));
    assert!(
        !quests.is_empty(),
        "no compiled native journey matches the selection"
    );
    if let (None, Some(sample)) = (filter, sample) {
        quests.truncate(sample);
    }
    fixture::run(async |admin| {
        let template = fixture::MigratedDatabaseTemplate::create(admin.clone()).await?;
        let result = async {
            for quest in quests {
                let h =
                    Harness::create_from_template(admin.clone(), "c6_native_journey", &template)
                        .await?;
                super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(h, async |h| {
                    play(h, &catalogue, quest).await
                })
                .await
                .map_err(|error| format!("{}: {error}", quest.quest))?;
                println!("POSTGRES_CASE_COMPLETED {}", quest.quest);
            }
            Ok(())
        }
        .await;
        let cleanup = template.cleanup().await;
        result.and(cleanup)
    })
}

async fn play(h: &Harness, catalogue: &Arc<QuestStateCatalogue>, quest: &BoundQuest) -> TestResult {
    let npcs: Vec<_> = quest
        .stages
        .iter()
        .filter_map(|stage| match &stage.trigger {
            Trigger::NpcDialogue { callback, .. } => Some(callback.npc.as_str()),
            _ => None,
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &pin).await?;
    let room = pin.qualified_room().clone();
    let start = pin.entry_start();
    let deps = Dependencies::with_content_and_capacity(
        pin.into_channel_pin(),
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        npcs.len() + 3,
    )?;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
            )
            .map_err(debug)?;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
    }
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.quest_catalogue = Some(Arc::clone(catalogue));
    owner.premium_coordinator = Some(&premium);
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest session")?;
    admitted.item_fence = Some(fence.item_fence());
    let actors =
        super::classic_quests_fixtures::install_npcs(&owner, &admitted, &npcs, None, |i| {
            (i % 3, 1 + i / 3)
        })
        .await?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    if quest.admission.as_ref().is_some_and(|gate| gate.premium) {
        owner.admit_premium(id(40), admitted.game_session_id);
    }
    owner.admit_quest_session(&admitted).await;
    super::qd_world_fixtures::select_talk_capabilities(
        &owner,
        &mut admitted,
        &[3, 4, 6, 11, 12, 14, 15, 16, 18],
    )?;
    let mut state = BTreeMap::new();
    let mut command = 20_000;
    for stage in &quest.stages {
        let (key, count) = match &stage.trigger {
            Trigger::NpcDialogue { callback, .. } => {
                let npc = npcs
                    .iter()
                    .position(|key| *key == callback.npc)
                    .ok_or("journey NPC")?;
                let before = reward_quantities(h, callback).await?;
                let (disposition, _, _) = super::qengine_rewards_fixtures::wire_conversation(
                    &mut owner,
                    &mut admitted,
                    actors[npc],
                    callback,
                    false,
                    vec!["hi", &callback.keywords[0]],
                )
                .await?;
                assert_eq!(disposition, NpcIntentDisposition::Ok, "{}", stage.key);
                let after = reward_quantities(h, callback).await?;
                assert_eq!(after, expected_quantities(before, callback));
                if stage.completes {
                    let (repeated, _, _) = super::qengine_rewards_fixtures::wire_conversation(
                        &mut owner,
                        &mut admitted,
                        actors[npc],
                        callback,
                        false,
                        vec!["hi", &callback.keywords[0]],
                    )
                    .await?;
                    assert_eq!(
                        repeated,
                        NpcIntentDisposition::Rejected,
                        "fresh repeat of {}",
                        stage.key
                    );
                    assert_eq!(reward_quantities(h, callback).await?, after);
                }
                (callback.key.as_str(), 1)
            }
            Trigger::CarriedUse { callback } => {
                let before = reward_quantities(h, callback).await?;
                use_on_creature(&owner, &mut admitted, callback).await?;
                assert_eq!(
                    reward_quantities(h, callback).await?,
                    expected_quantities(before, callback)
                );
                (callback.key.as_str(), 1)
            }
            Trigger::Kill { counter } => {
                let actor = admitted.runtime_actor.ok_or("player actor")?;
                let original = owner
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(actor)
                    .map_err(debug)?
                    .position();
                if let Some(area) = counter.death_area {
                    let [x, y, floor] = area.minimum;
                    let centre = MovementLocalPosition {
                        x: x + (area.maximum[0] - x) / 2,
                        y: y + (area.maximum[1] - y) / 2,
                        floor: i16::try_from(floor + (area.maximum[2] - floor) / 2)?,
                    };
                    super::qengine_kill_stories_fixtures::move_actor(&owner, actor, centre).await?;
                }
                let count = counter.maximum - counter.minimum;
                for _ in 0..count {
                    let target = super::qengine_kill_stories_fixtures::queue_death_at(
                        &owner,
                        &admitted,
                        &counter.creature,
                        command,
                        None,
                        None,
                    )
                    .await?;
                    super::qengine_kill_stories_fixtures::drain_deaths(
                        &owner,
                        &admitted,
                        &[target],
                    )
                    .await?;
                    command += 1;
                }
                if counter.death_area.is_some() {
                    super::qengine_kill_stories_fixtures::move_actor(&owner, actor, original)
                        .await?;
                }
                (counter.key.as_str(), count)
            }
            _ => return Err("unimplemented stage in selected journey".into()),
        };
        let transition = catalogue
            .transition(key)
            .ok_or("compiled stage transition")?;
        for _ in 0..count {
            for change in catalogue
                .evaluate(transition, &state, 1_800_000_000)
                .map_err(debug)?
            {
                state.insert(change.track, change.after);
            }
        }
        for track in &quest.tracks {
            let actual: Option<i64> = sqlx::query_scalar(
                "SELECT value FROM game_character_quest_tracks WHERE quest_key=$1 AND track_key=$2",
            )
            .bind(&quest.quest)
            .bind(&track.key)
            .fetch_optional(&h.pool)
            .await?;
            assert_eq!(
                actual.unwrap_or(track.initial),
                state.get(&track.key).copied().unwrap_or(track.initial),
                "{} after {}",
                track.key,
                stage.key
            );
        }
        let completions: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes",
        )
        .bind(&quest.quest)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(completions, i64::from(stage.completes), "{}", stage.key);
    }
    let completed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_character_quest_states WHERE quest_key=$1 AND completed_character_revision IS NOT NULL)",
    ).bind(&quest.quest).fetch_one(&h.pool).await?;
    assert!(completed, "{}", quest.quest);
    Ok(())
}

async fn reward_quantities(
    h: &Harness,
    callback: &RewardCallback,
) -> TestResult<BTreeMap<String, i64>> {
    let mut quantities = BTreeMap::new();
    for item in callback
        .take
        .iter()
        .map(|item| &item.item)
        .chain(callback.give.iter().map(|item| &item.item))
    {
        if !quantities.contains_key(item) {
            let amount = super::qengine_outfit_stories_fixtures::quantity(h, item).await?;
            quantities.insert(item.clone(), amount);
        }
    }
    Ok(quantities)
}

fn expected_quantities(
    mut quantities: BTreeMap<String, i64>,
    callback: &RewardCallback,
) -> BTreeMap<String, i64> {
    for item in &callback.take {
        *quantities.entry(item.item.clone()).or_default() -= i64::from(item.count);
    }
    if let Some(item) = &callback.give {
        *quantities.entry(item.item.clone()).or_default() += i64::from(item.count);
    }
    quantities
}

async fn use_on_creature(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    callback: &RewardCallback,
) -> TestResult {
    let item = callback.carried_item.as_deref().ok_or("carried source")?;
    let creature = callback
        .creature_target
        .as_deref()
        .ok_or("creature target")?;
    let reference = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|items| items.definition_ref("Item", item, "definition-r1"))
        .ok_or("native item definition")?;
    let target = {
        let mut runtime = owner.runtime.lock().await;
        let player = admitted.runtime_actor.ok_or("player actor")?;
        let at = runtime
            .read_actor_position(player)
            .map_err(debug)?
            .position();
        let health = runtime
            .companion_policy(creature)
            .map_err(debug)?
            .maximum_health;
        let actor = runtime
            .admit_encounter_actor(
                creature,
                health,
                MovementLocalPosition { x: at.x + 1, ..at },
            )
            .map_err(debug)?;
        runtime
            .install_creature_policy(actor, creature)
            .map_err(debug)?;
        runtime
            .visible_entities()
            .creatures
            .iter()
            .find(|visible| visible.actor == actor)
            .map(|visible| EntityRef {
                identity: actor.placement_identity(),
                generation: visible.generation,
            })
            .ok_or("visible creature")?
    };
    let request = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(reference),
        use_with: Some(target),
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let command = admitted.continuity.next_command_id;
    let (next, result, _) =
        super::rust_lottery_fixtures::exchange(owner, *admitted, command, &request, None, None)
            .await?;
    *admitted = next;
    assert_eq!(result, UseDisposition::Committed);
    Ok(())
}
//! A linear native journey uses ordinary dialogue, item USE and death settlement
//! with controlled actors. Geometry-dependent routes use the pinned-map driver.
use super::fixture::{self, Harness, debug, id};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::starter_grant::StarterTemplate;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    QuestStateCatalogue,
    authored_bindings::{BoundQuest, Trigger},
    loader::load_embedded_quest_state,
    reward_callbacks::RewardCallback,
};
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition,
    world_object::{UseDisposition, UseIntent, UseTarget, encode_item_use_intent},
    world_spatial_entities::EntityRef,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub(super) fn can_play(quest: &BoundQuest) -> bool {
    quest.occurrence.is_none()
        && quest
            .admission
            .as_ref()
            .is_none_or(|gate| gate.minimum_level <= 1 && gate.prerequisites.is_empty())
        && quest.stages.last().is_some_and(|stage| {
            stage.completes && matches!(stage.trigger, Trigger::NpcDialogue { .. })
        })
        && quest.stages.iter().filter(|stage| stage.completes).count() == 1
        && quest.stages.iter().all(|stage| match &stage.trigger {
            Trigger::NpcDialogue {
                callback,
                alternatives,
            } => {
                alternatives.is_empty()
                    && callback.topic == 0
                    && callback.npc_area.is_none()
                    && !callback.keywords.is_empty()
                    && straightforward_reward(callback)
            }
            Trigger::CarriedUse { callback } => {
                callback.carried_item.is_some()
                    && callback.creature_target.is_some()
                    && callback.corpse_target.is_none()
                    && callback.carried_target.is_none()
                    && straightforward_reward(callback)
            }
            Trigger::Kill { counter } => {
                counter.encounter_source.is_none()
                    && counter.world_change.is_none()
                    && (1..=30).contains(&(counter.maximum - counter.minimum))
            }
            _ => false,
        })
}

fn straightforward_reward(callback: &RewardCallback) -> bool {
    !callback.repeatable
        && callback.requirements.is_none()
        && callback.required_claims.is_empty()
        && callback.required_receipts.is_empty()
        && callback.minimum_level.is_none_or(|level| level <= 1)
        && callback.requires_completed_quests.is_empty()
        && callback.fee.is_none()
        && callback.experience.is_none()
        && callback.achievement.is_none()
        && callback.outfit.is_none()
        && callback.outfits.is_empty()
        && callback.mount.is_none()
        && callback.weighted_rewards.is_empty()
        && callback
            .give
            .as_ref()
            .is_none_or(|reward| reward.contents.is_empty())
}

pub(super) fn run(filter: Option<&str>, all: bool) -> TestResult {
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = Arc::new(lowered.catalogue().clone());
    let mut quests: Vec<_> = catalogue
        .authored_bindings()
        .ok_or("compiled authored bindings")?
        .quests
        .iter()
        .filter(|quest| can_play(quest))
        .filter(|quest| {
            filter.is_none_or(|filter| {
                quest.quest == filter || quest.quest.strip_prefix("oteryn:quest.") == Some(filter)
            })
        })
        .collect();
    quests.sort_by_key(|quest| super::quest_data_journey_fixtures::sample_key(&quest.quest));
    assert!(
        !quests.is_empty(),
        "no compiled native journey matches the selection"
    );
    if !all && filter.is_none() {
        quests.truncate(3);
    }
    fixture::run(async |admin| {
        let template = fixture::MigratedDatabaseTemplate::create(admin.clone()).await?;
        let result = async {
            for quest in quests {
                let h =
                    Harness::create_from_template(admin.clone(), "c6_native_journey", &template)
                        .await?;
                super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(h, async |h| {
                    play(h, &catalogue, quest).await
                })
                .await
                .map_err(|error| format!("{}: {error}", quest.quest))?;
                println!("POSTGRES_CASE_COMPLETED {}", quest.quest);
            }
            Ok(())
        }
        .await;
        let cleanup = template.cleanup().await;
        result.and(cleanup)
    })
}

async fn play(h: &Harness, catalogue: &Arc<QuestStateCatalogue>, quest: &BoundQuest) -> TestResult {
    let npcs: Vec<_> = quest
        .stages
        .iter()
        .filter_map(|stage| match &stage.trigger {
            Trigger::NpcDialogue { callback, .. } => Some(callback.npc.as_str()),
            _ => None,
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &pin).await?;
    let room = pin.qualified_room().clone();
    let start = pin.entry_start();
    let deps = Dependencies::with_content_and_capacity(
        pin.into_channel_pin(),
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        npcs.len() + 3,
    )?;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
            )
            .map_err(debug)?;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
    }
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.quest_catalogue = Some(Arc::clone(catalogue));
    owner.premium_coordinator = Some(&premium);
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest session")?;
    admitted.item_fence = Some(fence.item_fence());
    let actors =
        super::classic_quests_fixtures::install_npcs(&owner, &admitted, &npcs, None, |i| {
            (i % 3, 1 + i / 3)
        })
        .await?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    if quest.admission.as_ref().is_some_and(|gate| gate.premium) {
        owner.admit_premium(id(40), admitted.game_session_id);
    }
    owner.admit_quest_session(&admitted).await;
    super::qd_world_fixtures::select_talk_capabilities(
        &owner,
        &mut admitted,
        &[3, 4, 6, 11, 12, 14, 15, 16, 18],
    )?;
    let mut state = BTreeMap::new();
    let mut command = 20_000;
    for stage in &quest.stages {
        let (key, count) = match &stage.trigger {
            Trigger::NpcDialogue { callback, .. } => {
                let npc = npcs
                    .iter()
                    .position(|key| *key == callback.npc)
                    .ok_or("journey NPC")?;
                let before = reward_quantities(h, callback).await?;
                let (disposition, _, _) = super::qengine_rewards_fixtures::wire_conversation(
                    &mut owner,
                    &mut admitted,
                    actors[npc],
                    callback,
                    false,
                    vec!["hi", &callback.keywords[0]],
                )
                .await?;
                assert_eq!(disposition, NpcIntentDisposition::Ok, "{}", stage.key);
                let after = reward_quantities(h, callback).await?;
                assert_eq!(after, expected_quantities(before, callback));
                if stage.completes {
                    let (repeated, _, _) = super::qengine_rewards_fixtures::wire_conversation(
                        &mut owner,
                        &mut admitted,
                        actors[npc],
                        callback,
                        false,
                        vec!["hi", &callback.keywords[0]],
                    )
                    .await?;
                    assert_eq!(
                        repeated,
                        NpcIntentDisposition::Rejected,
                        "fresh repeat of {}",
                        stage.key
                    );
                    assert_eq!(reward_quantities(h, callback).await?, after);
                }
                (callback.key.as_str(), 1)
            }
            Trigger::CarriedUse { callback } => {
                let before = reward_quantities(h, callback).await?;
                use_on_creature(&owner, &mut admitted, callback).await?;
                assert_eq!(
                    reward_quantities(h, callback).await?,
                    expected_quantities(before, callback)
                );
                (callback.key.as_str(), 1)
            }
            Trigger::Kill { counter } => {
                let actor = admitted.runtime_actor.ok_or("player actor")?;
                let original = owner
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(actor)
                    .map_err(debug)?
                    .position();
                if let Some(area) = counter.death_area {
                    let [x, y, floor] = area.minimum;
                    let centre = MovementLocalPosition {
                        x: x + (area.maximum[0] - x) / 2,
                        y: y + (area.maximum[1] - y) / 2,
                        floor: i16::try_from(floor + (area.maximum[2] - floor) / 2)?,
                    };
                    super::qengine_kill_stories_fixtures::move_actor(&owner, actor, centre).await?;
                }
                let count = counter.maximum - counter.minimum;
                for _ in 0..count {
                    let target = super::qengine_kill_stories_fixtures::queue_death_at(
                        &owner,
                        &admitted,
                        &counter.creature,
                        command,
                        None,
                        None,
                    )
                    .await?;
                    super::qengine_kill_stories_fixtures::drain_deaths(
                        &owner,
                        &admitted,
                        &[target],
                    )
                    .await?;
                    command += 1;
                }
                if counter.death_area.is_some() {
                    super::qengine_kill_stories_fixtures::move_actor(&owner, actor, original)
                        .await?;
                }
                (counter.key.as_str(), count)
            }
            _ => return Err("unimplemented stage in selected journey".into()),
        };
        let transition = catalogue
            .transition(key)
            .ok_or("compiled stage transition")?;
        for _ in 0..count {
            for change in catalogue
                .evaluate(transition, &state, 1_800_000_000)
                .map_err(debug)?
            {
                state.insert(change.track, change.after);
            }
        }
        for track in &quest.tracks {
            let actual: Option<i64> = sqlx::query_scalar(
                "SELECT value FROM game_character_quest_tracks WHERE quest_key=$1 AND track_key=$2",
            )
            .bind(&quest.quest)
            .bind(&track.key)
            .fetch_optional(&h.pool)
            .await?;
            assert_eq!(
                actual.unwrap_or(track.initial),
                state.get(&track.key).copied().unwrap_or(track.initial),
                "{} after {}",
                track.key,
                stage.key
            );
        }
        let completions: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes",
        )
        .bind(&quest.quest)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(completions, i64::from(stage.completes), "{}", stage.key);
    }
    let completed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_character_quest_states WHERE quest_key=$1 AND completed_character_revision IS NOT NULL)",
    ).bind(&quest.quest).fetch_one(&h.pool).await?;
    assert!(completed, "{}", quest.quest);
    Ok(())
}

async fn reward_quantities(
    h: &Harness,
    callback: &RewardCallback,
) -> TestResult<BTreeMap<String, i64>> {
    let mut quantities = BTreeMap::new();
    for item in callback
        .take
        .iter()
        .map(|item| &item.item)
        .chain(callback.give.iter().map(|item| &item.item))
    {
        if !quantities.contains_key(item) {
            let amount = super::qengine_outfit_stories_fixtures::quantity(h, item).await?;
            quantities.insert(item.clone(), amount);
        }
    }
    Ok(quantities)
}

fn expected_quantities(
    mut quantities: BTreeMap<String, i64>,
    callback: &RewardCallback,
) -> BTreeMap<String, i64> {
    for item in &callback.take {
        *quantities.entry(item.item.clone()).or_default() -= i64::from(item.count);
    }
    if let Some(item) = &callback.give {
        *quantities.entry(item.item.clone()).or_default() += i64::from(item.count);
    }
    quantities
}

async fn use_on_creature(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    callback: &RewardCallback,
) -> TestResult {
    let item = callback.carried_item.as_deref().ok_or("carried source")?;
    let creature = callback
        .creature_target
        .as_deref()
        .ok_or("creature target")?;
    let reference = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|items| items.definition_ref("Item", item, "definition-r1"))
        .ok_or("native item definition")?;
    let target = {
        let mut runtime = owner.runtime.lock().await;
        let player = admitted.runtime_actor.ok_or("player actor")?;
        let at = runtime
            .read_actor_position(player)
            .map_err(debug)?
            .position();
        let health = runtime
            .companion_policy(creature)
            .map_err(debug)?
            .maximum_health;
        let actor = runtime
            .admit_encounter_actor(
                creature,
                health,
                MovementLocalPosition { x: at.x + 1, ..at },
            )
            .map_err(debug)?;
        runtime
            .install_creature_policy(actor, creature)
            .map_err(debug)?;
        runtime
            .visible_entities()
            .creatures
            .iter()
            .find(|visible| visible.actor == actor)
            .map(|visible| EntityRef {
                identity: actor.placement_identity(),
                generation: visible.generation,
            })
            .ok_or("visible creature")?
    };
    let request = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(reference),
        use_with: Some(target),
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let command = admitted.continuity.next_command_id;
    let (next, result, _) =
        super::rust_lottery_fixtures::exchange(owner, *admitted, command, &request, None, None)
            .await?;
    *admitted = next;
    assert_eq!(result, UseDisposition::Committed);
    Ok(())
}
