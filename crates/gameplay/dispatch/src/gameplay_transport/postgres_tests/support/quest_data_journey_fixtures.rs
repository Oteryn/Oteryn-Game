use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult,
    fixture::{self, Harness, MigratedDatabaseTemplate, debug, id},
    prepare_current_session,
    quest_catalogue_chests_fixtures::{self as chests, CatalogueActivation, CatalogueChest},
    quest_world_callbacks_fixtures::scenario::install_rooms,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::map::{boot::BundleWorld, overlay::TilePos, view::MapFacts};
use oteryn_gameplay_quests::quest::{
    QuestStateCatalogue,
    authored_bindings::{Trigger, compiled_quest_documents},
};
use oteryn_protocol_oteryn::{
    CommandStatus,
    world_object::{UseDisposition, WorldObjectTarget},
    world_spatial::StepDirection,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

const BARBARIAN_AXE_CHEST: u16 = 6026;
// The fixture progression curve covers these levels (at most 127 above start).
const LEVEL_AND_SET_JOURNEYS: [&str; 2] = [
    "oteryn:quest.circle_room_quest",
    "oteryn:quest.darashia_dragon_quest",
];
const BATTLE_AXE_START: TilePos = TilePos {
    x: 32301,
    y: 32257,
    floor: -8,
};
const BATTLE_AXE_SHAFT: TilePos = TilePos {
    x: 32302,
    ..BATTLE_AXE_START
};
const BATTLE_AXE_LANDING: TilePos = TilePos {
    floor: -9,
    ..BATTLE_AXE_SHAFT
};

pub(super) fn sample_key(quest: &str) -> [u8; 32] {
    Sha256::new()
        .chain_update(b"C6-quest-journey-seed-2026-12-12")
        .chain_update(quest.as_bytes())
        .finalize()
        .into()
}

/// Every journey runs by default. `OTERYN_QUEST_JOURNEY_SAMPLE=N` opts in to a local
/// sample of N seeded journeys.
pub(super) fn sample_size() -> TestResult<Option<usize>> {
    match std::env::var("OTERYN_QUEST_JOURNEY_SAMPLE") {
        Ok(value) => Ok(Some(value.parse()?)),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn run(filter: Option<&str>, sample: Option<usize>) -> TestResult {
    let catalogue = super::quest_container_chests_fixtures::embedded_catalogue()?;
    let chest_cases = chests::cases()?;
    let mut plans = Vec::new();
    let mut adapters = Vec::new();
    for (_, shard) in compiled_quest_documents() {
        let shard: Value = serde_json::from_str(shard)?;
        for record in shard["records"].as_array().ok_or("quest records")? {
            let definition = &record["definition"];
            let quest = definition["identity"]["key"]
                .as_str()
                .ok_or("quest identity")?;
            if filter.is_some_and(|filter| {
                filter != quest && quest.strip_prefix("oteryn:quest.") != Some(filter)
            }) {
                continue;
            }
            if let Some(adapter) = scenario_adapter(&catalogue, quest) {
                adapters.push((quest.to_owned(), adapter));
                continue;
            }
            match plan(definition, quest, &catalogue, &chest_cases) {
                Ok((chests, level)) => plans.push((
                    quest.to_owned(),
                    chests,
                    definition["requirements"]["premium"] == true,
                    level,
                )),
                Err(reason) => skipped(quest, &reason),
            }
        }
    }
    plans.sort_by_key(|(quest, _, _, _)| sample_key(quest));
    let limit = match (filter, sample) {
        (None, Some(sample)) => sample,
        _ => usize::MAX,
    };
    let (mut completed, available) = if plans.is_empty() {
        (0, 0)
    } else {
        run_chests(&catalogue, &plans, limit, false)?
    };
    let adapter_count = adapters.len();
    for (quest, adapter) in adapters {
        let started = std::time::Instant::now();
        adapter().map_err(|error| format!("{quest}: {error}"))?;
        completed += 1;
        println!(
            "POSTGRES_CASE_COMPLETED {quest} duration={:?}",
            started.elapsed()
        );
    }
    if let Some(filter) = filter {
        if completed == 0 {
            return Err(format!(
                "no runnable journey matches OTERYN_QUEST_JOURNEY_FILTER={filter}"
            )
            .into());
        }
        assert_eq!(completed, 1, "journeys matching {filter}");
    } else {
        assert_eq!(
            available + adapter_count,
            // Explorer Brooch and Studded Legs gained an NPC part and own their journeys
            // (explorer_brooch_journey.rs, studded_legs_quest_journey.rs).
            22,
            "qualified PostgreSQL quest journeys"
        );
        if sample.is_none() {
            assert_eq!(completed, 22, "completed PostgreSQL quest journeys");
        } else {
            assert_eq!(
                completed,
                available.min(limit) + adapter_count,
                "completed sampled PostgreSQL quest journeys"
            );
        }
    }
    Ok(())
}

pub(super) fn run_chests(
    catalogue: &Arc<QuestStateCatalogue>,
    plans: &[(String, Vec<&CatalogueChest>, bool, u32)],
    limit: usize,
    reload: bool,
) -> TestResult<(usize, usize)> {
    let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let activation = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        world_id,
        "content-1",
    )?;
    let native = activation
        .0
        .active()
        .ok_or("active generation")?
        .native_gameplay()
        .ok_or("native generation")?;
    let positions: Vec<_> = plans
        .iter()
        .flat_map(|(_, chests, _, _)| chests.iter())
        .map(|chest| (chest.position.0, chest.position.1))
        .collect();
    let world = super::qc_pinned_world::world_near(native, &positions)?;
    let bindings = crate::content::world_reward_claims::bind_embedded_reward_claims(
        world.base().as_ref(),
        &|item| crate::gameplay_transport::bundle_chest::reward_item_admitted(native, item),
    )?;

    let mut journeys = Vec::new();
    for (quest, chests, premium, level) in plans {
        let battle_axe = quest == "oteryn:quest.battle_axe_quest";
        let mut at = battle_axe.then_some(BATTLE_AXE_LANDING);
        let mut start = None;
        let mut legs = Vec::new();
        let mut gap = None;
        let mut requires_premium = *premium;
        for chest in chests {
            let placement = bindings
                .served
                .iter()
                .find(|row| row.key.as_str() == chest.claim)
                .and_then(|row| {
                    row.placements
                        .iter()
                        .find(|placement| {
                            (placement.cell.x, placement.cell.y, placement.cell.floor)
                                == chest.position
                        })
                        .map(|placement| (row, placement))
                });
            let Some((claim, placement)) = placement else {
                gap = Some("Complete: claim selector does not bind in the pinned map");
                break;
            };
            if placement.reward_callback.is_some() || placement.placement.achievement.is_some() {
                gap = Some("Complete: specialized reward callback or achievement");
                break;
            }
            requires_premium |= claim.requires_premium;
            // A claim-set member binds its mint-owned transition at USE.
            let transition = match placement.placement.quest_transition.as_deref() {
                Some(key) => Some(key),
                None => oteryn_gameplay_quests::quest::completion_sets::mint_transition_for_claim(
                    &chest.claim,
                )?,
            };
            let target = TilePos {
                x: chest.position.0,
                y: chest.position.1,
                floor: chest.position.2,
            };
            // Each further claim is approached from where the last one stood.
            let Some((from, path)) = approach(&world, target, at) else {
                gap = Some("Explore: pinned map has no local walking approach");
                break;
            };
            start.get_or_insert(from);
            at = Some(path.last().map_or(from, |&(_, to)| to));
            legs.push(Leg {
                path,
                chest,
                key: placement.bundle_placement_key,
                transition,
            });
        }
        let transitions: Vec<_> = legs.iter().map(|leg| leg.transition).collect();
        if let Some(reason) =
            gap.or_else(|| validate_terminal(catalogue, quest, &transitions).err())
        {
            skipped(quest, reason);
            continue;
        }
        let start = start.ok_or("journey start")?;
        journeys.push((
            quest,
            ChestJourney {
                start: if battle_axe { BATTLE_AXE_START } else { start },
                battle_axe,
                legs,
                requires_premium,
                level: *level,
                reload,
            },
        ));
    }
    let available = journeys.len();
    let mut completed = 0;
    fixture::run(async |admin| {
        let template = MigratedDatabaseTemplate::create(admin.clone()).await?;
        let result = async {
            for (quest, journey) in journeys.into_iter().take(limit) {
                let started = std::time::Instant::now();
                let channel = world.fresh_channel_for_test()?;
                let harness =
                    Harness::create_from_template(admin.clone(), "quest_data_journey", &template)
                        .await
                        .map_err(|error| {
                            format!("{quest}: create database and register node: {error}")
                        })?;
                let result =
                    Box::pin(play(&harness, &activation, catalogue, channel, journey)).await;
                let cleanup = harness.cleanup().await;
                result.map_err(|error| format!("{quest}: {error}"))?;
                cleanup?;
                completed += 1;
                println!(
                    "POSTGRES_CASE_COMPLETED {quest} duration={:?}",
                    started.elapsed()
                );
            }
            Ok::<(), Box<dyn std::error::Error>>(())
        }
        .await;
        let cleanup = template.cleanup().await;
        result.and(cleanup)
    })?;
    Ok((completed, available))
}

type ScenarioAdapter = fn() -> TestResult;

fn scenario_adapter(catalogue: &QuestStateCatalogue, quest: &str) -> Option<ScenarioAdapter> {
    let binding = catalogue
        .authored_bindings()?
        .quests
        .iter()
        .find(|binding| binding.quest == quest)?;
    // These scenarios own reversible puzzles and cross-floor return legs. A
    // changed graph needs a fresh review of the choreography and reward checks.
    match (quest, binding.recipe_sha256.as_str()) {
        (
            "oteryn:quest.serpentine_tower_quest",
            "bd4f995f9de9279530a7ac3395deaef1aed9cdc69f665acd231ce7cb2db88a2a",
        ) => Some(super::serpentine_tower_journey_fixtures::journey),
        _ => None,
    }
}

fn skipped(quest: &str, reason: &str) {
    println!("POSTGRES_CASE_SKIPPED {quest} {reason}");
}

pub(super) fn plan<'a>(
    definition: &Value,
    quest: &str,
    catalogue: &QuestStateCatalogue,
    chests: &'a [CatalogueChest],
) -> Result<(Vec<&'a CatalogueChest>, u32), String> {
    if let Some(binding) = catalogue.authored_bindings().and_then(|bindings| {
        bindings
            .quests
            .iter()
            .find(|binding| binding.quest == quest)
    }) {
        let stages = binding
            .stages
            .iter()
            .map(|stage| {
                let driver = match &stage.trigger {
                    Trigger::NpcDialogue { .. } => "NpcDialogue",
                    Trigger::CarriedUse { .. } => "CarriedUse",
                    Trigger::MapUse { .. } => "MapUse",
                    Trigger::StepIn { callback }
                        if callback.trigger
                            == oteryn_gameplay_quests::quest::world_callbacks::Trigger::StepOut =>
                    {
                        "StepOut"
                    }
                    Trigger::StepIn { .. } => "StepIn",
                    Trigger::Kill { .. } => "Kill",
                    Trigger::Hit { .. } => "Hit",
                    Trigger::Collect { .. } => "Collect",
                    Trigger::TerrainUse { .. } => "TerrainUse",
                    Trigger::TaskBoardUse { .. } => "TaskBoardUse",
                    Trigger::DoorUse { .. } => "DoorUse",
                };
                format!("{} ({driver})", stage.key)
            })
            .collect::<Vec<_>>()
            .join(", ");
        let reason = match quest {
            "oteryn:quest.alawar_s_vault_quest" | "oteryn:quest.the_new_frontier_quest" => {
                "existing scenario exceeds the 64 MiB stack; stage drivers pending"
            }
            _ => "stage drivers pending",
        };
        return Err(format!("{reason}: {stages}"));
    }
    if let Some(recipe) = definition
        .get("recipe")
        .or_else(|| definition["oteryn_recipe"]["payload"].get("recipe"))
    {
        let stages = recipe["stages"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|stage| format!("{} ({})", stage["key"], stage["kind"]))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!("missing executable recipe binding: {stages}"));
    }
    let features = definition["reported_source_readiness"]["features"].as_array();
    if definition["kind"] != "reward_only"
        || features.is_none_or(|features| {
            features
                .iter()
                .any(|feature| feature != "reward_claim" && feature != "trigger_use")
        })
    {
        return Err("missing ordered executable graph for source interactions".into());
    }
    // Reviewed level and claim-set journeys reach the required level through the
    // progression owner before the walk and claim every chest of their set.
    let adapted = LEVEL_AND_SET_JOURNEYS.contains(&quest);
    let level = u32::try_from(
        definition["requirements"]["min_level"]
            .as_u64()
            .unwrap_or_default(),
    )
    .map_err(|_| "Explore: level requirement out of range")?;
    if level > 1 && !adapted {
        return Err("Explore: level-gated approach needs an admission adapter".into());
    }
    let claims = definition["claims"]
        .as_array()
        .filter(|claims| claims.len() == 1 || (adapted && !claims.is_empty()))
        .ok_or("Complete: expected a single once-only entitlement")?;
    let mut planned = Vec::with_capacity(claims.len());
    for claim in claims {
        planned.push(placement(quest, chests, claim)?);
    }
    Ok((planned, level))
}

