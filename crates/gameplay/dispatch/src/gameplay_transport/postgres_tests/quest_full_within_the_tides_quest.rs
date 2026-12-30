//! One Premium character. Earn Lost Brother in play, borrow the three reusable
//! feathers (Fandom, Of Feathers and Flowers), and travel between published sites.
use super::classic_quests_fixtures::{install_published, talk, talk_expecting, travel};
use super::fixture::{Harness, debug, id};
use super::{Dependencies, prepare_current_session};
use crate::content::NativeEntryStart;
use crate::durability::starter_grant::StarterTemplate;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, NodeId};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;

use super::lovers_fixtures::use_source;
use super::nihaka_fixtures::{carried_prerequisites, track};
use super::quest_world_callbacks_fixtures::{self as world, local, wire};
use super::questpc8_authored_programmes_fixtures::{object_target, step, use_target};
use super::shards_research_fixtures::{
    enable_native_views, equip_diving_helmet, grant_diving_helmet, interact_from, quantity,
    speak_quest_wire,
};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::durability::item_loop_move::{LoopDestination, LoopGround, LoopMoveRequest};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, MapUseTarget, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use std::{sync::Arc, time::Instant};

const fn at(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}

#[test]
fn within_the_tides_from_tarun_to_saraki() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_async_with_stack(
        256 << 20,
        async move |admin| {
            let h = Harness::create_quest_reward(admin, "within_the_tides", true).await?;
            let result = Box::pin(play(&h)).await;
            let cleanup = h.cleanup().await;
            result.and(cleanup)
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED within-the-tides duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(h: &Harness) -> TestResult {
    let journey: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/authored-bindings/within_the_tides_journey.json"
    )))?;
    let stages = journey["quests"][0]["stages"].as_array().ok_or("stages")?;
    let row = |key: &str| {
        stages
            .iter()
            .find(|s| s["key"] == key)
            .map(|s| &s["trigger"]["callback"])
            .ok_or("stage")
    };
    let site = |key: &str| -> TestResult<Position> {
        Ok(serde_json::from_value(
            row(key)?["selector"]["position"].clone(),
        )?)
    };
    let tarun_at = super::shards_research_fixtures::TARUN_APPROACH;
    let remains = world::callback("the-lost-brother-remains")?
        .selector
        .position
        .ok_or("remains")?;
    let mut sites = vec![remains];
    for stage in stages {
        let cb = &stage["trigger"]["callback"];
        for p in [
            &cb["selector"]["position"],
            &cb["teleport"],
            &cb["npc_area"]["minimum"],
        ] {
            if p["x"].is_number() {
                sites.push(serde_json::from_value(p.clone())?);
            }
        }
    }
    sites.extend(SITES.map(|(p, _)| p));
    sites.extend([at(33762, 32776, -9), at(33708, 32804, -5), SHELL_APPROACH]);
    sites.extend(super::timira_fixtures::SECTORS);
    prepare_current_session(h).await?;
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
    let native = generation.native_gameplay().ok_or("native gameplay")?;

    // Set up a level 250 Monk as in the quest NPC scenarios.
    let initial_level = 250_u32;
    let policy = generation
        .native_gameplay()
        .and_then(|n| n.progression())
        .ok_or("native progression")?
        .policy_for("profile-1", "ruleset-1", "content-1")
        .map_err(debug)?;
    let binding = crate::gameplay_transport::SessionProgressionBinding::from_content(policy);
    let xp = binding
        .policy
        .thresholds
        .iter()
        .find(|t| t.level == initial_level)
        .ok_or("native initial level threshold")?
        .minimum_experience
        .get();
    let inserted = sqlx::query("INSERT INTO game_character_progression_state VALUES(encode($1,'hex')::uuid,1,$2,$3,'profile-1','ruleset-1','content-1',$4,$5,$6,$7,$8)")
                .bind(id(41).as_slice()).bind(i64::from(initial_level)).bind(xp).bind(&binding.context.simulation).bind(&binding.context.evidence)
                .bind(&binding.context.declaration).bind(&binding.policy_revision).bind(&binding.reward_revision).execute(&h.pool).await?;
    assert_eq!(inserted.rows_affected(), 1);
    // The live actor is initialized as a Monk; the durable build carries the same
    // class, so the classed level projection is the one eligibility reads. The build
    // is the receipt-backed `none` -> `monk` choice at r1 -> r2 that the deferred
    // Character consistency guard accepts (same chain as the atelier fixture).
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for advance in [
        "UPDATE game_character_roots SET character_revision=2 WHERE character_id=encode($1,'hex')::uuid AND character_revision=1",
        "UPDATE game_character_progression_state SET character_revision=2 WHERE character_id=encode($1,'hex')::uuid AND character_revision=1",
    ] {
        let advanced = sqlx::query(advance)
            .bind(id(41).as_slice())
            .execute(&mut *tx)
            .await?;
        assert_eq!(advanced.rows_affected(), 1);
    }
    let skills = "0,0,10,0,10,0,10,0,10,0,10,0,10,0,10,0";
    let columns = "magic_level{s},mana_spent{s},fist_level{s},fist_tries{s},club_level{s},club_tries{s},sword_level{s},sword_tries{s},axe_level{s},axe_tries{s},distance_level{s},distance_tries{s},shielding_level{s},shielding_tries{s},fishing_level{s},fishing_tries{s}";
    let receipt = format!(
        "INSERT INTO game_character_build_receipts(build_occurrence_id,command_binding,policy_digest,character_id,original_character_revision,committed_character_revision,cause,level_before,level_after,experience_before,experience_after,vocation_before,{before},vocation_after,{after},stance_before,stance_after,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision,committed_at) \
                 SELECT encode($2,'hex')::uuid,$3,$4,character_id,1,2,'vocation_choice',level,level,total_experience,total_experience,'none',{skills},'monk',{skills},NULL,NULL,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision,1 \
                 FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
        before = columns.replace("{s}", "_before"),
        after = columns.replace("{s}", "_after"),
    );
    let receipted = sqlx::query(sqlx::AssertSqlSafe(receipt))
        .bind(id(41).as_slice())
        .bind(id(119).as_slice())
        .bind([119_u8; 33].as_slice())
        .bind([119_u8; 32].as_slice())
        .execute(&mut *tx)
        .await?;
    assert_eq!(receipted.rows_affected(), 1);
    let built = sqlx::query(sqlx::AssertSqlSafe(format!(
                "INSERT INTO game_character_build_state(character_id,vocation,{plain},committed_character_revision,last_build_occurrence_id) VALUES(encode($1,'hex')::uuid,'monk',{skills},2,encode($2,'hex')::uuid)",
                plain = columns.replace("{s}", ""),
            )))
            .bind(id(41).as_slice())
            .bind(id(119).as_slice())
            .execute(&mut *tx)
            .await?;
    assert_eq!(built.rows_affected(), 1);
    tx.commit().await?;

    // One revision for admission, movement, corpse settlement and looting.
    let world = super::qc_pinned_world::crop(native, tarun_at, &sites)?;
    let start = tarun_at;
    let origin = super::quest_world_callbacks_fixtures::local(start);
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(deps.admitted.world_id);
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            world.map_revision_digest(),
            NativeEntryStart {
                x: origin.x,
                y: origin.y,
                floor: origin.floor,
            },
        )
        .ok_or("native Bundle room")?;
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (origin.x, origin.y, origin.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        NodeId::decode(&id(1)).map_err(debug)?,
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
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, origin)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);

    let (premium, _expire) =
        crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::expiring_travel(
            id(40),
            &h.root,
        )
        .await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();

    world::scenario::install_rooms(&mut owner, &room, true);
    owner.test_step_wait_receipts = Some(true);
    owner.premium_coordinator = Some(&premium);
    let loaded = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    let journal = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&loaded)?;
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(journal.content)
            .ok_or("journal")?,
    );
    owner.quest_catalogue = Some(Arc::new(loaded.catalogue().clone()));
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    admitted.item_fence = Some(fence.item_fence());
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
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
    let template = StarterTemplate {
        definition: crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i2854".into(),
            revision_ref: "definition-r1".into(),
        },
        ..StarterTemplate::main()
    };
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &template,
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    assert!(
        owner
            .progression_binding(admitted.game_session_id)
            .is_some()
    );
    deps.initialize(&owner).await;
    {
        owner.states.level_refresh.mark([fence.character_id]);
        Box::pin(owner.refresh_level_up_vitals(deps.actor, admitted.game_session_id)).await;
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        assert_eq!(
            states
                .get(&runtime, deps.actor, admitted.game_session_id)
                .ok_or("seeded live character facts")?
                .character_facts()
                .level,
            initial_level,
            "source eligibility uses the actual durable starting level"
        );
    }

    owner.admit_premium(id(40), admitted.game_session_id);
    owner.admit_quest_session(&admitted).await;
    let (owner, admitted) = (&mut owner, &mut admitted);
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    enable_native_views(owner, admitted)?;
    let (bytes, _) = super::qc_pinned_world::artifact()?;
    let npcs = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs;
    drop(bytes);
    let [
        tarun,
        gilmak,
        nilavarna,
        dhira,
        candra,
        tarisu,
        vrisaki,
        udu,
        nihaka,
        saraki,
        kaumudi,
    ] = install_published(
        owner,
        admitted,
        [
            "oteryn:npc.tarun",
            "oteryn:npc.gilmak_copperbeard",
            "oteryn:npc.nilavarna",
            "oteryn:npc.dhira",
            "oteryn:npc.candra",
            "oteryn:npc.tarisu",
            "oteryn:npc.vrisaki",
            "oteryn:npc.udu",
            "oteryn:npc.nihaka",
            "oteryn:npc.saraki",
            "oteryn:npc.kaumudi",
        ],
        &npcs,
    )
    .await?;
    travel(owner, admitted, tarun_at).await?;
    talk(owner, admitted, tarun, 3600, "hi").await?;
    talk_expecting(
        owner,
        admitted,
        tarun,
        3601,
        "asuri",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(track(h, "story").await?, 0);
    talk(owner, admitted, tarun, 3602, "mission").await?;
    talk(owner, admitted, tarun, 3603, "yes").await?;
    travel(
        owner,
        admitted,
        Position {
            x: remains.x - 1,
            ..remains
        },
    )
    .await?;
    step(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        StepDirection::East,
    )
    .await?;
    travel(owner, admitted, tarun_at).await?;
    speak_quest_wire(owner, admitted, tarun, &["hi", "mission"]).await?;
    let lost = row("accept")?["requires"][0]["track"]
        .as_str()
        .ok_or("Lost Brother prerequisite")?;
    let status: i64 =
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(lost)
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(status, 3);
    assert_eq!(quantity(h, owner, 3039).await?, 1);
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    let offer = talk(owner, admitted, tarun, 3604, "asuri").await?;
    assert!(offer.join(" ").contains("return to the palace"));
    talk(owner, admitted, tarun, 3605, "yes").await?;
    assert_eq!(track(h, "story").await?, 1);
    carried_prerequisites(owner, admitted, tarun_at, &[38634, 38635, 38633]).await?;
    let case = site("ornate-case")?;
    travel(
        owner,
        admitted,
        Position {
            x: case.x + 1,
            ..case
        },
    )
    .await?;
    assert_eq!(
        use_source(owner, admitted, case, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, 639).await?, 1);
    assert_eq!(track(h, "story").await?, 2);
    assert_eq!(
        use_source(owner, admitted, case, 2).await?,
        UseDisposition::Rejected
    );
    assert_eq!(quantity(h, owner, 639).await?, 1);
    travel(owner, admitted, tarun_at).await?;
    talk(owner, admitted, tarun, 3606, "hi").await?;
    talk(owner, admitted, tarun, 3607, "asuri").await?;
    assert_eq!(track(h, "story").await?, 3);
    travel(owner, admitted, at(32933, 32670, -5)).await?;
    talk(owner, admitted, gilmak, 3610, "hi").await?;
    talk(owner, admitted, gilmak, 3611, "naga").await?;
    assert_eq!(track(h, "story").await?, 4);
    eprintln!("Earned the investigation and chamber clues");
    for (flower, material, prize, dx) in [
        ("dawnfire-blossoms", "silver", 38649, -1),
        ("frost-flowers", "golden", 38650, 1),
        ("midnight-flowers", "bronze", 38934, 0),
    ] {
        let bloom = site(flower)?;
        let approach = Position {
            y: bloom.y - 1,
            ..bloom
        };
        travel(owner, admitted, approach).await?;
        crate::gameplay_transport::world_respawns::secret_chamber_blooms::sync(
            owner.bundle_map().ok_or("map")?,
            Some(8000),
        );
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(2))
            .ok_or("bloom clock")?;
        let appearance = serde_json::from_value(row(flower)?["selector"]["appearance"].clone())?;
        let (reply, _) = super::pressure_plate_sewer_fixtures::use_visible_map_item(
            owner,
            admitted,
            admitted.continuity.next_command_id,
            TilePos {
                x: bloom.x,
                y: bloom.y,
                floor: bloom.floor,
            },
            appearance,
            true,
        )
        .await?;
        assert_eq!(
            decode_use_result(&reply).map_err(debug)?,
            UseDisposition::Committed,
            "{flower}"
        );
        let door = site(&format!("{material}-chamber-door"))?;
        if dx != 0 {
            travel(
                owner,
                admitted,
                Position {
                    x: door.x.checked_add_signed(dx).ok_or("door")?,
                    ..door
                },
            )
            .await?;
        }
        assert_eq!(
            use_source(owner, admitted, door, 1).await?,
            UseDisposition::Committed
        );
        let chest = site(&format!("{material}-chamber-chest"))?;
        travel(
            owner,
            admitted,
            Position {
                x: chest.x - 1,
                ..chest
            },
        )
        .await?;
        assert_eq!(
            use_source(owner, admitted, chest, 1).await?,
            UseDisposition::Committed
        );
        assert_eq!(quantity(h, owner, prize).await?, 1);
        assert_eq!(
            reef_player_position(owner, admitted).await?,
            local(approach)
        );
    }
    let coffin = site("valorcrest-coffin")?;
    travel(
        owner,
        admitted,
        Position {
            x: coffin.x - 1,
            ..coffin
        },
    )
    .await?;
    assert_eq!(
        use_source(owner, admitted, coffin, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        use_source(owner, admitted, coffin, 2).await?,
        UseDisposition::Rejected
    );
    assert_eq!(quantity(h, owner, 38651).await?, 1);
    let portal = site("marapur-entry")?;
    travel(
        owner,
        admitted,
        Position {
            y: portal.y + 1,
            ..portal
        },
    )
    .await?;
    for (left, right, result) in [(38649, 38650, 38843), (38651, 38843, 38844)] {
        assert_eq!(
            Box::pin(combine_carried(owner, admitted, left, right)).await?,
            UseDisposition::Committed
        );
        for item in [left, right] {
            assert_eq!(quantity(h, owner, item).await?, 0);
        }
        assert_eq!(quantity(h, owner, result).await?, 1);
    }
    step(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        StepDirection::North,
    )
    .await?;
    assert_eq!(track(h, "story").await?, 5);
    eprintln!("Reached Marapur");
    make_space(owner, admitted, h, 94000, &[38844]).await?;
    select_reef_loot(owner, admitted).await?;
    Box::pin(coastal(owner, admitted, h, nilavarna, dhira)).await?;
    eprintln!("Timira redeemed");
    make_space(owner, admitted, h, 94100, &[39548]).await?;
    Box::pin(observatory(
        owner,
        admitted,
        h,
        [candra, tarisu, vrisaki, udu],
    ))
    .await?;
    eprintln!("Reached observatory completion");
    Box::pin(omens(owner, admitted, h, candra, tarisu)).await?;
    make_space(owner, admitted, h, 94200, &[39548]).await?;
    eprintln!("Reached Nihaka");
    Box::pin(wedding(owner, admitted, h, nihaka, vrisaki)).await?;
    make_space(owner, admitted, h, 94300, &[39548, 39754, 39573]).await?;
    eprintln!("Reached wedding completion");
    Box::pin(eggs(owner, admitted, h, [saraki, kaumudi, vrisaki])).await?;
    assert_eq!(track(h, "story").await?, 11);
    let completed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes",
    )
    .bind(journey["quests"][0]["quest"].as_str().ok_or("quest key")?)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(completed, 1);
    for reward in [39548, 39754, 39568] {
        assert_eq!(quantity(h, owner, reward).await?, 1);
    }
    let grants:i64=sqlx::query_scalar("SELECT count(*) FROM game_account_achievement_grant_requests WHERE achievement_key='oteryn:achievement/wedding_planner'").fetch_one(&h.pool).await?;
    assert_eq!(grants, 1);
    Ok(())
}
const SHELL_APPROACH: Position = at(33888, 32736, -8);
const DHIRA_APPROACH: Position = at(33726, 32860, -7);
const REFINER: Position = at(33775, 32853, -7);
const REFINER_APPROACH: Position = at(33775, 32854, -7);
async fn combine_carried(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    source_id: u32,
    target_id: u32,
) -> TestResult<UseDisposition> {
    let index = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|native| native.item_index())
        .ok_or("carried inventory definitions")?;
    let definition = |source_id| {
        index
            .definition_ref(
                "Item",
                &format!("oteryn:item.tibia.i{source_id}"),
                "definition-r1",
            )
            .ok_or("carried item definition")
    };
    let source = definition(source_id)?;
    let target = definition(target_id)?;
    // exchange_carried resolves these two handles from the live inventory snapshot.
    let frame = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(
            std::num::NonZeroU64::new(2).ok_or("target handle")?,
        )),
        use_with_position: None,
    })
    .map_err(debug)?;
    let (next, outcome, _) = super::item_craft_fixtures::exchange_carried(
        owner,
        *admitted,
        admitted.continuity.next_command_id,
        &frame,
        Some(source),
        Some(target),
    )
    .await?;
    *admitted = next;
    Ok(outcome)
}
const COASTAL_APPROACH: Position = at(33729, 32823, -6);
const REEF_APPROACH: Position = at(33743, 32779, -7);
const REEF_LANDING: Position = at(33742, 32775, -8);
const REEF_GEYSER: Position = at(33739, 32779, -8);
const REEF_SURFACE: Position = at(33739, 32780, -7);
async fn coastal(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    nilavarna: EntityRef,
    dhira: EntityRef,
) -> TestResult {
    const MINT: u32 = 39132;
    const CORAL: u32 = 39406;
    const POWDER: u32 = 39397;
    const CURE: u32 = 39398;
    const MINT_PLANT: Position = at(33637, 32732, -7);
    const MINT_APPROACH: Position = at(33637, 32731, -7);
    const MORTAR: Position = at(33768, 32854, -7);
    const MORTAR_APPROACH: Position = at(33769, 32855, -7);
    travel(owner, admitted, COASTAL_APPROACH).await?;
    speak_quest_wire(owner, admitted, nilavarna, &["hi", "mission", "yes"]).await?;
    assert_eq!(track(h, "coastal-referral").await?, 1);
    travel(owner, admitted, DHIRA_APPROACH).await?;
    speak_quest_wire(owner, admitted, dhira, &["hi", "mission"]).await?;
    assert_eq!(track(h, "story").await?, 6);

    travel(owner, admitted, MINT_APPROACH).await?;
    let plant = object_target(
        owner,
        TilePos {
            x: MINT_PLANT.x,
            y: MINT_PLANT.y,
            floor: MINT_PLANT.floor,
        },
        2,
    )?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, command, &plant).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, MINT).await?, 1);
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, command, &plant).await?,
        UseDisposition::Rejected
    );
    assert_eq!(quantity(h, owner, MINT).await?, 1);

    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    equip_reef_helmet_and_dive(owner, admitted, h).await?;
    loot_foam_stalker_coral(owner, admitted, h).await?;
    assert_eq!(quantity(h, owner, CORAL).await?, 1);
    assert_eq!(track(h, "reef-defeated").await?, 0);
    surface_from_reef(owner, admitted).await?;
    assert_eq!(
        interact_from(owner, admitted, CORAL, MORTAR_APPROACH, MORTAR, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, CORAL).await?, 0);
    assert_eq!(quantity(h, owner, POWDER).await?, 1);
    assert_eq!(
        interact_from(owner, admitted, POWDER, REFINER_APPROACH, REFINER, 2).await?,
        UseDisposition::Rejected
    );
    assert_eq!(quantity(h, owner, POWDER).await?, 1);
    assert_eq!(quantity(h, owner, CURE).await?, 0);
    assert_eq!(track(h, "coastal-cure-brewed").await?, 0);
    assert_eq!(
        interact_from(owner, admitted, MINT, REFINER_APPROACH, REFINER, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, MINT).await?, 0);
    assert_eq!(track(h, "coastal-mint-in-refiner").await?, 1);
    assert_eq!(
        interact_from(owner, admitted, POWDER, REFINER_APPROACH, REFINER, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, POWDER).await?, 0);
    assert_eq!(quantity(h, owner, CURE).await?, 1);
    assert_eq!(track(h, "coastal-cure-brewed").await?, 1);
    travel(owner, admitted, DHIRA_APPROACH).await?;
    speak_quest_wire(owner, admitted, dhira, &["hi", "mission"]).await?;
    assert_eq!(track(h, "story").await?, 7);
    assert_eq!(quantity(h, owner, CURE).await?, 0);
    travel(owner, admitted, COASTAL_APPROACH).await?;
    speak_quest_wire(owner, admitted, nilavarna, &["hi", "mission"]).await?;
    assert_eq!(track(h, "story").await?, 8);
    dive_with_equipped_reef_helmet(owner, admitted).await?;
    hunt_the_reef(owner, admitted, h).await?;
    surface_from_reef(owner, admitted).await?;
    travel(owner, admitted, COASTAL_APPROACH).await?;
    speak_quest_wire(owner, admitted, nilavarna, &["hi", "mission", "yes"]).await?;
    assert_eq!(track(h, "story").await?, 9);
    super::timira_fixtures::continue_after_reef_hunt(owner, admitted, h, nilavarna).await?;
    Ok(())
}

