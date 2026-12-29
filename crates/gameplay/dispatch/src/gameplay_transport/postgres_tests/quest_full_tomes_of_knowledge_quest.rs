//! Prepare Premium, the other quests' mission gates, starter backpack and travel.
//! Only rice, lantern, cloth and a traded thirteenth book come from outside.
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult,
    classic_quests_fixtures::{install_with_offsets, travel},
    fixture::{Harness, debug, id, run},
    m39_bone_journey_fixtures::{carried, grant, stage, use_at},
    m39_tomes_journey_fixtures::{FRONTIER, world},
    prepare_current_session,
    qengine_outfit_stories_fixtures::commit_fixture,
    qengine_rewards_fixtures::wire_conversation,
    quest_world_callbacks_fixtures::{callback, input_item, local},
    rottin_rewards_fixtures::experience,
};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, CommandId, CommandRef};

use crate::gameplay_transport::{
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use oteryn_gameplay_quests::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestTransition, loader,
    reward_callbacks::{self, RewardCallback, StateCondition},
    world_callbacks::{Offering, Position},
};
use oteryn_protocol_oteryn::{npc_service::NpcIntentDisposition, world_object::UseDisposition};
use std::time::Instant;

#[path = "support/m39_tomes_journey/prerequisites.rs"]
mod prerequisites;

#[test]
fn tomes_sources_handins_and_exchanges() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "tomes-of-knowledge",
        256 << 20,
        scenario,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED tomes-of-knowledge duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn scenario() -> TestResult {
    let callbacks = reward_callbacks::load()?;
    let trigger = world::start()?;
    let catalogue = loader::load_embedded_quest_state("content-1")
        .map_err(debug)?
        .catalogue()
        .clone();
    run(async |admin| {
        let h = Harness::create_quest_reward(admin, "tomes_of_knowledge", false).await?;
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
            let world = world::build(generation.native_gameplay().ok_or("native")?)?;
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
                    i32::from(trigger.x),
                    i32::from(trigger.y),
                    -i16::from(trigger.floor),
                ),
            );
            let room = activated
                .qualified_room()
                .bundle_view(
                    cells.clone(),
                    activated.frame_binding().digest(),
                    world.map_revision_digest(),
                    crate::content::NativeEntryStart {
                        x: i32::from(trigger.x),
                        y: i32::from(trigger.y),
                        floor: -i16::from(trigger.floor),
                    },
                )
                .ok_or("tomes bundle room")?;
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
            owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&room));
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
            admitted.item_fence = Some(fence.item_fence());
            sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
                    .bind(id(42).as_slice()).bind(id(43).as_slice())
                    .execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
                    .bind(id(42).as_slice()).bind(id(43).as_slice())
                    .bind(generation.identity().server_artifact_digest().as_slice())
                    .bind(generation.identity().client_artifact_digest().as_slice()).bind(activated.frame_binding().digest().as_slice()).execute(&h.pool).await?;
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
            Box::pin(play(&mut owner, &mut admitted, &h, &callbacks)).await?;
        }
        h.cleanup().await
    })
}

