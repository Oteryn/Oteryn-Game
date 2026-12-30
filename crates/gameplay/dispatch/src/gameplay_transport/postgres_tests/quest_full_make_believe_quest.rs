//! One Premium combat character (level 700 from the raid fixture), no saved quest state.
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult,
    classic_quests_fixtures::{install_positions, talk, travel},
    fixture::{Harness, debug, id, run},
    l6_paradox_native_fixtures::at,
    quest_world_callbacks_fixtures::local,
    questpc7_eligibility_fixtures::WAYLAND,
    questpc8_authored_programmes_fixtures::{object_target, step, use_target},
};
use crate::content::{NativeEntryStart, channel_content_pin::ChannelContentPin};
use crate::foundation::WorldId;
use crate::gameplay_transport::{
    connection::FreshAdmissionAuthority,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{make_believe::THALASSARA, world_callbacks::Position};
use oteryn_protocol_oteryn::{world_object::UseDisposition, world_spatial::StepDirection};
use std::time::{Duration, Instant};

#[allow(
    clippy::duplicate_mod,
    dead_code,
    reason = "The raid cases mount the same file, in another partition. Only the raid combat setup and fight are shared. Enlistment must be earned here."
)]
#[path = "raid_live/defence.rs"]
mod defence;
#[allow(
    clippy::duplicate_mod,
    reason = "The raid cases mount the same file, in another partition."
)]
#[path = "raid_live/salgadora.rs"]
mod salgadora;

const CASE: &str = "make_believe_from_venore";