async fn equip_reef_helmet_and_dive(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial::{
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDisposition, decode_step_result,
        encode_step_intent,
    };

    async fn reject_unprotected_dive(
        owner: &mut ComposedFreshAdmission<'_, '_, '_>,
        admitted: &mut AdmittedSession,
    ) -> TestResult {
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(2))
            .ok_or("reef approach clock")?;
        let command = admitted.continuity.next_command_id;
        let reply = wire(
            owner,
            admitted,
            command,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            encode_step_intent(StepDirection::North),
        )
        .await?;
        // The refused StepIn enters the vortex and returns to fromPosition in the same STEP.
        assert_eq!(
            decode_step_result(&reply).map_err(debug)?,
            StepDisposition::Moved
        );
        Ok(())
    }

    travel(owner, admitted, REEF_APPROACH).await?;
    reject_unprotected_dive(owner, admitted).await?;
    assert_eq!(
        reef_player_position(owner, admitted).await?,
        local(REEF_APPROACH)
    );
    grant_diving_helmet(owner, admitted, REEF_APPROACH, 807).await?;
    reject_unprotected_dive(owner, admitted).await?;
    assert_eq!(
        reef_player_position(owner, admitted).await?,
        local(REEF_APPROACH),
        "the backpack does not admit a dive"
    );
    equip_diving_helmet(owner, admitted, h, 3543).await?;
    dive_with_equipped_reef_helmet(owner, admitted).await
}

