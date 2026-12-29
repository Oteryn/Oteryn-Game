//! One Premium character. Only travel, the bloom draw and purchased paws/dust
//! are arranged. Both containers come from Ceiron and the chain from the chest.
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult,
    classic_quest_native_fixtures::{use_object, use_tool, walkable},
    classic_quests_fixtures::install_positions,
    fixture::{Harness, debug, id, run},
    l6_native_signs_fixtures::relocate,
    l6_paradox_native_fixtures::at,
    prepare_current_session,
    qengine_outfit_stories_fixtures::{quantity, select_outfit_capabilities, supply},
    qengine_rewards_fixtures::{counts, wire_conversation},
    quest_world_callbacks_fixtures::{callback, local},
};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1};
use crate::gameplay_transport::{
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
    quest_callbacks::startup_transforms::Cycle,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use oteryn_gameplay_quests::quest::{
    loader,
    reward_callbacks::{self, RewardCallback},
    world_callbacks::{Callback, NativeSelector, Position},
};
use oteryn_protocol_oteryn::{npc_service::NpcIntentDisposition, world_object::UseDisposition};
use std::time::Instant;

#[test]
fn druid_outfits_journey() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "druid-outfits",
        256 << 20,
        scenario,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED druid-outfits duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn binding(row: &Callback) -> TestResult<&NativeSelector> {
    row.selector
        .native
        .as_ref()
        .ok_or_else(|| "native placement".into())
}

fn position(npc: &str) -> TestResult<Position> {
    let placement = super::npc_placement_fixtures::published(npc)?.ok_or("NPC placement")?;
    let mut p: Position = serde_json::from_value(placement["cell"].clone())?;
    p.floor = -p.floor;
    Ok(p)
}

fn scenario() -> TestResult {
    let callbacks = reward_callbacks::load()?;
    let npcs = [
        position(&step(&callbacks, "body")?.npc)?,
        position(&step(&callbacks, "chain")?.npc)?,
        position(&step(&callbacks, "hat")?.npc)?,
    ];
    let flower = callback("druid-griffinclaw")?;
    let water = callback("druid-ceiron-waterskin")?;
    let chest = callback("druid-ceiron-chain-chest")?;
    let chain = binding(&chest)?.position;
    let trigger = Position {
        y: chain.y - 2,
        ..chain
    };
    let sites = [
        npcs[0],
        npcs[1],
        npcs[2],
        binding(&flower)?.position,
        binding(&water)?.position,
        chain,
    ]
    .map(|p| (p.x, p.y));
    let catalogue = loader::load_embedded_quest_state("content-1")
        .map_err(debug)?
        .catalogue()
        .clone();
    run(async |admin| {
        let h = Harness::create_quest_reward(admin, "druid_outfits", false).await?;
        {
            prepare_current_session(&h).await?;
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
            let world = super::qc_pinned_world::world_near(
                generation.native_gameplay().ok_or("native")?,
                &sites,
            )?;
            let cells = world
                .movement_cells(activated.qualified_room().movement_cells())
                .map_err(debug)?;
            let frame = world.frame_binding_digest(deps.admitted.world_id);
            let pin = ChannelContentPin::from_activation(
                deps.admitted.world_id,
                1,
                generation.identity().server_artifact_digest(),
                generation.identity().client_artifact_digest(),
                frame,
                world.map_revision_digest(),
                (
                    i32::from(trigger.x),
                    i32::from(trigger.y),
                    -i16::from(trigger.floor),
                ),
            );
            let room = activated
                .qualified_room()
                .bundle_view(
                    cells.clone(),
                    frame,
                    world.map_revision_digest(),
                    crate::content::NativeEntryStart {
                        x: i32::from(trigger.x),
                        y: i32::from(trigger.y),
                        floor: -i16::from(trigger.floor),
                    },
                )
                .ok_or("druid bundle room")?;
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
            let origin = local(trigger);
            runtime
                .initialize_pinned_test_position(deps.actor, origin)
                .map_err(debug)?;
            deps.runtime = tokio::sync::Mutex::new(runtime);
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
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(generation);
            owner.movement_cells = (&cells).into();
            owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&room), Some(&room));
            let mut admitted = deps.admitted;
            admitted.first_entry = FirstEntryOutcome::Positioned;
            owner.premium_coordinator = Some(&premium);
            owner.admit_premium(id(40), admitted.game_session_id);
            owner.quest_catalogue = Some(std::sync::Arc::new(catalogue.clone()));
            let fence = owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(|()| "fence")?
                .ok_or("fence")?;
            deps.bind_lease(fence.item_fence()).await?;
            admitted.item_fence = Some(fence.item_fence());
            sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
                    .bind(id(42).as_slice()).bind(id(43).as_slice())
                    .execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
                    .bind(id(42).as_slice()).bind(id(43).as_slice())
                    .bind(generation.identity().server_artifact_digest().as_slice())
                    .bind(generation.identity().client_artifact_digest().as_slice()).bind(frame.as_slice()).execute(&h.pool).await?;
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
            let native = generation.native_gameplay().ok_or("native")?;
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
                    &fence.item_fence(),
                    &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
                    &template,
                )
                .await
                .map_err(debug)?;
            owner.admit_progression_session(&mut admitted).await;
            deps.initialize(&owner).await;
            owner.admit_quest_session(&admitted).await;
            admitted.continuity.selected_capabilities =
                crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                    owner.offered_capabilities(),
                    &[4, 6, 11, 15, 18],
                )
                .ok_or("item use")?;
            select_outfit_capabilities(&owner, &mut admitted)?;

            Box::pin(play(
                &mut owner,
                &mut admitted,
                &h,
                &callbacks,
                npcs,
                [&flower, &water, &chest],
            ))
            .await?;
        }
        h.cleanup().await
    })
}