fn placement<'a>(
    quest: &str,
    chests: &'a [CatalogueChest],
    claim: &Value,
) -> Result<&'a CatalogueChest, String> {
    let claim = claim["key"].as_str().ok_or("missing reward key")?;
    // Barbarian Axe offers an axe or a scimitar under one once-only claim. The
    // journey chooses the axe chest that names the quest.
    let chosen = |chest: &&CatalogueChest| {
        quest != "oteryn:quest.barbarian_axe_quest" || chest.unique == BARBARIAN_AXE_CHEST
    };
    let mut placements = chests
        .iter()
        .filter(|chest| chest.claim == claim && chest.servable)
        .filter(chosen);
    let chest = placements
        .next()
        .ok_or("Complete: missing native payout fixture")?;
    if placements.next().is_some() {
        return Err("Complete: alternate placement driver pending".into());
    }
    Ok(chest)
}

fn validate_terminal(
    catalogue: &QuestStateCatalogue,
    quest: &str,
    keys: &[Option<&str>],
) -> Result<(), &'static str> {
    let mut transitions = Vec::new();
    for key in keys.iter().flatten() {
        let transition = catalogue
            .transition(key)
            .ok_or("Complete: missing lowered transition")?;
        if transition.quest != quest
            || transition.experience.is_some()
            || transition.world_change.is_some()
        {
            return Err("Complete: terminal requires a specialized reward or occurrence driver");
        }
        transitions.push(transition);
    }
    if catalogue
        .declared_tracks()
        // A repeat clock belongs to a separate reusable chest, not to completion.
        .filter(|track| {
            track.quest == quest && !track.key.starts_with("oteryn:quest-progress/qready1-clock/")
        })
        .any(|track| {
            !transitions.iter().any(|transition| {
                transition
                    .effects
                    .iter()
                    .any(|effect| effect.track == track.key)
            })
        })
    {
        return Err("Complete: lowered progress is outside the terminal claim");
    }
    Ok(())
}