async fn reef_player_position(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult<crate::foundation::MovementLocalPosition> {
    owner
        .runtime
        .lock()
        .await
        .read_actor_position(admitted.runtime_actor.ok_or("reef diver")?)
        .map(|snapshot| snapshot.position())
        .map_err(debug)
}

async fn dive_with_equipped_reef_helmet(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    travel(owner, admitted, REEF_APPROACH).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::North).await?;
    assert_eq!(
        reef_player_position(owner, admitted).await?,
        local(REEF_LANDING)
    );
    Ok(())
}

const FOAM_STALKER: &str = "oteryn:creature.foam_stalker";

async fn defeat_native_reef_creature(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    species: &str,
    occurrence: u64,
) -> TestResult<[u8; 16]> {
    use super::questpc7_native_deaths_fixtures::lethal_creature;

    let victim = {
        let mut runtime = owner.runtime.lock().await;
        let hp = runtime
            .companion_policy(species)
            .map_err(debug)?
            .maximum_health;
        let victim = runtime
            .admit_encounter_actor(species, hp, local(at(33741, 32775, -8)))
            .map_err(debug)?;
        runtime
            .install_creature_policy(victim, species)
            .map_err(debug)?;
        victim
    };
    lethal_creature(owner, admitted, victim, occurrence, species).await?;
    let mut runtime = owner.runtime.lock().await;
    let corpse = runtime
        .visible_corpses()
        .into_iter()
        .find(|corpse| corpse.identity == victim.corpse_identity())
        .ok_or("the native reef creature's settled corpse")?;
    runtime.remove_encounter_actor(victim).map_err(debug)?;
    Ok(corpse.item.item_instance_id)
}

