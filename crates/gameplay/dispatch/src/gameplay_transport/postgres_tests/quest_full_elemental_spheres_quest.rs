//! Druid route through the entry machine. No quest progress or boss drops are seeded.
use super::{
    Dependencies, TestResult,
    classic_quests_fixtures::{install_positions, talk},
    fixture::{Harness, debug, id, run},
    m39_bone_journey_fixtures::{carried, stage},
    prepare_current_session,
    quest_world_callbacks_fixtures::{input_item, local, wire},
    questpc8_authored_programmes_fixtures::{object_target, use_target},
};
use crate::{
    content::channel_content_pin::ChannelContentPin,
    foundation::ChannelRuntimeV1,
    gameplay_transport::{capabilities::SelectedCapabilities, connection::FirstEntryOutcome},
    map::overlay::TilePos,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    elemental_spheres,
    npc_rules::{NpcRuleCatalog, NpcRuleGuard},
    world_callbacks::{Offering, Position},
};
use oteryn_protocol_oteryn::{
    item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
    world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
    world_object::{
        CAPABILITY_ITEM_USE_V1, CAPABILITY_WORLD_INTERACTION_V1, COMMAND_TYPE_USE_INTENT,
        MapUseTarget, UseDisposition, UseIntent, UseTarget, decode_use_result,
        encode_item_use_intent,
    },
    world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
};
use std::time::{Duration, Instant};

const NAME: &str = "elemental_spheres_druid";

#[test]
fn arkulius_to_earth_sphere() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, NAME, false, false).await?;
                let result = exercise(&h).await;
                h.cleanup().await?;
                result
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}
fn tile(p: Position) -> TilePos {
    TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}