fn step<'a>(rows: &'a [RewardCallback], key: &str) -> TestResult<&'a RewardCallback> {
    let key = format!("oteryn:quest-reward/{key}");
    rows.iter().find(|r| r.key == key).ok_or_else(|| key.into())
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    rows: &[RewardCallback],
) -> TestResult {
    let version: String = sqlx::query_scalar("SELECT current_setting('server_version')")
        .fetch_one(&h.pool)
        .await?;
    println!("POSTGRES_PLAYER_JOURNEY tomes server_version={version}");
    let mut selected = a.continuity.selected_capabilities.as_slice().to_vec();
    selected.extend([3, 4, 6, 11, 13, 15, 18]);
    selected.sort_unstable();
    selected.dedup();
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    a.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(&offered, &selected)
            .ok_or("Tomes capabilities")?;

    let start = world::start()?;
    let first = step(rows, "l2-cael-tome-1")?;
    prerequisites::install(owner, a, h, true, false).await?;
    // PostgreSQL checks set_now against transaction time. Like Beggar Outfits,
    // age only the two saved timestamps through fenced fixture transitions.
    let mut catalogue = owner.quest_catalogue.as_deref().ok_or("catalogue")?.clone();
    for (suffix, row, interval) in [
        ("book", first, 72000),
        ("throne", step(rows, "l2-tomes-cloth")?, 35 * 86400),
    ] {
        let op = &row.state_ops[0];
        let StateCondition::ElapsedAtLeast { seconds } = op.from else {
            return Err("missing timer".into());
        };
        assert_eq!(seconds, interval);
        catalogue = catalogue
            .with_fixture_transition(QuestTransition {
                key: format!("oteryn:quest-transition/tomes-age-{suffix}"),
                quest: row.quest.clone(),
                world_change: None,
                completes: false,
                experience: None,
                effects: vec![QuestEffect {
                    track: op.track.clone(),
                    from: QuestComparison::Gt(i64::from(seconds)),
                    effect: QuestEffectKind::Add(-i64::from(seconds)),
                }],
            })
            .map_err(debug)?;
    }
    owner.quest_catalogue = Some(std::sync::Arc::new(catalogue));
    let [cael, curos, zalamon, swolt] = install_with_offsets(
        owner,
        a,
        [
            &first.npc,
            &step(rows, "l2-alliance-finish")?.npc,
            &step(rows, "l2-zalamon-tome")?.npc,
            &step(rows, "l2-tomes-rice")?.npc,
        ],
        Some([(0, -1), (1, -1), (2, -1), (-1, -1)]),
    )
    .await?;
    let counter = &first.storage[0].track;
    check_shops(counter, 0)?;
    assert_eq!(stage(h, counter).await?, None);
    assert_eq!(carried(h, 10217).await?, 0);
    prerequisites::frontier_ready(owner, a, h, false).await?;
    assert_eq!(
        grant(owner, a, cael, "l2-cael-tome-1").await?.0,
        NpcIntentDisposition::Rejected
    );
    assert_eq!(stage(h, counter).await?, None);

    let before = experience(h).await?;
    let sources = [
        "knowledge-1",
        "top-tower",
        "frontier-1",
        "curos",
        "children-1",
        "frontier-2",
        "knowledge-2",
        "zalamon",
        "children-2",
        "knowledge-3",
        "container",
        "knowledge-4",
        "traded",
    ];
    for (index, source) in sources.into_iter().enumerate() {
        let n = i64::try_from(index)? + 1;
        match source {
            "curos" | "zalamon" => {
                let (npc, key) = if source == "curos" {
                    (curos, "l2-alliance-finish")
                } else {
                    (zalamon, "l2-zalamon-tome")
                };
                assert_eq!(grant(owner, a, npc, key).await?.0, NpcIntentDisposition::Ok);
            }
            "traded" => supply(owner, a, start, 10217, 19000).await?,
            name => {
                let book = callback(&format!("l2-tome-{name}"))?;
                let p = book.selector.position.ok_or("book")?;
                if p.x != start.x + 1 || p.y != start.y || p.floor != start.floor {
                    travel(owner, a, Position { x: p.x - 1, ..p }).await?;
                }
                assert_eq!(
                    use_at(owner, a, p).await?.0,
                    UseDisposition::Committed,
                    "{name}"
                );
                assert_eq!(
                    use_at(owner, a, p).await?.0,
                    UseDisposition::Rejected,
                    "duplicate {name}"
                );
                if p.x != start.x + 1 || p.y != start.y || p.floor != start.floor {
                    travel(owner, a, start).await?;
                }
            }
        }
        assert_eq!(carried(h, 10217).await?, 1, "{source}");
        let key = format!("l2-cael-tome-{n}");

        let row = step(rows, &key)?;
        if n == 7 {
            assert_eq!(
                wire_conversation(owner, a, cael, row, false, vec!["hi", "tome"])
                    .await?
                    .0,
                NpcIntentDisposition::Rejected
            );
            assert_eq!(carried(h, 10217).await?, 1);
            prerequisites::frontier_finished(owner, a, h, false).await?;
        }
        if n > 1 {
            let stamp = stage(h, &first.state_ops[0].track).await?;
            assert_eq!(
                grant(owner, a, cael, &key).await?.0,
                NpcIntentDisposition::Rejected
            );
            assert_eq!(carried(h, 10217).await?, 1);
            assert_eq!(stage(h, counter).await?, Some(n - 1));
            assert_eq!(stage(h, &first.state_ops[0].track).await?, stamp);
            age(owner, a, "book", 20000 + u64::try_from(n)?).await?;
        }
        let keywords = [
            "lizard",
            "minotaur",
            "draken",
            "food",
            "zzaion",
            "human",
            "steppe",
            "corruption",
            "origin",
            "founder",
            "dragons",
            "thrones",
        ];
        let mut words = vec!["hi", "tome of knowledge", "yes", "zao"];
        if let Some(word) = keywords.get(index) {
            words.push(word);
        }
        let now = h.root.read_quest_clock().await?;
        assert_eq!(
            wire_conversation(owner, a, cael, row, false, words)
                .await?
                .0,
            NpcIntentDisposition::Ok,
            "{source}"
        );
        let stamp = stage(h, &first.state_ops[0].track)
            .await?
            .ok_or("delivery")?;
        assert!((now..=h.root.read_quest_clock().await?).contains(&stamp));
        check_shops(counter, n.min(12))?;
        println!("POSTGRES_TOMES delivery {n} from {source}");
        assert_eq!(stage(h, counter).await?, Some(n.min(12)));
        assert_eq!(carried(h, 10217).await?, 0);
        assert_eq!(
            experience(h).await? - before,
            if n == 13 { 5000 } else { 0 }
        );
        for (at, flag) in [
            (7, "snake_head_teleport"),
            (8, "corruption_hole"),
            (10, "zao_palace_doors"),
        ] {
            assert_eq!(
                stage(h, &format!("{FRONTIER}{flag}")).await? == Some(1),
                n >= at
            );
        }
        let (npc, keyword, payment, item, count) = match n {
            4 => (swolt, "rice", 10328, 10329, 10),
            11 => (cael, "lantern", 10289, 10216, 1),
            12 => (cael, "cloth", 5911, 10288, 1),
            _ => continue,
        };
        let row = step(rows, &format!("l2-tomes-{keyword}"))?;
        supply(owner, a, start, payment, 19100 + u64::try_from(n)?).await?;
        assert_eq!(carried(h, item).await?, 0);
        let words = vec!["hi", keyword, "yes"];
        assert_eq!(
            wire_conversation(owner, a, npc, row, false, words.clone())
                .await?
                .0,
            NpcIntentDisposition::Ok,
            "{keyword}"
        );
        assert_eq!(carried(h, payment).await?, 0);
        assert_eq!(carried(h, item).await?, count);
        if n == 12 {
            supply(owner, a, start, payment, 19200).await?;

            assert_eq!(
                wire_conversation(owner, a, npc, row, false, words.clone())
                    .await?
                    .0,
                NpcIntentDisposition::Rejected
            );
            assert_eq!(carried(h, payment).await?, 1);
            assert_eq!(carried(h, item).await?, 1);
            age(owner, a, "throne", 20100).await?;
            assert_eq!(
                wire_conversation(owner, a, npc, row, false, words).await?.0,
                NpcIntentDisposition::Ok
            );
            assert_eq!(carried(h, payment).await?, 0);
            assert_eq!(carried(h, item).await?, 2);
        }
    }
    age(owner, a, "book", 20101).await?;
    assert_eq!(
        grant(owner, a, cael, "l2-cael-tome-13").await?.0,
        NpcIntentDisposition::Rejected
    );
    assert_eq!(experience(h).await? - before, 5000);
    Ok(())
}