async fn loot_foam_stalker_coral(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
) -> TestResult {
    use crate::durability::item_loop_move::QuickLootInput;
    use crate::foundation::CommandStatus;
    use crate::gameplay_transport::connection::UseCommand;
    use oteryn_protocol_oteryn::quick_loot::{
        QuickLootAction, QuickLootItemResult, QuickLootRequest, decode_quick_loot_result,
    };

    // Follow the native loot table. A Foam Stalker need not drop a branch on every kill.
    let mut misses = Vec::new();
    for occurrence in 95_000..95_512 {
        let victim = defeat_native_reef_creature(owner, admitted, FOAM_STALKER, occurrence).await?;
        let drop: Option<(sqlx::types::Uuid, sqlx::types::Uuid)> = sqlx::query_as(
            "SELECT item_instance_id, parent_item_instance_id
             FROM game_item_corpse_container_entries JOIN game_item_instances USING(item_instance_id)
             WHERE definition_production_key='oteryn:item.tibia.i39406' AND lifecycle=1 LIMIT 1",
        )
        .fetch_optional(&h.pool)
        .await?;
        let Some((coral, corpse)) = drop else {
            misses.push(victim);
            if misses.len() == 16 {
                super::corpse_decay_fixtures::retire_hunted_corpses(owner, h, &misses).await?;
                misses.clear();
            }
            continue;
        };
        let fence =
            super::death_ml_loss_composed_fixtures::current_fence(owner, admitted.game_session_id)
                .await
                .map_err(|error| format!("reef loot fence: {error}"))?;
        let (status, response) = owner
            .execute_quick_loot(
                *admitted,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: 91_100,
                    item_fence: Some(fence.item_fence()),
                },
                QuickLootInput::Legacy(QuickLootRequest {
                    action: QuickLootAction::Click,
                    corpse: Some(*corpse.as_bytes()),
                    category: None,
                    recipient: None,
                    recipient_id: None,
                    fallback_to_main: false,
                    filter_mode: None,
                    filter_definition_ref: None,
                }),
            )
            .await
            .ok_or("native Coral Branch loot response")?;
        assert_eq!(status, CommandStatus::Accepted);
        assert!(
            decode_quick_loot_result(&response)
                .map_err(debug)?
                .items
                .contains(&QuickLootItemResult {
                    item: *coral.as_bytes(),
                    accepted: true
                })
        );
        return Ok(());
    }
    Err("the native Foam Stalker loot table failed to produce a Coral Branch in 512 kills".into())
}

async fn hunt_the_reef(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
) -> TestResult {
    // Let the actual corpse timer reclaim batches during the accelerated hunt.
    let mut corpses = Vec::with_capacity(16);
    for kill in 0..=300 {
        let species = if kill % 2 == 0 {
            FOAM_STALKER
        } else {
            "oteryn:creature.two_headed_turtle"
        };
        corpses.push(
            defeat_native_reef_creature(owner, admitted, species, 92_000 + u64::try_from(kill)?)
                .await?,
        );
        if corpses.len() == 16 || kill == 300 {
            super::corpse_decay_fixtures::retire_hunted_corpses(owner, h, &corpses).await?;
            corpses.clear();
        }
        if matches!(kill, 0 | 1 | 298 | 299 | 300) {
            let count = track(h, "reef-defeated").await?;
            assert_eq!(count, i64::from((kill + 1).min(300)));
        }
    }
    Ok(())
}

async fn surface_from_reef(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    travel(owner, admitted, at(33740, 32779, -8)).await?;
    let geyser = object_target(
        owner,
        TilePos {
            x: REEF_GEYSER.x,
            y: REEF_GEYSER.y,
            floor: REEF_GEYSER.floor,
        },
        1,
    )?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, command, &geyser).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        reef_player_position(owner, admitted).await?,
        local(REEF_SURFACE)
    );
    Ok(())
}

