//! Prepare Premium, the other quests' mission gates, starter backpack and travel.
//! Only rice, lantern, cloth and a traded thirteenth book come from outside.
use super::classic_quests_fixtures::{install_with_offsets, travel};
use super::m39_bone_journey_fixtures::{carried, grant, stage, use_at};
use super::m39_tomes_journey_fixtures::{FRONTIER, world};
use super::quest_world_callbacks_fixtures::{callback, input_item};
use super::rottin_rewards_fixtures::experience;
use super::{AdmittedSession, ComposedFreshAdmission};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_protocol_oteryn::{npc_service::NpcIntentDisposition, world_object::UseDisposition};

#[path = "support/m39_tomes_journey/prerequisites.rs"]
mod prerequisites;

use super::fixture::{Harness, debug, id, run};
use super::quest_world_callbacks_fixtures::scenario::install_rooms;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::starter_grant::StarterTemplate;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, NodeId};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::loader::load_embedded_quest_state;
use std::{sync::Arc, time::Instant};

#[test]
fn tomes_sources_handins_and_exchanges() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "tomes-of-knowledge",
        256 << 20,
        journey,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED tomes-of-knowledge duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn journey() -> TestResult {
    run(async |admin| {
        let h = Harness::create_quest_reward(admin, "tomes_of_knowledge", true).await?;
        let result = play(&h).await;
        let cleanup = h.cleanup().await;
        result.and(cleanup)
    })
}

async fn play(h: &Harness) -> TestResult {
    let start = world::start()?;
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let world_id = deps.admitted.world_id;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native policies")?;
    let world = world::build(native)?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(world_id);
    let entry = crate::content::NativeEntryStart {
        x: start.x.into(),
        y: start.y.into(),
        floor: -i16::from(start.floor),
    };
    let room = activated
        .qualified_room()
        .bundle_view(cells.clone(), frame, world.map_revision_digest(), entry)
        .ok_or("Tomes Bundle room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (entry.x, entry.y, entry.floor),
    );
    let mut admitted = deps.admitted;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world_id,
        admitted.channel_id,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        5,
        pin,
    )
    .map_err(debug)?;
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(
            deps.actor,
            super::quest_world_callbacks_fixtures::local(start),
        )
        .map_err(debug)?;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?
            .0;
    runtime
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            current.current_character_lease(),
        )
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);

    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(generation.identity().server_artifact_digest().as_slice())
                .bind(generation.identity().client_artifact_digest().as_slice())
                .bind(frame.as_slice()).execute(&h.pool).await?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence,
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    let starter = StarterTemplate {
        definition: TypedDefinitionRef {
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
            &fence,
            &NativeItemWeights(native),
            &starter,
        )
        .await
        .map_err(debug)?;
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let catalogue = Arc::new(
        load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.premium_coordinator = Some(&premium);
    owner.quest_catalogue = Some(catalogue);
    owner.movement_cells = (&cells).into();
    install_rooms(&mut owner, &room, true);
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_premium(id(40), admitted.game_session_id);
    owner.admit_quest_session(&admitted).await;

    prerequisites::install(&mut owner, &admitted, h, true, false).await?;
    super::qd_world_fixtures::select_talk_capabilities(
        &owner,
        &mut admitted,
        &[3, 4, 6, 11, 13, 15, 18],
    )?;
    let [cael, curos, zalamon, swolt] = install_with_offsets(
        &owner,
        &admitted,
        [
            "oteryn:npc.cael",
            "oteryn:npc.curos",
            "oteryn:npc.zalamon",
            "oteryn:npc.swolt",
        ],
        Some([(0, -1), (1, -1), (2, -1), (-1, -1)]),
    )
    .await?;
    let owner = &mut owner;
    let a = &mut admitted;
    let counter = format!("{FRONTIER}tomeof_knowledge");
    let clock = h.root.quest_clock_seconds().await?;
    h.root.set_test_quest_clock(clock)?;
    assert_eq!(stage(h, &counter).await?, None);
    assert_eq!(carried(h, 10217).await?, 0);
    prerequisites::frontier_ready(owner, a, h, false).await?;
    assert_eq!(
        grant(owner, a, cael, "l2-cael-tome-1").await?.0,
        NpcIntentDisposition::Rejected
    );
    assert_eq!(stage(h, &counter).await?, None);
    let rewards = oteryn_gameplay_quests::quest::reward_callbacks::load()?;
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
        if n == 7 {
            prerequisites::frontier_finished(owner, a, h, false).await?;
        }
        if (2..=12).contains(&n) {
            h.root.advance_test_quest_clock(71999)?;
            assert_eq!(
                grant(owner, a, cael, &key).await?.0,
                NpcIntentDisposition::Rejected
            );
            assert_eq!(carried(h, 10217).await?, 1);
            assert_eq!(stage(h, &counter).await?, Some(n - 1));
            h.root.advance_test_quest_clock(1)?;
        }
        assert_eq!(
            grant(owner, a, cael, &key).await?.0,
            NpcIntentDisposition::Ok,
            "{source}"
        );
        assert_eq!(stage(h, &counter).await?, Some(n.min(12)));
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
        let word = [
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
        let phrases = if let Some(keyword) = word.get(index) {
            vec!["zao", *keyword]
        } else {
            vec!["zao"]
        };
        super::shards_research_fixtures::speak_quest_wire(owner, a, cael, &phrases).await?;
        let (npc, keyword, payment, item, count) = match n {
            4 => (swolt, "rice", 10328, 10329, 10),
            11 => (cael, "lantern", 10289, 10216, 1),
            12 => (cael, "cloth", 5911, 10288, 1),
            _ => continue,
        };
        let row = rewards
            .iter()
            .find(|r| r.key == format!("oteryn:quest-reward/tomes-{keyword}"))
            .ok_or("Tome exchange")?;
        supply(owner, a, start, payment, 19100 + u64::try_from(n)?).await?;
        assert_eq!(carried(h, item).await?, 0);
        let words = vec!["hi", keyword, "yes"];
        assert_eq!(
            super::qengine_rewards_fixtures::wire_conversation(
                owner,
                a,
                npc,
                row,
                false,
                words.clone()
            )
            .await?
            .0,
            NpcIntentDisposition::Ok,
            "{keyword}"
        );
        assert_eq!(carried(h, payment).await?, 0);
        assert_eq!(carried(h, item).await?, count);
        if n == 12 {
            supply(owner, a, start, payment, 19200).await?;
            h.root.advance_test_quest_clock(35 * 86400 - 1)?;
            assert_eq!(
                super::qengine_rewards_fixtures::wire_conversation(
                    owner,
                    a,
                    npc,
                    row,
                    false,
                    words.clone()
                )
                .await?
                .0,
                NpcIntentDisposition::Rejected
            );
            assert_eq!(carried(h, payment).await?, 1);
            assert_eq!(carried(h, item).await?, 1);
            h.root.advance_test_quest_clock(1)?;
            assert_eq!(
                super::qengine_rewards_fixtures::wire_conversation(
                    owner, a, npc, row, false, words
                )
                .await?
                .0,
                NpcIntentDisposition::Ok
            );
            assert_eq!(carried(h, payment).await?, 0);
            assert_eq!(carried(h, item).await?, 2);
        }
    }
    h.root.advance_test_quest_clock(72000)?;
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