async fn supply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    position: Position,
    id: u32,
    ordinal: u64,
) -> TestResult {
    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("item fence")?;
    input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position,
            item: format!("oteryn:item.tibia.i{id}"),
            count: 1,
        },
        ordinal,
        true,
    )
    .await
}

async fn age(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    suffix: &str,
    id: u64,
) -> TestResult {
    commit_fixture(
        owner,
        a,
        &format!("oteryn:quest-transition/tomes-age-{suffix}"),
        id,
    )
    .await?;
    owner.refresh_quest_session(a.game_session_id, false).await;
    Ok(())
}
fn check_shops(counter: &str, delivered: i64) -> TestResult {
    use crate::content::ProjectV2ServiceOfferDirection::{BuyFromPlayer, SellToPlayer};
    use crate::content::npc_catalogue::quest_shops;
    let shops = quest_shops::shops()?;
    for (npc, item, price, minimum) in [
        ("pompan", 10347, 80, 1),
        ("pompan", 10327, 200, 2),
        ("esrik", 10209, 500, 3),
        ("pompan", 10326, 200, 5),
        ("cael", 2965, 5000, 6),
        ("cael", 2966, 1000, 6),
        ("esrik", 10385, 45000, 9),
        ("esrik", 10384, 14000, 9),
        ("esrik", 10387, 14000, 9),
        ("esrik", 10386, 5000, 9),
        ("esrik", 10388, 10000, 9),
        ("esrik", 10389, 16500, 9),
        ("esrik", 10390, 30000, 9),
        ("esrik", 10391, 10000, 9),
        ("esrik", 10392, 500, 9),
        ("esrik", 10406, 500, 9),
        ("esrik", 10412, 3000, 9),
    ] {
        let npc = format!("oteryn:npc.{npc}");
        let item = format!("oteryn:item.tibia.i{item}");
        let offer = shops
            .iter()
            .find(|shop| shop.npc == npc)
            .ok_or("quest shop")?
            .offers
            .iter()
            .find(|o| o.item.key == item)
            .ok_or_else(|| format!("missing {item}"))?;
        assert_eq!(
            offer.direction,
            if minimum == 9 {
                BuyFromPlayer
            } else {
                SellToPlayer
            }
        );
        assert_eq!(
            quest_shops::price(offer, |r| {
                assert_eq!(r.track, counter);
                Some(delivered)
            }),
            (delivered >= minimum).then_some(price),
            "{item}"
        );
    }
    Ok(())
}