use super::quest_world_callbacks_fixtures::{input_item, native_journal_description_and_resume};
use crate::gameplay_transport::quest_tool_use::CELESTIAL_CHART_UTC_MS;
use oteryn_gameplay_quests::quest::world_callbacks::Offering;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
const SITES: [(Position, &str); 3] = [
    (at(33716, 32677, -5), "chart-turtle"),
    (at(33876, 32818, -6), "chart-southern-crab"),
    (at(33747, 32786, -2), "chart-smaller-rose"),
];
async fn chart(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    hour: u64,
) -> TestResult<UseDisposition> {
    let reference = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", "oteryn:item.tibia.i39136", "definition-r1"))
        .ok_or("Udu's celestial chart")?;
    let intent = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let command = admitted.continuity.next_command_id;
    let (next, disposition, _) = CELESTIAL_CHART_UTC_MS
        .scope(
            hour * 150_000,
            super::rust_lottery_fixtures::exchange_latest_source(
                owner,
                *admitted,
                command,
                &intent,
                Some(reference),
            ),
        )
        .await?;
    *admitted = next;
    Ok(disposition)
}
async fn observatory(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    [candra, tarisu, vrisaki, udu]: [EntityRef; 4],
) -> TestResult {
    const START: Position = at(33729, 32827, -4);
    const VRI_SQUARE: Position = at(33779, 32733, -2);
    const TARISU: Position = at(33798, 32860, -6);
    const UDU: Position = at(33849, 32789, -2);
    const DOOR: Position = at(33847, 32785, -4);
    const LEVER: Position = at(33843, 32784, -7);
    const WHEEL: Position = at(33842, 32787, -7);
    const NEST: Position = at(33716, 32777, -2);
    const CHART: u32 = 39136;
    for (npc, position, keywords) in [
        (candra, START, &["hi", "mission", "yes"][..]),
        (tarisu, TARISU, &["hi", "mission"]),
        (vrisaki, VRI_SQUARE, &["hi", "mission"]),
        (udu, UDU, &["hi", "mission", "yes"]),
    ] {
        travel(owner, admitted, position).await?;
        speak_quest_wire(owner, admitted, npc, keywords).await?;
    }
    assert_eq!(track(h, "observatory").await?, 2);
    travel(owner, admitted, at(33846, 32785, -4)).await?;
    assert_eq!(
        use_source(owner, admitted, DOOR, 1).await?,
        UseDisposition::Committed
    );
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "observatory hammer fence")?
        .ok_or("observatory hammer fence")?;
    input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: WHEEL,
            item: "oteryn:item.tibia.i3460".into(),
            count: 1,
        },
        811,
        true,
    )
    .await?;
    let approach = at(33843, 32788, -7);
    assert_eq!(
        interact_from(owner, admitted, 3460, approach, WHEEL, 1).await?,
        UseDisposition::Rejected
    );
    travel(owner, admitted, at(33844, 32784, -7)).await?;
    assert_eq!(
        use_source(owner, admitted, LEVER, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        interact_from(owner, admitted, 3460, approach, WHEEL, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, 3460).await?, 1);
    travel(owner, admitted, UDU).await?;
    speak_quest_wire(owner, admitted, udu, &["hi", "mission"]).await?;
    assert_eq!(track(h, "observatory").await?, 5);
    travel(owner, admitted, at(33717, 32777, -2)).await?;
    assert_eq!(
        use_source(owner, admitted, NEST, 3).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, 39241).await?, 1);
    travel(owner, admitted, UDU).await?;
    speak_quest_wire(owner, admitted, udu, &["hi", "mission"]).await?;
    assert_eq!(quantity(h, owner, 39241).await?, 0);
    assert_eq!(quantity(h, owner, CHART).await?, 1);
    assert_eq!(chart(owner, admitted, 20).await?, UseDisposition::Rejected);
    travel(owner, admitted, SITES[0].0).await?;
    assert_eq!(chart(owner, admitted, 12).await?, UseDisposition::Committed);
    assert_eq!(track(h, SITES[0].1).await?, 0);
    for (cell, key) in SITES {
        travel(owner, admitted, cell).await?;
        assert_eq!(chart(owner, admitted, 20).await?, UseDisposition::Committed);
        assert_eq!(track(h, key).await?, 1);
        assert_eq!(chart(owner, admitted, 20).await?, UseDisposition::Rejected);
    }
    travel(owner, admitted, UDU).await?;
    speak_quest_wire(owner, admitted, udu, &["hi", "mission"]).await?;
    assert_eq!(quantity(h, owner, CHART).await?, 0);
    assert_eq!(track(h, "observatory").await?, 8);
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Within the Tides Quest",
        "The Moonfall Observatory",
        true,
    )
    .await?;
    assert!(journal.contains("completed chart"), "{journal}");
    Ok(())
}
async fn assert_at(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    expected: Position,
) -> TestResult {
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(admitted.runtime_actor.ok_or("Candra's courier")?)
            .map_err(debug)?
            .position(),
        local(expected),
    );
    Ok(())
}
async fn omens(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    candra: EntityRef,
    tarisu: EntityRef,
) -> TestResult {
    const START: Position = at(33729, 32827, -4);
    const TARISU: Position = at(33798, 32860, -6);
    const VORTEX_APPROACH: Position = at(33884, 32742, -7);
    const VORTEX_LANDING: Position = at(33884, 32740, -8);
    const SHELL: Position = at(33889, 32735, -8);
    const GEYSER: Position = at(33883, 32739, -8);
    const GEYSER_APPROACH: Position = at(33883, 32740, -8);
    const WOOD: Position = at(33810, 32760, -6);
    const WOOD_APPROACH: Position = at(33811, 32760, -6);
    const FLAMES: Position = at(33823, 32777, -6);
    const FLAME_APPROACH: Position = at(33822, 32776, -6);
    const POND: Position = at(33789, 32671, -7);
    const POND_APPROACH: Position = at(33788, 32671, -7);
    const PEARL: u32 = 39134;
    const SPLINT: u32 = 39144;
    const BURNING_SPLINT: u32 = 39137;
    const BLESSED_WATER: u32 = 39145;
    travel(owner, admitted, TARISU).await?;
    speak_quest_wire(owner, admitted, tarisu, &["hi", "mission"]).await?;
    assert_eq!(track(h, "lovers-candra-omens").await?, 1);

    travel(owner, admitted, POND_APPROACH).await?;
    assert_eq!(
        use_source(owner, admitted, POND, 1).await?,
        UseDisposition::Rejected
    );
    assert_eq!(quantity(h, owner, BLESSED_WATER).await?, 0);
    travel(owner, admitted, WOOD_APPROACH).await?;
    assert_eq!(
        use_source(owner, admitted, WOOD, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, SPLINT).await?, 1);
    assert_eq!(
        interact_from(owner, admitted, SPLINT, FLAME_APPROACH, FLAMES, 4).await?,
        UseDisposition::Committed,
    );
    assert_eq!(quantity(h, owner, SPLINT).await?, 0);
    assert_eq!(quantity(h, owner, BURNING_SPLINT).await?, 1);
    assert_eq!(
        interact_from(owner, admitted, BURNING_SPLINT, POND_APPROACH, POND, 1).await?,
        UseDisposition::Committed,
    );
    assert_eq!(quantity(h, owner, BURNING_SPLINT).await?, 0);
    let pond = owner.bundle_map().ok_or("cemetery pond map")?;
    let tile = TilePos {
        x: POND.x,
        y: POND.y,
        floor: POND.floor,
    };
    let visible = crate::map::view::compose_tile(&pond.overlay, &pond.facts.pinned(), tile)
        .map_err(debug)?
        .ok_or("thawed cemetery pond")?;
    assert!(
        visible
            .entries
            .iter()
            .any(|entry| entry.facts.appearance_id == 39146)
    );
    assert_eq!(
        use_source(owner, admitted, POND, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, BLESSED_WATER).await?, 1);
    assert_eq!(
        use_source(owner, admitted, POND, 1).await?,
        UseDisposition::Rejected
    );

    travel(owner, admitted, START).await?;
    speak_quest_wire(owner, admitted, candra, &["hi", "mission", "pearl"]).await?;
    assert_eq!(track(h, "lovers-water-delivered").await?, 1);
    assert_eq!(track(h, "lovers-candra-omens").await?, 1);
    assert_eq!(quantity(h, owner, BLESSED_WATER).await?, 0);

    travel(owner, admitted, VORTEX_APPROACH).await?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("pearl vortex movement clock")?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::North).await?;
    assert_at(owner, admitted, VORTEX_LANDING).await?;
    travel(owner, admitted, SHELL_APPROACH).await?;
    assert_eq!(
        use_source(owner, admitted, SHELL, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        use_source(owner, admitted, SHELL, 2).await?,
        UseDisposition::Rejected
    );
    assert_eq!(quantity(h, owner, PEARL).await?, 1);
    travel(owner, admitted, GEYSER_APPROACH).await?;
    assert_eq!(
        use_source(owner, admitted, GEYSER, 3).await?,
        UseDisposition::Committed
    );
    assert_at(owner, admitted, VORTEX_APPROACH).await?;

    travel(owner, admitted, START).await?;
    speak_quest_wire(owner, admitted, candra, &["hi", "mission"]).await?;
    assert_eq!(track(h, "lovers-candra-omens").await?, 2);
    assert_eq!(quantity(h, owner, PEARL).await?, 0);
    assert_eq!(quantity(h, owner, BLESSED_WATER).await?, 0);
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Within the Tides Quest",
        "Candra's Wedding Omens",
        true,
    )
    .await?;
    assert!(
        journal.contains("Candra has both wedding omens"),
        "{journal}"
    );
    Ok(())
}

