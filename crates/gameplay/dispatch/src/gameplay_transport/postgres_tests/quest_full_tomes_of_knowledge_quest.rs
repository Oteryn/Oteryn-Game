//! Premium, earlier mission prerequisites and travel between source cells are arranged.
//! Only rice, a lantern, two pieces of cloth and the thirteenth (traded) book are supplied.
use super::classic_quests_fixtures::{install_with_offsets, talk, talk_expecting, travel};
use super::fixture::{Harness, debug, id};
use super::full_world_support::{
    ChannelContentPin, FreshAdmissionAuthority, NativeItemWeights, SelectedCapabilities,
};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::m39_bone_journey_fixtures::{carried, grant, stage, use_at};
use super::m39_tomes_journey_fixtures::{FRONTIER, world};
use super::quest_world_callbacks_fixtures::{input_item, local};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, FirstEntryOutcome, TestResult,
    prepare_current_session,
};
use crate::foundation::{CommandId, CommandRef};
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    world_callbacks::{self, Offering, Position},
};
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition::{Ok as Accepted, Rejected},
    world_object::UseDisposition,
};
use std::{sync::Arc, time::Instant};

#[path = "support/m39_tomes_journey/prerequisites.rs"]
mod prerequisites;

const NAME: &str = "tomes_of_knowledge_slice";
#[test]
fn tomes_of_knowledge_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let result = scenario_thread::run_async_with_stack(256 << 20, async |admin| {
        let h = Harness::create_with_admission_seed(admin, NAME, false, false).await?;
        scenario_thread::with_fixture(h, exercise).await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

async fn exercise(h: &Harness) -> TestResult {
    let fresh = prepare_current_session(h).await?;
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = Arc::new(loaded.catalogue().clone());
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, active_pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active production content")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = world::build(native)?;
    let cells = world
        .movement_cells(active_pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(world_id);
    let server = generation.identity().server_artifact_digest();
    let client = generation.identity().client_artifact_digest();
    let start = local(world::start()?);
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        server,
        client,
        frame,
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let deps = Dependencies::with_content(
        pin,
        active_pin.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.quest_catalogue = Some(catalogue);
    owner.movement_cells = (&cells).into();
    let mut admitted = deps.admitted;
    deps.runtime
        .lock()
        .await
        .initialize_pinned_test_position(deps.actor, start)
        .map_err(debug)?;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("journey character fence")?;
    deps.bind_lease(fence.item_fence()).await?;
    admitted.item_fence = Some(fence.item_fence());
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(server.as_slice()).bind(client.as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            server,
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    let template = crate::durability::starter_grant::StarterTemplate {
        definition: super::viola_book_fixtures::definition(2854),
        ..crate::durability::starter_grant::StarterTemplate::main()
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
    let premium = super::qengine_endgame_stories_fixtures::current_premium(h).await?;
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(&offered, &[3, 4, 6, 11, 13, 15, 18])
            .ok_or("quest capabilities")?;
    deps.initialize(&owner).await;
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    prerequisites::install(&mut owner, &admitted, h, true, false).await?;
    play(&mut owner, &mut admitted, h).await
}

async fn xp(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT total_experience::bigint FROM game_character_progression_state")
            .fetch_one(&h.pool)
            .await?,
    )
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let _clock = h
        .root
        .scoped_test_quest_clock(h.root.read_quest_clock().await?)?;
    let home = world::start()?;
    let [cael, curos, zalamon, swolt] = install_with_offsets(
        owner,
        a,
        [
            "oteryn:npc.cael",
            "oteryn:npc.curos",
            "oteryn:npc.zalamon",
            "oteryn:npc.swolt",
        ],
        Some([(0, -1), (1, -1), (2, -1), (-1, -1)]),
    )
    .await?;
    let counter = format!("{FRONTIER}tomeof_knowledge");
    assert_eq!(stage(h, &counter).await?, None);
    prerequisites::frontier_ready(owner, a, h, false).await?;
    assert_eq!(grant(owner, a, cael, "l2-cael-tome-1").await?.0, Rejected);
    assert_eq!(stage(h, &counter).await?, None);
    let books = world_callbacks::load()?;
    let mut command = 30000;
    macro_rules! say {
        ($npc:expr,$word:expr) => {{
            command += 1;
            talk(owner, a, $npc, command, $word).await?
        }};
    }
    macro_rules! supply {
        ($item:expr) => {{
            command += 1;
            input_item(
                owner,
                a.item_fence.ok_or("item fence")?,
                &Offering {
                    position: home,
                    item: format!("oteryn:item.tibia.i{}", $item),
                    count: 1,
                },
                command,
                true,
            )
            .await?;
        }};
    }
    let before = xp(h).await?;
    for (index, (source, keyword)) in [
        ("knowledge-1", "lizard"),
        ("top-tower", "minotaur"),
        ("frontier-1", "draken"),
        ("curos", "food"),
        ("children-1", "zzaion"),
        ("frontier-2", "human"),
        ("knowledge-2", "steppe"),
        ("zalamon", "corruption"),
        ("children-2", "origin"),
        ("knowledge-3", "founder"),
        ("container", "dragons"),
        ("knowledge-4", "thrones"),
    ]
    .into_iter()
    .enumerate()
    {
        let n = i64::try_from(index)? + 1;
        if n == 7 {
            prerequisites::frontier_finished(owner, a, h, false).await?;
        }
        match source {
            "curos" => assert_eq!(
                grant(owner, a, curos, "l2-alliance-finish").await?.0,
                Accepted
            ),
            "zalamon" => assert_eq!(
                grant(owner, a, zalamon, "l2-zalamon-tome").await?.0,
                Accepted
            ),
            _ => {
                let key = format!("/l2-tome-{source}");
                let p = books
                    .iter()
                    .find(|row| row.key.ends_with(&key))
                    .and_then(|row| row.selector.position)
                    .ok_or("source chest")?;
                travel(owner, a, Position { x: p.x - 1, ..p }).await?;
                assert_eq!(
                    use_at(owner, a, p).await?.0,
                    UseDisposition::Committed,
                    "{source}"
                );
                assert_eq!(use_at(owner, a, p).await?.0, UseDisposition::Rejected);
                travel(owner, a, home).await?;
            }
        }
        assert_eq!(carried(h, 10217).await?, 1);
        let key = format!("l2-cael-tome-{n}");
        if n == 2 {
            assert_eq!(grant(owner, a, cael, &key).await?.0, Rejected);
            assert_eq!(carried(h, 10217).await?, 1);
        }
        if n > 1 {
            h.root.advance_test_quest_clock(72000)?;
        }
        assert_eq!(grant(owner, a, cael, &key).await?.0, Accepted, "book {n}");
        assert_eq!(stage(h, &counter).await?, Some(n));
        assert_eq!(carried(h, 10217).await?, 0);
        assert!(say!(cael, "zao").join(" ").to_lowercase().contains(keyword));
        assert!(!say!(cael, keyword).is_empty());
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
        if n == 4 || n == 11 || n == 12 {
            let (npc, word, item, reward, count) = match n {
                4 => (swolt, "rice", 10328, 10329, 10),
                11 => (cael, "lantern", 10289, 10216, 1),
                _ => (cael, "cloth", 5911, 10288, 1),
            };
            supply!(item);
            say!(npc, "hi");
            say!(npc, word);
            say!(npc, "yes");
            assert_eq!(carried(h, item).await?, 0);
            assert_eq!(carried(h, reward).await?, count);
        }
    }
    assert_eq!(xp(h).await?, before);
    supply!(5911);
    h.root.advance_test_quest_clock(35 * 86400 - 1)?;
    say!(cael, "cloth");
    command += 1;
    talk_expecting(owner, a, cael, command, "yes", Rejected).await?;
    assert_eq!(carried(h, 5911).await?, 1);
    assert_eq!(carried(h, 10288).await?, 1);
    h.root.advance_test_quest_clock(1)?;
    say!(cael, "cloth");
    say!(cael, "yes");
    assert_eq!(carried(h, 5911).await?, 0);
    assert_eq!(carried(h, 10288).await?, 2);
    supply!(10217);
    assert_eq!(grant(owner, a, cael, "l2-cael-tome-13").await?.0, Accepted);
    assert_eq!(carried(h, 10217).await?, 0);
    assert_eq!(stage(h, &counter).await?, Some(12));
    assert_eq!(xp(h).await? - before, 5000);
    assert_eq!(grant(owner, a, cael, "l2-cael-tome-13").await?.0, Rejected);
    assert_eq!(xp(h).await? - before, 5000);
    eprintln!("POSTGRES_TOMES_EXECUTED twelve books, exchanges, timed replay and XP");
    Ok(())
}
