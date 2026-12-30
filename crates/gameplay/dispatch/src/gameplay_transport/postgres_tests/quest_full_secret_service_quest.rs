//! Chester through opening the TBI parcel. Prepare Premium, level, funds, travel, fire bug
//! and crowbar. Use the scheduled knight location and supply lethal damage after targeting.
//! The original package journey's admission and combat helpers are private to that case.
use super::fixture::{Harness, debug, id, run};
use super::quest_world_callbacks_fixtures::{input_item, local, wire};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::map::{
    overlay::TilePos,
    view::{EntrySource, MapFacts, compose_tile},
};
use oteryn_gameplay_quests::quest::authored_bindings::{BoundQuest, Trigger};
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, decode_use_result,
    encode_item_use_intent, encode_use_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::sync::Arc;

const PHASE: &str = "oteryn:quest-progress/secret-service/tbi-phase";
fn npc_position(name: &str) -> TestResult<Position> {
    let placements: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/world/npc-placements/placements-00000-00055.json"
    ))?;
    let npc = placements["records"]
        .as_array()
        .ok_or("NPC placements")?
        .iter()
        .map(|r| &r["declaration"])
        .find(|r| r["npc"] == name)
        .ok_or("NPC position")?;
    let mut at: Position = serde_json::from_value(npc["cell"].clone())?;
    at.floor = -at.floor;
    Ok(at)
}

fn mission_doors(quest: &str) -> TestResult<std::collections::BTreeMap<String, Position>> {
    let definitions: serde_json::Value = serde_json::from_slice(&std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../content/quests/definitions/quests-00100-00199.json"),
    )?)?;
    let row = definitions["records"]
        .as_array()
        .ok_or("quest records")?
        .iter()
        .map(|r| &r["definition"])
        .find(|r| r["identity"]["key"] == quest)
        .ok_or("TBI gates")?;
    let mut doors = std::collections::BTreeMap::new();
    for gate in row["source_data"]["gates"]
        .as_array()
        .ok_or("mission gates")?
    {
        let name = gate["condition"]["progress"]
            .as_str()
            .ok_or("mission track")?
            .rsplit('/')
            .next()
            .ok_or("mission")?;
        let cell = &gate["placements"][0]["position"];
        doors.insert(
            name.to_owned(),
            Position {
                x: serde_json::from_value(cell["x"].clone())?,
                y: serde_json::from_value(cell["y"].clone())?,
                floor: -serde_json::from_value::<i8>(cell["z"].clone())?,
            },
        );
    }
    Ok(doors)
}

fn quest_key() -> TestResult<String> {
    let document: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/authored-bindings/secret-service-tbi.json"
    ))?;
    Ok(document["quests"][0]["quest"]
        .as_str()
        .ok_or("TBI quest key")?
        .to_owned())
}

#[test]
fn chester_to_whacking_driller() -> TestResult {
    run_journey(false)
}

#[test]
fn chester_accepts_traded_beard_without_kill() -> TestResult {
    run_journey(true)
}

fn run_journey(traded: bool) -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    assert!(!admin.is_empty());
    let started = std::time::Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run("secret-service-tbi", move || {
        run(async move |admin| {
            let h = Harness::create_with_admission_seed(admin, "chester_to_driller", true, false)
                .await?;
            let result = journey(&h, traded).await;
            let cleanup = h.cleanup().await;
            result.and(cleanup)
        })
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED chester_to_whacking_driller {:?}",
        started.elapsed()
    );
    Ok(())
}