#[test]
fn wayland_to_mimar_and_doctor_marrow() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(CASE, 256 << 20, || {
            run(journey)
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {CASE} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

async fn journey(admin: String) -> TestResult {
    let origin = Position {
        x: WAYLAND.x - 1,
        ..WAYLAND
    };
    let quest: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/authored-bindings/make_believe_journey.json"
    ))?;
    let stages = quest["quests"][0]["stages"]
        .as_array()
        .ok_or("journey stages")?;
    let callback = |key: &str| {
        stages
            .iter()
            .find(|s| s["key"] == key)
            .map(|s| &s["trigger"]["callback"])
            .ok_or("missing stage")
    };
    let routes: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/authored-world-callbacks.json"
    ))?;
    let route = |key: &str| {
        routes["callbacks"]
            .as_array()
            .and_then(|a| a.iter().find(|c| c["key"] == key))
            .ok_or("missing passage")
    };
    let warehouse =
        pos(&route("oteryn:quest-callback/authored-make-believe-storehouse-access")?["teleport"])?;
    let passage = route("oteryn:quest-callback/authored-make-believe-pocaro-approach")?;
    let gate = pos(&passage["selector"]["position"])?;
    let landing = pos(&passage["teleport"])?;
    let mayor = pos(&callback("s3")?["npc_area"]["minimum"])?;
    let plank = pos(&callback("s2-disembark")?["selector"]["position"])?;
    let hold = pos(&callback("s2-board")?["teleport"])?;
    let board = pos(&callback("s2-board")?["selector"]["position"])?;
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("generation")?;
    let mut centres = vec![
        (origin.x, origin.y),
        (warehouse.x, warehouse.y),
        (plank.x, plank.y),
        (mayor.x, mayor.y),
    ];
    for key in [
        "recifar-portal",
        "recifar-gong",
        "recifar-excavation-gate",
        "mimar-lobby",
        "mimar-fight",
        "mimar-ascend",
        "marrow-castle-entry",
        "marrow-prison-portal",
        "maior-fight",
    ] {
        let site = pos(&callback(key)?["selector"]["position"])?;
        centres.push((site.x, site.y));
    }
    let world = super::qc_pinned_world::world_near(
        generation.native_gameplay().ok_or("native gameplay")?,
        &centres,
    )?;
    let identity = generation.identity();
    let frame = world.frame_binding_digest(world_id);
    let start = NativeEntryStart {
        x: origin.x.into(),
        y: origin.y.into(),
        floor: -i16::from(origin.floor),
    };
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        identity.server_artifact_digest(),
        identity.client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let room = activated
        .qualified_room()
        .bundle_view(cells, frame, world.map_revision_digest(), start)
        .ok_or("warehouse bundle room")?;
    let mut deps = Dependencies::with_content_and_capacity(
        pin,
        room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        128,
    )?;
    deps.combat_room = Some(room);
    deps.runtime
        .lock()
        .await
        .initialize_pinned_test_position(deps.actor, local(origin))
        .map_err(debug)?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    native
        .install_companion_policies(&mut *deps.runtime.lock().await)
        .map_err(debug)?;
    let catalogue = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    // Verify the corrected player-facing keyword on the resolved production offer,
    // even though the first guaranteed title is absent before the forge.
    let offers =
        oteryn_gameplay_quests::quest::reward_callbacks::offered_rows(catalogue.catalogue())?;
    let key = callback("forge-stellar-specre")?["key"]
        .as_str()
        .ok_or("sceptre offer")?;
    let sceptre = offers
        .iter()
        .find(|row| row.key == key)
        .ok_or("Fate Forge sceptre offer")?;
    assert!(
        sceptre
            .keywords
            .iter()
            .any(|keyword| keyword == "forge sceptre")
    );
    assert!(
        sceptre
            .reply
            .iter()
            .any(|line| line.contains("stellar moonsilver sceptre"))
    );
    let reward = sceptre.give.as_ref().ok_or("sceptre reward")?;
    assert_eq!(
        (reward.item.as_str(), reward.count),
        ("oteryn:item.tibia.i53222", 1)
    );

    let h = Harness::create_with_admission_seed(admin, CASE, false, false).await?;
    let fresh = super::prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut owner = deps.owner(&h, &authority);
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
    owner.premium_coordinator = Some(&premium);
    owner.active_generation = Some(generation);
    owner.quest_catalogue = Some(std::sync::Arc::new(catalogue.catalogue().clone()));
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(
            oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&catalogue)?
                .content,
        )
        .ok_or("quest log")?,
    );
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = super::FirstEntryOutcome::Positioned;
    owner.admit_premium(id(40), admitted.game_session_id);
    defence::initialize_combat(&mut owner, &mut admitted, &h, &deps, fresh.operation()).await?;
    let template = crate::durability::starter_grant::StarterTemplate {
        definition: crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i2854".into(),
            revision_ref: "definition-r1".into(),
        },
        ..crate::durability::starter_grant::StarterTemplate::main()
    };
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &admitted.item_fence.ok_or("item fence")?,
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            &template,
        )
        .await
        .map_err(debug)?;
    let owner = &mut owner;
    let admitted = &mut admitted;
    warehouse_capabilities(owner, admitted)?;
    let doctor = callback("marrow-capable")?;
    let [wayland, pocaro, marrow] = install_positions(
        owner,
        admitted,
        [
            callback("s1")?["npc"].as_str().ok_or("Wayland")?,
            callback("s3")?["npc"].as_str().ok_or("Pocaro")?,
            doctor["npc"].as_str().ok_or("Marrow")?,
        ],
        [WAYLAND, mayor, pos(&doctor["npc_area"]["minimum"])?],
    )
    .await?;
    let story = super::recifar_fixtures::STORY;
    let actor = admitted.runtime_actor.ok_or("Venore player")?;
    owner
        .paced_step(actor, admitted.game_session_id, StepDirection::North)
        .await;
    assert_eq!(
        at(owner, admitted).await?,
        origin,
        "no access before the briefing"
    );
    assert_eq!(track(owner, admitted, story).await?, 0);
    let mut access_granted = false;
    for (n, (word, value)) in [
        ("hi", 0),
        ("danger", 0),
        ("hear", 0),
        ("marrow", 0),
        ("spherequake", 0),
        ("moonsilver", 0),
        ("thalassara", 0),
        ("headstart", 0),
        ("threat", 0),
        ("reputation", 0),
        ("align", 0),
        ("entity", 0),
        ("find", 0),
        ("proceed", 0),
        ("captive", 0),
        ("stronghold", 0),
        ("further", 0),
        ("yes", 1),
        ("infiltration", 1),
        ("yes", 2),
        ("infiltration", 2),
        ("yes", 2),
    ]
    .into_iter()
    .enumerate()
    {
        let lines = talk(owner, admitted, wayland, 2100 + u64::try_from(n)?, word).await?;
        assert_eq!(
            track(owner, admitted, story).await?,
            value,
            "{word}: {lines:?}"
        );
        if word == "yes" {
            assert_eq!(
                lines
                    .iter()
                    .any(|s| s.contains("You have access to the storehouse")),
                value == 2 && !access_granted,
                "{lines:?}"
            );
            access_granted |= value == 2;
        }
    }
    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts
  WHERE transition_key='oteryn:quest-reward/make-believe/storehouse-ready'",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(receipts, 1);
    move_one(owner, admitted, StepDirection::North, warehouse).await?;
    let native = &callback("s2-disguise")?["selector"]["native"];
    let Position { x, y, floor } = pos(&native["position"])?;
    let target = object_target(
        owner,
        TilePos { x, y, floor },
        serde_json::from_value(native["ordinal"].clone())?,
    )?;
    assert_eq!(
        use_target(
            owner,
            admitted,
            admitted.continuity.next_command_id,
            &target
        )
        .await?,
        UseDisposition::Committed
    );
    let store = callback("s2-disguise")?["storage"][1]["track"]
        .as_str()
        .ok_or("storehouse")?;
    assert_eq!(track(owner, admitted, store).await?, 1);
    for x in warehouse.x + 1..board.x {
        move_one(
            owner,
            admitted,
            StepDirection::East,
            Position { x, ..warehouse },
        )
        .await?;
    }
    move_one(owner, admitted, StepDirection::East, hold).await?;
    assert_eq!(track(owner, admitted, story).await?, 2);
    let dock = Position {
        x: plank.x + 1,
        ..plank
    };
    tokio::time::timeout(Duration::from_secs(12), async {
        let mut poll = tokio::time::interval(Duration::from_millis(100));
        while at(owner, admitted).await? != dock {
            poll.tick().await;
            owner.drain_make_believe_arrivals().await;
        }
        Ok::<_, Box<dyn std::error::Error>>(())
    })
    .await??;
    move_one(owner, admitted, StepDirection::West, plank).await?;
    assert_eq!(track(owner, admitted, story).await?, 3);
    assert_eq!(track(owner, admitted, store).await?, 2);
    travel(
        owner,
        admitted,
        Position {
            y: gate.y - 1,
            ..gate
        },
    )
    .await?;
    move_one(owner, admitted, StepDirection::South, landing).await?;
    talk(owner, admitted, pocaro, 2300, "hi").await?;
    talk(owner, admitted, pocaro, 2301, "help").await?;
    assert_eq!(track(owner, admitted, THALASSARA).await?, 1);
    let digest = owner.bundle_map().ok_or("map")?.overlay.base().digest();
    let raids = oteryn_gameplay_encounter_rules::raid::RaidCatalogue::embedded().map_err(debug)?;
    // Salgadora publishes the first durable reset when the raid starts.
    owner.reset_epoch = 1;
    salgadora::exercise(&h, owner, &raids, digest, Some((admitted, pocaro))).await?;
    assert_eq!(track(owner, admitted, THALASSARA).await?, 3);
    shards_research_fixtures::enable_native_views(owner, admitted)?;
    recifar::continue_from_mayor(owner, admitted, &h).await?;
    assert_eq!(track(owner, admitted, THALASSARA).await?, 6);
    excavation::fight(owner, admitted, &h).await?;
    assert_eq!(track(owner, admitted, THALASSARA).await?, 7);
    let mimar = stages
        .iter()
        .find(|s| s["key"] == "mimar-defeated")
        .ok_or("Mimar counter")?;
    let defeated = mimar["trigger"]["counter"]["track"]
        .as_str()
        .ok_or("Mimar track")?;
    assert_eq!(track(owner, admitted, defeated).await?, 1);
    let scraps: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_boss_reward_items WHERE definition_production_key=$1",
    )
    .bind("oteryn:item.tibia.i54640")
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        scraps, 0,
        "base difficulty cannot award Radiant Attire scraps"
    );
    // Fandom's first guaranteed title cannot be awarded by this build. Keep testing
    // the independently reachable prison route using the actual boss kill.
    eprintln!(
        "Mimar defeated; Lamp Breaker in runtime title catalogue = {}",
        oteryn_protocol_oteryn::character_info::CharacterTitle::ALL
            .iter()
            .any(|title| title.name() == "Lamp Breaker")
    );
    for (key, direction) in [
        ("marrow-castle-entry", StepDirection::North),
        ("marrow-prison-portal", StepDirection::East),
    ] {
        let portal = callback(key)?;
        let mut approach = pos(&portal["selector"]["position"])?;
        if direction == StepDirection::North {
            approach.y += 1;
        } else {
            approach.x -= 1;
        }
        travel(owner, admitted, approach).await?;
        move_one(owner, admitted, direction, pos(&portal["teleport"])?).await?;
    }
    talk(owner, admitted, marrow, 3000, "hi").await?;
    for (index, word) in [
        "capable",
        "prison",
        "explain",
        "samples",
        "interaction",
        "believers",
        "purpose",
        "creation",
        "failure",
        "god",
        "unpleasant",
        "stopped",
        "traitor",
        "abomination",
        "hesitate",
        "helping",
    ]
    .into_iter()
    .enumerate()
    {
        let lines = talk(owner, admitted, marrow, 3001 + u64::try_from(index)?, word).await?;
        let reply = callback(&format!("marrow-{word}"))?["reply"][0]
            .as_str()
            .ok_or("prison reply")?;
        assert!(lines.iter().any(|line| line == reply), "{word}: {lines:?}");
        assert_eq!(
            track(owner, admitted, THALASSARA).await?,
            if word == "helping" { 8 } else { 7 }
        );
    }
    Ok(())
}