async fn supplies(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    position: Position,
    items: &[(u64, u32)],
) -> TestResult {
    for &(ordinal, id) in items {
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "supply fence")?
            .ok_or("fence")?;
        input_item(
            owner,
            fence.item_fence(),
            &Offering {
                position,
                count: 1,
                item: format!("oteryn:item.tibia.i{id}"),
            },
            ordinal,
            true,
        )
        .await?;
    }
    Ok(())
}
const DAMSELFLY: &str = "oteryn:creature.emerald_damselfly";
const KUSUMA: &str = "oteryn:creature.kusuma";
const VENERABLE: &str = "oteryn:creature.venerable_foam_stalker";
const VENERABLE_SOURCE: &str = "oteryn:spawn.marapur_wedding.x33762_y32776_z9";
const REEF: Position = below(33762, 32776, 9);
const fn below(x: u16, y: u16, floor: i8) -> Position {
    Position {
        x,
        y,
        floor: -floor,
    }
}
async fn use_kit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    target: EntityRef,
) -> TestResult<UseDisposition> {
    let tool = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", "oteryn:item.tibia.i4863", "definition-r1"))
        .ok_or("Butterfly Conservation Kit")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(tool),
        use_with: Some(target),
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let command = admitted.continuity.next_command_id;
    let reply = wire(owner, admitted, command, COMMAND_TYPE_USE_INTENT, payload).await?;
    decode_use_result(&reply).map_err(debug)
}
async fn loot_venerable_spume(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    spawn: &oteryn_world_bundle::spawn::Table,
) -> TestResult {
    use crate::durability::item_loop_move::QuickLootInput;
    use crate::foundation::CommandStatus;
    use crate::gameplay_transport::connection::UseCommand;
    use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
    use oteryn_protocol_oteryn::quick_loot::{
        QuickLootAction, QuickLootItemResult, QuickLootRequest, decode_quick_loot_result,
    };

    let target = {
        let mut runtime = owner.runtime.lock().await;
        let native = owner
            .active_generation
            .and_then(|g| g.native_gameplay())
            .ok_or("Marapur native content")?;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let source = crate::map::boot::table_activation_spawns_with_eligibility(
            spawn,
            |key| {
                let policy = runtime.companion_policy(key).ok()?;
                Some((
                    u64::try_from(policy.maximum_health).ok()?,
                    policy.blocked_by_nearby_players,
                ))
            },
            |key| runtime.bundle_spawn_eligibility(key),
        )
        .ok_or("activation spawn policy for the Venerable Foam Stalker")?;
        assert_eq!(
            runtime
                .begin_activation_spawn_sources(source)
                .map_err(debug)?,
            1
        );
        let started = runtime.realize_activation_spawn_window(0).map_err(debug)?;
        assert_eq!((started.realized, started.remaining), (1, 0));
        runtime
            .current_live_creature_census()
            .map_err(debug)?
            .into_iter()
            .find(|actor| {
                runtime.matches_live_creature_identity(*actor, VENERABLE.as_bytes())
                    && runtime.creature_spawn_cell(*actor) == Some(local(REEF))
            })
            .ok_or("Venerable Foam Stalker from the compiled World")?
    };
    super::questpc7_native_deaths_fixtures::lethal_creature(
        owner, admitted, target, 2500, VENERABLE,
    )
    .await?;
    let (spume, corpse): (sqlx::types::Uuid, sqlx::types::Uuid) = sqlx::query_as(
        "SELECT item_instance_id, parent_item_instance_id
         FROM game_item_corpse_container_entries JOIN game_item_instances USING(item_instance_id)
         WHERE definition_production_key='oteryn:item.tibia.i39240' AND lifecycle=1",
    )
    .fetch_one(&h.pool)
    .await?;
    let fence =
        super::death_ml_loss_composed_fixtures::current_fence(owner, admitted.game_session_id)
            .await?;
    let (status, response) = owner
        .execute_quick_loot(
            *admitted,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: 2502,
                item_fence: Some(fence.item_fence()),
            },
            QuickLootInput::Legacy(QuickLootRequest {
                action: QuickLootAction::Click,
                corpse: Some(*corpse.as_bytes()),
                category: None,
                recipient: None,
                recipient_id: None,
                fallback_to_main: false,
                filter_mode: None,
                filter_definition_ref: None,
            }),
        )
        .await
        .ok_or("native Spume corpse loot")?;
    assert_eq!(status, CommandStatus::Accepted);
    assert!(
        decode_quick_loot_result(&response)
            .map_err(debug)?
            .items
            .contains(&QuickLootItemResult {
                item: *spume.as_bytes(),
                accepted: true
            },)
    );
    Ok(())
}
async fn wedding(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    nihaka: EntityRef,
    vrisaki: EntityRef,
) -> TestResult {
    const REEF_APPROACH: Position = below(33763, 32776, 9);
    const BASIN: Position = below(33703, 32804, 5);
    const BASIN_APPROACH: Position = below(33705, 32803, 5);
    const FLOWER: Position = below(33738, 32680, 5);
    const FLOWER_APPROACH: Position = below(33738, 32681, 5);
    const START: Position = below(33720, 32769, 3);
    const VRISAKI: Position = below(33779, 32733, 2);
    const KUSUMA_APPROACH: Position = below(33712, 32771, 5);
    const KUSUMA_LANDING: Position = below(33710, 32777, 5);
    const KUSUMA_CHEST: Position = below(33712, 32777, 5);
    const KUSUMA_CHEST_APPROACH: Position = below(33711, 32777, 5);
    const BUTTERFLY_KIT: u32 = 4863;
    const CAPTURED_DAMSELFLY: u32 = 39340;
    const CORAL_FLOWER: u32 = 39141;
    const SPUME: u32 = 39240;
    let (bundle, _) = super::qc_pinned_world::artifact()?;
    let mut world = oteryn_world_bundle::bundle::visit(&bundle, |_, _| Ok(()))?;
    drop(bundle);
    world
        .spawns
        .sources
        .retain(|source| source.key == VENERABLE_SOURCE);
    assert_eq!(world.spawns.point_count(), 1);
    travel(owner, admitted, VRISAKI).await?;
    speak_quest_wire(owner, admitted, vrisaki, &["hi", "mission"]).await?;
    assert_eq!(track(h, "lovers-nihaka-omens").await?, 1);
    travel(owner, admitted, START).await?;
    speak_quest_wire(owner, admitted, nihaka, &["hi", "damselfly"]).await?;
    assert_eq!(quantity(h, owner, BUTTERFLY_KIT).await?, 1);
    travel(owner, admitted, below(33703, 32808, 5)).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::South).await?;
    assert_eq!(track(h, "lovers-damselfly-discovery").await?, 1);
    travel(owner, admitted, START).await?;
    talk(owner, admitted, nihaka, 3620, "hi").await?;
    let advice = talk(owner, admitted, nihaka, 3621, "damselfly").await?;
    assert!(advice.join(" ").contains("honeyed mango juice"));
    assert_eq!(quantity(h, owner, BUTTERFLY_KIT).await?, 1);
    travel(owner, admitted, REEF_APPROACH).await?;
    loot_venerable_spume(owner, admitted, h, &world.spawns).await?;
    assert_eq!(quantity(h, owner, SPUME).await?, 1);
    travel(owner, admitted, FLOWER_APPROACH).await?;
    assert_eq!(
        super::lovers_fixtures::use_source(owner, admitted, FLOWER, 3).await?,
        UseDisposition::Rejected
    );
    assert_eq!(
        interact_from(owner, admitted, SPUME, FLOWER_APPROACH, FLOWER, 3).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, SPUME).await?, 0);
    assert_eq!(
        super::lovers_fixtures::use_source(owner, admitted, FLOWER, 3).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, CORAL_FLOWER).await?, 1);

    supplies(
        owner,
        admitted,
        FLOWER_APPROACH,
        &[(910, 5865), (911, 5096), (912, 5902)],
    )
    .await?;
    for (tool, item, output) in [(5865, 5096, 39338), (39338, 5902, 39339)] {
        assert_eq!(
            Box::pin(combine_carried(owner, admitted, tool, item)).await?,
            UseDisposition::Committed
        );
        assert_eq!(quantity(h, owner, output).await?, 1);
    }
    let lure = interact_from(owner, admitted, 39339, BASIN_APPROACH, BASIN, 1).await?;
    assert_eq!(lure, UseDisposition::Committed);
    assert_eq!(quantity(h, owner, 39339).await?, 0);
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(1))
        .ok_or("lure clock")?;
    owner.drain_quest_encounter_deadlines().await;
    let damselfly = {
        let runtime = owner.runtime.lock().await;
        let shown = runtime.visible_entities();
        let subjects = shown
            .creatures
            .iter()
            .filter(|entry| {
                runtime.matches_live_creature_identity(entry.actor, DAMSELFLY.as_bytes())
            })
            .collect::<Vec<_>>();
        assert_eq!(subjects.len(), 3);
        let selected = subjects
            .into_iter()
            .find(|subject| {
                runtime
                    .read_actor_position(subject.actor)
                    .is_ok_and(|position| position.position() == local(below(33708, 32803, 5)))
            })
            .ok_or("the lured damselfly on the east bank")?;
        (
            selected.actor,
            EntityRef {
                identity: selected.actor.placement_identity(),
                generation: selected.generation,
            },
        )
    };
    assert_eq!(
        use_kit(owner, admitted, damselfly.1).await?,
        UseDisposition::Rejected
    );
    travel(owner, admitted, below(33708, 32804, 5)).await?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("damselfly collection clock")?;
    assert_eq!(
        use_kit(owner, admitted, damselfly.1).await?,
        UseDisposition::Committed
    );
    assert!(
        !owner
            .runtime
            .lock()
            .await
            .contains_live_creature(damselfly.0)
    );
    assert_eq!(quantity(h, owner, BUTTERFLY_KIT).await?, 0);
    assert_eq!(quantity(h, owner, CAPTURED_DAMSELFLY).await?, 1);
    travel(owner, admitted, START).await?;
    speak_quest_wire(owner, admitted, nihaka, &["hi", "mission"]).await?;
    assert_eq!(quantity(h, owner, CORAL_FLOWER).await?, 0);
    assert_eq!(quantity(h, owner, CAPTURED_DAMSELFLY).await?, 0);
    assert_eq!(track(h, "lovers-nihaka-omens").await?, 2);
    assert_eq!(track(h, "lovers-married").await?, 1);
    travel(owner, admitted, KUSUMA_APPROACH).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::West).await?;
    let kusuma = {
        let runtime = owner.runtime.lock().await;
        assert_eq!(
            runtime
                .read_actor_position(admitted.runtime_actor.ok_or("Kusuma entrant")?)
                .map_err(debug)?
                .position(),
            local(KUSUMA_LANDING)
        );
        runtime
            .current_live_creature_census()
            .map_err(debug)?
            .into_iter()
            .find(|actor| runtime.matches_live_creature_identity(*actor, KUSUMA.as_bytes()))
            .ok_or("native Kusuma")?
    };
    assert_eq!(track(h, "lovers-kusuma-defeated").await?, 0);
    super::questpc7_native_deaths_fixtures::lethal_creature_with_quest_reactions(
        owner, admitted, kusuma, 2501, KUSUMA,
    )
    .await?;
    assert_eq!(track(h, "lovers-kusuma-defeated").await?, 1);
    travel(owner, admitted, KUSUMA_CHEST_APPROACH).await?;
    assert_eq!(
        super::lovers_fixtures::use_source(owner, admitted, KUSUMA_CHEST, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, 39573).await?, 1);
    travel(owner, admitted, KUSUMA_LANDING).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::West).await?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(admitted.runtime_actor.ok_or("Kusuma visitor")?)
            .map_err(debug)?
            .position(),
        local(KUSUMA_APPROACH)
    );
    travel(owner, admitted, START).await?;
    speak_quest_wire(owner, admitted, nihaka, &["hi", "mission"]).await?;
    assert_eq!(track(h, "lovers-married").await?, 2);
    assert_eq!(quantity(h, owner, 39754).await?, 1);
    assert_eq!(
        quantity(h, owner, 39573).await?,
        1,
        "the brooch is kept for the stolen eggs"
    );
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Within the Tides Quest",
        "Star-Crossed Lovers",
        true,
    )
    .await?;
    assert!(journal.contains("Kusuma"), "{journal}");
    Ok(())
}
async fn dialogue(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    keyword: &str,
) -> TestResult {
    speak_quest_wire(owner, admitted, npc, &["hi", keyword]).await
}
async fn eggs(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    [saraki, kaumudi, vrisaki]: [EntityRef; 3],
) -> TestResult {
    const START: Position = below(33722, 32765, 4);
    const KAUMUDI: Position = below(33705, 32765, 7);
    const VRISAKI: Position = below(33779, 32733, 2);
    const SHRINE: Position = below(33776, 32733, 2);
    const SHRINE_APPROACH: Position = below(33778, 32733, 2);
    const CAGE: Position = below(33727, 32822, 4);
    const CAGE_APPROACH: Position = below(33727, 32823, 4);
    const WALL: Position = below(33627, 32775, 9);
    const WALL_APPROACH: Position = below(33627, 32776, 9);
    const HIDDEN_ROOM: Position = below(33627, 32773, 9);
    const EGG_STONE: Position = below(33627, 32769, 9);
    const EGG_APPROACH: Position = below(33627, 32770, 9);

    supplies(owner, admitted, START, &[(913, 39418), (914, 7441)]).await?;
    for (contact, approach, keyword) in [
        (saraki, START, "mission"),
        (kaumudi, KAUMUDI, "mission"),
        (vrisaki, VRISAKI, "naga eggs"),
    ] {
        travel(owner, admitted, approach).await?;
        dialogue(owner, admitted, contact, keyword).await?;
    }
    assert_eq!(track(h, "mountains-eggs").await?, 3);
    assert_eq!(quantity(h, owner, 39578).await?, 1);
    travel(owner, admitted, CAGE_APPROACH).await?;
    assert_eq!(
        super::lovers_fixtures::use_source(owner, admitted, CAGE, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        Box::pin(combine_carried(owner, admitted, 39578, 7441)).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, 39578).await?, 1);
    assert_eq!(quantity(h, owner, 39580).await?, 1);
    assert_eq!(quantity(h, owner, 7441).await?, 0);
    assert_eq!(
        interact_from(owner, admitted, 39580, VRISAKI, SHRINE, 2).await?,
        UseDisposition::TooFar
    );
    assert_eq!(quantity(h, owner, 39580).await?, 1);
    for tool in [39580, 39571, 39418] {
        assert_eq!(
            interact_from(owner, admitted, tool, SHRINE_APPROACH, SHRINE, 2).await?,
            UseDisposition::Committed
        );
        assert_eq!(quantity(h, owner, tool).await?, 0);
    }
    travel(owner, admitted, VRISAKI).await?;
    dialogue(owner, admitted, vrisaki, "naga eggs").await?;
    assert_eq!(track(h, "mountains-eggs").await?, 4);
    travel(owner, admitted, WALL_APPROACH).await?;
    assert_eq!(
        super::lovers_fixtures::use_source(owner, admitted, WALL, 1).await?,
        UseDisposition::Rejected
    );
    assert_eq!(
        interact_from(owner, admitted, 39573, WALL_APPROACH, WALL, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, 39573).await?, 1);
    assert_eq!(
        super::lovers_fixtures::use_source(owner, admitted, WALL, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(admitted.runtime_actor.ok_or("temple visitor")?)
            .map_err(debug)?
            .position(),
        local(HIDDEN_ROOM)
    );
    travel(owner, admitted, EGG_APPROACH).await?;
    assert_eq!(
        super::lovers_fixtures::use_source(owner, admitted, EGG_STONE, 1).await?,
        UseDisposition::Committed
    );
    travel(owner, admitted, KAUMUDI).await?;
    dialogue(owner, admitted, kaumudi, "mission").await?;
    assert_eq!(quantity(h, owner, 39577).await?, 0);
    assert_eq!(quantity(h, owner, 39568).await?, 1);
    travel(owner, admitted, START).await?;
    dialogue(owner, admitted, saraki, "mission").await?;
    assert_eq!(track(h, "mountains-eggs").await?, 9);
    dialogue(owner, admitted, saraki, "mission").await?;
    assert_eq!(track(h, "mountains-eggs").await?, 10);
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Within the Tides Quest",
        "Mountainous Matters",
        true,
    )
    .await?;
    assert!(journal.contains("redeeming Timira"), "{journal}");
    Ok(())
}