async fn journey(h: &Harness, traded: bool) -> TestResult {
    let initial = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    let catalogue = Arc::new(initial.catalogue().clone());
    let key = quest_key()?;
    let binding = catalogue
        .authored_bindings()
        .and_then(|bindings| bindings.quests.iter().find(|quest| quest.quest == key));
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, active) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active content generation")?;
    let world = world(
        generation
            .native_gameplay()
            .ok_or("native item catalogue")?,
    )?;
    let entry = world.start();
    let start = Position {
        x: entry.x,
        y: entry.y,
        floor: entry.floor,
    };
    let spawns = world.boss_spawns();
    let (_, _, at, respawn) = spawns
        .iter()
        .find(|(_, species, _, _)| species == "oteryn:creature.black_knight")
        .ok_or("scheduled Black Knight spawn")?;
    assert_eq!(*at, (32874, 31946, 11));
    assert_eq!(
        *respawn,
        crate::content::BossPolicy::Respawn {
            min_s: 80,
            max_s: 80
        },
    );
    let cells = world
        .movement_cells(active.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        active.activation_sequence(),
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        active.frame_binding().digest(),
        world.map_revision_digest(),
        (i32::from(start.x), i32::from(start.y), 6),
    );
    let mut deps = Dependencies::with_content_and_capacity(
        pin,
        crate::content::qualify_native_entry_room(world_id).map_err(debug)?,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        64,
    )?;
    let room = active
        .qualified_room()
        .bundle_view(
            cells.clone(),
            active.frame_binding().digest(),
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: i32::from(start.x),
                y: i32::from(start.y),
                floor: 6,
            },
        )
        .ok_or("qualified TBI World room")?;
    deps.combat_room = Some(room);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::clone(&catalogue));
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(
            oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&initial)?.content,
        )
        .ok_or("TBI log bounds")?,
    );
    let (consumer, clock, activation, _) =
        crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium =
        crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(h.root.clone()),
        );
    owner.premium_coordinator = Some(&premium);
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[
                3,
                4,
                6,
                11,
                12,
                13,
                14,
                15,
                16,
                17,
                18,
                117,
                oteryn_protocol_oteryn::boss_rewards::CAPABILITY_BOSS_REWARDS_V1,
            ],
        )
        .ok_or("TBI journey capabilities")?;
    position(&owner, &admitted, start).await?;
    deps.initialize(&owner).await;
    deps.bind_current_lease(&owner).await?;
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        h,
        &owner,
        admitted.game_session_id,
    )
    .await?;
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_premium(id(40), admitted.game_session_id);
    owner.admit_quest_session(&admitted).await;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("TBI quest fence")?
        .item_fence();
    admitted.item_fence = Some(fence);
    // `initialize` seeds live level 8; Character Entry publishes the durable level.
    let level = h
        .root
        .read_character_progression(&authority, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("TBI progression")?
        .level;
    {
        let actor = admitted.runtime_actor.ok_or("TBI actor")?;
        let runtime = owner.runtime.lock().await;
        owner
            .states
            .spell_states
            .lock()
            .await
            .get_mut(&runtime, actor, admitted.game_session_id)
            .ok_or("TBI live state")?
            .facts
            .level = level;
    }
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(active.frame_binding().digest().as_slice()).execute(&h.pool).await?;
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
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence,
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(
                generation
                    .native_gameplay()
                    .ok_or("native item catalogue")?,
            ),
            &crate::durability::starter_grant::StarterTemplate::main(),
        )
        .await
        .map_err(debug)?;
    for (n, item) in [(1, 5467), (2, 3304)] {
        input_item(
            &owner,
            fence,
            &Offering {
                position: start,
                item: item_key(item),
                count: 1,
            },
            n,
            true,
        )
        .await?;
    }
    let [chester, elathriel] = super::classic_quests_fixtures::install_positions(
        &owner,
        &admitted,
        ["oteryn:npc.chester_kahs", "oteryn:npc.elathriel"],
        [
            npc_position("oteryn:npc.chester_kahs")?,
            npc_position("oteryn:npc.elathriel")?,
        ],
    )
    .await?;
    assert_phase(h, 0).await?;
    let binding = binding.ok_or("Chester cannot recruit: missing production TBI binding")?;
    let report = crate::content::world_reward_claims::bind_embedded_reward_claims(
        world.base().as_ref(),
        &|_| true,
    )?;
    let mut loot = Vec::new();
    for (suffix, appearance) in [
        ("lottery_ticket", 2469),
        ("poem_scroll", 2472),
        ("intelligence_reports", 4240),
    ] {
        let key = format!("oteryn:reward-claim.quest.u8_1.secret_service.{suffix}");
        let claim = report
            .served
            .iter()
            .find(|claim| claim.key.as_str() == key)
            .ok_or("TBI claim")?;
        let [placement] = claim.placements.as_slice() else {
            return Err("expected one TBI chest".into());
        };
        let cell = &placement.cell;
        loot.push((
            Position {
                x: cell.x,
                y: cell.y,
                floor: cell.floor,
            },
            appearance,
        ));
    }
    exercise(
        &mut owner,
        &mut admitted,
        binding,
        [chester, elathriel],
        start,
        h,
        &loot,
        traded,
    )
    .await
}

