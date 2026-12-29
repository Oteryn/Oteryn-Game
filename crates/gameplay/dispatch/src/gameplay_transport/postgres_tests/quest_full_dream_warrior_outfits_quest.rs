//! Earn each Court prerequisite on the same character as the outfit.
//! Only travel, Premium, level and externally sourced materials are arranged.
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult,
    classic_quest_native_fixtures::{use_object, use_tool, walkable},
    classic_quests_fixtures::{install_positions, talk, talk_expecting},
    creature_death_fixtures::death,
    fixture::{Harness, debug, id},
    kill_reward_e2e_fixtures::scenario_thread,
    prepare_current_session,
    qengine_voucher_stories_fixtures::{mask, mint_at, quantity},
    quest_collect_owed_fixtures::track,
    quest_full_fiend_slayer_outfits_quest::victory,
};
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    reward_callbacks,
    world_callbacks::{self, Callback, Position},
};
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition, world_object::UseDisposition, world_spatial::StepDirection,
};
use std::time::Instant;

const QUEST: &str = "oteryn:quest.dream_warrior_outfits_quest";
const STEPS: &[&str] = &[
    "ward-calassa",
    "ward-cormaya",
    "ward-feyrist",
    "ward-folda",
    "ward-meriana",
    "ward-okolnir",
    "ward-port-hope",
    "onyx-1",
    "skeleton-container",
    "slime-barrier-32279-2",
    "idol-1-0",
    "idol-2-0",
    "idol-3-0",
    "idol-4-3",
    "barrel-word",
    "bed-word",
    "estatue-word",
    "lake-33554-32559",
    "table-book",
    "chant-1-0",
    "chant-2-1",
    "chant-3-2",
    "chant-4-3",
    "ward-catedral",
];

#[test]
fn dream_warrior_outfits_journey() -> TestResult {
    journey("dream_warrior_outfits", "-task-base")
}

#[test]
fn dream_warrior_winter_court_journey() -> TestResult {
    journey("dream_warrior_winter", "-undal-base")
}