async fn exercise(h: &Harness) -> TestResult {
    let _fresh = prepare_current_session(h).await?;
    let evidence = super::house_transfer_fixtures::RecoverySource::start(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("generation")?;
    let native = generation.native_gameplay().ok_or("native")?;
    let content = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    let callbacks = oteryn_gameplay_quests::quest::world_callbacks::load_for(content.catalogue())?;

    let rules = &NpcRuleCatalog::runtime()
        .map_err(debug)?
        .program(elemental_spheres::QUEST)
        .ok_or("quest")?
        .document;
    let offer = rules
        .rules
        .iter()
        .find(|r| r.key.ends_with("/druid-offer"))
        .ok_or("offer")?;
    let level = offer
        .guards
        .iter()
        .find_map(|g| match g {
            NpcRuleGuard::Level { value, .. } => Some(*value),
            _ => None,
        })
        .ok_or("level")?;
    let track = &rules.tracks.first().ok_or("quest line")?.key;
    let placement = super::npc_placement_fixtures::published(&offer.npc)?.ok_or("Arkulius")?;
    let mut npc_pos: Position = serde_json::from_value(placement["cell"].clone())?;
    npc_pos.floor = -npc_pos.floor;
    let approach = Position {
        y: npc_pos.y - 1,
        ..npc_pos
    };
    let start = tile(approach);
    let route = |suffix: &str| {
        callbacks
            .iter()
            .find(|c| c.quest == elemental_spheres::QUEST && c.key.ends_with(suffix))
            .ok_or("machine callback")
    };
    let charge = route("/charge-1-druid")?;
    let machine = route("/enter-1-druid")?;
    let counter = machine.storage.first().ok_or("counter")?;
    let gem = charge.item_on_target.as_ref().ok_or("gem")?;
    let gem_id = gem
        .item
        .strip_prefix("oteryn:item.tibia.i")
        .ok_or("item key")?
        .parse::<u32>()?;
    let binding = charge.selector.native.as_ref().ok_or("machine")?;
    let pos = binding.position;
    let beside = Position {
        y: pos.y + 1,
        ..pos
    };
    let destination = machine.teleport.ok_or("sphere")?;
    let world =
        super::qc_pinned_world::crop(native, approach, &[npc_pos, pos, beside, destination])?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activated.frame_binding().digest(),
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        8,
        pin,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    super::tutorial_vitals_fixture::publish_native_activation(h, &activated).await?;
    super::maintain_ready(&h.root).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.evidence = &evidence.evidence;
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(std::sync::Arc::new(content.catalogue().clone()));
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    owner.admit_progression_session(&mut admitted).await;

    super::memory_cast_fixtures::store_druid(h, 0).await?;
    super::ADMIT_DURABLE_CAST_FACTS.set(true);
    let premium = super::qengine_endgame_stories_fixtures::current_premium(h).await?;
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    owner
        .refresh_quest_session(admitted.game_session_id, true)
        .await;
    super::questpc8_magic_sword_fixtures::raise_level(&owner, &admitted, u32::try_from(level)?, 80)
        .await?;
    deps.initialize(&owner).await;
    owner
        .refresh_quest_session(admitted.game_session_id, true)
        .await;
    admitted.item_fence = Some(
        owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(debug)?
            .ok_or("fence")?
            .item_fence(),
    );
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[
            CAPABILITY_ITEM_VIEW_MOVE_V1,
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            CAPABILITY_WORLD_INTERACTION_V1,
            CAPABILITY_ITEM_USE_V1,
            CAPABILITY_WORLD_MAP_VIEW_V1,
        ],
    )
    .ok_or("item capabilities")?;
    let [npc] = install_positions(&owner, &admitted, [&offer.npc], [npc_pos]).await?;
    // Purchased enchanted emeralds plus one to exercise the overcharge refusal.
    let bought = counter.minimum + 1;
    input_item(
        &owner,
        admitted.item_fence.ok_or("fence")?,
        &Offering {
            position: approach,
            item: gem.item.clone(),
            count: u16::try_from(bought)?,
        },
        1,
        true,
    )
    .await?;
    assert_eq!(carried(h, gem_id).await?, bought);
    for (command, word) in (1..).zip([
        "hi", "alverus", "shrines", "sphere", "mission", "yes", "mission",
    ]) {
        let lines = talk(&mut owner, &admitted, npc, command, word).await?;
        if word != "hi" {
            assert!(!lines.is_empty(), "no reply to {word}");
        }
        if command == 5 {
            assert_eq!(lines, offer.reply);
        }
        // The second mission request lacks Mother Soil.
        assert_eq!(
            stage(h, track).await?,
            (command >= 6).then_some(1),
            "{word}"
        );
    }
    super::questpc8_mystery_geometry_fixtures::arrive(&owner, &admitted, tile(beside)).await?;
    let definition = native
        .item_index()
        .and_then(|i| i.definition_ref("Item", &gem.item, "definition-r1"))
        .ok_or("enchanted emerald")?;
    for n in 1..=bought {
        let target = object_target(&owner, tile(pos), binding.ordinal)?;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::ItemByDefinition(definition),
            use_with: None,
            use_with_position: None,
            use_with_map_item: Some(MapUseTarget::Object(target)),
        })
        .map_err(debug)?;
        owner.clock_origin -= Duration::from_secs(2);
        let command = admitted.continuity.next_command_id;
        let response = wire(
            &mut owner,
            &mut admitted,
            command,
            COMMAND_TYPE_USE_INTENT,
            payload,
        )
        .await?;
        let outcome = decode_use_result(&response).map_err(debug)?;
        if n == bought {
            assert!(matches!(
                outcome,
                UseDisposition::Rejected | UseDisposition::NotPossible
            ));
        } else {
            assert_eq!(outcome, UseDisposition::Committed, "gem {n}");
        }
        let used = n.min(counter.minimum);
        assert_eq!(stage(h, &counter.track).await?, Some(used));
        assert_eq!(carried(h, gem_id).await?, bought - used);
    }
    let target = object_target(&owner, tile(pos), binding.ordinal)?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(&mut owner, &mut admitted, command, &target).await?,
        UseDisposition::Committed
    );
    assert_eq!(stage(h, &counter.track).await?, Some(0));
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(deps.actor)
            .map_err(debug)?
            .position(),
        local(destination)
    );
    assert_eq!(stage(h, track).await?, Some(1));
    Ok(())
}
