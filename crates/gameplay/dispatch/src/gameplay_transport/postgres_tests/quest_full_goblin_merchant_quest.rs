//! One character, one circuit. Travel between sites and creature placement are
//! arranged. Only mouldy cheese comes from outside the quest.
use super::fixture::{Harness, debug, id, run};
use super::quest_world_callbacks_fixtures::local;
use super::questpc7_ferumbras_fixtures::{use_at, value};
use super::questpc7_goblin_fixtures::{ROOT, receipts, stalker_death};
use super::questpc7_outfit_items_fixtures::quantity;
use super::questpc8_venore_fixtures::{arrive_near, carry, experience, refresh};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::{item_mint::TypedDefinitionRef, starter_grant::StarterTemplate};
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::item_view::ItemKey;
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::{
    death_objectives, goblin_merchant as lift, loader,
    world_callbacks::{self, Position},
};
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition,
    world_object::{MapUseTarget, UseDisposition, UseIntent, UseTarget},
    world_spatial_entities::EntityRef,
};
use std::{num::NonZeroU64, sync::Arc, time::Instant};

#[test]
fn rafzan_six_jobs_and_payments() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "goblin-merchant",
        256 << 20,
        || run(journey),
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED goblin-merchant duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

fn cell(row: &serde_json::Value) -> TestResult<Position> {
    let mut p: Position = serde_json::from_value(row.clone())?;
    p.floor = -p.floor;
    Ok(p)
}

fn tile(p: Position) -> TilePos {
    TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}