async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    binding: &BoundQuest,
    [chester, elathriel]: [EntityRef; 2],
    start: Position,
    h: &Harness,
    loot: &[(Position, u16)],
    traded: bool,
) -> TestResult {
    let doors = mission_doors(&binding.quest)?;
    let open = |mission: &str| doors.get(mission).copied().ok_or("mission door");
    use super::classic_quest_native_fixtures::{use_carried_key, use_object};
    let mut held = [1, 1, 0, 0, 0, 0, 0, 0, 0, 0];
    let mut phase = 0;
    let mut offer = None;
    let mut terminal = None;
    let mut replacement = None;
    let expected = [
        "join-offer",
        "s1",
        "thais-briefing",
        "oteryn:quest-callback/secret-service-tbi-s2-miss",
        "oteryn:quest-callback/secret-service-tbi-s2-lost",
        "oteryn:quest-callback/secret-service-tbi-s2-burst",
        "s2",
        "thais-report-offer",
        "thais-report",
        "green-claw-briefing",
        "s3",
        "green-claw-report-offer",
        "green-claw-report",
        "port-hope-briefing",
        "s4",
        "port-hope-report-offer",
        "port-hope-report",
        "hellgate-briefing",
        "s5",
        "hellgate-report-offer",
        "hellgate-report",
        "coldfinger-briefing",
        "s6",
        "coldfinger-report-offer",
        "coldfinger-report",
        "weakest-spot-briefing",
        "weakest-spot-disguise",
        "s7",
        "weakest-spot-report-offer",
        "weakest-spot-report",
        "s8",
        "licence-briefing",
        "technomancer-lever",
        "technomancer",
        "s9-offer",
        "s9",
    ];
    assert!(binding.stages.iter().map(|s| s.key.as_str()).eq(expected));
    for stage in &binding.stages {
        eprintln!("TBI phase {phase}: {}", stage.key);
        match &stage.trigger {
            Trigger::NpcDialogue {
                callback,
                alternatives,
            } => {
                if stage.key == "weakest-spot-briefing" {
                    replacement = alternatives
                        .iter()
                        .find(|row| row.key.ends_with("-replacement-expired"));
                }
                if callback.next_topic != 0 {
                    offer = Some(callback.keywords[0].as_str());
                    continue;
                }
                position(owner, admitted, start).await?;
                let words: Vec<&str> = std::iter::once("hi")
                    .chain(offer.take())
                    .chain(std::iter::once(callback.keywords[0].as_str()))
                    .collect();
                if stage.key == "s1" {
                    let (refused, _, _) = super::qengine_rewards_fixtures::wire_conversation(
                        owner,
                        admitted,
                        chester,
                        callback,
                        false,
                        vec!["hi", "mission"],
                    )
                    .await?;
                    assert_eq!(refused, NpcIntentDisposition::Rejected);
                    assert_progress(owner, admitted, h, 0, &held).await?;
                }
                let (outcome, _, _) = super::qengine_rewards_fixtures::wire_conversation(
                    owner, admitted, chester, callback, false, words,
                )
                .await?;
                assert_eq!(outcome, NpcIntentDisposition::Ok, "{}", stage.key);
                if stage.key == "s1" {
                    let joined: i64 = sqlx::query_scalar("SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/secret_agent'").fetch_one(&h.pool).await?;
                    assert_eq!(joined, 1);
                }
                for amount in &callback.take {
                    change(&mut held, &amount.item, -i64::from(amount.count))?;
                }
                if let Some(reward) = &callback.give {
                    change(&mut held, &reward.item, i64::from(reward.count))?;
                }
                phase += if traded && stage.completes { 2 } else { 1 };
                if stage.completes {
                    terminal = Some(callback);
                }
            }
            Trigger::MapUse { .. } if traded && stage.key == "technomancer-lever" => {
                // Bert's customer goes directly to Chester. A missing beard cannot finish.
                position(owner, admitted, start).await?;
                let Some(Trigger::NpcDialogue { callback, .. }) =
                    binding.stages.last().map(|s| &s.trigger)
                else {
                    return Err("hand-in".into());
                };
                super::qengine_rewards_fixtures::wire_conversation_with_prefix_refusal(
                    owner,
                    admitted,
                    chester,
                    callback,
                    false,
                    vec!["hi", "mission", "yes"],
                    Some(1),
                )
                .await?;
                assert_progress(owner, admitted, h, 22, &held).await?;
            }
            Trigger::MapUse { callback } => {
                if stage.key == "technomancer-lever" {
                    let gate = open("mission07")?;
                    position(owner, admitted, adjacent(owner, gate)?).await?;
                    assert_eq!(
                        use_object(owner, admitted, gate, 1).await?,
                        UseDisposition::Committed,
                        "Kazordoon gate"
                    );
                }
                let at = callback.selector.position.ok_or("TBI map position")?;
                position(owner, admitted, adjacent(owner, at)?).await?;
                if let Some(tool) = &callback.item_on_target {
                    let object = target(
                        owner,
                        at,
                        callback.selector.appearance.ok_or("tool target")?,
                    )?;
                    if stage.key == "s7" {
                        // The first kit expired. Refuse the cask before charging for a fresh kit.
                        owner.clock_origin -= std::time::Duration::from_secs(20);
                        item_outcome(
                            owner,
                            admitted,
                            &tool.item,
                            Some(object.clone()),
                            UseDisposition::Rejected,
                        )
                        .await?;
                        assert_progress(owner, admitted, h, phase, &held).await?;
                        position(owner, admitted, start).await?;
                        use super::item_forge_fusion_fixtures::fixture::bank;
                        let before = bank(h).await?;
                        let (result, _, _) = super::qengine_rewards_fixtures::wire_conversation(
                            owner,
                            admitted,
                            chester,
                            replacement.ok_or("expired disguise replacement")?,
                            false,
                            vec!["hi", "disguise", "yes"],
                        )
                        .await?;
                        assert_eq!(result, NpcIntentDisposition::Ok);
                        assert_eq!(bank(h).await?, before - 1000);
                        held[6] = 1;
                        assert_progress(owner, admitted, h, 17, &held).await?;
                        position(owner, admitted, adjacent(owner, at)?).await?;
                        use_item(owner, admitted, &item_key(397), None).await?;
                        held[6] = 0;
                        assert_progress(owner, admitted, h, phase, &held).await?;
                    }
                    if let Some(band) = callback.effects.chance_band {
                        owner
                            .states
                            .quest_callbacks
                            .fixture_outcome_roll
                            .store(band.from, std::sync::atomic::Ordering::Relaxed);
                        if stage.key != "s2" {
                            let before = health(owner, admitted).await?;
                            use_item(owner, admitted, &tool.item, Some(object.clone())).await?;
                            assert_eq!(
                                health(owner, admitted).await?,
                                before - if band.from == 1 { 5 } else { 0 }
                            );
                            if band.from <= 2 {
                                held[0] = 0;
                            }
                            assert_progress(owner, admitted, h, phase, &held).await?;
                            self::target(
                                owner,
                                at,
                                callback.selector.appearance.ok_or("unlit yard")?,
                            )?;
                            if held[0] == 0 {
                                input_item(
                                    owner,
                                    owner
                                        .current_quest_fence(admitted.game_session_id)
                                        .await
                                        .map_err(debug)?
                                        .ok_or("item fence")?
                                        .item_fence(),
                                    &Offering {
                                        position: at,
                                        item: tool.item.clone(),
                                        count: 1,
                                    },
                                    50 + u64::from(band.from),
                                    true,
                                )
                                .await?;
                                held[0] = 1;
                            }
                            continue;
                        }
                    }
                    use_item(owner, admitted, &tool.item, Some(object)).await?;
                    if stage.key == "s2" {
                        assert_eq!(callback.effects.reset_after_ms, Some(420_000));
                        let map = owner.bundle_map().ok_or("shipyard")?;
                        let due = map
                            .facts
                            .next_movement_decay_time()
                            .ok_or("shipyard fire")?;
                        assert_eq!(map.facts.expire_movement_items(due - 1), 0);
                        target(owner, at, 2118)?;
                        assert_eq!(map.facts.expire_movement_items(due), 1);
                        target(owner, at, callback.selector.appearance.ok_or("shipyard")?)?;
                    }
                    if stage.key == "s7" {
                        let runtime = owner.runtime.lock().await;
                        assert_eq!(
                            runtime
                                .visible_entities()
                                .creatures
                                .into_iter()
                                .filter(|c| runtime.matches_live_creature_identity(
                                    c.actor,
                                    b"oteryn:creature.barbarian_skullhunter"
                                ))
                                .count(),
                            2
                        );
                    }
                    if !tool.reusable {
                        change(&mut held, &tool.item, -1)?;
                    }
                    phase += 1;
                } else {
                    let [resting, active] = callback.lever.ok_or("TBI lever appearances")?;
                    for appearance in [resting, active, resting, active] {
                        let lever = target(owner, at, appearance)?;
                        confirmed_use(owner, admitted, encode_use_intent(&lever).map_err(debug)?)
                            .await?;
                    }
                    target(owner, at, resting)?;
                    let queue = owner.states.attack.lock().await.kills().clone();
                    let runtime = owner.runtime.lock().await;
                    let bosses: Vec<_> = runtime
                        .visible_entities()
                        .creatures
                        .into_iter()
                        .filter(|c| {
                            runtime.matches_live_creature_identity(
                                c.actor,
                                b"oteryn:creature.mad_technomancer",
                            )
                        })
                        .collect();
                    assert_eq!(bosses.len(), 1);
                    let boss = bosses[0].actor;
                    let outside = crate::foundation::RewardDamageShare {
                        character: crate::foundation::CharacterId::decode(&id(69))
                            .map_err(debug)?,
                        total: 100,
                        summon: 0,
                        session: Some(
                            crate::foundation::GameSessionId::decode(&id(70)).map_err(debug)?,
                        ),
                        lease_generation: Some(1),
                        last_damage_at_ms: Some(100),
                    };
                    let participants = queue
                        .freeze_boss_participation(boss, &[outside])
                        .ok_or("lever census")?;
                    assert_eq!(participants.len(), 1);
                    assert_eq!(participants[0].session, admitted.game_session_id);
                    assert_eq!(participants[0].contribution.damage_dealt, 0);
                }
            }
            Trigger::CarriedUse { callback } => {
                let cask = binding
                    .stages
                    .iter()
                    .find_map(|s| match &s.trigger {
                        Trigger::MapUse { callback } if s.key == "s7" => callback.selector.position,
                        _ => None,
                    })
                    .ok_or("Svargrond cellar")?;
                position(owner, admitted, adjacent(owner, cask)?).await?;
                use_item(
                    owner,
                    admitted,
                    callback.carried_item.as_deref().ok_or("disguise")?,
                    None,
                )
                .await?;
                change(&mut held, &item_key(397), -1)?;
                phase += 1;
            }
            Trigger::Collect { .. } => {
                // Pick up key 5010 and use it at the villa before the mission door.
                use super::classic_quest_native_fixtures::p;
                let key = p(32800, 31959, 7);
                position(owner, admitted, adjacent(owner, key)?).await?;
                assert_eq!(
                    use_object(owner, admitted, key, 1).await?,
                    UseDisposition::Committed,
                    "villa key"
                );
                let lock = p(32824, 31969, 8);
                position(owner, admitted, adjacent(owner, lock)?).await?;
                use_carried_key(owner, admitted, h, lock, 5010).await?;
                position(owner, admitted, p(32874, 31975, 12)).await?;
                assert_eq!(
                    use_object(owner, admitted, p(32874, 31974, 12), 1).await?,
                    UseDisposition::Committed,
                    "level gate"
                );
                portal(
                    owner,
                    admitted,
                    p(32874, 31942, 12),
                    oteryn_protocol_oteryn::world_spatial::StepDirection::North,
                    p(32874, 31948, 11),
                )
                .await?;
                let door = open("tbimission02")?;
                position(owner, admitted, adjacent(owner, door)?).await?;
                let payload = encode_use_intent(&target(owner, door, 5104)?).map_err(debug)?;
                confirmed_use(owner, admitted, payload).await?;
                chest(owner, admitted, loot[0]).await?;
                change(&mut held, &item_key(5956), 1)?;
                phase += 1;
            }
            Trigger::StepIn { callback } => {
                let at = callback
                    .selector
                    .position
                    .ok_or("reconnaissance position")?;
                if stage.key == "s4" {
                    let gate = open("tbimission03")?;
                    position(owner, admitted, adjacent(owner, gate)?).await?;
                    assert_eq!(
                        use_object(owner, admitted, gate, 1).await?,
                        UseDisposition::Committed,
                        "Port Hope gate"
                    );
                } else {
                    use super::classic_quest_native_fixtures::p;
                    use super::classic_quests_fixtures::talk;
                    use super::item_forge_fusion_fixtures::fixture::{bank, seed_bank};
                    assert_eq!(open("tbimission04")?, at);
                    position(
                        owner,
                        admitted,
                        adjacent(owner, npc_position("oteryn:npc.elathriel")?)?,
                    )
                    .await?;
                    sqlx::query("INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT DO NOTHING").execute(&h.pool).await?;
                    seed_bank(h).await?;
                    let before = bank(h).await?;
                    for (id, word) in [(1001, "hi"), (1002, "key"), (1003, "yes please")] {
                        talk(owner, admitted, elathriel, id, word).await?;
                    }
                    assert_eq!(bank(h).await?, before - 5000);
                    for lock in [p(32676, 31671, 10), p(32675, 31649, 10)] {
                        position(owner, admitted, adjacent(owner, lock)?).await?;
                        use_carried_key(owner, admitted, h, lock, 3012).await?;
                    }
                    portal(
                        owner,
                        admitted,
                        p(32676, 31646, 10),
                        oteryn_protocol_oteryn::world_spatial::StepDirection::West,
                        p(32725, 31589, 12),
                    )
                    .await?;
                }
                step_to(owner, admitted, at, stage.key == "s5").await?;
                if stage.key == "s4" {
                    let runtime = owner.runtime.lock().await;
                    assert_eq!(
                        runtime
                            .visible_entities()
                            .creatures
                            .into_iter()
                            .filter(|c| runtime.matches_live_creature_identity(
                                c.actor,
                                b"oteryn:creature.pirate_buccaneer"
                            ))
                            .count(),
                        2
                    );
                }
                phase += 1;
                assert_progress(owner, admitted, h, phase, &held).await?;
                let (chest_index, item) = if stage.key == "s4" {
                    (1, 5952)
                } else {
                    (2, 348)
                };
                chest(owner, admitted, loot[chest_index]).await?;
                change(&mut held, &item_key(item), 1)?;
            }
            Trigger::Kill { .. } if traded && stage.key == "technomancer" => {
                // Supply the transferable trade input, without any kill or participation receipt.
                input_item(
                    owner,
                    owner
                        .current_quest_fence(admitted.game_session_id)
                        .await
                        .map_err(debug)?
                        .ok_or("trade fence")?
                        .item_fence(),
                    &Offering {
                        position: start,
                        item: item_key(396),
                        count: 1,
                    },
                    77,
                    true,
                )
                .await?;
                change(&mut held, &item_key(396), 1)?;
            }
            Trigger::Kill { counter } => {
                let (x, y, floor) = if stage.key == "s8" {
                    (32873, 31946, -11)
                } else {
                    (32570, 31859, -14)
                };
                position(owner, admitted, Position { x, y, floor }).await?;
                kill(owner, admitted, &counter.creature).await?;
                phase += 1;
                assert_progress(owner, admitted, h, phase, &held).await?;
                if stage.key == "technomancer" {
                    loot_beard(owner, admitted, h).await?;
                    change(&mut held, &item_key(396), 1)?;
                }
            }
            _ => return Err(format!("unexpected TBI stage {}", stage.key).into()),
        }
        assert_progress(owner, admitted, h, phase, &held).await?;
    }
    assert_eq!(phase, 24);
    assert_eq!(held, [1, 1, 0, 0, 0, 0, 0, 0, 1, 0]);
    let terminal = terminal.ok_or("terminal Chester hand-in")?;
    // Every wire_conversation replays its last command. This new connection
    // offers a fresh command after the reward has already been committed.
    let (reply, _, _) = super::qengine_rewards_fixtures::wire_conversation_with_prefix_refusal(
        owner,
        admitted,
        chester,
        terminal,
        false,
        vec!["hi", "mission", "yes"],
        Some(1),
    )
    .await?;
    // With no pending hand-in, a confirmation is ordinary NPC speech.
    assert_eq!(reply, NpcIntentDisposition::Ok);
    assert_progress(owner, admitted, h, phase, &held).await?;
    let completions: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes",
    )
    .bind(quest_key()?)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(completions, 1);
    let title: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/top_tbi_agent'",
    ).fetch_one(&h.pool).await?;
    assert_eq!(title, 1);
    use_item(owner, admitted, &item_key(897), None).await?;
    assert_progress(owner, admitted, h, phase, &[1, 1, 0, 0, 0, 0, 0, 0, 0, 1]).await?;
    use oteryn_protocol_oteryn::quest_log::{
        QuestLogQuery, QuestLogView, decode_quest_log, encode_quest_log_query,
    };
    let query = encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?;
    let log = decode_quest_log(&command(owner, admitted, 22, query).await?).map_err(debug)?;
    let Some(QuestLogView::List(entries)) = log.view else {
        return Err("TBI quest list unavailable".into());
    };
    let journal = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    let journal = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&journal)?;
    let quest_index = u32::try_from(
        journal
            .content
            .active()
            .quests()
            .iter()
            .position(|quest| quest.key == binding.quest)
            .ok_or("TBI journal index")?,
    )?;
    assert!(
        entries
            .iter()
            .any(|entry| entry.quest_index == quest_index && entry.completed)
    );
    Ok(())
}