fn step<'a>(callbacks: &'a [RewardCallback], suffix: &str) -> TestResult<&'a RewardCallback> {
    let key = format!("oteryn:quest-reward/l7-druid-{suffix}");
    callbacks
        .iter()
        .find(|c| c.key == key)
        .ok_or_else(|| key.into())
}

async fn approach(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    p: Position,
) -> TestResult {
    for dx in -1..=1 {
        for dy in -1..=1 {
            if (dx, dy) == (0, 0) {
                continue;
            }
            let cell = Position {
                x: p.x.checked_add_signed(dx).ok_or("x")?,
                y: p.y.checked_add_signed(dy).ok_or("y")?,
                ..p
            };
            if walkable(owner, cell) {
                return relocate(
                    owner,
                    a.runtime_actor.ok_or("actor")?,
                    a.game_session_id,
                    cell,
                )
                .await;
            }
        }
    }
    Err(format!("no approach to {p:?}").into())
}

async fn stage(h: &Harness, track: &str) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(track)
            .fetch_one(&h.pool)
            .await?,
    )
}

async fn collect(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    row: &Callback,
) -> TestResult {
    let site = binding(row)?;
    approach(owner, a, site.position).await?;
    let tool = row.item_on_target.as_ref().ok_or("tool")?;
    let id = tool
        .item
        .strip_prefix("oteryn:item.tibia.i")
        .ok_or("tool id")?
        .parse()?;
    let sample = tool.replacement.as_ref().ok_or("sample")?;
    assert_eq!(quantity(h, &tool.item).await?, 1);
    assert_eq!(quantity(h, sample).await?, 0);
    if let Some(rule) = row.effects.startup_transform {
        let map = owner.bundle_map().ok_or("flower map")?;
        let mut cycle = Cycle::new(map, std::slice::from_ref(row));
        cycle.tick(map, 0, || Some(1));
        let due = u64::from(rule.interval_ms) * 1000;
        assert_eq!(cycle.next_due(), Some(due));
        cycle.tick(map, due, || Some(0));
    }
    assert_eq!(
        use_tool(owner, a, id, site.position, site.ordinal, 0).await?,
        UseDisposition::Committed,
        "{}",
        row.key
    );
    assert_eq!(quantity(h, &tool.item).await?, 0);
    assert_eq!(quantity(h, sample).await?, 1);
    assert_eq!(stage(h, &row.storage[0].track).await?, 1);
    if row.effects.startup_transform.is_some() {
        let timer = row.state_operations.first().ok_or("harvest timer")?;
        assert!(stage(h, &timer.track).await? > 0);
    }
    Ok(())
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    callbacks: &[RewardCallback],
    npcs: [Position; 3],
    [flower, water, chest]: [&Callback; 3],
) -> TestResult {
    let site = binding(chest)?;
    for (suffix, expected) in [
        (
            "body",
            &[
                ("oteryn:item.tibia.i5896", 50),
                ("oteryn:item.tibia.i5897", 50),
            ][..],
        ),
        ("griffinclaw", &[("oteryn:item.tibia.i5937", 1)]),
        ("water", &[("oteryn:item.tibia.i5939", 1)]),
        ("dust", &[("oteryn:item.tibia.i5906", 100)]),
        ("chain", &[("oteryn:item.tibia.i5940", 1)]),
    ] {
        let inputs = &step(callbacks, suffix)?.take;
        assert!(
            inputs
                .iter()
                .map(|item| (item.item.as_str(), item.count))
                .eq(expected.iter().copied()),
            "{suffix}"
        );
    }
    let door = Position {
        y: site.position.y - 1,
        ..site.position
    };
    let outside = at(owner, a).await?;
    assert_eq!(use_object(owner, a, door, 1).await?, UseDisposition::Locked);
    let keys = [
        step(callbacks, "body")?.npc.as_str(),
        step(callbacks, "chain")?.npc.as_str(),
        step(callbacks, "hat")?.npc.as_str(),
    ];
    let actors = install_positions(owner, a, keys, npcs).await?;
    let mut bags = Vec::new();
    let mut occurrence = 500;
    let mut mask = 0;
    for (suffix, expected, words) in [
        ("body-start", 1, vec!["hi", "addon"]),
        ("body", 2, vec!["hi", "bear paws", "yes"]),
        ("hat-start", 1, vec!["hi", "outfit", "faolan", "yes", "yes"]),
        ("griffinclaw", 2, vec!["hi", "griffinclaw", "yes"]),
        ("water-start", 3, vec!["hi", "task", "yes"]),
        ("water", 4, vec!["hi", "water", "yes"]),
        ("dust-start", 5, vec!["hi", "task", "yes"]),
        ("dust", 6, vec!["hi", "demon dust", "yes"]),
        ("chain-start", 7, vec!["hi", "task", "yes"]),
        ("chain", 8, vec!["hi", "wolf tooth chain", "yes"]),
        ("language", 9, vec!["hi", "faolan"]),
        ("hat", 10, vec!["hi", "addon", "yes"]),
    ] {
        let row = step(callbacks, suffix)?;
        let index = keys.iter().position(|&key| key == row.npc).ok_or("npc")?;
        let actor = actors[index];
        match suffix {
            "griffinclaw" => collect(owner, a, h, flower).await?,
            "water" => collect(owner, a, h, water).await?,
            "chain" => {
                relocate(
                    owner,
                    a.runtime_actor.ok_or("actor")?,
                    a.game_session_id,
                    outside,
                )
                .await?;
                assert_eq!(
                    use_object(owner, a, door, 1).await?,
                    UseDisposition::Committed
                );
                assert_eq!(at(owner, a).await?, door);
                for disposition in [UseDisposition::Committed, UseDisposition::Rejected] {
                    assert_eq!(
                        use_object(owner, a, site.position, site.ordinal).await?,
                        disposition
                    );
                    assert_eq!(quantity(h, "oteryn:item.tibia.i5940").await?, 1);
                    assert_eq!(stage(h, &chest.storage[0].track).await?, 1);
                }
            }
            _ => {}
        }
        approach(owner, a, npcs[index]).await?;
        for item in &row.take {
            if matches!(suffix, "body" | "dust") {
                supply(owner, a, h, item, &mut bags, &mut occurrence).await?;
            }
            assert_eq!(
                quantity(h, &item.item).await?,
                i64::from(item.count) + i64::from(item.count > 1)
            );
        }
        let before = counts(h).await?;
        let (result, catalogues, _) =
            wire_conversation(owner, a, actor, row, row.outfit.is_some(), words).await?;
        assert_eq!(result, NpcIntentDisposition::Ok, "{suffix}");
        assert_eq!(counts(h).await?.0, before.0 + 1, "{suffix}");
        assert_eq!(stage(h, &row.storage[0].track).await?, expected, "{suffix}");
        for storage in &row.storage[1..] {
            assert_eq!(stage(h, &storage.track).await?, storage.set);
        }
        for item in &row.take {
            assert_eq!(quantity(h, &item.item).await?, i64::from(item.count > 1));
        }
        if let Some(gift) = &row.give {
            assert_eq!(quantity(h, &gift.item).await?, 1);
        }
        if matches!(suffix, "body" | "hat") {
            mask |= if suffix == "body" { 1 } else { 2 };
            assert!(
                catalogues
                    .iter()
                    .flat_map(|c| &c.outfits)
                    .any(|o| o.key == "oteryn:outfit.druid" && o.permitted_addons == mask)
            );
        }
        let awards:i64=sqlx::query_scalar("SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/of_wolves_and_bears'").fetch_one(&h.pool).await?;
        assert_eq!(awards, i64::from(mask == 3), "{suffix}");
    }
    let before = counts(h).await?;
    let hat = step(callbacks, "hat")?;
    assert_eq!(
        wire_conversation(owner, a, actors[2], hat, false, vec!["hi", "addon", "yes"])
            .await?
            .0,
        NpcIntentDisposition::Rejected
    );
    assert_eq!(counts(h).await?, before);
    assert_eq!(stage(h, &hat.storage[0].track).await?, 10);
    Ok(())
}