// Discover a route backwards from cells in USE range. Start outside that range
// so the journey must move on the real map before it can reach the reward.
fn approach(
    world: &BundleWorld,
    chest: TilePos,
    start: Option<TilePos>,
) -> Option<(TilePos, Vec<(StepDirection, TilePos)>)> {
    let directions = [
        (0, -1, StepDirection::South),
        (1, 0, StepDirection::West),
        (0, 1, StepDirection::North),
        (-1, 0, StepDirection::East),
    ];
    let distance = |at: TilePos| at.x.abs_diff(chest.x).max(at.y.abs_diff(chest.y));
    let safe = |at: TilePos| {
        world.base().tile(at.x, at.y, at.floor).is_some()
            && world.enterable(at)
            && !world.floors().contains(at)
            && world.floors().teleport(at).is_none()
    };
    let mut queue = VecDeque::new();
    let mut visited = BTreeMap::new();
    for dx in -1..=1 {
        for dy in -1..=1 {
            let at = TilePos {
                x: chest.x.checked_add_signed(dx)?,
                y: chest.y.checked_add_signed(dy)?,
                ..chest
            };
            if at != chest && safe(at) {
                visited.insert(at, None);
                queue.push_back(at);
            }
        }
    }
    while let Some(at) = queue.pop_front() {
        if start.map_or_else(|| distance(at) >= 3, |start| at == start) {
            let mut path = Vec::new();
            let mut cursor = at;
            while let Some((direction, next)) = visited[&cursor] {
                path.push((direction, next));
                cursor = next;
            }
            return Some((at, path));
        }
        for (dx, dy, direction) in directions {
            let next = TilePos {
                x: at.x.checked_add_signed(dx)?,
                y: at.y.checked_add_signed(dy)?,
                ..at
            };
            if next == chest || visited.contains_key(&next) || !safe(next) {
                continue;
            }
            visited.insert(next, Some((direction, at)));
            queue.push_back(next);
        }
    }
    None
}