fn item_key(item: u16) -> String {
    format!("oteryn:item.tibia.i{item}")
}

const ITEMS: [u16; 10] = [5467, 3304, 5956, 5952, 348, 349, 397, 396, 897, 9598];

fn change(held: &mut [i64; 10], key: &str, delta: i64) -> TestResult {
    let index = ITEMS
        .iter()
        .position(|item| item_key(*item) == key)
        .ok_or("unexpected TBI item")?;
    held[index] += delta;
    Ok(())
}

async fn assert_phase(h: &Harness, expected: i64) -> TestResult {
    let phase: Option<i64> = sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks WHERE quest_key=$1 AND track_key=$2",
    )
    .bind(quest_key()?)
    .bind(PHASE)
    .fetch_optional(&h.pool)
    .await?;
    assert_eq!(phase.unwrap_or_default(), expected);
    Ok(())
}

async fn assert_progress(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    phase: i64,
    expected: &[i64; 10],
) -> TestResult {
    assert_phase(h, phase).await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("current inventory fence")?
        .item_fence();
    let inventory = h
        .root
        .read_item_use_inventory(owner.character, &h.node, fence)
        .await
        .map_err(debug)?;
    let mut actual = [0; 10];
    for entry in inventory
        .backpack
        .iter()
        .flat_map(|bag| &bag.entries)
        .chain(inventory.nested.iter().map(|(_, entry)| entry))
    {
        if let Some(index) = ITEMS
            .iter()
            .position(|item| item_key(*item) == entry.item.definition.production_key)
        {
            actual[index] += i64::from(entry.item.quantity);
        }
    }
    assert_eq!(&actual, expected, "TBI custody after phase {phase}");
    Ok(())
}

