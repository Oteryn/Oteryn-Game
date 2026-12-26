use super::fixture::{Harness, debug, id, run};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, FirstEntryOutcome, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::gameplay_transport::connection::{ControllerBinding, FreshAdmissionAuthority};
use crate::gameplay_transport::quest_log::QuestLogLines;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    log::loader::load_embedded_quest_log,
    world_callbacks::{Callback, Position},
};
use oteryn_protocol_oteryn::attack::{CAPABILITY_ATTACK_V1, ChaseMode};
use oteryn_protocol_oteryn::quest_log::{CAPABILITY_QUEST_LOG_V1, QuestLogQuery, QuestLogView};
use oteryn_protocol_oteryn::world_object::{CAPABILITY_WORLD_INTERACTION_V1, UseDisposition};
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1,
};
use std::sync::Arc;

const QUEST: &str = "oteryn:quest.authored.fire_from_the_earth_mini_world_change";
const ENTRY: &str = "oteryn:quest-callback/worldchg-m31/fire_from_the_earth/volcano";
const PHASE: &str = "oteryn:quest-progress/world-change-journal/fire_from_the_earth/phase";
const KILLS: &str = "oteryn:quest-progress/world-change-journal/fire_from_the_earth/kills";
const ACHIEVEMENT: &str = "oteryn:achievement/fire_from_the_earth";