struct Leg<'a> {
    path: Vec<(StepDirection, TilePos)>,
    chest: &'a CatalogueChest,
    key: u64,
    transition: Option<&'a str>,
}

struct ChestJourney<'a> {
    start: TilePos,
    battle_axe: bool,
    legs: Vec<Leg<'a>>,
    requires_premium: bool,
    level: u32,
    reload: bool,
}

async fn play(
    harness: &Harness,
    activation: &CatalogueActivation,
    catalogue: &Arc<QuestStateCatalogue>,
    world: BundleWorld,
    journey: ChestJourney<'_>,
) -> TestResult {
    let ChestJourney {
        start,
        battle_axe,
        legs,
        requires_premium,
        level,
        reload,
    } = journey;
    prepare_current_session(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let (controller, pin) = activation;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let mut deps = Dependencies::new()?;
    let mut admitted = deps.admitted;
    let cells = world
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(admitted.world_id);
    let origin = MovementLocalPosition {
        x: start.x.into(),
        y: start.y.into(),
        floor: -i16::from(start.floor),
    };
    let room = pin
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: origin.x,
                y: origin.y,
                floor: origin.floor,
            },
        )
        .ok_or("qualified journey room")?;
    let channel_pin = ChannelContentPin::from_activation(
        admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (origin.x, origin.y, origin.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        admitted.world_id,
        admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        channel_pin,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, origin)
        .map_err(debug)?;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(harness.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?
            .0;
    runtime
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            current.current_character_lease(),
        )
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
    admitted.item_fence = Some(fence);
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&harness.pool).await?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    harness
        .root
        .initialize_admission_equipment(
            &authority,
            &harness.node,
            &fence,
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    harness
        .root
        .grant_starter_items(
            &authority,
            &harness.node,
            &fence,
            &NativeItemWeights(native),
            &crate::durability::starter_grant::StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..crate::durability::starter_grant::StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    let premium = if requires_premium {
        use crate::gameplay_transport::spell_premium_coordinator::{
            SpellPremiumCoordinator, purchase_fixture,
        };
        let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
        harness
            .root
            .latch_premium_activation(
                &activation.activation_id,
                activation.switch_over_us,
                activation.switch_over_us + 60_000_000,
            )
            .await
            .map_err(debug)?;
        Some(SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(harness.root.clone()),
        ))
    } else {
        None
    };
    let mut owner = deps.owner(harness, &authority);
    owner.premium_coordinator = premium.as_ref();
    if requires_premium {
        owner.admit_premium(id(40), admitted.game_session_id);
        assert!(
            owner
                .session_premium_gate(admitted.game_session_id)
                .await
                .premium_current()
        );
    }
    owner.active_generation = Some(generation);
    owner.quest_catalogue = Some(Arc::clone(catalogue));
    owner.movement_cells = (&cells).into();
    install_rooms(&mut owner, &room, true);
    let capabilities: &[u32] = if battle_axe {
        &[4, 6, 11, 15, 18]
    } else {
        &[4, 6]
    };
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            capabilities,
        )
        .ok_or("journey map capabilities")?;
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    deps.initialize(&owner).await;
    if battle_axe {
        // The closed shaft must leave the actor upstairs.
        step(
            &mut owner,
            &mut admitted,
            StepDirection::East,
            BATTLE_AXE_SHAFT,
        )
        .await?;
        step(
            &mut owner,
            &mut admitted,
            StepDirection::West,
            BATTLE_AXE_START,
        )
        .await?;
        open_battle_axe_shaft(&owner, &mut admitted, harness).await?;
        step(
            &mut owner,
            &mut admitted,
            StepDirection::East,
            BATTLE_AXE_LANDING,
        )
        .await?;
    }
    if level > 1 {
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "level fence")?
            .ok_or("level fence")?;
        let current: i64 = sqlx::query_scalar(
            "SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(fence.character_id.as_bytes().as_slice())
        .fetch_one(&harness.pool)
        .await?;
        if current < i64::from(level) {
            super::l6_paradox_fixtures::raise_level(&owner, &admitted, &authority, harness, level)
                .await?;
        }
    }
    for leg in &legs {
        for &(direction, to) in &leg.path {
            step(&mut owner, &mut admitted, direction, to).await?;
        }
        let mut placement = world.base().digest().to_vec();
        placement.extend_from_slice(&leg.key.to_be_bytes());
        let target = WorldObjectTarget {
            placement,
            expected_revision: world.facts().object_revision(leg.key),
        };
        reward(
            &owner,
            &mut admitted,
            harness,
            leg.chest,
            &target,
            leg.transition,
            std::ptr::eq(leg, legs.last().ok_or("journey legs")?),
        )
        .await?;
    }
    if reload {
        let last = legs.last().ok_or("journey legs")?;
        let chest = last.chest;
        let mut placement = world.base().digest().to_vec();
        placement.extend_from_slice(&last.key.to_be_bytes());
        let target = WorldObjectTarget {
            placement,
            expected_revision: world.facts().object_revision(last.key),
        };
        let saved = snapshot(&owner, &admitted, harness, chest).await?;
        drop(owner);
        // Keep the map position but discard the command cache and quest session.
        let mut reloaded = deps.owner(harness, &authority);
        reloaded.premium_coordinator = premium.as_ref();
        if requires_premium {
            reloaded.admit_premium(id(40), admitted.game_session_id);
        }
        reloaded.active_generation = Some(generation);
        reloaded.quest_catalogue = Some(Arc::clone(catalogue));
        reloaded.movement_cells = (&cells).into();
        install_rooms(&mut reloaded, &room, true);
        // The fresh ingress ledger starts at command 1, like a reconnect that lost its cache.
        admitted.continuity.next_command_id = 1;
        reloaded.admit_progression_session(&mut admitted).await;
        reloaded.admit_quest_session(&admitted).await;
        deps.initialize(&reloaded).await;
        assert_eq!(snapshot(&reloaded, &admitted, harness, chest).await?, saved);
        let next = admitted.continuity.next_command_id;
        assert_refused(&reloaded, &mut admitted, chest, next, &target).await?;
        assert_eq!(snapshot(&reloaded, &admitted, harness, chest).await?, saved);
    }
    Ok(())
}

