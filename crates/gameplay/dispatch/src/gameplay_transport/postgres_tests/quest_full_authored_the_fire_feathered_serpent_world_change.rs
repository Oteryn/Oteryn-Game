//! Shared kill credits drive both phase changes. Prepare the carried supplies and
//! project the awake map objects as the server scheduler does, then use real USE and TALK.
use super::classic_quests_fixtures::{install_positions, talk};
use super::fixture::{Harness, debug, id};
use super::quest_world_callbacks_fixtures::local;
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::world_event::changes::counters::{
    CounterKind, Credit, CreditEvent, CreditOutcome, bindings,
};
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::{connection::FirstEntryOutcome, quest_callbacks::tile};
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};
use oteryn_gameplay_quests::quest::{
    fire_feathered_native::{
        GUARDIAN_NATIVE_POSITION, PERSONAL_COMPLETION, QUEST, callbacks, tracks,
    },
    log::{QuestLogFacts, QuestLogState, loader::load_embedded_quest_log},
};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};
use std::{
    collections::BTreeMap,
    num::NonZeroU64,
    time::{Duration, Instant},
};

#[path = "support/fire_feathered/surface.rs"]
mod surface;

const CHANGE: CounterKind = CounterKind::FireFeathered;

#[test]
fn seacrest_orbs_guardian_and_quara_reset() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run_async_with_stack(
        256 << 20,
        async |admin| {
            let h = Harness::create_with_admission_seed(admin, "serpent_orbs", true, false).await?;
            super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(h, play).await
        },
    )?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED {QUEST} duration={:?}",
        start.elapsed()
    );
    Ok(())
}

fn at(c: &Callback) -> TestResult<Position> {
    c.selector
        .position
        .ok_or_else(|| "callback position".into())
}