async fn journey(admin: String) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "goblin_merchant", false, false).await?;
    let request = super::prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let mut admitted = deps.admitted;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native generation")?;
    let objective = death_objectives::load()?
        .iter()
        .find(|o| o.key.ends_with("/questpc7-goblin-stalkers"))
        .ok_or("swamp hunt")?;
    let sites = world_callbacks::load()?
        .into_iter()
        .filter(|c| c.quest == objective.quest)
        .collect::<Vec<_>>();
    let site = |name: &str| -> TestResult<_> {
        let c = sites
            .iter()
            .find(|c| c.key.ends_with(name))
            .ok_or_else(|| format!("site {name}"))?;
        Ok((
            c.selector.position.ok_or("site position")?,
            c.selector.appearance.ok_or("site appearance")?,
        ))
    };
    let rafzan = oteryn_gameplay_quests::quest::reward_callbacks::load()?
        .into_iter()
        .find(|c| c.quest == objective.quest)
        .ok_or("Rafzan")?
        .npc;
    let content = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/world");
    let placements: serde_json::Value = serde_json::from_slice(&std::fs::read(
        content.join("npc-placements/placements-00500-00999.json"),
    )?)?;
    let merchant = cell(
        &placements["records"]
            .as_array()
            .ok_or("placements")?
            .iter()
            .map(|r| &r["declaration"])
            .find(|r| r["npc"] == rafzan)
            .ok_or("Rafzan placement")?["cell"],
    )?;
    let spawns: serde_json::Value = serde_json::from_slice(&std::fs::read(
        content.join("spawns/spawns-10000-11999.json"),
    )?)?;
    let mut hunt = Vec::new();
    for r in spawns["records"].as_array().ok_or("spawns")? {
        for point in r["declaration"]["points"].as_array().ok_or("points")? {
            if point["creature"] == objective.creature {
                let p = cell(&point["cell"])?;
                if objective.matches(
                    &objective.creature,
                    p.x.into(),
                    p.y.into(),
                    -i16::from(p.floor),
                ) {
                    hunt.push(p);
                }
            }
        }
    }
    let mut positions = sites
        .iter()
        .filter_map(|c| c.selector.position)
        .collect::<Vec<_>>();
    positions.push(merchant);
    positions.extend_from_slice(&hunt);
    let start = lift::LOWER;
    let world = super::qc_pinned_world::crop(native, start, &positions)?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let server_digest = generation.identity().server_artifact_digest();
    let client_digest = generation.identity().client_artifact_digest();
    let frame = world.frame_binding_digest(admitted.world_id);
    let start = local(start);
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        )
        .ok_or("goblin room")?;
    let pin = ChannelContentPin::from_activation(
        admitted.world_id,
        1,
        server_digest,
        client_digest,
        frame,
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        admitted.world_id,
        admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        16,
        pin,
    )
    .map_err(debug)?;
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, start)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.combat_room = Some(room);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.runtime_actor = Some(deps.actor);

    let loaded = loader::load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = Arc::new(loaded.catalogue().clone());
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::clone(&catalogue));
    let fence = owner
        .current_quest_fence_durable(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("goblin fence")?;
    admitted.item_fence = Some(fence.item_fence());
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(server_digest.as_slice()).bind(client_digest.as_slice()).bind(frame.as_slice())
        .execute(&h.pool).await?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            server_digest,
            request.operation(),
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
    owner.admit_quest_session(&admitted).await;
    let a = &mut admitted;
    let o = &mut owner;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(o, a).await?;
    let mut selected = a.continuity.selected_capabilities.as_slice().to_vec();
    selected.extend([3, 4, 6, 11, 12, 14, 15, 18]);
    selected.sort_unstable();
    selected.dedup();
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        o.offered_capabilities(),
        o.appearance_available(),
    );
    a.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(&offered, &selected)
            .ok_or("capabilities")?;
    let actor = a.runtime_actor.ok_or("player")?;
    let (winch, appearance) = site(lift::LOWER_KEY)?;
    assert_eq!(
        use_at(o, a, winch, appearance).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        o.runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        local(lift::UPPER)
    );
    arrive_near(o, a, tile(merchant)).await?;
    let [npc] =
        super::classic_quests_fixtures::install_positions(o, a, [&rafzan], [merchant]).await?;
    assert_eq!(receipts(&h).await?, 0);
    let mut seq = 40000;
    let jobs = [
        ("advertisement", "signs", 600, 1),
        ("perfume", "odours", 1000, 2),
        ("guards", "captures", 600, 1),
        ("busy", "urine", 1200, 3),
        ("destroy", "trunks", 1200, 3),
        ("kill", "stalkers", 600, 1),
    ];
    for (word, track, _, _) in jobs {
        for text in ["hi", word, "yes"] {
            assert_eq!(
                super::qengine_rewards_fixtures::talk(o, a, npc, seq, text).await?,
                NpcIntentDisposition::Ok,
                "{word} {text}"
            );
            seq += 1;
        }
        assert_eq!(value(o, a, &format!("{ROOT}{track}")).await?, 0, "{word}");
    }
    for (item, count) in [(17668, 3), (17669, 1), (17670, 1), (17671, 1), (17676, 1)] {
        assert_eq!(quantity(&h, item).await?, count);
    }
    let before = receipts(&h).await?;
    assert_eq!(
        super::questpc7_outfit_items_fixtures::talk(o, a, npc, &mut seq, "report kill").await?,
        NpcIntentDisposition::Rejected
    );
    assert_eq!(receipts(&h).await?, before);
    for n in 1..=3 {
        let (p, id) = site(&format!("goblin-sign-{n}"))?;
        arrive_near(o, a, tile(p)).await?;
        use_site_tool(o, a, p, id, 17668).await?;
        assert_eq!(value(o, a, &format!("{ROOT}signs")).await?, n);
        assert_eq!(quantity(&h, 17668).await?, 3 - n);
    }
    let at = *hunt.first().ok_or("swamp spawns")?;
    arrive_near(o, a, tile(at)).await?;
    carry(o, a, 3120, 75000).await?;
    stalker_death(o, a, "oteryn:creature.slug", at, 11000).await?;
    let corpse = instance(&h, 12526).await?;
    tool(o, a, 17670, None, Some(corpse), 11001).await?;
    assert_eq!(value(o, a, &format!("{ROOT}odours")).await?, 1);
    assert_eq!(quantity(&h, 17672).await?, 1);
    let gas = sites
        .iter()
        .find(|c| c.key.contains("/rafzan-swamp-gas-"))
        .ok_or("gas")?;
    let (p, id) = site(&gas.key)?;
    arrive_near(o, a, tile(p)).await?;
    use_site_tool(o, a, p, id, 17672).await?;
    assert_eq!(value(o, a, &format!("{ROOT}odours")).await?, 2);
    assert_eq!(quantity(&h, 17673).await?, 1);
    arrive_near(o, a, tile(at)).await?;
    let worm = spawn(o, "oteryn:creature.rotworm", at).await?;
    tool(o, a, 17673, Some(worm), None, 11002).await?;
    assert_eq!(
        value(o, a, "oteryn:quest-progress/goblin_merchant/rotworm_sample").await?,
        1
    );
    assert_eq!(quantity(&h, 17674).await?, 1);
    let cheese = UseIntent {
        target: UseTarget::Item(NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(NonZeroU64::new(2).ok_or("cheese")?)),
        use_with_position: None,
    };
    let result = o
        .use_cooking_conversion(
            actor,
            UseCommand {
                game_session_id: a.game_session_id,
                command_id: 11003,
                item_fence: a.item_fence,
            },
            cheese,
            Some(instance(&h, 17674).await?),
            Some(instance(&h, 3120).await?),
        )
        .await
        .ok_or("cheese route")?;
    assert_eq!(result.disposition, UseDisposition::Committed);
    assert_eq!(value(o, a, &format!("{ROOT}odours")).await?, 4);
    assert_eq!(quantity(&h, 17675).await?, 1);
    assert_eq!(quantity(&h, 3120).await?, 0);
    assert!(hunt.len() >= 4);
    for (n, &p) in hunt.iter().enumerate().take(4).skip(1) {
        arrive_near(o, a, tile(p)).await?;
        let target = spawn(o, "oteryn:creature.adventurer", p).await?;
        tool(o, a, 17669, Some(target), None, 12000 + u64::try_from(n)?).await?;
        assert_eq!(
            value(o, a, &format!("{ROOT}captures")).await?,
            i64::try_from(n)?
        );
        assert_eq!(quantity(&h, 17669).await?, i64::from(n < 3));
    }
    let (p, id) = site("goblin-pond")?;
    arrive_near(o, a, tile(p)).await?;
    assert_eq!(use_at(o, a, p, id).await?, UseDisposition::Committed);
    assert_eq!(value(o, a, &format!("{ROOT}urine")).await?, 1);
    assert_eq!(quantity(&h, 17671).await?, 0);
    for n in 1..=3 {
        let (p, id) = site(&format!("goblin-trunk-{n}"))?;
        arrive_near(o, a, tile(p)).await?;
        use_site_tool(o, a, p, id, 17676).await?;
        assert_eq!(value(o, a, &format!("{ROOT}trunks")).await?, n);
        assert_eq!(quantity(&h, 17676).await?, i64::from(n < 3));
    }
    for (index, &p) in hunt
        .iter()
        .rev()
        .take(usize::from(objective.required))
        .enumerate()
    {
        arrive_near(o, a, tile(p)).await?;
        stalker_death(o, a, &objective.creature, p, 13000 + u64::try_from(index)?).await?;
        assert_eq!(
            value(o, a, &objective.counter).await?,
            i64::try_from(index + 1)?
        );
    }
    assert_eq!(value(o, a, &objective.counter).await?, 5);
    arrive_near(o, a, tile(merchant)).await?;
    let xp = experience(&h).await?;
    let coins = quantity(&h, 3035).await?;
    let (mut earned, mut paid) = (0, 0);
    for (i, (job, track, reward, platinum)) in jobs.into_iter().enumerate() {
        refresh(o, a).await;
        assert_eq!(
            super::questpc7_outfit_items_fixtures::talk(o, a, npc, &mut seq, job).await?,
            NpcIntentDisposition::Ok,
            "report {job}"
        );
        earned += reward;
        paid += platinum;
        assert_eq!(experience(&h).await?, xp + earned, "{job}");
        assert_eq!(quantity(&h, 3035).await?, coins + paid, "{job}");
        assert_eq!(value(o, a, &format!("{ROOT}{track}")).await?, -1);
        assert_eq!(
            value(o, a, &format!("{ROOT}reports")).await?,
            i64::try_from(i + 1)?
        );
    }
    assert_eq!(quantity(&h, 17675).await?, 0);
    let total = receipts(&h).await?;
    assert_eq!(
        super::questpc7_outfit_items_fixtures::talk(o, a, npc, &mut seq, "report kill").await?,
        NpcIntentDisposition::Rejected
    );
    assert_eq!(receipts(&h).await?, total);
    assert_eq!(experience(&h).await?, xp + 5200);
    assert_eq!(quantity(&h, 3035).await?, coins + 11);
    eprintln!("Rafzan: six reports committed, 5200 XP and 11 platinum, duplicate refused");
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