async fn open_battle_axe_shaft(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    harness: &Harness,
) -> TestResult {
    use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseIntent, UseTarget, encode_item_use_intent,
    };

    const PICK: &str = "oteryn:item.tibia.i3456";
    let index = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .ok_or("native item index")?;
    let pick = index
        .definition_ref("Item", PICK, "definition-r1")
        .ok_or("pick definition")?;
    let shaft =
        super::questpc8_authored_programmes_fixtures::object_target(owner, BATTLE_AXE_SHAFT, 0)?;
    assert_eq!(shaft.expected_revision, 0);
    let map = owner.bundle_map().ok_or("Battle Axe map")?;
    assert_eq!(
        map.overlay
            .base()
            .tile(
                BATTLE_AXE_SHAFT.x,
                BATTLE_AXE_SHAFT.y,
                BATTLE_AXE_SHAFT.floor
            )
            .and_then(|tile| tile.appearance(0)),
        Some(355),
    );
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(pick),
        use_with_map_item: Some(MapUseTarget::Object(shaft.clone())),
        use_with: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "pick fence")?
        .ok_or("pick fence")?;
    super::quest_world_callbacks_fixtures::input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: Position {
                x: BATTLE_AXE_START.x,
                y: BATTLE_AXE_START.y,
                floor: BATTLE_AXE_START.floor,
            },
            item: PICK.into(),
            count: 1,
        },
        60,
        true,
    )
    .await?;
    let (next, outcome, _) = super::item_craft_fixtures::exchange(
        owner,
        *admitted,
        admitted.continuity.next_command_id,
        &payload,
        Some(pick),
    )
    .await?;
    *admitted = next;
    assert_eq!(
        outcome,
        UseDisposition::Committed,
        "the pick must open the shaft"
    );
    let state: (i64, i64) = sqlx::query_as(
        "SELECT state_item_id, object_revision FROM game_terrain_tool_transforms WHERE placement = $1",
    )
    .bind(shaft.placement)
    .fetch_one(&harness.pool).await?;
    assert_eq!(state, (394, 1));
    Ok(())
}