// Use real ground drops to free the starter bag between missions.
async fn make_space(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    mut next: u64,
    keep: &[u32],
) -> TestResult {
    let items: Vec<(sqlx::types::Uuid,String)> = sqlx::query_as(
       "SELECT item_instance_id, definition_production_key FROM game_item_container_entries
        JOIN game_item_instances USING(item_instance_id) WHERE lifecycle=1 ORDER BY item_instance_id"
    ).fetch_all(&h.pool).await?;
    for (uuid, definition) in items {
        if keep
            .iter()
            .any(|id| definition == format!("oteryn:item.tibia.i{id}"))
        {
            continue;
        }
        let item = *uuid.as_bytes();
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "fence")?
            .ok_or("fence")?;
        let (at, digest, frame) = {
            let runtime = owner.runtime.lock().await;
            (
                runtime
                    .read_actor_position(admitted.runtime_actor.ok_or("actor")?)
                    .map_err(debug)?
                    .position(),
                runtime.content_pin().server_artifact_digest(),
                runtime.content_pin().frame_binding_digest(),
            )
        };
        let map = owner.bundle_map().ok_or("map")?;
        let native = owner
            .active_generation
            .and_then(|g| g.native_gameplay())
            .ok_or("native")?;
        let permit = owner.optional_spell_lane_permit().await.ok_or("lane")?;
        let result = owner
            .root
            .commit_item_loop_move(
                &permit,
                owner.character,
                owner.holder,
                &fence.item_fence(),
                crate::foundation::CommandRef::new(
                    admitted.game_session_id,
                    crate::foundation::CommandId::new(next).map_err(debug)?,
                ),
                &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
                LoopMoveRequest {
                    item,
                    count: None,
                    pickup_cell: None,
                    destination: LoopDestination::Ground(LoopGround {
                        spatial_position:
                            crate::durability::map_item_mint_audit::map_item_spatial_position(
                                u16::try_from(at.x)?,
                                u16::try_from(at.y)?,
                                -i8::try_from(at.floor)?,
                            ),
                        map_revision: crate::map::overlay::map_revision(map.overlay.base()),
                        content_revision: format!(
                            "sha256:{}",
                            digest
                                .iter()
                                .map(|b| format!("{b:02x}"))
                                .collect::<String>()
                        ),
                        placement_context: frame.to_vec(),
                    }),
                },
            )
            .await
            .map_err(debug)?;
        next += 1;
        assert!(result.is_ok(), "drop {definition}: {result:?}");
    }
    Ok(())
}