async fn play(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let wid = deps.admitted.world_id;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(wid, "content-1")?;
    let generation = controller.active().ok_or("generation")?;
    let native = generation.native_gameplay().ok_or("native")?;

    let orbs = callbacks();
    let (x, y, floor) = GUARDIAN_NATIVE_POSITION;
    let npc = Position { x, y, floor };
    let player = Position { y: y - 2, ..npc };
    let world = super::questpc8_native_slice::world_with_production_items(
        native,
        &[(x - 4, y - 4, x + 4, y + 4, floor)],
        &[],
        tile(player),
    )?;
    let origin = local(player);
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = super::rust_lottery_fixtures::bundle_action_room(
        activated.qualified_room(),
        &world,
        deps.admitted.world_id,
        &cells,
    )?;
    let bundle_frame = room.frame_binding().digest();
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        bundle_frame,
        room.map_revision_digest(),
        (origin.x, origin.y, origin.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        64,
        pin,
    )
    .map_err(debug)?;
    // This generic bundle view has no qualified native onDeath source room.
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let scouts = surface::activate(&mut runtime)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, origin)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.combat_room = Some(room);

    let premium = super::qengine_endgame_stories_fixtures::current_premium(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.reset_epoch = 1;
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(std::sync::Arc::new(lowered.catalogue().clone()));
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    admitted.item_fence = Some(fence.item_fence());
    deps.bind_lease(fence.item_fence()).await?;
    admitted.runtime_actor = Some(deps.actor);
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(bundle_frame.as_slice()).execute(&h.pool).await?;

    super::world_journey_day::publish(h, wid, owner.reset_epoch).await?;
    let inputs = orbs
        .iter()
        .map(|c| {
            let t = c.item_on_target.as_ref().ok_or("orb tool")?;
            Ok((t.item.as_str(), i64::from(t.count)))
        })
        .collect::<TestResult<Vec<_>>>()?;
    super::item_look_fixtures::seed_main_backpack(h, &inputs).await?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    super::qd_world_fixtures::select_talk_capabilities(
        &owner,
        &mut admitted,
        &[4, 6, 11, 13, 15, 16, 18],
    )?;

    let rules = bindings()?;
    let goals: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/encounters/world-changes/counter-goals.json"
    ))?;
    let goal = |key: &str| -> TestResult<u32> { Ok(serde_json::from_value(goals[key].clone())?) };
    let middle = goal("serpent_middle")?;
    let awake = goal("serpent_final")?;
    let reset = goal("serpent_reset")?;
    let state = || async {
        Ok::<serde_json::Value,Box<dyn std::error::Error>>(sqlx::query_scalar("SELECT state FROM game_world_change_counters WHERE world_id=encode($1,'hex')::uuid AND change_key=$2").bind(wid.as_bytes().as_slice()).bind(CHANGE.key()).fetch_one(&h.pool).await?)
    };
    let at_sea = (origin.x, origin.y, origin.floor);
    let spawn = rules
        .spawn_rules
        .iter()
        .find(|s| s.kind == CHANGE)
        .ok_or("Seacrest spawn")?;
    let hunt = async |range: std::ops::Range<u32>, stage: u8, lane: u8| -> TestResult {
        let day = h.root.world_changes(wid, 1).await?.ok_or("day")?;
        assert_eq!(day.counter_stages[CHANGE.index()], stage);
        let target = rules
            .spawn_projection(&spawn.creature, at_sea, day.counter_stages)
            .flatten()
            .ok_or("phase creature")?;
        let credits = rules.credits(target, at_sea);
        assert_eq!(credits, [(CHANGE, Credit::Kill(lane))]);
        for n in range {
            let mut occurrence = wid.as_bytes().to_vec();
            occurrence.extend_from_slice(deps.admitted.channel_id.as_bytes());
            occurrence.extend_from_slice(&fence.scope_ownership_generation.get().to_be_bytes());
            occurrence.extend_from_slice(&n.to_be_bytes());
            occurrence.extend_from_slice(&1u64.to_be_bytes());
            let event = CreditEvent {
                source_kind: 1,
                occurrence,
                credits: credits.clone(),
                counter_generations: day.counter_generations,
                occurred_at_ms: u64::from(n),
                character: Some(
                    crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                        .map_err(debug)?,
                ),
            };
            let result = h
                .root
                .credit_world_change_event(
                    &authority,
                    &h.node,
                    fence.runtime_scope,
                    fence.scope_ownership_generation,
                    1,
                    event,
                )
                .await?;
            assert!(
                matches!(result, CreditOutcome::Applied { .. }),
                "kill {n}: {result:?}"
            );
        }
        Ok(())
    };
    let dialogue: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/npcs/fire-feathered.json"
    ))?;
    let [actor, guide] = install_positions(
        &owner,
        &admitted,
        [
            dialogue["npc"].as_str().ok_or("Guardian")?,
            "oteryn:npc.guide_jonathan",
        ],
        [npc, Position { x: x + 1, ..npc }],
    )
    .await?;
    let question = "Sea Serpent";
    let asleep = "The Fire-Feathered Serpent is fast asleep.";
    super::classic_quests_fixtures::talk_expecting(
        &mut owner,
        &admitted,
        guide,
        90,
        question,
        oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::NoConversation,
    )
    .await?;
    talk(&mut owner, &admitted, guide, 91, "hi").await?;
    assert_eq!(
        talk(&mut owner, &admitted, guide, 92, question).await?,
        [asleep]
    );
    use crate::foundation::GameSessionId;
    use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
    let hub = owner.states.server_messages.clone();
    let listeners = [
        GameSessionId::decode(&id(77)).map_err(debug)?,
        GameSessionId::decode(&id(78)).map_err(debug)?,
    ];
    for session in listeners {
        assert!(hub.join(session, 1));
    }
    let mut known = Default::default();
    let news = |line: Option<&str>| {
        for session in listeners {
            assert_eq!(
                hub.take(session, 1),
                line.map(|text| ServerMessage::Advance(text.into()))
            );
            assert_eq!(hub.take(session, 1), None);
        }
    };
    owner.observe_counter_news(&mut known).await;
    news(None);
    hunt(1..middle, 1, 0).await?;
    let day = h.root.world_changes(wid, 1).await?.ok_or("day")?;
    surface::project(&mut *deps.runtime.lock().await, &day, &scouts, true)?;
    assert_eq!(state().await?["stage"], 1);
    hunt(middle..middle + 1, 1, 0).await?;
    let day = h.root.world_changes(wid, 1).await?.ok_or("day")?;
    surface::project(&mut *deps.runtime.lock().await, &day, &scouts, false)?;
    owner.observe_counter_news(&mut known).await;
    news(Some(
        "Sleeping beneath the Oramond sea, the Fire-Feathered Serpent twitches and dreams of calling its children back.",
    ));
    owner.observe_counter_news(&mut known).await;
    news(None);
    assert_eq!(state().await?["stage"], 2);
    assert_eq!(
        talk(&mut owner, &admitted, guide, 93, question).await?,
        ["The Fire-Feathered Serpent dreams and the earth is bleeding lava."]
    );
    hunt(middle + 1..awake, 2, 0).await?;
    assert_eq!(state().await?["stage"], 2);
    hunt(awake..awake + 1, 2, 0).await?;
    let day = h.root.world_changes(wid, 1).await?.ok_or("day")?;
    surface::project(&mut *deps.runtime.lock().await, &day, &scouts, false)?;
    owner.observe_counter_news(&mut known).await;
    news(Some(
        "The Fire-Feathered Serpent has awoken! Renegade Quara attack the sunken lands of Oramond!",
    ));
    owner.observe_counter_news(&mut known).await;
    news(None);
    assert_eq!(state().await?["stage"], 3);
    assert_eq!(state().await?["condition"], false);
    assert_eq!(
        talk(&mut owner, &admitted, guide, 94, question).await?,
        [
            "The Fire-Feathered Serpent is awake. Renegade Quara control the sunken regions of Oramond."
        ]
    );
    for c in &orbs {
        assert!(
            owner
                .bundle_map()
                .ok_or("map")?
                .facts
                .create_world_change_callback_item(
                    tile(at(c)?),
                    c.selector.appearance.ok_or("appearance")?
                )
        );
    }

    let topic = dialogue["help"][0].as_str().ok_or("orb topic")?;
    let instructions = dialogue["instructions"].as_str().ok_or("instructions")?;
    let read = || {
        h.root
            .read_character_quest_state(&authority, fence.character_id)
    };
    talk(&mut owner, &admitted, actor, 101, "hi").await?;
    assert_eq!(
        talk(&mut owner, &admitted, actor, 102, topic).await?,
        [instructions]
    );
    assert!(!read().await?.states().contains_key(QUEST));
    let mind = || achievement_count(h, "oteryn:achievement/mind_the_step");
    let charmer = || achievement_count(h, "oteryn:achievement/snake_charmer");
    let mut inventory = carried(h).await?;
    assert_eq!(orbs.len(), 3);
    for c in &orbs {
        use_source(&mut owner, &mut admitted, c, UseDisposition::Rejected).await?;
        assert_eq!(carried(h).await?, inventory);
        assert!(!read().await?.states().contains_key(QUEST));
    }
    assert_eq!(mind().await?, 0);
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    for (i, c) in orbs.iter().enumerate() {
        let tool = c.item_on_target.as_ref().ok_or("tool")?;
        assert_eq!(inventory.get(&tool.item), Some(&1));
        use_source(&mut owner, &mut admitted, c, UseDisposition::Committed).await?;
        assert_eq!(mind().await?, 1);
        if i < 2 {
            inventory.remove(&tool.item);
        }
        assert_eq!(carried(h).await?, inventory);
        let progress = read().await?;
        for (j, key) in tracks().iter().enumerate() {
            assert_eq!(
                progress.tracks().get(*key).copied().unwrap_or_default(),
                i64::from(j <= i)
            );
        }
        assert!(!progress.states().get(QUEST).is_some_and(|s| s.completed));
    }
    use_source(
        &mut owner,
        &mut admitted,
        &orbs[2],
        UseDisposition::Rejected,
    )
    .await?;
    assert_eq!(mind().await?, 1);
    assert_eq!(charmer().await?, 0);
    talk(&mut owner, &admitted, actor, 103, "hi").await?;
    assert_eq!(
        talk(&mut owner, &admitted, actor, 104, "mission").await?,
        [dialogue["complete"].as_str().ok_or("completion")?]
    );
    for key in [
        "oteryn:item.tibia.i16119",
        "oteryn:item.tibia.i16121",
        "oteryn:item.tibia.i16120",
        "oteryn:item.tibia.i3098",
    ] {
        inventory.insert(key.into(), 1);
    }
    assert_eq!(carried(h).await?, inventory);
    assert_eq!(charmer().await?, 1);
    let after = state().await?;
    assert_eq!(after["stage"], 3);
    assert_eq!(after["condition"], true);
    let copy = read().await?;
    for track in tracks() {
        assert_eq!(copy.tracks().get(track), Some(&0));
    }
    assert_eq!(copy.tracks().get(PERSONAL_COMPLETION), Some(&1));
    let journal = load_embedded_quest_log(&lowered)?.content;
    let index = u32::try_from(
        journal
            .active()
            .quests()
            .iter()
            .position(|q| q.key == QUEST)
            .ok_or("journal")?,
    )?;
    let line = journal
        .line(&JournalFacts(&copy), index)
        .ok_or("completed journal")?;
    assert!(line.completed);
    assert_eq!(line.missions.len(), 1);
    assert!(line.missions[0].done);
    assert_eq!(
        talk(&mut owner, &admitted, actor, 105, topic).await?,
        [instructions]
    );
    let completions: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts
         WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 AND completes",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(QUEST)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(completions, 1);
    assert_eq!(charmer().await?, 1);
    assert_eq!(state().await?, after);
    assert_eq!(carried(h).await?, inventory);
    hunt(awake + 1..awake + reset, 3, 1).await?;
    let pending = state().await?;
    assert_eq!(pending["stage"], 3);
    assert_eq!(pending["counts"][1], reset - 1);
    hunt(awake + reset..awake + reset + 1, 3, 1).await?;
    let day = h.root.world_changes(wid, 1).await?.ok_or("day")?;
    surface::project(&mut *deps.runtime.lock().await, &day, &scouts, true)?;
    owner.observe_counter_news(&mut known).await;
    news(Some(
        "The Fire-Feathered Serpent goes back to sleep, beseeched by the blood of the Renegade Quara.",
    ));
    owner.observe_counter_news(&mut known).await;
    news(None);
    talk(&mut owner, &admitted, guide, 106, "hi").await?;
    assert_eq!(
        talk(&mut owner, &admitted, guide, 107, question).await?,
        [asleep]
    );
    let sleeping = state().await?;
    assert_eq!(sleeping["stage"], 1);
    assert_eq!(sleeping["condition"], false);
    assert_eq!(sleeping["counts"], serde_json::json!([0, 0, 0]));
    assert_eq!(
        journal.line(&JournalFacts(&read().await?), index),
        Some(line)
    );
    Ok(())
}
async fn achievement_count(h: &Harness, key: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements WHERE account_id=encode($1,'hex')::uuid AND achievement_key=$2",
    )
    .bind(id(40).as_slice())
    .bind(key)
    .fetch_one(&h.pool)
    .await?)
}
async fn use_source(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    c: &Callback,
    expected: UseDisposition,
) -> TestResult {
    let p = at(c)?;
    use super::item_craft_fixtures::{ExchangeOperands, SelectedTarget, exchange_with_operands};
    owner.clock_origin -= Duration::from_secs(2);
    let tool = c.item_on_target.as_ref().ok_or("orb input")?;
    let mut operands = ExchangeOperands::default();
    let payload = {
        let reference = owner
            .active_generation
            .and_then(|g| g.native_gameplay())
            .and_then(|n| n.item_index())
            .and_then(|i| i.definition_ref("Item", &tool.item, "definition-r1"))
            .ok_or("orb input")?;
        operands.current_source = Some(reference);
        let pos = local(p);
        operands.selected_target = Some(SelectedTarget::OnMap(
            pos.x,
            pos.y,
            pos.floor,
            c.selector.appearance.ok_or("orb")?,
        ));
        // Both handles are replaced from the live inventory and map snapshot.
        encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(NonZeroU64::MIN),
            use_with_map_item: Some(MapUseTarget::Item(NonZeroU64::new(2).ok_or("target")?)),
            use_with: None,
            use_with_position: None,
        })
        .map_err(debug)?
    };
    let (next, outcome, _) = exchange_with_operands(
        owner,
        *admitted,
        admitted.continuity.next_command_id,
        &payload,
        operands,
    )
    .await
    .map_err(|e| format!("{}: {e}", c.key))?;
    *admitted = next;
    assert_eq!(outcome, expected, "{}", c.key);
    Ok(())
}
type Inventory = BTreeMap<String, i64>;
async fn carried(h: &Harness) -> TestResult<Inventory> {
    let rows:Vec<(String,i64)>=sqlx::query_as("SELECT i.definition_production_key,sum(i.quantity)::bigint
        FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c
        JOIN game_item_instances i ON i.item_instance_id=c.item AND i.lifecycle=1 GROUP BY i.definition_production_key")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).fetch_all(&h.pool).await?;
    Ok(rows.into_iter().collect())
}
struct JournalFacts<'a>(&'a crate::durability::quest_state::QuestStateCopy);

impl QuestLogFacts for JournalFacts<'_> {
    fn track_value(&self, track: &str) -> Option<i64> {
        self.0.tracks().get(track).copied()
    }

    fn quest_state(&self, quest: &str) -> Option<QuestLogState<'_>> {
        let state = self.0.states().get(quest)?;
        Some(QuestLogState {
            pinned_content_revision: &state.pinned_content_revision,
            completed: state.completed,
        })
    }
}