async fn step(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    direction: StepDirection,
    to: TilePos,
) -> TestResult {
    let (dx, dy) = match direction {
        StepDirection::North => (0, -1),
        StepDirection::East => (1, 0),
        StepDirection::South => (0, 1),
        StepDirection::West => (-1, 0),
        _ => return Err("journey approach requires a cardinal step".into()),
    };
    super::l6_paradox_native_fixtures::step(owner, admitted, dx, dy).await?;
    let at = super::l6_paradox_native_fixtures::at(owner, admitted).await?;
    assert_eq!((at.x, at.y, at.floor), (to.x, to.y, to.floor));
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
struct Snapshot {
    backpack: Vec<([u8; 16], String, u32)>,
    grants: (i64, i64),
    nested: Value,
    tracks: BTreeMap<String, i64>,
    quantities: BTreeMap<String, i64>,
    quest_state: Value,
    experience: Option<i64>,
    account_grants: (i64, i64),
}

async fn snapshot(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    harness: &Harness,
    chest: &CatalogueChest,
) -> TestResult<Snapshot> {
    let fence = admitted.item_fence.ok_or("item fence")?;
    let backpack = owner
        .root
        .read_character_backpack(owner.character, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("backpack")?
        .entries
        .iter()
        .map(|entry| {
            (
                entry.item.item_instance_id,
                entry.item.definition.production_key.clone(),
                entry.item.quantity,
            )
        })
        .collect();
    let grants = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_reward_claims WHERE claim_production_key=$1),
                (SELECT count(*) FROM game_reward_claim_mint_receipts WHERE claim_production_key=$1)",
    )
    .bind(&chest.claim)
    .fetch_one(&harness.pool)
    .await?;
    let quest_state = sqlx::query_scalar("SELECT COALESCE(jsonb_agg(to_jsonb(s) ORDER BY quest_key), '[]'::jsonb) FROM game_character_quest_states s")
        .fetch_one(&harness.pool).await?;
    let nested = sqlx::query_scalar(
        "SELECT COALESCE(jsonb_agg(to_jsonb(i) ORDER BY e.placement_ordinal), '[]'::jsonb)
         FROM game_reward_claim_mint_receipts r JOIN game_item_nested_entries e
         ON e.parent_item_instance_id=r.item_instance_id
         JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id
         WHERE r.claim_production_key=$1",
    )
    .bind(&chest.claim)
    .fetch_one(&harness.pool)
    .await?;
    let tracks = owner
        .root
        .read_character_quest_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?
        .tracks()
        .clone();
    let mut quantities = BTreeMap::new();
    for item in std::iter::once(&chest.root).chain(chest.contents.iter().map(|(item, _, _)| item)) {
        if !quantities.contains_key(item) {
            quantities.insert(
                item.clone(),
                super::qengine_outfit_stories_fixtures::quantity(harness, item).await?,
            );
        }
    }
    let experience = owner
        .root
        .read_character_progression(owner.character, fence.character_id)
        .await
        .map_err(debug)?
        .map(|progression| progression.total_experience.get());
    let account_grants = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_account_achievements),
                (SELECT count(*) FROM game_account_appearance_unlock_receipts)",
    )
    .fetch_one(&harness.pool)
    .await?;
    Ok(Snapshot {
        backpack,
        grants,
        nested,
        quest_state,
        tracks,
        quantities,
        experience,
        account_grants,
    })
}

