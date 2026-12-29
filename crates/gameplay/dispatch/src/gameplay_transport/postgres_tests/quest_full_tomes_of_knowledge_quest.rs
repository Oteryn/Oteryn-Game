//! Foreign missions start at their report stages, as in M39. Fixture portals
//! replace travel. Only rice, lantern, cloth and the extra traded book are supplied.
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult,
    classic_quests_fixtures::install_with_offsets,
    fixture::{Harness, debug, id, run},
    m39_bone_journey_fixtures::{grant, stage, use_at},
    m39_tomes_journey_fixtures::world,
    prepare_current_session,
    qengine_outfit_stories_fixtures::{commit_fixture, quantity},
    qengine_rewards_fixtures::wire_conversation,
    quest_world_callbacks_fixtures::{input_item, local, wire},
};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1};
use crate::gameplay_transport::{
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use oteryn_gameplay_quests::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestTransition, loader,
    reward_callbacks::{self, RewardCallback},
    world_callbacks::{self, Offering},
};
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition,
    world_object::UseDisposition,
    world_spatial::{self, StepDirection, StepDisposition},
};
use std::time::Instant;

#[test]
fn twelve_sources_timed_handins_and_exchanges() -> TestResult {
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
    let source = loader::load_embedded_quest_state("content-1").map_err(debug)?;
    let canonical = source.catalogue();
    // Keep the production transitions intact. Only the three other quests'
    // entry conditions are prepared. Their authored routes own those writes
    // in the full catalogue, so use the M39 callback catalogue here.
    let mut tracks: std::collections::BTreeMap<_, _> = canonical
        .declared_tracks()
        .map(|t| (t.key.clone(), t.clone()))
        .collect();
    for key in ["l2-alliance-finish", "l2-zalamon-tome"] {
        for state in &step(&callbacks, key)?.storage {
            tracks.get_mut(&state.track).ok_or("mission track")?.initial = state.minimum;
        }
    }
    let worlds = world_callbacks::load()?;
    let mut transitions = callbacks
        .iter()
        .map(|row| &row.key)
        .chain(worlds.iter().map(|row| &row.key))
        .filter_map(|key| canonical.transition(key).cloned())
        .collect::<Vec<_>>();
    for (name, key) in [
        ("frontier-eight", "l2-cael-tome-1"),
        ("frontier-end", "l2-cael-tome-7"),
    ] {
        let row = step(&callbacks, key)?;
        let req = row.requires.last().ok_or("Frontier prerequisite")?;
        transitions.push(QuestTransition {
            key: format!("oteryn:quest-transition/tomes-fixture/{name}"),
            quest: row.quest.clone(),
            world_change: None,
            completes: false,
            experience: None,
            effects: vec![QuestEffect {
                track: req.track.clone(),
                from: QuestComparison::Any,
                effect: QuestEffectKind::Set(req.minimum),
            }],
        });
    }
    let catalogue = oteryn_gameplay_quests::quest::QuestStateCatalogue::new(
        canonical.content_revision(),
        tracks.into_values().collect(),
        transitions,
    )
    .map_err(debug)?;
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
    use NpcIntentDisposition::{Ok as Accepted, Rejected};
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
    let first = step(rows, "l2-cael-tome-1")?;
    let book = &first.take[0].item;
    let counter = &first.storage[0].track;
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
    assert_eq!(stage(h, counter).await?, None);
    assert_eq!(quantity(h, book).await?, 0);
    commit_fixture(
        owner,
        a,
        "oteryn:quest-transition/tomes-fixture/frontier-eight",
        18000,
    )
    .await
    .map_err(|e| format!("Frontier mission eight: {e}"))?;
    owner.refresh_quest_session(a.game_session_id, false).await;
    assert_eq!(grant(owner, a, cael, "l2-cael-tome-1").await?.0, Rejected);
    for (npc, key) in [(curos, "l2-alliance-finish"), (zalamon, "l2-zalamon-tome")] {
        println!("TOMES report {key}");
        let before = quantity(h, book).await?;
        assert_eq!(grant(owner, a, npc, key).await?.0, Accepted, "{key}");
        assert_eq!(quantity(h, book).await?, before + 1);
    }
    let mut books = world_callbacks::load()?
        .into_iter()
        .filter(|c| c.key.contains("/l2-tome-"))
        .map(|c| Ok((c.selector.position.ok_or("position")?, c.key)))
        .collect::<TestResult<Vec<_>>>()?;
    books.sort_by_key(|(p, _)| (p.floor, p.x, p.y));
    assert_eq!(books.len(), 10);
    h.root
        .set_test_quest_clock(h.root.read_quest_clock().await?)?;
    // The fixture portal ring returns to Cael after each circuit. Leave
    // Corruption Hole and the palace until their respective access flags.
    let unlocks = [
        (7, "snake_head_teleport"),
        (8, "corruption_hole"),
        (10, "zao_palace_doors"),
    ];
    for (low, high) in [(1, 8), (9, 10), (11, 12)] {
        for (p, key) in &books {
            let circuit = if key.ends_with("knowledge-4") {
                11
            } else if key.ends_with("knowledge-3") {
                9
            } else {
                1
            };
            if low == circuit {
                println!("TOMES source {key}");
                let before = quantity(h, book).await?;
                assert_eq!(
                    use_at(owner, a, *p).await?.0,
                    UseDisposition::Committed,
                    "{key}"
                );
                assert_eq!(
                    use_at(owner, a, *p).await?.0,
                    UseDisposition::Rejected,
                    "{key} replay"
                );
                assert_eq!(quantity(h, book).await?, before + 1);
            }
            owner.clock_origin -= std::time::Duration::from_secs(2);
            let command = a.continuity.next_command_id;
            let result = wire(
                owner,
                a,
                command,
                1,
                world_spatial::encode_step_intent(StepDirection::South),
            )
            .await?;
            assert_eq!(
                world_spatial::decode_step_result_paced(&result, true).map_err(debug)?,
                StepDisposition::Moved
            );
        }
        for n in low..=high {
            println!("TOMES hand-in {n}");
            let key = format!("l2-cael-tome-{n}");
            let row = step(rows, &key)?;
            let before = quantity(h, book).await?;
            if n == 2 {
                assert_eq!(grant(owner, a, cael, &key).await?.0, Rejected);
                assert_eq!(quantity(h, book).await?, before);
            }
            if n > 1 {
                h.root.advance_test_quest_clock(20 * 3600)?;
            }
            if n == 7 {
                assert_eq!(
                    wire_conversation(owner, a, cael, row, false, vec!["hi", "tome"])
                        .await?
                        .0,
                    Rejected
                );
                assert_eq!(quantity(h, book).await?, before);
                commit_fixture(
                    owner,
                    a,
                    "oteryn:quest-transition/tomes-fixture/frontier-end",
                    18005,
                )
                .await?;
                owner.refresh_quest_session(a.game_session_id, false).await;
            }
            let topic = [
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
            ][usize::try_from(n - 1)?];
            assert_eq!(
                wire_conversation(
                    owner,
                    a,
                    cael,
                    row,
                    false,
                    vec!["hi", "tome of knowledge", "yes", "zao", topic]
                )
                .await?
                .0,
                Accepted,
                "{key}"
            );
            let delivered = stage(h, counter).await?.ok_or("delivery counter")?;
            assert_eq!(delivered, n);
            check_shops(counter, delivered)?;
            assert_eq!(quantity(h, book).await?, before - 1);
            for (threshold, name) in unlocks {
                let track = format!("{}{name}", super::m39_tomes_journey_fixtures::FRONTIER);
                assert_eq!(
                    stage(h, &track).await? == Some(1),
                    n >= threshold,
                    "{name} at {n}"
                );
            }
            let (npc, word, item, count) = match n {
                4 => (swolt, "rice", 10329, 10),
                11 => (cael, "lantern", 10216, 1),
                12 => (cael, "cloth", 10288, 1),
                _ => continue,
            };
            let exchange = step(rows, &format!("l2-tomes-{word}"))?;
            let output = format!("oteryn:item.tibia.i{item}");
            let cost = &exchange.take[0].item;
            for attempt in 0..=i64::from(n == 12) {
                if attempt == 1 {
                    h.root.advance_test_quest_clock(35 * 86400 - 1)?;
                }
                supply(owner, a, cost, 19000 + u64::try_from(n + attempt)?).await?;
                let result =
                    wire_conversation(owner, a, npc, exchange, false, vec!["hi", word, "yes"])
                        .await?
                        .0;
                assert_eq!(
                    result,
                    if attempt == 0 { Accepted } else { Rejected },
                    "{word}"
                );
                assert_eq!(quantity(h, &output).await?, count);
                assert_eq!(quantity(h, cost).await?, attempt);
                if attempt == 1 {
                    h.root.advance_test_quest_clock(1)?;
                    assert_eq!(
                        wire_conversation(owner, a, npc, exchange, false, vec!["hi", word, "yes"])
                            .await?
                            .0,
                        Accepted
                    );
                    assert_eq!(quantity(h, &output).await?, 2);
                    assert_eq!(quantity(h, cost).await?, 0);
                }
            }
        }
    }
    assert_eq!(quantity(h, book).await?, 0);
    supply(owner, a, book, 19014).await?;
    h.root.advance_test_quest_clock(20 * 3600)?;
    let xp = async || -> TestResult<i64> {
        Ok(sqlx::query_scalar(
            "SELECT total_experience::bigint FROM game_character_progression_state",
        )
        .fetch_one(&h.pool)
        .await?)
    };
    let before = xp().await?;
    assert_eq!(grant(owner, a, cael, "l2-cael-tome-13").await?.0, Accepted);
    assert_eq!(quantity(h, book).await?, 0);
    assert_eq!(stage(h, counter).await?, Some(12));
    assert_eq!(xp().await?, before + 5000);
    h.root.advance_test_quest_clock(20 * 3600)?;
    assert_eq!(grant(owner, a, cael, "l2-cael-tome-13").await?.0, Rejected);
    assert_eq!(xp().await?, before + 5000, "no XP without another book");
    assert_eq!(stage(h, counter).await?, Some(12));
    Ok(())
}

async fn supply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    item: &str,
    id: u64,
) -> TestResult {
    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: world::start()?,
            item: item.into(),
            count: 1,
        },
        id,
        true,
    )
    .await
}

// The reward is eligibility. Consult the production trade price predicate
// with the persisted count on both sides of every unlock.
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