async fn command(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    kind: u32,
    payload: Vec<u8>,
) -> TestResult<Vec<u8>> {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("pacing clock")?;
    let next = admitted.continuity.next_command_id;
    wire(owner, admitted, next, kind, payload).await
}

async fn confirmed_use(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    payload: Vec<u8>,
) -> TestResult {
    assert_eq!(
        decode_use_result(&command(owner, admitted, 2, payload).await?).map_err(debug)?,
        UseDisposition::Committed
    );
    Ok(())
}

async fn use_item(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    item: &str,
    target: Option<WorldObjectTarget>,
) -> TestResult {
    item_outcome(owner, admitted, item, target, UseDisposition::Committed).await
}
async fn item_outcome(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    item: &str,
    target: Option<WorldObjectTarget>,
    expected: UseDisposition,
) -> TestResult {
    let definition = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", item, "definition-r1"))
        .ok_or("qualified TBI item")?;
    let bare = target.is_none();
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(definition),
        use_with: None,
        use_with_map_item: target.map(MapUseTarget::Object),
        use_with_position: None,
    })
    .map_err(debug)?;
    if bare {
        // Bare USE needs the item's live inventory handle.
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(2))
            .ok_or("pacing clock")?;
        let (next, outcome, _) = super::item_craft_fixtures::exchange(
            owner,
            *admitted,
            admitted.continuity.next_command_id,
            &payload,
            Some(definition),
        )
        .await?;
        *admitted = next;
        assert_eq!(outcome, expected, "{item}");
        return Ok(());
    }
    assert_eq!(
        decode_use_result(&command(owner, admitted, 2, payload).await?).map_err(debug)?,
        expected,
        "{item}"
    );
    Ok(())
}

