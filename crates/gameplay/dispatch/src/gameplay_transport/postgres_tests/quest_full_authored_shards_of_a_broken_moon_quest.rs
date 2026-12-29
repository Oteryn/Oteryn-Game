//! Saraki to Javala to Nilavarna. Only the two parent completions are prepared.
//! The native crop, knife, Moon Mirror and escape rope follow shards_research_journey.
use super::classic_quests_fixtures::{install_published, talk, talk_expecting, travel};
use super::fixture::{Harness, debug, id};
use super::quest_world_callbacks_fixtures::{self as world, input_item, local};
use super::questpc8_authored_programmes_fixtures::{object_target, step, use_target};
use super::shards_research_fixtures::{self as research, interact_from, quantity};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::SeamRooms;
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition, world_object::UseDisposition, world_spatial::StepDirection,
};
use std::{sync::Arc, time::Instant};

#[test]
fn javala_report_to_amatis_echo_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "shards-javala",
        256 << 20,
        || {
            world::scenario::quest_npc_scenario(
                research::START,
                Some(550),
                true,
                40,
                |owner, a, h| Box::pin(play(owner, a, h)),
            )
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED shards-javala duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn install_world(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
) -> TestResult {
    let start = local(research::START);
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let map = research::world(native, research::START, true)?;
    let (_, activated) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        a.world_id,
        "content-1",
    )?;
    let generation = owner.active_generation.ok_or("generation")?;
    assert_eq!(
        generation.identity().server_artifact_digest(),
        activated.identity().server_artifact_digest()
    );
    let cells = map
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = map.frame_binding_digest(a.world_id);
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        )
        .ok_or("Shards room")?;
    let pin = ChannelContentPin::from_activation(
        a.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        map.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        a.world_id,
        a.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        40,
        pin,
    )
    .map_err(debug)?;
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(a.game_session_id)
        .map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    assert_eq!(Some(actor), a.runtime_actor);
    runtime
        .initialize_pinned_test_position(actor, start)
        .map_err(debug)?;

    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("fence")?;
    runtime
        .bind_attacker_lease(
            actor,
            a.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    owner.rooms = SeamRooms::owned(Arc::new(room), true);
    owner.movement_cells = Arc::new(cells).into();
    *owner.runtime.lock().await = runtime;
    owner.test_step_wait_receipts = Some(true);
    let loaded = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    let journal = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&loaded)?;
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(journal.content)
            .ok_or("journal")?,
    );
    Ok(())
}

fn offset(p: Position, x: i16, y: i16) -> Position {
    Position {
        x: p.x.saturating_add_signed(x),
        y: p.y.saturating_add_signed(y),
        ..p
    }
}

async fn use_native_object(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    target: Position,
    approach: Position,
) -> TestResult<UseDisposition> {
    travel(owner, admitted, approach).await?;
    let object = object_target(
        owner,
        TilePos {
            x: target.x,
            y: target.y,
            floor: target.floor,
        },
        1,
    )?;
    let command = admitted.continuity.next_command_id;
    use_target(owner, admitted, command, &object).await
}