fn journey(name: &'static str, suffix: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = scenario_thread::run_async_with_stack(
        scenario_thread::LARGE_STACK_BYTES,
        async move |admin| {
            let h = Harness::create_appearance(admin, name).await?;
            scenario_thread::with_fixture(h, async |h| scenario(h, suffix).await).await
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn placement(npc: &str) -> TestResult<Position> {
    let row = super::npc_placement_fixtures::published(npc)?.ok_or("published NPC")?;
    let mut p: Position = serde_json::from_value(row["cell"].clone())?;
    p.floor = -p.floor;
    Ok(p)
}

async fn scenario(h: &Harness, suffix: &str) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("generation")?;
    let native = generation.native_gameplay().ok_or("native")?;
    let rewards = reward_callbacks::load()?;
    let base = rewards
        .iter()
        .find(|r| r.quest == QUEST && r.key.ends_with(suffix))
        .ok_or("Court task")?;
    let keys = [
        base.npc.as_str(),
        "oteryn:npc.stricken_soul",
        "oteryn:npc.andrew_lyze",
    ];
    let positions = [
        placement(keys[0])?,
        placement(keys[1])?,
        placement(keys[2])?,
    ];
    let callbacks = world_callbacks::load()?;
    let route = STEPS
        .iter()
        .map(|name| {
            callbacks
                .iter()
                .find(|c| c.key == format!("oteryn:quest-callback/dream-courts/{name}"))
                .ok_or_else(|| format!("missing {name}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut sites = positions.map(|p| (p.x, p.y)).to_vec();
    // Each egg has a callback per bucket stage. Visit each location at most once.
    let eggs: Vec<_> = callbacks
        .iter()
        .filter(|c| {
            c.key.starts_with("oteryn:quest-callback/dream-courts/egg-")
                && c.key.ends_with("-29310")
        })
        .collect();
    for c in route.iter().chain(&eggs) {
        let p = c.selector.native.as_ref().ok_or("map target")?.position;
        sites.push((p.x, p.y));
    }
    let map = super::qc_pinned_world::world_near(native, &sites)?;
    let start = Position {
        x: positions[0].x - 1,
        ..positions[0]
    };
    let cells = map
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = map.frame_binding_digest(world_id);
    let entry = (
        i32::from(start.x),
        i32::from(start.y),
        -i16::from(start.floor),
    );
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: entry.0,
                y: entry.1,
                floor: entry.2,
            },
        )
        .ok_or("bundle room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        map.map_revision_digest(),
        entry,
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        crate::content::qualify_native_entry_room(world_id).map_err(debug)?,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        8,
    )?;
    let premium = super::qengine_endgame_stories_fixtures::current_premium(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&room), Some(&room));
    owner.quest_catalogue = Some(std::sync::Arc::new(
        oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    ));
    let mut admitted = deps.admitted;
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fence")?;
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
    super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        h,
        &owner,
        admitted.game_session_id,
    )
    .await?;
    super::w11_journey_session::prepare(&deps, &owner, &mut admitted).await?;
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            &offered,
            &[3, 4, 6, 11, 15, 18, 25],
        )
        .ok_or("capabilities")?;
    super::qengine_outfit_stories_fixtures::earn_level(
        &owner,
        &admitted,
        &authority,
        base.minimum_level.ok_or("quest minimum level")?,
    )
    .await?;
    let [contact, soul, andrew] = install_positions(&owner, &admitted, keys, positions).await?;
    // Stricken Soul checks the spoken name against the character root at commit.
    let player = h
        .root
        .read_character_chat_name(&authority, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("character name")?;
    owner
        .states
        .chat
        .admit(admitted.game_session_id, player.as_str(), owner.owner_now());
    owner.states.chat.set_npc_service(admitted.game_session_id);
    let o = &mut owner;
    let a = &mut admitted;
    let mut command = 80000;
    let mut ordinal = 800;
    for word in ["hi", "talk", "task"] {
        command += 1;
        talk(o, a, contact, command, word).await?;
    }
    let ward = &base
        .requires
        .iter()
        .find(|r| r.track.ends_with("/ward_stones/questline"))
        .ok_or("ward gate")?
        .track;
    assert_eq!(track(h, ward).await?, 1);
    assert_eq!(quantity(h, 30132).await?, 1);
    let court = base
        .requires
        .iter()
        .find(|r| r.track.ends_with("_court"))
        .ok_or("court gate")?;
    assert_eq!(track(h, &court.track).await?, 1);
    let premature = if suffix == "-undal-base" {
        for word in ["addon", "yes", "yes"] {
            command += 1;
            talk(o, a, contact, command, word).await?;
        }
        "pomegranate"
    } else {
        "dream warrior outfit"
    };
    command += 1;
    talk_expecting(
        o,
        a,
        contact,
        command,
        premature,
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(grants(h).await?, 0);
    let count = ward.replace("/questline", "/count");
    let mut stones = 0;
    for (name, c) in STEPS.iter().zip(route) {
        if *name == "ward-port-hope" {
            approach(o, a, positions[2]).await?;
            for word in [
                "hi",
                "monument",
                "deep",
                "sarcophagus",
                "materials",
                "materials",
            ] {
                command += 1;
                talk(o, a, andrew, command, word).await?;
            }
            let program: serde_json::Value = serde_json::from_str(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/dialogues/quest-rules/quest-batch3-r4-andrew-lyze.json"
            )))?;
            for (stage, word) in [("/build", "yes"), ("/charge", "unleash")] {
                let rule = program["rules"]
                    .as_array()
                    .ok_or("rules")?
                    .iter()
                    .find(|r| r["key"].as_str().is_some_and(|k| k.ends_with(stage)))
                    .ok_or("compass recipe")?;
                for guard in rule["guards"]
                    .as_array()
                    .ok_or("guards")?
                    .iter()
                    .filter(|g| g["kind"] == "item")
                {
                    let id = item_id(guard["item"].as_str().ok_or("material")?)?;
                    let needed = guard["count"].as_i64().ok_or("count")? - quantity(h, id).await?;
                    if stage == "/charge" {
                        // Compass crystals are individual instances, unlike the glass plates.
                        for _ in 0..needed {
                            mint_at(o, a, id, 1, &mut ordinal, start).await?;
                        }
                    } else if needed > 0 {
                        mint_at(o, a, id, u16::try_from(needed)?, &mut ordinal, start).await?;
                    }
                }
                command += 1;
                talk(o, a, andrew, command, word).await?;
            }
            assert_eq!(quantity(h, 29294).await?, 1);
        }
        if *name == "onyx-1" {
            approach(o, a, positions[1]).await?;
            for word in ["hi", "yes", "yes", player.as_str()] {
                command += 1;
                talk(o, a, soul, command, word).await?;
            }
        }
        if name.starts_with("slime-barrier") {
            Box::pin(fill_bucket(h, o, a, &eggs)).await?;
        }
        if *name == "ward-catedral" {
            command += 1;
            // Only the encounter's admitted victory settles the Bane, never a loose death.
            victory(o, a, "oteryn:creature.faceless_bane", command).await?;
            o.refresh_quest_session(a.game_session_id, false).await;
        }
        Box::pin(interact(o, a, c, name, &mut ordinal)).await?;
        if name.starts_with("slime-barrier") {
            assert_eq!(quantity(h, 29310).await?, 1);
            let cellar = c
                .storage
                .iter()
                .find(|s| s.track.ends_with("/cellar"))
                .ok_or("cellar")?;
            assert_eq!(track(h, &cellar.track).await?, 1);
        }
        if name.starts_with("ward-") {
            stones += 1;
            assert_eq!(track(h, &count).await?, stones, "{name}");
        }
    }
    approach(o, a, positions[0]).await?;
    for word in ["hi", "talk", "task"] {
        command += 1;
        talk(o, a, contact, command, word).await?;
    }
    assert_eq!(track(h, ward).await?, 2);
    command += 1;
    death(o, a, "oteryn:creature.the_nightmare_beast", command).await?;
    assert_eq!(track(h, ward).await?, 3);
    for word in ["talk", "task"] {
        command += 1;
        talk(o, a, contact, command, word).await?;
    }
    let outfit = "oteryn:outfit.dream_warrior";
    mask(o, a, outfit, 0).await?;
    assert_eq!(grants(h).await?, 1);
    for (word, id, amount, expected, replay) in [
        ("pomegranate", 30169, 5, 1, false),
        ("shield", 30168, 1, 3, false),
        ("shield", 30168, 1, 3, true),
    ] {
        // Pomegranates and shields are non-stackable.
        for _ in 0..amount {
            mint_at(o, a, id, 1, &mut ordinal, start).await?;
        }
        for prompt in ["addon", "yes", "yes"] {
            command += 1;
            talk(o, a, contact, command, prompt).await?;
        }
        command += 1;
        talk_expecting(
            o,
            a,
            contact,
            command,
            word,
            if replay {
                NpcIntentDisposition::Rejected
            } else {
                NpcIntentDisposition::Ok
            },
        )
        .await?;
        assert_eq!(quantity(h, id).await?, i64::from(replay));
        mask(o, a, outfit, expected).await?;
        assert_eq!(grants(h).await?, if expected == 1 { 2 } else { 3 });
        let earned:i64=sqlx::query_scalar("SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/dream_warrior'").fetch_one(&h.pool).await?;
        assert_eq!(earned, i64::from(expected == 3));
    }
    Ok(())
}