async fn chest(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    (at, appearance): (Position, u16),
) -> TestResult {
    position(owner, admitted, adjacent(owner, at)?).await?;
    let payload = encode_use_intent(&target(owner, at, appearance)?).map_err(debug)?;
    confirmed_use(owner, admitted, payload).await
}

async fn position(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    at: Position,
) -> TestResult {
    let mut runtime = owner.runtime.lock().await;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let Ok(expected) = runtime.read_actor_position(actor) else {
        runtime
            .initialize_pinned_test_position(actor, local(at))
            .map_err(debug)?;
        return Ok(());
    };
    if expected.position() != local(at) {
        // Fixture travel positions isolate the mission interactions from cross-map travel.
        let map = owner.bundle_map().ok_or("TBI map")?;
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let proof = crate::map::floor::prepare_quest_callback_teleport(
            &runtime,
            owner.movement_cells(),
            actor,
            admitted.game_session_id,
            expected,
            local(at),
            false,
            &closed,
        )
        .map_err(debug)?;
        runtime
            .commit_quest_relocation(vec![proof], || true)
            .map_err(debug)?;
    }
    Ok(())
}

fn adjacent(owner: &ComposedFreshAdmission<'_, '_, '_>, target: Position) -> TestResult<Position> {
    let map = owner.bundle_map().ok_or("TBI map")?;
    for (x, y) in [
        (target.x - 1, target.y),
        (target.x, target.y - 1),
        (target.x + 1, target.y),
        (target.x, target.y + 1),
    ] {
        let cells = owner.movement_cells();
        let cell = crate::content::LogicalCell {
            x: i32::from(x),
            y: i32::from(y),
            z: -i32::from(target.floor),
        };
        if cells.index().lookup(cells.scope(), cell) == Ok(crate::content::CollisionClass::Walkable)
            && !map.facts.quest_callback_blocked(
                map.overlay.base(),
                TilePos {
                    x,
                    y,
                    floor: target.floor,
                },
                false,
            )
        {
            return Ok(Position { x, y, ..target });
        }
    }
    Err(format!("no adjacent source ground at {target:?}").into())
}