fn pos(value: &serde_json::Value) -> TestResult<Position> {
    Ok(serde_json::from_value(value.clone())?)
}

async fn move_one(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    direction: StepDirection,
    expected: Position,
) -> TestResult {
    step(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        direction,
    )
    .await?;
    assert_eq!(at(owner, admitted).await?, expected);
    Ok(())
}

async fn track(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    key: &str,
) -> TestResult<i64> {
    let fence =
        super::death_ml_loss_composed_fixtures::current_fence(owner, admitted.game_session_id)
            .await?;
    let copy = owner
        .root
        .read_character_quest_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    Ok(copy.tracks().get(key).copied().unwrap_or_default())
}
fn warehouse_capabilities(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;

    let mut capabilities = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    capabilities.extend([
        oteryn_protocol_oteryn::quest_log::CAPABILITY_QUEST_LOG_V1,
        oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
        oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1,
        oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
        oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    ]);
    capabilities.sort_unstable();
    capabilities.dedup();
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &capabilities)
            .ok_or("Make Believe warehouse capabilities")?;
    Ok(())
}

// Reuse the command bodies inside the existing fixtures without their saved-progress setup.
use super::{
    classic_quests_fixtures, death_ml_loss_composed_fixtures, fixture, fresh_session_fixtures,
    qc_pinned_world, qengine_outfit_stories_fixtures, quest_world_callbacks_fixtures,
    questpc7_native_deaths_fixtures, questpc8_authored_programmes_fixtures,
    shards_research_fixtures,
};