async fn select_reef_loot(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult {
    use crate::durability::item_loop_move::QuickLootInput;
    use crate::foundation::CommandStatus;
    use crate::gameplay_transport::connection::UseCommand;
    use oteryn_protocol_oteryn::quick_loot::{
        QuickLootAction, QuickLootFilterMode, QuickLootRequest,
    };
    let index = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .ok_or("item index")?;
    let fence =
        super::death_ml_loss_composed_fixtures::current_fence(owner, admitted.game_session_id)
            .await?;
    for (command_id, key) in [
        (91080, Some("oteryn:item.tibia.i39406")),
        (91081, Some("oteryn:item.tibia.i39240")),
        (91082, None),
    ] {
        let filter_definition_ref = key
            .map(|k| {
                index
                    .definition_ref("Item", k, "definition-r1")
                    .ok_or("reef loot")
                    .map(|r| r.get())
            })
            .transpose()?;
        let (status, _) = owner
            .execute_quick_loot(
                *admitted,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id,
                    item_fence: Some(fence.item_fence()),
                },
                QuickLootInput::Legacy(QuickLootRequest {
                    action: if key.is_some() {
                        QuickLootAction::FilterAdd
                    } else {
                        QuickLootAction::FilterSelect
                    },
                    corpse: None,
                    category: None,
                    recipient: None,
                    recipient_id: None,
                    fallback_to_main: false,
                    filter_mode: Some(QuickLootFilterMode::Accept),
                    filter_definition_ref,
                }),
            )
            .await
            .ok_or("reef filter")?;
        assert_eq!(status, CommandStatus::Accepted);
    }
    Ok(())
}