async fn reward(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    harness: &Harness,
    chest: &CatalogueChest,
    target: &WorldObjectTarget,
    transition: Option<&str>,
    last: bool,
) -> TestResult {
    let before = snapshot(owner, admitted, harness, chest).await?;
    assert_eq!(before.grants, (0, 0));
    super::quest_container_chests_fixtures::expose_reward(owner, admitted, target).await?;
    let command = admitted.continuity.next_command_id;
    let send = super::quest_callbacks_fixtures::wire_use_targets_retained;
    let granted = (CommandStatus::Accepted, UseDisposition::Committed);
    assert_eq!(
        send(owner, admitted, &[(command, target)]).await?,
        [granted]
    );
    let after = snapshot(owner, admitted, harness, chest).await?;
    assert_eq!(after.grants, (1, 1));
    assert_eq!(after.experience, before.experience);
    assert_eq!(after.account_grants, before.account_grants);
    let mut quantities = before.quantities.clone();
    *quantities.entry(chest.root.clone()).or_default() += i64::from(chest.quantity);
    for (item, count, _) in &chest.contents {
        *quantities.entry(item.clone()).or_default() += count;
    }
    assert_eq!(after.quantities, quantities);
    assert_eq!(after.backpack.len(), before.backpack.len() + 1);
    assert!(
        before
            .backpack
            .iter()
            .all(|item| after.backpack.contains(item))
    );
    let (id, root, quantity) = after
        .backpack
        .iter()
        .find(|item| !before.backpack.contains(item))
        .ok_or("granted instance")?;
    assert_eq!((root, *quantity), (&chest.root, chest.quantity));
    let children: Vec<(String, i64, i32)> = sqlx::query_as(
        "SELECT i.definition_production_key,i.quantity,COALESCE(k.key_number,0)
         FROM game_item_nested_entries e JOIN game_item_instances i USING(item_instance_id)
         LEFT JOIN game_item_keys k USING(item_instance_id)
         WHERE e.parent_item_instance_id=encode($1,'hex')::uuid ORDER BY e.placement_ordinal",
    )
    .bind(id.as_slice())
    .fetch_all(&harness.pool)
    .await?;
    assert_eq!(children, chest.contents);
    chests::assert_charges(&harness.pool, *id, chest).await?;
    let key_number: Option<i32> = sqlx::query_scalar(
        "SELECT key_number FROM game_item_keys WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id.as_slice())
    .fetch_optional(&harness.pool)
    .await?;
    assert_eq!(key_number, chest.key_number);
    let texts: Vec<(String, String)> = sqlx::query_as(
        "SELECT i.definition_production_key,t.text
         FROM game_item_texts t JOIN game_item_instances i USING(item_instance_id)
         WHERE i.item_instance_id=encode($1,'hex')::uuid OR i.item_instance_id IN
         (SELECT item_instance_id FROM game_item_nested_entries
          WHERE parent_item_instance_id=encode($1,'hex')::uuid)
         ORDER BY i.definition_production_key,t.text",
    )
    .bind(id.as_slice())
    .fetch_all(&harness.pool)
    .await?;
    let mut expected_texts = chest.texts.clone();
    expected_texts.sort();
    assert_eq!(texts, expected_texts);
    let fluids: Vec<(String, i32)> = sqlx::query_as(
        "SELECT i.definition_production_key,f.fluid_subtype::integer
         FROM game_item_fluid_states f JOIN game_item_instances i USING(item_instance_id)
         WHERE i.item_instance_id=encode($1,'hex')::uuid OR i.item_instance_id IN
         (SELECT item_instance_id FROM game_item_nested_entries
          WHERE parent_item_instance_id=encode($1,'hex')::uuid)
         ORDER BY i.definition_production_key,f.fluid_subtype",
    )
    .bind(id.as_slice())
    .fetch_all(&harness.pool)
    .await?;
    let mut expected_fluids = chest.fluids.clone();
    expected_fluids.sort();
    assert_eq!(fluids, expected_fluids);
    if let Some(key) = transition {
        // These once-only source claims each set their authored track from 0 to 1
        // and complete the quest. Keep this oracle independent of the evaluator.
        let pinned = match key {
            "oteryn:quest-transition/kv/adoreduh/chest" => Some((
                "oteryn:quest.adorned_uh_rune_quest",
                "oteryn:quest-progress/kv/adoreduh/claimed",
            )),
            "oteryn:quest-transition/kv/barbarianaxe1/chest" => Some((
                "oteryn:quest.barbarian_axe_quest",
                "oteryn:quest-progress/kv/barbarianaxe1/claimed",
            )),
            "oteryn:quest-transition/kv/battleaxe/chest" => Some((
                "oteryn:quest.battle_axe_quest",
                "oteryn:quest-progress/kv/battleaxe/claimed",
            )),
            "oteryn:quest-transition/kv/bloodherb/chest" => Some((
                "oteryn:quest.blood_herb_quest",
                "oteryn:quest-progress/kv/bloodherb/claimed",
            )),
            "oteryn:quest-transition/kv/captain_iglues/chest" => Some((
                "oteryn:quest.captain_iglues_treasure_quest",
                "oteryn:quest-progress/kv/captain_iglues/claimed",
            )),
            "oteryn:quest-transition/kv/circleroom1/chest" => Some((
                "oteryn:quest.circle_room_quest",
                "oteryn:quest-progress/kv/circleroom1/claimed",
            )),
            "oteryn:quest-transition/kv/circleroom2/chest" => Some((
                "oteryn:quest.circle_room_quest",
                "oteryn:quest-progress/kv/circleroom2/claimed",
            )),
            _ => None,
        };
        let mut expected = before.tracks.clone();
        let quest = if let Some((quest, track)) = pinned {
            assert_eq!(before.tracks.get(track).copied().unwrap_or_default(), 0);
            expected.insert(track.into(), 1);
            quest
        } else {
            let catalogue = owner.quest_catalogue.as_ref().ok_or("quest catalogue")?;
            let terminal = catalogue
                .transition(key)
                .ok_or("compiled chest transition")?;
            let now: i64 =
                sqlx::query_scalar("SELECT extract(epoch from transaction_timestamp())::bigint")
                    .fetch_one(&harness.pool)
                    .await?;
            let changes = catalogue
                .evaluate(terminal, &before.tracks, now)
                .map_err(debug)?;
            // The settlement writer asks the claim sets, not `terminal.completes`:
            // a mint-only set completes only with its last member.
            assert_eq!(
                catalogue.completes_after_claim_sets(terminal, &before.tracks, &changes),
                last,
                "completion of {} by chest {key}",
                terminal.quest
            );
            for change in changes {
                expected.insert(change.track, change.after);
            }
            terminal.quest.as_str()
        };
        assert_eq!(after.tracks, expected);
        // A claim-set member completes the quest only with its last claim.
        let completed = after
            .quest_state
            .as_array()
            .ok_or("quest state rows")?
            .iter()
            .find(|state| state["quest_key"] == quest)
            .is_some_and(|state| !state["completed_character_revision"].is_null());
        assert_eq!(completed, last, "{quest} completion after {key}");
    } else {
        assert_eq!(after.quest_state, before.quest_state);
        assert_eq!(after.tracks, before.tracks);
    }
    assert_eq!(
        send(owner, admitted, &[(command, target)]).await?,
        [(CommandStatus::DuplicateReplay, UseDisposition::Committed)]
    );
    assert_eq!(snapshot(owner, admitted, harness, chest).await?, after);
    assert_refused(owner, admitted, chest, command + 1, target).await?;
    assert_eq!(snapshot(owner, admitted, harness, chest).await?, after);
    Ok(())
}

async fn assert_refused(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    chest: &CatalogueChest,
    command: u64,
    target: &WorldObjectTarget,
) -> TestResult {
    let send = super::quest_callbacks_fixtures::wire_use_targets_retained;
    let refused = if super::source_quest_rewards_fixtures::legacy_world_owned(&chest.claim)? {
        (CommandStatus::Rejected, UseDisposition::Rejected)
    } else {
        (CommandStatus::Accepted, UseDisposition::NothingToUse)
    };
    assert_eq!(
        send(owner, admitted, &[(command, target)]).await?,
        [refused]
    );
    Ok(())
}