fn target(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    at: Position,
    appearance: u16,
) -> TestResult<WorldObjectTarget> {
    let map = owner.bundle_map().ok_or("TBI map")?;
    let tile = TilePos {
        x: at.x,
        y: at.y,
        floor: at.floor,
    };
    let entries = compose_tile(&map.overlay, &map.facts.pinned(), tile)
        .map_err(debug)?
        .ok_or("TBI source tile")?
        .entries;
    let key = entries
        .into_iter()
        .find_map(|entry| match entry.source {
            EntrySource::Base { placement_key, .. } if entry.facts.appearance_id == appearance => {
                Some(placement_key)
            }
            _ => None,
        })
        .ok_or("TBI source object")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
}

async fn portal(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    from: Position,
    direction: oteryn_protocol_oteryn::world_spatial::StepDirection,
    to: Position,
) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial::{
        StepDisposition, decode_step_result, encode_step_intent,
    };
    position(owner, admitted, from).await?;
    let reply = command(owner, admitted, 1, encode_step_intent(direction)).await?;
    assert_eq!(
        decode_step_result(&reply).map_err(debug)?,
        StepDisposition::Moved
    );
    let here = owner
        .runtime
        .lock()
        .await
        .read_actor_position(admitted.runtime_actor.ok_or("actor")?)
        .map_err(debug)?;
    assert_eq!(here.position(), local(to));
    Ok(())
}

async fn step_to(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    at: Position,
    sealed: bool,
) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial::{
        StepDirection, StepDisposition, decode_step_result, encode_step_intent,
    };
    let from = adjacent(owner, at)?;
    let direction = match (
        i32::from(at.x) - i32::from(from.x),
        i32::from(at.y) - i32::from(from.y),
    ) {
        (1, 0) => StepDirection::East,
        (-1, 0) => StepDirection::West,
        (0, 1) => StepDirection::South,
        (0, -1) => StepDirection::North,
        _ => return Err("invalid recon approach".into()),
    };
    position(owner, admitted, from).await?;
    if sealed {
        // The Hellgate door guards the reconnaissance STEP trigger.
        let payload = encode_use_intent(&target(owner, at, 5131)?).map_err(debug)?;
        confirmed_use(owner, admitted, payload).await?;
        position(owner, admitted, from).await?;
    }
    let reply = command(owner, admitted, 1, encode_step_intent(direction)).await?;
    assert_eq!(
        decode_step_result(&reply).map_err(debug)?,
        StepDisposition::Moved
    );
    Ok(())
}

fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    use oteryn_world_bundle::bundle;
    use oteryn_world_bundle_compiler::{compile, project, source};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let regions = [
        (126, 125),
        (128, 125),
        (128, 124),
        (127, 127),
        (127, 123), // Elathriel and both key 3012 doors
        (128, 123),
        (125, 122),
        (125, 121),
        (127, 124),
        (125, 126), // Thais reward chest
    ];
    let project = source::project_regions(&root, &regions)?;
    let (registry, palette) = source::registry(&root, &project)?;
    let identity: bundle::Identity = serde_json::from_slice(&std::fs::read(
        root.join("content/world/pins/oteryn.identity.json"),
    )?)?;
    let compiled = compile::compile(
        &compile::Input {
            regions: &project.regions,
            palette: &palette,
            identity: identity.clone(),
            world: source::world_extent(&root)?,
            build_class: bundle::BuildClass::NonProduction,
            draft_areas: project::draft_areas(&project.index)?,
            families: &project.families,
        },
        &registry,
    )?;
    let pins = crate::map::BundlePins {
        digest: compiled.digest,
        project_format_version: identity.project_format_version,
        world_schema_version: identity.world_schema_version,
        content_revision: identity.content_revision,
        production: false,
    };
    let chester = npc_position("oteryn:npc.chester_kahs")?;
    let visited = bundle::visit(&compiled.bytes, |_, _| Ok(()))?;
    assert!(visited.npcs.npcs.iter().any(|npc| {
        npc.key == "oteryn:npc.chester_kahs"
            && npc.placements.iter().any(|placement| {
                (placement.x, placement.y, placement.floor) == (chester.x, chester.y, chester.floor)
            })
    }));
    let base = crate::map::load(&compiled.bytes, &pins).map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
    let map_revision = crate::map::overlay::map_revision(&base);
    for (x, y) in [
        (chester.x - 1, chester.y),
        (chester.x + 1, chester.y),
        (chester.x, chester.y + 1),
        (chester.x, chester.y - 1),
    ] {
        let start = TilePos {
            x,
            y,
            floor: chester.floor,
        };
        match crate::map::boot::boot(
            &compiled.bytes,
            &crate::map::boot::BootPins {
                map_revision: map_revision.clone(),
                bundle: pins.clone(),
                start,
            },
            world,
            channel,
            |key| crate::map::boot::native_item_definition(Some(native), key),
        ) {
            Ok(bundle) => return Ok(bundle),
            Err(crate::map::boot::BootRefusal::StartNotEnterable) => {}
            Err(error) => return Err(debug(error)),
        }
    }
    Err("no enterable tile beside Chester".into())
}