async fn instance(h: &Harness, item: u32) -> TestResult<ItemKey> {
    let bytes:Vec<u8>=sqlx::query_scalar("SELECT uuid_send(item_instance_id) FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=$1").bind(format!("oteryn:item.tibia.i{item}")).fetch_one(&h.pool).await?;
    Ok(ItemKey::Instance(
        bytes.try_into().map_err(|_| "item instance")?,
    ))
}

async fn spawn(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    key: &str,
    p: Position,
) -> TestResult<EntityRef> {
    let mut runtime = o.runtime.lock().await;
    let hp = runtime.companion_policy(key).map_err(debug)?.maximum_health;
    let actor = runtime
        .admit_encounter_actor(key, hp, local(p))
        .map_err(debug)?;
    runtime.install_creature_policy(actor, key).map_err(debug)?;
    let generation = runtime
        .visible_entities()
        .creatures
        .iter()
        .find(|m| m.actor == actor)
        .ok_or("target")?
        .generation;
    Ok(EntityRef {
        identity: actor.placement_identity(),
        generation,
    })
}

async fn tool(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    item: u32,
    target: Option<EntityRef>,
    body: Option<ItemKey>,
    id: u64,
) -> TestResult {
    refresh(o, a).await;
    o.clock_origin = o
        .clock_origin
        .checked_sub(crate::gameplay_transport::map_door::WORLD_USE_WITH_COOLDOWN)
        .ok_or("use clock")?;
    let reference = o
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .and_then(|idx| {
            idx.definition_ref(
                "Item",
                &format!("oteryn:item.tibia.i{item}"),
                "definition-r1",
            )
        })
        .ok_or("tool")?;
    let result = o
        .use_quest_tool(
            a.runtime_actor.ok_or("actor")?,
            UseCommand {
                game_session_id: a.game_session_id,
                command_id: id,
                item_fence: a.item_fence,
            },
            UseIntent {
                target: UseTarget::ItemByDefinition(reference),
                use_with: target,
                use_with_map_item: body.as_ref().map(|_| MapUseTarget::Item(NonZeroU64::MIN)),
                use_with_position: None,
            },
            None,
            body,
            None,
        )
        .await
        .map_err(|()| "tool dispatch")?
        .ok_or("tool route")?;
    assert_eq!(result.disposition, UseDisposition::Committed, "tool {item}");
    Ok(())
}
async fn use_site_tool(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    site: Position,
    appearance: u16,
    tool: u32,
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseIntent, UseTarget, decode_use_intent, encode_item_use_intent,
    };
    super::m44_source_lifecycle_fixtures::wait_for_world_action(owner, admitted).await?;
    let target = decode_use_intent(&super::questpc7_hoist_story_fixtures::target(
        owner, site, appearance,
    )?)
    .map_err(debug)?;
    let reference = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| {
            index.definition_ref(
                "Item",
                &format!("oteryn:item.tibia.i{tool}"),
                "definition-r1",
            )
        })
        .ok_or("site tool definition")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(target)),
        use_with_position: None,
    })
    .map_err(debug)?;
    // A tool used on the World starts a one-second action clock.
    owner.clock_origin -= std::time::Duration::from_secs(2);
    let (next, disposition, _) = super::rust_lottery_fixtures::exchange(
        owner,
        *admitted,
        admitted.continuity.next_command_id,
        &payload,
        Some(reference),
        None,
    )
    .await?;
    *admitted = next;
    assert_eq!(disposition, UseDisposition::Committed, "site {site:?}");
    Ok(())
}