async fn grants(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_account_appearance_unlock_receipts")
            .fetch_one(&h.pool)
            .await?,
    )
}

fn item_id(key: &str) -> TestResult<u16> {
    Ok(key
        .strip_prefix("oteryn:item.tibia.i")
        .ok_or("item key")?
        .parse()?)
}

// Crystal actions_strange_bucket.lua consumes each egg, even on an unsuccessful roll.
async fn fill_bucket(
    h: &Harness,
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    eggs: &[&Callback],
) -> TestResult {
    let mut stages = [29307, 29308, 29309].into_iter();
    let mut bucket = 29310;
    assert_eq!(quantity(h, bucket).await?, 1);
    for egg in eggs {
        let target = egg.selector.native.as_ref().ok_or("mutated egg")?;
        approach(o, a, target.position).await?;
        tokio::time::sleep(crate::gameplay_transport::map_door::WORLD_USE_WITH_COOLDOWN).await;
        let result = use_tool(o, a, bucket, target.position, target.ordinal, 0).await?;
        if result == UseDisposition::NothingToUse {
            assert_eq!(quantity(h, bucket).await?, 1);
            continue;
        }
        assert_eq!(result, UseDisposition::Committed, "{}", egg.key);
        assert_eq!(quantity(h, bucket).await?, 0);
        bucket = stages.next().ok_or("bucket stage")?;
        assert_eq!(quantity(h, bucket).await?, 1);
        if bucket == 29309 {
            return Ok(());
        }
    }
    Err("no full bucket after all mutated eggs".into())
}