pub(super) fn journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("fire-from-the-earth", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "fire_earth_journey", false, false)
                .await?;
            let version: i32 =
                sqlx::query_scalar("SELECT current_setting('server_version_num')::int")
                    .fetch_one(&h.pool)
                    .await?;
            eprintln!(
                "POSTGRES_CASE_OBSERVED fire_from_the_earth_full_journey server_version_num={version}"
            );
            let result = play(&h).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn play(h: &Harness) -> TestResult {
    let source = load_embedded_quest_state("content-1").map_err(debug)?;
    let log = load_embedded_quest_log(&source)?;
    let goal = log
        .content
        .active()
        .quests()
        .iter()
        .find(|q| q.key == QUEST)
        .and_then(|q| q.missions.first())
        .ok_or("Hellgore hunt mission")?
        .end_value;
    let callbacks = oteryn_gameplay_quests::quest::world_callbacks::load()?;
    let entry = callbacks
        .iter()
        .find(|c| c.key == ENTRY)
        .ok_or("Hellgore entry")?;
    let encounter = entry.effects.encounter.as_ref().ok_or("Hellgore cohort")?;
    let origin = encounter.players.first().ok_or("Hellgore approach")?.from;
    let cell = |p: Position| TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    };
    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("production generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = super::source_world_crop::compiled_region(
        cell(Position {
            x: origin.x - 2,
            y: origin.y - 2,
            ..origin
        }),
        cell(Position {
            x: encounter.room_max.x + 2,
            y: encounter.room_max.y + 2,
            ..origin
        }),
        cell(origin),
        native,
    )?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = super::rust_lottery_fixtures::bundle_action_room(
        activation.qualified_room(),
        &world,
        world_id,
        &cells,
    )?;
    let frame = room.frame_binding().digest();
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (origin.x.into(), origin.y.into(), i16::from(-origin.floor)),
    );
    let mut deps = Dependencies::with_content_and_capacity(
        pin,
        activation.qualified_room().clone(),
        native.spell_book().clone(),
        64,
    )?;
    deps.combat_room = Some(room);
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime.use_classic_creature_deaths().map_err(debug)?;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
    }
    let (consumer, clock, premium_activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &premium_activation.activation_id,
            premium_activation.switch_over_us,
            premium_activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(premium_activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.test_step_wait_receipts = Some(true);
    owner.quest_catalogue = Some(Arc::new(source.catalogue().clone()));
    owner.quest_log_content =
        Some(QuestLogLines::new(log.content).ok_or("Hellgore journal bounds")?);
    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("Hellgore admission")?;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence.item_fence());
    admitted.controller = Some(ControllerBinding {
        transport: current.current_transport().ok_or("Hellgore controller")?,
        account_id: id(40),
    });
    let offered = owner.offered_capabilities();
    let mut selected = std::collections::BTreeSet::new();
    let mut required = vec![
        CAPABILITY_WORLD_INTERACTION_V1,
        CAPABILITY_ATTACK_V1,
        CAPABILITY_QUEST_LOG_V1,
        oteryn_protocol_oteryn::logout::CAPABILITY_LOGOUT_V1,
        CAPABILITY_DIAGONAL_MOVEMENT_V1,
        CAPABILITY_PACED_MOVEMENT_V1,
    ];
    while let Some(id) = required.pop() {
        if selected.insert(id) {
            let capability = offered
                .iter()
                .find(|c| c.id == id)
                .ok_or("Hellgore capability")?;
            required.extend_from_slice(capability.requires);
        }
    }
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            offered,
            &selected.into_iter().collect::<Vec<_>>(),
        )
        .ok_or("Hellgore capabilities")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(deps.actor, session, current.current_character_lease())
        .map_err(debug)?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    owner.admit_progression_session(&mut admitted).await;
    super::annihilator_route_fixtures::level(&owner, admitted, 2000, 180).await?;
    super::character_build_fixtures::initialize_build(&owner, session, "knight", 220).await?;
    train_knight(h).await?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            request.operation(),
        )
        .await
        .map_err(debug)?;
    let build = h
        .root
        .read_character_build_state(&authority, fence.character_id)
        .await
        .map_err(debug)?;
    super::annihilator_combat::prepare_supplies(&owner, &admitted, &build, false).await?;
    // The ordinary defender fixture stocks two stacks for six enemies. Provision
    // the longer hunt before entry so healing still uses a real carried item.
    let supplies = oteryn_gameplay_quests::quest::world_callbacks::Offering {
        position: origin,
        item: super::annihilator_combat::KNIGHT_POTION.into(),
        count: 100,
    };
    for occurrence in 4000..4006 {
        super::quest_world_callbacks_fixtures::input_item(
            &owner,
            fence.item_fence(),
            &supplies,
            occurrence,
            true,
        )
        .await?;
    }
    wield_magic_sword(h).await?;
    use crate::gameplay_transport::spell_character_facts::{
        CastFactsLoad, load_character_cast_facts,
    };
    let CastFactsLoad::Ready { facts, .. } =
        load_character_cast_facts(&h.root, &authority, fence.character_id).await
    else {
        return Err("Hellgore combatant's durable cast facts".into());
    };
    let monk = owner
        .load_monk_state(fence.character_id)
        .await
        .ok_or("durable monk state")?;
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(
                    &runtime,
                    deps.actor,
                    session,
                    facts,
                    monk,
                    owner.owner_now()
                )
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, deps.actor, session, &build));
    }
    // The positioned admission normally publishes this before any attack can
    // freeze a personal kill recipient, including a solo character.
    assert!(
        owner
            .refresh_source_party_presence(deps.actor, session)
            .await
    );
    owner.admit_quest_session(&admitted).await;
    let (index, initial) =
        super::full_world_support::journey_quest_line(&owner, &admitted, QUEST).await?;
    assert!(initial.is_none());

    assert_eq!(
        use_entry(&mut owner, &mut admitted, entry).await?,
        UseDisposition::Rejected
    );
    assert_eq!(
        super::engworldchg_journals_fixtures::value(h, PHASE).await?,
        0
    );
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), session);
    let mut kills = 0;
    while kills < goal {
        let before_wave = kills;
        super::desert_earned_route_fixtures::walk_to(&mut owner, &mut admitted, origin).await?;
        assert_eq!(
            use_entry(&mut owner, &mut admitted, entry).await?,
            UseDisposition::Committed
        );
        if kills == 0 {
            journal(&owner, &admitted, 0, goal).await?;
        }
        let cohort = {
            let runtime = owner.runtime.lock().await;
            runtime.visible_entities().creatures
        };
        assert_eq!(cohort.len(), encounter.monsters.len());
        let mut waiting: std::collections::VecDeque<_> =
            cohort.into_iter().map(|enemy| (enemy, false)).collect();
        // Enemies put back since the last kill.
        let mut put_back = 0;
        while let Some((enemy, wounded)) = waiting.pop_front() {
            // The short wire exchanges do not run the periodic owner cycle.
            owner.refresh_quest_session(session, false).await;
            assert!(
                owner
                    .refresh_source_party_presence(deps.actor, session)
                    .await
            );
            let creature = owner
                .runtime
                .lock()
                .await
                .companion_snapshot(enemy.actor)
                .map_err(debug)?
                .state
                .policy
                .definition_key
                .clone();
            if !wounded {
                super::elvenbane_combat_fixtures::assert_full_health(&owner, enemy.actor).await?;
            }
            let death = match super::elvenbane_combat_fixtures::finish_and_locate(
                &mut owner,
                &mut admitted,
                enemy.actor,
                enemy.generation,
                super::annihilator_combat::KNIGHT_POTION,
                1200,
                ChaseMode::Chase,
            )
            .await
            {
                Ok(death) => death,
                // The target fled while the rest of the cohort holds the player at the wall.
                // A player fights the way free first and then follows the wounded one.
                Err(error)
                    if put_back < waiting.len()
                        && error.is::<super::desert_earned_route_fixtures::NoSourceWalk>() =>
                {
                    put_back += 1;
                    waiting.push_back((enemy, true));
                    continue;
                }
                Err(error) => return Err(error),
            };
            put_back = 0;
            let species = creature
                .strip_prefix("oteryn:creature.")
                .ok_or("cohort species")?;
            let transition =
                format!("oteryn:quest-transition/native-kills/m31/fire_from_the_earth/{species}");
            // A creature that flees beyond the volcano is still a genuine death.
            // Its lethal position must leave the personal hunt's counter unchanged.
            let inside = oteryn_gameplay_quests::quest::world_change_journals::admits_position(
                &transition,
                Some((
                    u16::try_from(death.x)?,
                    u16::try_from(death.y)?,
                    i8::try_from(-death.floor)?,
                )),
            );
            kills += i64::from(inside);
            assert_eq!(
                super::engworldchg_journals_fixtures::value(h, KILLS).await?,
                kills,
                "{creature} lethal at {death:?} must credit exactly when it is inside Hellgore",
            );
            if inside && kills == goal - 1 {
                journal(&owner, &admitted, kills, goal).await?;
                award(h, 0).await?;
            }
            if kills == goal {
                break;
            }
        }
        assert!(
            kills > before_wave,
            "each live Hellgore cohort must advance the hunt"
        );
    }
    journal(&owner, &admitted, goal, goal).await?;
    award(h, 1).await?;
    super::desert_earned_route_fixtures::walk_to(&mut owner, &mut admitted, origin).await?;
    let successor =
        super::full_world_support::reopen_journey_session(&mut owner, &mut admitted, &h.pool, true)
            .await?;
    let state = h
        .root
        .read_character_quest_state(&authority, successor.character_id)
        .await
        .map_err(debug)?;
    assert_eq!(state.tracks().get(KILLS), Some(&goal));
    assert!(
        state
            .states()
            .get(QUEST)
            .is_some_and(|state| state.completed)
    );
    let QuestLogView::Line(line) = super::full_world_support::journey_log(
        &owner,
        &mut admitted,
        QuestLogQuery::Quest { quest_index: index },
    )
    .await?
    else {
        return Err("expected successor Hellgore quest line".into());
    };
    assert_eq!(line.quest_index, index);
    assert!(line.completed);
    let [mission] = line.missions.as_slice() else {
        return Err("expected one Hellgore hunt mission".into());
    };
    assert!(mission.done && mission.text.contains(&format!("Progress: {goal}/{goal}.")));

    award(h, 1).await?;
    assert_eq!(
        use_entry(&mut owner, &mut admitted, entry).await?,
        UseDisposition::Rejected
    );
    assert!(
        owner
            .runtime
            .lock()
            .await
            .visible_entities()
            .creatures
            .is_empty()
    );
    award(h, 1).await?;
    eprintln!("POSTGRES_CASE_COMPLETED fire_from_the_earth_full_journey");
    Ok(())
}