#[allow(
    dead_code,
    reason = "The standalone Recifar entry points prepare saved progress."
)]
mod recifar {
    include!("support/recifar_fixtures.rs");
    pub(super) async fn continue_from_mayor(
        owner: &mut ComposedFreshAdmission<'_, '_, '_>,
        admitted: &mut AdmittedSession,
        h: &Harness,
    ) -> TestResult {
        super::travel(owner, admitted, START).await?;
        exercise_disguise(owner, admitted, h).await?;
        solve_gong(owner, admitted).await
    }
}

#[allow(
    dead_code,
    reason = "Use only the live cannon and mining commands with the unmodified production loot table."
)]
mod excavation {
    include!("support/mimar_encounter_fixtures.rs");
    pub(super) async fn fight(
        owner: &mut ComposedFreshAdmission<'_, '_, '_>,
        admitted: &mut AdmittedSession,
        h: &Harness,
    ) -> TestResult {
        travel(owner, admitted, START).await?;
        for y in [32674, 32673] {
            step_to(
                owner,
                admitted,
                StepDirection::North,
                at(START.x, y, START.floor),
            )
            .await?;
        }
        step_to(owner, admitted, StepDirection::North, LOBBY).await?;
        travel(owner, admitted, STAND).await?;
        let target = object_target(
            owner,
            TilePos {
                x: SWITCH.x,
                y: SWITCH.y,
                floor: SWITCH.floor,
            },
            1,
        )?;
        let command = admitted.continuity.next_command_id;
        assert_eq!(
            use_target(owner, admitted, command, &target).await?,
            UseDisposition::Committed
        );
        let (boss, _) = creature(owner, MIMAR).await?;
        travel(owner, admitted, LOWER_SOUTH).await?;

        step_to(owner, admitted, StepDirection::South, UPPER_SOUTH).await?;
        let ascend = super::track(
            owner,
            admitted,
            "oteryn:quest-progress/make-believe/mimar-floor-at",
        )
        .await?;
        assert!(ascend > 0);
        for occurrence in 0..20 {
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(std::time::Duration::from_secs(12))
                .ok_or("miner wave clock")?;
            owner.drain_quest_encounter_deadlines().await;
            loot_crystal(owner, admitted, h, occurrence)
                .await
                .map_err(|error| format!("Moonsilver Crystal {}: {error}", occurrence + 1))?;
        }
        travel(owner, admitted, UPPER_NORTH).await?;
        {
            let _clock = h.root.scoped_test_quest_clock(ascend + 30)?;
            step_to(owner, admitted, StepDirection::North, LOWER_NORTH).await?;
        }
        fill_cannon(
            owner,
            admitted,
            h,
            LEFT_CANNON,
            at(33865, 32689, -15),
            false,
        )
        .await?;
        fill_cannon(
            owner,
            admitted,
            h,
            RIGHT_CANNON,
            at(33877, 32689, -15),
            false,
        )
        .await?;
        lethal_creature(owner, admitted, boss, 95_002, MIMAR).await?;
        let remaining:i64=sqlx::query_scalar(
 "SELECT count(*) FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1"
 ).bind(CRYSTAL).fetch_one(&h.pool).await?;
        assert_eq!(remaining, 0);
        Ok(())
    }
}