async fn pour_bucket(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::{UseIntent, UseTarget, encode_item_use_intent};
    let actor = a.runtime_actor.ok_or("player")?;
    let generation = o
        .runtime
        .lock()
        .await
        .visible_entities()
        .players
        .iter()
        .find(|p| p.actor == actor)
        .ok_or("visible player")?
        .generation;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: Some(oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
            identity: actor.placement_identity(),
            generation,
        }),
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let reference = o
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .ok_or("item index")?
        .definition_ref("Item", "oteryn:item.tibia.i29309", "definition-r1")
        .ok_or("full bucket")?;
    let (next, result, _) = super::rust_lottery_fixtures::exchange_latest_source(
        o,
        *a,
        a.continuity.next_command_id,
        &payload,
        Some(reference),
    )
    .await?;
    *a = next;
    assert_eq!(result, UseDisposition::Committed, "slime disguise");
    Ok(())
}

async fn interact(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    c: &Callback,
    name: &str,
    ordinal: &mut u64,
) -> TestResult {
    let target = c.selector.native.as_ref().ok_or("native target")?;
    let p = target.position;
    eprintln!("Dream Courts {name}");
    if name.starts_with("slime-barrier") {
        relocate(o, a, Position { x: p.x + 1, ..p }).await?;
        Box::pin(pour_bucket(o, a)).await?;
        super::questpc8_authored_programmes_fixtures::step(
            o,
            a,
            a.continuity.next_command_id,
            StepDirection::West,
        )
        .await?;
        assert_eq!(
            super::l6_paradox_native_fixtures::at(o, a).await?,
            c.teleport.ok_or("cellar destination")?
        );
        return Ok(());
    }
    if name.starts_with("lake-") {
        relocate(o, a, Position { y: p.y - 3, ..p }).await?;
    } else {
        approach(o, a, p).await?;
    }
    let result = if let Some(tool) = &c.item_on_target {
        let id = item_id(&tool.item)?;
        if name.starts_with("idol-") || name.starts_with("lake-") {
            mint_at(o, a, id, tool.count, ordinal, p).await?;
        }
        // Using a tool on a map target has its own cooldown between sites.
        tokio::time::sleep(crate::gameplay_transport::map_door::WORLD_USE_WITH_COOLDOWN).await;
        use_tool(o, a, id, p, target.ordinal, 0).await?
    } else {
        use_object(o, a, p, target.ordinal).await?
    };
    assert_eq!(result, UseDisposition::Committed, "{name}");
    Ok(())
}
async fn relocate(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    pos: Position,
) -> TestResult {
    super::l6_native_signs_fixtures::relocate(
        o,
        a.runtime_actor.ok_or("actor")?,
        a.game_session_id,
        pos,
    )
    .await
}

async fn approach(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    pos: Position,
) -> TestResult {
    // A corner object can be reached from a diagonal on the same floor.
    let near = [
        (-1, 0),
        (1, 0),
        (0, -1),
        (0, 1),
        (-1, -1),
        (-1, 1),
        (1, -1),
        (1, 1),
    ]
    .into_iter()
    .filter_map(|(dx, dy)| {
        Some(Position {
            x: pos.x.checked_add_signed(dx)?,
            y: pos.y.checked_add_signed(dy)?,
            ..pos
        })
    })
    .find(|&cell| walkable(o, cell))
    .ok_or_else(|| format!("no approach to {pos:?}"))?;
    relocate(o, a, near).await
}