async fn cross_red_door(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    door: Position,
    side: i16,
) -> TestResult {
    assert_eq!(
        use_native_object(owner, admitted, door, offset(door, 0, side)).await?,
        UseDisposition::Committed
    );
    let actor = admitted.runtime_actor.ok_or("Citadel player")?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        local(offset(door, 0, -side))
    );
    Ok(())
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    install_world(owner, admitted).await?;
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    research::enable_native_views(owner, admitted)?;
    let data: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/authored-bindings/shards_of_a_broken_moon_journey.json"
    ))?;
    let q = &data["quests"][0];
    let stages = q["stages"].as_array().ok_or("stages")?;
    let row = |key: &str| {
        stages
            .iter()
            .find(|s| s["key"] == key)
            .map(|s| &s["trigger"]["callback"])
            .ok_or("callback")
    };
    let site = |key: &str| -> TestResult<Position> {
        Ok(serde_json::from_value(
            row(key)?["selector"]["position"].clone(),
        )?)
    };
    let npc = |key: &str| -> TestResult<Position> {
        Ok(serde_json::from_value(
            row(key)?["npc_area"]["minimum"].clone(),
        )?)
    };
    let ordinal = |key: &str| -> TestResult<u8> {
        Ok(u8::try_from(
            row(key)?["selector"]["native"]["ordinal"]
                .as_u64()
                .ok_or("ordinal")?,
        )?)
    };
    let story = row("s1")?["storage"][0]["track"].as_str().ok_or("story")?;
    let stage = async || -> TestResult<i64> {
        Ok(super::m39_bone_journey_fixtures::stage(h, story)
            .await?
            .unwrap_or_default())
    };
    let (bytes, _) = super::qc_pinned_world::artifact()?;
    let npcs = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs;
    drop(bytes);
    let contact = |key: &str| row(key)?["npc"].as_str().ok_or("NPC");
    let [
        saraki,
        sundara,
        tarisu,
        dhira,
        udu,
        sharai,
        javala,
        niral,
        nilavarna,
    ] = install_published(
        owner,
        admitted,
        [
            contact("s1")?,
            contact("s2")?,
            contact("gauge")?,
            contact("plants-briefing")?,
            contact("s5")?,
            contact("sharai-crater")?,
            contact("javala-alliance")?,
            contact("niral-moonfang")?,
            contact("nilavarna-magnolia-report")?,
        ],
        &npcs,
    )
    .await?;
    talk(owner, admitted, saraki, 3500, "hi").await?;
    talk_expecting(
        owner,
        admitted,
        saraki,
        3501,
        "moon",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(stage().await?, 0);
    for parent in q["admission"]["prerequisites"]
        .as_array()
        .ok_or("parents")?
    {
        super::questpc7_eligibility_fixtures::complete_parent_key(
            owner,
            admitted,
            parent["quest"].as_str().ok_or("parent")?,
        )
        .await?;
    }
    talk(owner, admitted, saraki, 3502, "moon").await?;
    assert_eq!(stage().await?, 1);
    travel(owner, admitted, offset(npc("s2")?, 1, 0)).await?;
    talk(owner, admitted, sundara, 3504, "hi").await?;
    talk(owner, admitted, sundara, 3505, "yukti").await?;
    travel(owner, admitted, offset(npc("gauge")?, -1, 0)).await?;
    talk(owner, admitted, tarisu, 3506, "hi").await?;
    talk(owner, admitted, tarisu, 3507, "tides").await?;
    for key in ["tide-lagoon", "tide-south-garden", "tide-north-garden"] {
        let p = site(key)?;
        assert_eq!(
            interact_from(owner, admitted, 53783, offset(p, -1, 0), p, ordinal(key)?).await?,
            UseDisposition::Committed
        );
        assert_eq!(quantity(h, owner, 53783).await?, 1);
    }
    let lab = npc("plants-briefing")?;
    travel(owner, admitted, offset(lab, 0, -1)).await?;
    talk(owner, admitted, dhira, 3508, "hi").await?;
    talk(owner, admitted, dhira, 3509, "plants").await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("fence")?;
    input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: lab,
            item: "oteryn:item.tibia.i9598".into(),
            count: 1,
        },
        14,
        true,
    )
    .await?;
    for (key, sample) in [("tide-veil-sample", 53692), ("whisper-reed-sample", 53693)] {
        let plant = site(key)?;
        assert_eq!(
            interact_from(
                owner,
                admitted,
                9598,
                offset(plant, -1, 0),
                plant,
                ordinal(key)?
            )
            .await?,
            UseDisposition::Committed
        );
        assert_eq!(quantity(h, owner, sample).await?, 1);
        let refiner = site("tide-veil-analysis")?;
        assert_eq!(
            interact_from(
                owner,
                admitted,
                sample,
                offset(refiner, 0, 1),
                refiner,
                ordinal("tide-veil-analysis")?
            )
            .await?,
            UseDisposition::Committed
        );
        assert_eq!(quantity(h, owner, sample).await?, 0);
    }
    travel(owner, admitted, research::START).await?;
    talk(owner, admitted, saraki, 3510, "hi").await?;
    talk(owner, admitted, saraki, 3511, "moon").await?;
    assert_eq!(stage().await?, 2);
    travel(owner, admitted, offset(npc("s5")?, -1, 0)).await?;
    talk(owner, admitted, udu, 3512, "hi").await?;
    talk(owner, admitted, udu, 3513, "moon").await?;
    assert_eq!(stage().await?, 3);
    travel(owner, admitted, offset(site("discover-crater")?, 1, 1)).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::NorthWest).await?;
    assert_eq!(stage().await?, 4);
    travel(owner, admitted, offset(npc("sharai-crater")?, 1, 0)).await?;
    talk(owner, admitted, sharai, 3516, "hi").await?;
    talk(owner, admitted, sharai, 3517, "moon").await?;
    assert_eq!(stage().await?, 5);
    let rocks = site("citadel-entrance")?;
    assert_eq!(
        use_native_object(owner, admitted, rocks, offset(rocks, -1, 0)).await?,
        UseDisposition::Committed
    );
    assert_eq!(stage().await?, 6);
    travel(owner, admitted, offset(site("discover-moon-shard")?, 1, 0)).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::West).await?;
    assert_eq!(stage().await?, 7);
    let door = site("knock-citadel-door")?;
    assert_eq!(
        use_native_object(owner, admitted, door, offset(door, 0, 1)).await?,
        UseDisposition::Committed
    );
    assert_eq!(stage().await?, 8);
    let passage = world::callback("authored-shards/javala-passage")?
        .selector
        .position
        .ok_or("red door")?;
    cross_red_door(owner, admitted, passage, 1).await?;
    let audience = offset(npc("javala-alliance")?, 0, 1);
    travel(owner, admitted, audience).await?;
    talk(owner, admitted, javala, 3518, "hi").await?;
    talk(owner, admitted, javala, 3519, "moon").await?;
    assert_eq!(stage().await?, 9);
    assert_eq!(quantity(h, owner, 54262).await?, 1);
    cross_red_door(owner, admitted, passage, -1).await?;
    assert_eq!(
        interact_from(owner, admitted, 54262, offset(door, 0, 1), door, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(stage().await?, 10);
    {
        // Select the red, turquoise, violet day in the production daily rotation.
        let _clock = h.root.scoped_test_quest_clock(21_000 * 86_400)?;
        for (key, x, y) in [
            ("crystal-plinth", 0, 1),
            ("red-crystal", 0, 1),
            ("turquoise-crystal", 0, 1),
            ("violet-crystal", 1, 0),
            ("sealed-laboratory-door", 0, 1),
        ] {
            let p = site(key)?;
            assert_eq!(
                use_native_object(owner, admitted, p, offset(p, x, y)).await?,
                UseDisposition::Committed,
                "{key}"
            );
        }
        let large = stages
            .iter()
            .filter_map(|s| s["key"].as_str())
            .find(|k| k.starts_with("inspect-large-"))
            .ok_or("large apparatus")?;
        let p = site(large)?;
        assert_eq!(
            use_native_object(owner, admitted, p, offset(p, -1, 0)).await?,
            UseDisposition::Committed
        );
    }
    cross_red_door(owner, admitted, passage, 1).await?;
    travel(owner, admitted, audience).await?;
    talk(owner, admitted, javala, 3520, "hi").await?;
    talk(owner, admitted, javala, 3521, "moon").await?;
    assert_eq!(stage().await?, 11);
    cross_red_door(owner, admitted, passage, -1).await?;
    let niral_at = offset(npc("niral-moonfang")?, 0, 1);
    let lair = row("rakesh-lair")?;
    let spawn: Position =
        serde_json::from_value(lair["effects"]["encounter"]["monsters"][0]["position"].clone())?;
    let rakesh = lair["effects"]["encounter"]["monsters"][0]["creature"]
        .as_str()
        .ok_or("Rakesh")?;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    let actor = admitted.runtime_actor.ok_or("Rakesh player")?;
    let creature = |runtime: &crate::foundation::ChannelRuntimeV1| {
        runtime.positioned_melee_census().map(|actors| {
            actors
                .into_iter()
                .find_map(|(candidate, position, session)| {
                    (session.is_none()
                        && position.position() == local(spawn)
                        && runtime.live_creature_health(candidate).is_some())
                    .then_some(candidate)
                })
        })
    };

    travel(owner, admitted, niral_at).await?;
    talk(owner, admitted, niral, 3530, "hi").await?;
    talk(owner, admitted, niral, 3531, "moon").await?;
    assert_eq!(stage().await?, 12);
    travel(owner, admitted, offset(site("rakesh-lair")?, -1, 0)).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::East).await?;
    let target = {
        let runtime = owner.runtime.lock().await;
        assert_eq!(
            runtime
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            local(serde_json::from_value(lair["teleport"].clone())?)
        );
        let target = creature(&runtime)
            .map_err(debug)?
            .ok_or("live Rakesh Moonfang")?;
        assert_eq!(runtime.live_creature_health(target), Some(25_500));
        target
    };
    let cooldown = lair["state_operations"][0]["track"]
        .as_str()
        .ok_or("Rakesh cooldown")?;
    assert!(
        super::m39_bone_journey_fixtures::stage(h, cooldown)
            .await?
            .is_some_and(|value| value > 0)
    );
    super::questpc7_native_deaths_fixtures::lethal_creature(owner, admitted, target, 3532, rakesh)
        .await?;
    assert_eq!(stage().await?, 13);
    travel(owner, admitted, offset(site("rakesh-retreat")?, 0, -1)).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::South).await?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        local(serde_json::from_value(
            row("rakesh-retreat")?["teleport"].clone()
        )?),
    );
    travel(owner, admitted, niral_at).await?;
    talk(owner, admitted, niral, 3533, "hi").await?;
    talk(owner, admitted, niral, 3534, "moon").await?;
    assert_eq!(stage().await?, 14);

    let pile = site("wreck-crystal-flask")?;
    let approach = offset(pile, 0, 1);
    let lava = site("volcano-blue-lava")?;
    use crate::gameplay_transport::connection::UseCommand;
    use crate::gameplay_transport::item_move::{EquipmentMove, EquipmentMoveResult};
    use crate::gameplay_transport::item_view::ItemKey;
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;

    const EMPTY_FLASK: u32 = 53696;
    const BLUE_LAVA: u32 = 54564;
    const BLESSED_LAVA: u32 = 54566;
    const MOON_MIRROR: &str = "oteryn:item.tibia.i25975";

    assert_eq!(
        use_native_object(owner, admitted, pile, approach).await?,
        UseDisposition::Committed,
    );
    assert_eq!(quantity(h, owner, EMPTY_FLASK).await?, 1);
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "Moon Mirror inventory fence")?
        .ok_or("Moon Mirror inventory fence")?;
    input_item(
        owner,
        fence.item_fence(),
        &Offering {
            item: MOON_MIRROR.into(),
            count: 1,
            position: approach,
        },
        800,
        true,
    )
    .await?;
    let mirror = sqlx::query_scalar::<_, Vec<u8>>(
        "SELECT uuid_send(item_instance_id) FROM game_item_instances
         WHERE definition_production_key=$1 AND lifecycle=1",
    )
    .bind(MOON_MIRROR)
    .fetch_one(&h.pool)
    .await?;
    let collect_at = async |owner: &mut ComposedFreshAdmission<'_, '_, '_>,
                            admitted: &mut AdmittedSession,
                            minute: u64| {
        crate::gameplay_transport::quest_callbacks::threatened_dreams::LIGHT_TEST_TIME
            .scope(
                minute * crate::world_clock::TIBIAN_MINUTE_MS,
                interact_from(owner, admitted, EMPTY_FLASK, offset(lava, -1, 0), lava, 0),
            )
            .await
    };
    assert_eq!(
        collect_at(owner, admitted, 0).await?,
        UseDisposition::Rejected,
        "a Moon Mirror in the backpack does not protect against the heat",
    );
    assert_eq!(quantity(h, owner, EMPTY_FLASK).await?, 1);
    assert_eq!(quantity(h, owner, BLUE_LAVA).await?, 0);
    assert_eq!(stage().await?, 14);
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "Moon Mirror equipment fence")?
        .ok_or("Moon Mirror equipment fence")?;
    let equipment = crate::gameplay_transport::equipment_move::move_equipment(
        owner,
        admitted.runtime_actor.ok_or("player with Moon Mirror")?,
        UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: 3540,
            item_fence: Some(fence.item_fence()),
        },
        EquipmentMove::Equip {
            item: ItemKey::Instance(mirror.try_into().map_err(|_| "Moon Mirror instance id")?),
            to: EquipmentSlot::Ammo,
        },
    )
    .await;
    assert!(matches!(equipment, EquipmentMoveResult::Committed));
    assert_eq!(
        collect_at(owner, admitted, 6 * 60).await?,
        UseDisposition::Rejected
    );
    assert_eq!(quantity(h, owner, EMPTY_FLASK).await?, 1);
    assert_eq!(quantity(h, owner, BLUE_LAVA).await?, 0);
    assert_eq!(stage().await?, 14);
    assert_eq!(
        collect_at(owner, admitted, 18 * 60).await?,
        UseDisposition::Committed,
    );
    assert_eq!(quantity(h, owner, EMPTY_FLASK).await?, 0);
    assert_eq!(quantity(h, owner, BLUE_LAVA).await?, 1);
    assert_eq!(stage().await?, 15);
    travel(owner, admitted, niral_at).await?;
    talk(owner, admitted, niral, 3541, "hi").await?;
    talk(owner, admitted, niral, 3542, "moon").await?;
    assert_eq!(quantity(h, owner, BLUE_LAVA).await?, 0);
    assert_eq!(quantity(h, owner, BLESSED_LAVA).await?, 1);
    assert_eq!(stage().await?, 16);

    for (key, dx) in [
        ("silent-moon", -1),
        ("silverflow", 1),
        ("veiled-night", -1),
        ("fallen-star", 1),
    ] {
        let plate = site(key)?;
        assert_eq!(
            interact_from(
                owner,
                admitted,
                BLESSED_LAVA,
                offset(plate, dx, 0),
                plate,
                ordinal(key)?
            )
            .await?,
            UseDisposition::Committed,
            "{key}"
        );
        let last = key == "fallen-star";
        assert_eq!(stage().await?, if last { 17 } else { 16 });
        assert_eq!(quantity(h, owner, BLESSED_LAVA).await?, i64::from(!last));
        assert_eq!(quantity(h, owner, EMPTY_FLASK).await?, i64::from(last));
    }
    super::magnolia_fixtures::finish(owner, admitted, h, nilavarna).await?;
    assert_eq!(stage().await?, 21);
    travel(owner, admitted, research::START).await?;
    talk(owner, admitted, saraki, 3590, "hi").await?;
    talk_expecting(
        owner,
        admitted,
        saraki,
        3591,
        "moon",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(stage().await?, 21);
    assert_eq!(quantity(h, owner, 54638).await?, 1);
    let achievements: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
    )
    .bind(
        row("saraki-magnolia-report")?["achievement"]
            .as_str()
            .ok_or("Amati's Echo")?,
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(achievements, 1);
    eprintln!("PostgreSQL story 21, one Skewered Fish and one Amati's Echo after cross-NPC replay");
    Ok(())
}