/// Fifty genuine kills need a hunter's skills. With skill 10 and the starter steel axe each kill
/// takes twice the owner turns and potions, and every one of them is many short transactions.
async fn train_knight(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let trained = sqlx::query("UPDATE game_character_build_state SET sword_level=110,sword_tries=0,shielding_level=110,shielding_tries=0 WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice()).execute(&mut *tx).await?;
    assert_eq!(trained.rows_affected(), 1);
    // The build guard refuses every later commit unless the last receipt names the same skills.
    let receipt = sqlx::query("UPDATE game_character_build_receipts r SET sword_level_after=110,sword_tries_after=0,shielding_level_after=110,shielding_tries_after=0 FROM game_character_build_state s WHERE s.character_id=encode($1,'hex')::uuid AND r.build_occurrence_id=s.last_build_occurrence_id")
        .bind(id(41).as_slice()).execute(&mut *tx).await?;
    assert_eq!(receipt.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}

/// The hunt carries the magic sword in place of the starter kit's steel axe.
async fn wield_magic_sword(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let swapped = sqlx::query("UPDATE game_item_instances SET definition_production_key='oteryn:item.tibia.i3288' WHERE definition_production_key='oteryn:item.tibia.i7773' AND lifecycle=1")
        .execute(&mut *tx).await?;
    assert_eq!(swapped.rows_affected(), 1);
    sqlx::query("UPDATE game_character_equipment_state SET revision=revision+1 WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn use_entry(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    entry: &Callback,
) -> TestResult<UseDisposition> {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(crate::gameplay_transport::map_door::WORLD_ACTION_COOLDOWN)
        .ok_or("Hellgore owner clock")?;
    let command = admitted.continuity.next_command_id;
    super::engworldchg_journals_fixtures::use_marker_at_depth(owner, admitted, entry, command, 0)
        .await
}

async fn journal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    kills: i64,
    goal: i64,
) -> TestResult {
    let (_, line) = super::full_world_support::journey_quest_line(owner, admitted, QUEST).await?;
    let line = line.ok_or("Fire from the Earth quest line")?;
    assert_eq!(line.completed, kills == goal);
    let [mission] = line.missions.as_slice() else {
        return Err("expected one Hellgore hunt mission".into());
    };
    assert_eq!(mission.name, "Fire from the Earth Mini World Change");
    assert_eq!(mission.done, kills == goal);
    assert!(mission.text.contains(&format!("Progress: {kills}/{goal}.")));
    Ok(())
}

async fn award(h: &Harness, expected: i64) -> TestResult {
    let achievements: Vec<String> = sqlx::query_scalar(
        "SELECT achievement_key FROM game_account_achievements WHERE account_id = encode($1,'hex')::uuid AND achievement_key = $2",
    ).bind(id(40).as_slice()).bind(ACHIEVEMENT).fetch_all(&h.pool).await?;
    assert_eq!(achievements, vec![ACHIEVEMENT; usize::try_from(expected)?]);
    let consumed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievement_grant_requests
         WHERE account_id = encode($1,'hex')::uuid AND achievement_key = $2
           AND source_kind = 'oteryn:world-change-journal-goal'",
    )
    .bind(id(40).as_slice())
    .bind(ACHIEVEMENT)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(consumed, expected);
    let completions: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key = $1 AND completes",
    )
    .bind(QUEST)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(completions, expected);
    Ok(())
}
