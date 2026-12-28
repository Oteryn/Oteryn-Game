//! Edron Dragon Lair, Fire Axe Quest/Spoiler rev 855030. Crystal chest.lua:1084
//! also gives an axe upstairs. The selected route reserves it for the bones.
use super::classic_quest_native_fixtures::{expect_step, p, reward, use_object, use_tool, walk_to};
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::l6_paradox_native_fixtures::at;
use super::quest_catalogue_chests_fixtures::{CatalogueChest, cases_including};
use super::quest_world_callbacks_fixtures::{callback, input_item};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    world_callbacks::{Offering, Position},
};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1,
    StepDirection::{East, North, West},
    StepDisposition,
};
use std::{sync::Arc, time::Instant};

#[test]
fn fire_axe_quest_from_lair_entry_to_pile_of_bones() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let result = scenario_thread::run_async_with_stack(256 << 20, async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "fire_axe_journey", false, false).await?;
        eprintln!("POSTGRES_CASE_STARTED fire_axe_journey");
        scenario_thread::with_fixture(h, play).await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED fire_axe_journey duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

fn position(chest: &CatalogueChest) -> Position {
    let (x, y, floor) = chest.position;
    Position { x, y, floor }
}

async fn play(h: &Harness) -> TestResult {
    let entry = callback("m01b/fire-axe/s1/entry")?;
    let trigger = entry.selector.position.ok_or("lair entrance")?;
    let minimum = entry.minimum_level.ok_or("entry level")?;
    let claims = [
        "oteryn:reward-claim.kv.fireaxe1",
        "oteryn:reward-claim.kv.fireaxe2",
    ];
    let cases = cases_including(|key| claims.contains(&key))?;
    let chest = |key: &str| {
        cases
            .iter()
            .find(|c| c.servable && c.claim == key)
            .ok_or("missing native reward")
    };
    let bag = chest(claims[0])?;
    let axe = chest(claims[1])?;
    let start = TilePos {
        x: trigger.x - 1,
        y: trigger.y,
        floor: trigger.floor,
    };
    super::reset();
    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("production generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = super::source_world_crop::compiled_regions(
        TilePos {
            x: bag.position.0 - 3,
            y: axe.position.1 - 4,
            floor: axe.position.2,
        },
        TilePos {
            x: trigger.x + 5,
            y: trigger.y + 3,
            floor: trigger.floor,
        },
        start,
        native,
    )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let room = activation.qualified_room();
    let cells = world.movement_cells(room.movement_cells()).map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let mut deps = Dependencies::with_content_and_capacity(
        pin,
        room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        16,
    )?;
    deps.combat_room = Some(
        room.bundle_view(
            cells.clone(),
            activation.frame_binding().digest(),
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: start.x.into(),
                y: start.y.into(),
                floor: -i16::from(start.floor),
            },
        )
        .ok_or("Edron combat room")?,
    );
    // The same captured startup selectors consumed by map/facts/source_bindings.rs.
    let startup: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tools/content-schema/world-authoring/samples/quest-key-door-bindings.json"
    )))?;
    let binding = startup["bindings"]
        .as_array()
        .ok_or("startup bindings")?
        .iter()
        .find(|row| {
            row["map_path"] == "content/world/placements/region-z10-x129-y123.b3"
                && row["value"] == 1000 + minimum
        })
        .ok_or("Edron level gate")?;
    let [x, y, z]: [u16; 3] = serde_json::from_value(binding["position"].clone())?;
    let gate = p(x, y, z.try_into()?);
    let guardian_floor = gate.floor + 1;
    let mut defenders = [0usize; 2];
    {
        let mut runtime = deps.runtime.lock().await;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let mut sources = world
            .activation_spawns(|key| {
                let policy = runtime.companion_policy(key).ok()?;
                Some((
                    u64::try_from(policy.maximum_health).ok()?,
                    policy.blocked_by_nearby_players,
                ))
            })
            .ok_or("lair spawns")?;
        for (points, _) in &mut sources {
            points.retain(|point| {
                let (x, y, z) = point.position;
                let floor = -z;
                x.abs_diff(gate.x.into()) <= 8
                    && y.abs_diff(gate.y.into()) <= 8
                    && (floor == i16::from(guardian_floor) || floor == i16::from(bag.position.2))
                    && matches!(
                        point.creature.as_str(),
                        "oteryn:creature.dragon_lord" | "oteryn:creature.dragon_lord_hatchling"
                    )
            });
        }
        for point in sources.iter().flat_map(|(points, _)| points) {
            defenders[usize::from(point.position.2 == -i16::from(bag.position.2))] += 1;
        }
        sources.retain(|(points, _)| !points.is_empty());
        let count = runtime
            .begin_activation_spawn_sources(sources)
            .map_err(debug)?;
        assert_eq!(
            runtime
                .realize_activation_spawn_window(0)
                .map_err(debug)?
                .realized,
            count
        );
    }
    let source = load_embedded_quest_state("content-1").map_err(debug)?;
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
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(source.catalogue().clone()));

    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let current = store.current_session(session).await?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "first fence")?
        .ok_or("first session")?;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(deps.actor, session, current.current_character_lease())
            .map_err(debug)?;
    }
    assert!(owner.track_restored(session, deps.actor, &AdmissionPosition::FirstLogin, fence));
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence.item_fence());
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[
            3,
            4,
            6,
            11,
            13,
            15,
            16,
            17,
            18,
            CAPABILITY_DIAGONAL_MOVEMENT_V1,
        ],
    )
    .ok_or("journey capabilities")?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            request.operation(),
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    // Use the same stocked knight as the native chest hunt journeys.
    super::qengine_outfit_stories_fixtures::earn_level(&owner, &admitted, &authority, 2000).await?;
    let (facts, build) =
        super::character_build_fixtures::initialize_build(&owner, session, "knight", 213).await?;
    assert!(facts.level >= minimum);
    let heal_at = facts.max_health / 2;
    super::annihilator_combat::prepare_supplies(&owner, &admitted, &build, true).await?;
    owner.admit_quest_session(&admitted).await;
    initialize_combat(&owner, &admitted, facts, &build).await?;
    owner.test_step_wait_receipts = Some(true);
    for (n, tool) in [(901, 3003), (902, 3456)] {
        input_item(
            &owner,
            fence.item_fence(),
            &Offering {
                position: trigger,
                item: format!("oteryn:item.tibia.i{tool}"),
                count: 1,
            },
            n,
            true,
        )
        .await?;
    }
    // Without current Premium the step moves, but grants no exploration credit.
    expect_step(&mut owner, &mut admitted, East, StepDisposition::Moved).await?;
    let state = h
        .root
        .read_character_quest_state(&authority, fence.character_id)
        .await
        .map_err(debug)?;
    for track in &entry.storage {
        assert!(!state.tracks().contains_key(&track.track));
    }
    expect_step(&mut owner, &mut admitted, West, StepDisposition::Moved).await?;
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), session);
    expect_step(&mut owner, &mut admitted, East, StepDisposition::Moved).await?;
    assert_eq!(at(&owner, &admitted).await?, trigger);
    let state = h
        .root
        .read_character_quest_state(&authority, fence.character_id)
        .await
        .map_err(debug)?;
    for track in &entry.storage {
        assert_eq!(state.tracks().get(&track.track), Some(&1));
    }
    // Rope spot on the north side of the tunnel, region-z09-x129-y123.b3.
    let rope = p(33091, 31666, 9);
    walk_to(&mut owner, &mut admitted, rope, 1).await?;
    assert_eq!(
        use_tool(&mut owner, &mut admitted, 3003, rope, 0, 0).await?,
        UseDisposition::Committed
    );
    assert_eq!(at(&owner, &admitted).await?.floor, rope.floor + 1);
    walk_to(&mut owner, &mut admitted, p(33084, 31653, 9), 1).await?;
    clear_floor(
        &mut owner,
        &mut admitted,
        guardian_floor,
        defenders[0],
        heal_at,
    )
    .await?;
    // The lone guardian precedes the pick hole on the playable route.
    let guardian = "oteryn:quest-progress/chosen-source/fire_axe_quest/s3";
    let passage = "oteryn:quest-progress/chosen-source/fire_axe_quest/s2";
    let state = h
        .root
        .read_character_quest_state(&authority, fence.character_id)
        .await
        .map_err(debug)?;
    assert_eq!(state.tracks().get(guardian), Some(&1));
    assert!(!state.tracks().contains_key(passage));
    walk_to(&mut owner, &mut admitted, gate, 1).await?;
    assert_eq!(
        use_object(&mut owner, &mut admitted, gate, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(at(&owner, &admitted).await?, gate);
    walk_to(&mut owner, &mut admitted, p(33083, 31649, 11), 0).await?;
    clear_floor(
        &mut owner,
        &mut admitted,
        bag.position.2,
        defenders[1],
        heal_at,
    )
    .await?;
    walk_to(&mut owner, &mut admitted, position(bag), 1).await?;
    reward(&mut owner, &mut admitted, position(bag), 1).await?;
    let state = h
        .root
        .read_character_quest_state(&authority, fence.character_id)
        .await
        .map_err(debug)?;
    assert!(
        !state
            .states()
            .get(&entry.quest)
            .ok_or("bag progress")?
            .completed
    );
    assert_rewards(h, &[bag]).await?;
    // Fandom locates the hidden hole three east and five north of the chest.
    let hole = Position {
        x: bag.position.0 + 3,
        y: bag.position.1 - 5,
        floor: bag.position.2,
    };
    walk_to(
        &mut owner,
        &mut admitted,
        Position {
            y: hole.y + 1,
            ..hole
        },
        0,
    )
    .await?;
    assert_eq!(
        use_tool(&mut owner, &mut admitted, 3456, hole, 0, 0).await?,
        UseDisposition::Committed
    );
    let state = h
        .root
        .read_character_quest_state(&authority, fence.character_id)
        .await
        .map_err(debug)?;
    assert_eq!(state.tracks().get(passage), Some(&1));
    assert_eq!(state.tracks().get(guardian), Some(&1));
    assert!(
        !state
            .states()
            .get(&entry.quest)
            .ok_or("pick progress")?
            .completed
    );
    expect_step(&mut owner, &mut admitted, North, StepDisposition::Moved).await?;
    assert_eq!(
        at(&owner, &admitted).await?,
        Position {
            floor: axe.position.2,
            ..hole
        }
    );
    walk_to(&mut owner, &mut admitted, position(axe), 1).await?;
    reward(&mut owner, &mut admitted, position(axe), 1).await?;
    let state = h
        .root
        .read_character_quest_state(&authority, fence.character_id)
        .await
        .map_err(debug)?;
    assert!(
        state
            .states()
            .get(&entry.quest)
            .ok_or("final progress")?
            .completed
    );
    assert_rewards(h, &[bag, axe]).await
}

async fn assert_rewards(h: &Harness, chests: &[&CatalogueChest]) -> TestResult {
    let roots: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT c.claim_production_key,i.definition_production_key,i.quantity FROM game_reward_claims c
         JOIN game_reward_claim_mint_receipts r ON r.transaction_id=c.claimed_transaction_id
         JOIN game_item_instances i ON i.item_instance_id=r.item_instance_id
         ORDER BY c.claim_production_key LIMIT 3",
    )
    .fetch_all(&h.pool)
    .await?;
    let expected: Vec<_> = chests
        .iter()
        .map(|c| (c.claim.clone(), c.root.clone(), i64::from(c.quantity)))
        .collect();
    assert_eq!(roots, expected);
    let children: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key,i.quantity FROM game_item_nested_entries e
         JOIN game_item_instances i USING(item_instance_id)
         JOIN game_reward_claim_mint_receipts r ON r.item_instance_id=e.parent_item_instance_id
         JOIN game_reward_claims c ON c.claimed_transaction_id=r.transaction_id
         WHERE c.claim_production_key=$1 ORDER BY i.definition_production_key LIMIT 4",
    )
    .bind(&chests[0].claim)
    .fetch_all(&h.pool)
    .await?;
    let mut expected: Vec<_> = chests[0]
        .contents
        .iter()
        .map(|(key, n, _)| (key.clone(), *n))
        .collect();
    expected.sort_unstable();
    assert_eq!(children, expected);
    let root: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(r.item_instance_id) FROM game_reward_claims c
         JOIN game_reward_claim_mint_receipts r ON r.transaction_id=c.claimed_transaction_id
         WHERE c.claim_production_key=$1 LIMIT 1",
    )
    .bind(&chests[0].claim)
    .fetch_one(&h.pool)
    .await?;
    super::quest_catalogue_chests_fixtures::assert_charges(
        &h.pool,
        root.as_slice().try_into()?,
        chests[0],
    )
    .await?;
    Ok(())
}
async fn initialize_combat(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    facts: crate::spell::cast::CharacterCastFacts,
    build: &crate::durability::character_build::DurableBuildState,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("combat actor")?;
    let fence = admitted.item_fence.ok_or("combat fence")?;
    let stamina = owner
        .root
        .read_hunting_stamina(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    let monk = owner
        .load_monk_state(fence.character_id)
        .await
        .ok_or("durable character monk state")?;
    let runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    assert!(
        states
            .initialize(
                &runtime,
                actor,
                admitted.game_session_id,
                facts,
                monk,
                owner.owner_now()
            )
            .is_some(),
        "combat actor initialized from admitted character facts"
    );
    assert!(states.load_owned_build(&runtime, actor, admitted.game_session_id, build));
    states.load_stamina_at(
        &runtime,
        actor,
        admitted.game_session_id,
        stamina,
        owner.owner_now().get(),
    );
    Ok(())
}

async fn clear_floor(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    floor: i8,
    count: usize,
    heal_at: u32,
) -> TestResult {
    assert_eq!(at(owner, admitted).await?.floor, floor);
    assert!(
        owner
            .refresh_source_party_presence(
                admitted.runtime_actor.ok_or("hunter")?,
                admitted.game_session_id
            )
            .await
    );
    let defenders = {
        let runtime = owner.runtime.lock().await;
        runtime
            .visible_entities()
            .creatures
            .into_iter()
            .filter(|c| {
                runtime
                    .creature_spawn_cell(c.actor)
                    .is_some_and(|pos| pos.floor == -i16::from(floor))
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(defenders.len(), count);
    assert!(!defenders.is_empty(), "defenders on {floor}");
    for target in defenders {
        super::elvenbane_combat_fixtures::fight(
            owner,
            admitted,
            target.actor,
            target.generation,
            super::annihilator_combat::KNIGHT_POTION,
            heal_at,
            oteryn_protocol_oteryn::attack::ChaseMode::Chase,
        )
        .await?;
    }
    Ok(())
}