async fn kill(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    creature: &str,
) -> TestResult {
    use crate::foundation::{CommandId, CommandRef, OwnerDamageCommand};
    use crate::gameplay_transport::kill_reward::{KillSink, record_creature_kill};
    use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
    use oteryn_protocol_oteryn::attack::{
        AttackIntentDisposition, decode_attack_intent_result, encode_attack_target_intent,
    };
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    owner.refresh_quest_session(session, false).await;
    assert!(owner.refresh_source_party_presence(actor, session).await);
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native policies")?;
    let (target, entity) = {
        let mut runtime = owner.runtime.lock().await;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        if creature == "oteryn:creature.black_knight" {
            let health = runtime
                .companion_policy(creature)
                .map_err(debug)?
                .maximum_health;
            runtime
                .commit_quest_creature_spawn(&[(
                    creature,
                    health,
                    local(Position {
                        x: 32874,
                        y: 31946,
                        floor: -11,
                    }),
                )])
                .map_err(debug)?;
        }
        let boss = runtime
            .visible_entities()
            .creatures
            .into_iter()
            .find(|candidate| {
                runtime.matches_live_creature_identity(candidate.actor, creature.as_bytes())
            })
            .ok_or("source boss actor")?;
        (
            boss.actor,
            EntityRef {
                identity: boss.actor.placement_identity(),
                generation: boss.generation,
            },
        )
    };
    let payload = encode_attack_target_intent(Some(&entity)).map_err(debug)?;
    let reply = command(owner, admitted, 11, payload).await?;
    assert_eq!(
        decode_attack_intent_result(&reply).map_err(debug)?,
        AttackIntentDisposition::Ok
    );
    let queue = owner.states.attack.lock().await.kills().clone();
    let observed = owner.owner_now();
    // Supply a deterministic lethal hit after the wire target has been accepted.
    {
        let mut runtime = owner.runtime.lock().await;
        let lease = runtime
            .bound_attacker_lease(actor, session)
            .map_err(debug)?;
        let health = runtime.companion_snapshot(target).map_err(debug)?.health;
        let command = CommandRef::new(
            session,
            CommandId::new(88000 + admitted.continuity.next_command_id).map_err(debug)?,
        );
        runtime
            .borrow_exact_actor_commit_at(observed.get() / 1000)
            .commit_damage_for_bound_attacker(
                target,
                actor,
                command,
                0,
                OwnerDamageCommand {
                    target: creature.as_bytes(),
                    occurrence: session.as_bytes(),
                    binding: b"secret-service-tbi-journey",
                    damage: health,
                },
            )
            .map_err(debug)?;
        record_creature_kill(
            &mut runtime,
            KillSink {
                prey: None,
                activity: &[],
                queue: &queue,
                rewards: native.reward_table(),
                charms: None,
            },
            target,
            crate::combat::CapturedRewardPrincipal {
                character: lease.character_id(),
                lease_generation: lease.generation(),
                session,
                actor,
            },
            observed.get() / 1000,
            Some(observed),
        );
    }
    super::qengine_kill_stories_fixtures::drain_deaths(owner, admitted, &[]).await
}

async fn loot_beard(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use oteryn_protocol_oteryn::boss_rewards::{
        BossRewardStatus, COMMAND_TYPE_BOSS_REWARD_TAKE, TakeRequest, decode_collect_reply,
        encode_take_request,
    };
    // The Mad Technomancer is a reward boss. His physical corpse is empty.
    let (death, ordinal): (Vec<u8>, i32) = sqlx::query_as(
        "SELECT uuid_send(death_id), item_ordinal FROM game_boss_reward_items
         WHERE character_id=encode($1,'hex')::uuid AND definition_production_key=$2
         AND quantity=1 AND collected_transaction_id IS NULL AND NOT expired
         LIMIT 2",
    )
    .bind(id(41).as_slice())
    .bind(item_key(396))
    .fetch_optional(&h.pool)
    .await?
    .ok_or("missing personal Technomancer beard reward")?;
    let chest = Position {
        x: 32192,
        y: 32292,
        floor: -7,
    };
    position(owner, admitted, adjacent(owner, chest)?).await?;
    let payload = encode_take_request(&TakeRequest {
        death: death.try_into().map_err(|_| "Technomancer death id")?,
        ordinal: u16::try_from(ordinal)?,
    })
    .map_err(debug)?;
    let first = admitted.continuity.next_command_id;
    let bytes = command(
        owner,
        admitted,
        COMMAND_TYPE_BOSS_REWARD_TAKE,
        payload.clone(),
    )
    .await?;
    assert_eq!(
        wire(
            owner,
            admitted,
            first,
            COMMAND_TYPE_BOSS_REWARD_TAKE,
            payload.clone()
        )
        .await?,
        bytes
    );
    let refused = command(owner, admitted, COMMAND_TYPE_BOSS_REWARD_TAKE, payload).await?;
    assert_eq!(decode_collect_reply(&refused).map_err(debug)?.moved, 0);
    let reply = decode_collect_reply(&bytes).map_err(debug)?;
    assert_eq!((reply.status, reply.moved), (BossRewardStatus::Ok, 1));
    Ok(())
}

async fn health(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult<u32> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    Ok(states
        .get(
            &runtime,
            admitted.runtime_actor.ok_or("actor")?,
            admitted.game_session_id,
        )
        .ok_or("player")?
        .vitals()
        .health)
}
