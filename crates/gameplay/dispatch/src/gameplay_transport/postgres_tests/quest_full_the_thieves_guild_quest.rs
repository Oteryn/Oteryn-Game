//! Premium admission, travel, level, tusks and coins are prepared. All quest writes
//! come from NPC, combat, item, movement and reward commands on catalogue placements.
use super::fixture::{Harness, debug, id};
use super::full_world_support::{ChannelContentPin, FreshAdmissionAuthority, NativeItemWeights};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::quest_world_callbacks_fixtures::local;
use super::quest_world_callbacks_fixtures::{self as callbacks, wire};
use super::questpc8_trader::{prepare_item, say, teleport, trade_intent, visit};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::map::view::MapFacts;
use oteryn_gameplay_quests::quest::loader::load_embedded_quest_state;
use std::sync::Arc;
use std::time::Instant;

use oteryn_gameplay_quests::quest::world_callbacks::Position;

use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTradeSide};
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, WorldObjectTarget, decode_use_result, encode_use_intent,
};

const DORIAN: &str = "oteryn:npc.dorian";
const OSWALD: &str = "oteryn:npc.oswald";
const HERBERT: &str = "oteryn:npc.herbert";
const CARINA: &str = "oteryn:npc.carina";
const CHANTALLE: &str = "oteryn:npc.chantalle";
const BERT: &str = "oteryn:npc.black_bert";

const AHMET: &str = "oteryn:npc.ahmet";
const NURIK: &str = "oteryn:npc.nurik";
const PERCYBALD: &str = "oteryn:npc.percybald";
const SNAKE_EYE: &str = "oteryn:npc.snake_eye";

const NAME: &str = "thieves_guild_transcript";

#[test]
fn eight_missions_achievements_and_single_reward() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let result =
        scenario_thread::run_async_with_stack(scenario_thread::LARGE_STACK_BYTES, async |admin| {
            let harness = Harness::create_with_admission_seed(admin, NAME, false, false).await?;
            scenario_thread::with_fixture(harness, exercise).await
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

fn npc_cell(npc: &str) -> TestResult<Position> {
    let placement = super::npc_placement_fixtures::published(npc)?.ok_or("NPC placement")?;
    let cell = &placement["cell"];
    Ok(Position {
        x: u16::try_from(cell["x"].as_u64().ok_or("x")?)?,
        y: u16::try_from(cell["y"].as_u64().ok_or("y")?)?,
        floor: -i8::try_from(cell["floor"].as_i64().ok_or("floor")?)?,
    })
}

async fn exercise(h: &Harness) -> TestResult {
    route(h, None).await
}

#[test]
fn arch_postman_uniform_key() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    for sex in [2i16, 1] {
        scenario_thread::run_async_with_stack(
            scenario_thread::LARGE_STACK_BYTES,
            async move |admin| {
                let harness =
                    Harness::create_with_admission_seed(admin, NAME, false, false).await?;
                scenario_thread::with_fixture(harness, async move |h| route(h, Some(sex)).await)
                    .await
            },
        )?;
    }
    Ok(())
}

const BERTRAM: &str = "oteryn:npc.bertram";

async fn route(h: &Harness, uniform: Option<i16>) -> TestResult {
    prepare_current_session(h).await?;
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = Arc::new(lowered.catalogue().clone());
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    if let Some(sex) = uniform {
        let mut seed = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *seed)
            .await?;
        sqlx::query(
            "UPDATE game_character_roots SET sex=$1 WHERE character_id=encode($2,'hex')::uuid",
        )
        .bind(sex)
        .bind(id(41).as_slice())
        .execute(&mut *seed)
        .await?;
        seed.commit().await?;
    }
    let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, active_pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active production content")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;

    let npcs = [
        AHMET, BERT, BERTRAM, CARINA, CHANTALLE, DORIAN, HERBERT, NURIK, OSWALD, PERCYBALD,
        SNAKE_EYE,
    ]
    .into_iter()
    .map(|key| Ok((key, npc_cell(key)?)))
    .collect::<TestResult<Vec<_>>>()?;
    let start = npc_cell(DORIAN)?;
    let chests = super::quest_catalogue_chests_fixtures::cases()?
        .into_iter()
        .filter(|c| c.claim.contains(".the_thieves_guild_quest."))
        .collect::<Vec<_>>();
    let mut cells: Vec<_> = npcs
        .iter()
        .flat_map(|(_, p)| [*p, Position { x: p.x - 1, ..*p }])
        .collect();
    let mut props = Vec::new();
    let mut objects = std::collections::BTreeMap::new();
    for (prefix, names) in [
        (
            "thieves-guild-",
            &[
                "cathedral-note",
                "fish-room-exit",
                "goldfish",
                "sarina-vase",
                "sarina-vine-climb",
                "sarina-vine-descend",
            ][..],
        ),
        (
            "dark-cathedral-lever-",
            &["1", "2", "3", "4", "5", "6", "gate"][..],
        ),
    ] {
        for name in names {
            let callback = callbacks::callback(&format!("{prefix}{name}"))?;
            let selector = &callback.selector;
            let (position, appearance, ordinal) = if let Some(native) = &selector.native {
                (
                    native.position,
                    native.appearance,
                    u16::from(native.ordinal),
                )
            } else {
                (
                    selector.position.ok_or("guild source position")?,
                    selector.appearance.ok_or("guild source appearance")?,
                    selector.ordinal.ok_or("guild source ordinal")?,
                )
            };
            // Ground occupies slot zero. Keep the captured object at its source top-level ordinal.
            for _ in 1..ordinal {
                props.push((position, 100, Default::default()));
            }
            props.push((
                position,
                appearance,
                oteryn_world_bundle::sector::Attrs {
                    unique: selector.unique,
                    ..Default::default()
                },
            ));

            cells.push(Position {
                x: position.x - 1,
                ..position
            });
            cells.extend(callback.teleport);
            objects.insert(*name, (position, u8::try_from(ordinal)?));
        }
    }
    cells.extend(callbacks::callback("thieves-guild-fish-room-key")?.teleport);
    let world = super::quest_catalogue_chests_fixtures::catalogue_source_worlds_with_items(
        &chests,
        &props,
        &cells,
        false,
        Some(native),
    )?;
    let cells = world
        .movement_cells(active_pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(world_id);
    let server = generation.identity().server_artifact_digest();
    let client = generation.identity().client_artifact_digest();
    let start = local(Position {
        x: start.x - 1,
        ..start
    });
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        server,
        client,
        frame,
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        active_pin.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        13,
    )?;
    let room = active_pin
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
        .ok_or("guild room")?;
    let mut owner = deps.owner(h, &authority);
    owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&room), Some(&room));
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
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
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
    owner.premium_coordinator = Some(&premium);

    owner.admit_premium(id(40), admitted.game_session_id);
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    let owner = &mut owner;
    let admitted = &mut admitted;
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[3, 4, 6, 11, 13, 15, 16, 18],
        )
        .ok_or("journey capabilities")?;
    let (keys, positions): (Vec<_>, Vec<_>) = npcs.into_iter().unzip();
    super::classic_quests_fixtures::install_npcs(owner, admitted, &keys, Some(&positions), |_| {
        (0, 0)
    })
    .await?;

    let note = callbacks::callback("thieves-guild-cathedral-note")?;
    let quest = &note.quest;
    let hash = lowered
        .catalogue()
        .definition_hash(quest)
        .ok_or("guild definition")?;
    eprintln!("Guild definition {hash:02x?}");
    let chest = |item: u32| -> TestResult<Position> {
        let (x, y, floor) = chests
            .iter()
            .find(|c| c.root == format!("oteryn:item.tibia.i{item}"))
            .ok_or("chest")?
            .position;
        Ok(Position { x, y, floor })
    };
    let claim = &chests
        .iter()
        .find(|c| c.root.ends_with(".i7404"))
        .ok_or("dagger")?
        .claim;
    let object = |name: &str| objects.get(name).copied().ok_or("object");

    // Check the production door predicates on stored values, not projected defaults.
    let doors = async |expected: [bool; 3]| -> TestResult {
        let state = h
            .root
            .read_character_quest_state(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        assert_eq!(
            [41721, 41715, 41719].map(|action| state.meets_door_storage(action)),
            expected
        );
        Ok(())
    };
    doors([false, false, false]).await?;
    expect(h, 0, &[(3044, 0), (7404, 0)]).await?;
    talk(owner, admitted, DORIAN, &["thieves", "yes"]).await?;
    expect(h, 1, &[(3044, 0)]).await?;

    let log =
        oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&lowered)?.content;
    let quest_index = u32::try_from(
        log.active()
            .quests()
            .iter()
            .position(|q| q.key == *quest)
            .ok_or("native Thieves Guild journal")?,
    )?;
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(log)
            .ok_or("quest journal bounds")?,
    );
    journal(owner, admitted, quest_index, false).await?;
    talk(owner, admitted, DORIAN, &["mission"]).await?;
    expect(h, 1, &[(3044, 0)]).await?;

    super::questpc8_magic_sword_fixtures::raise_level(owner, admitted, 50, 200).await?;
    prepare_item(owner, admitted, 3044, 10, 401).await?;
    prepare_item(owner, admitted, 3035, 84, 402).await?;
    expect(h, 1, &[(3044, 10), (3035, 84)]).await?;
    buy(
        owner,
        admitted,
        h,
        BERT,
        130,
        NpcIntentDisposition::Rejected,
    )
    .await?;
    expect(h, 1, &[(130, 0), (3035, 84)]).await?;
    talk(owner, admitted, DORIAN, &["mission", "yes"]).await?;
    expect(h, 2, &[(3044, 0)]).await?;

    talk(owner, admitted, DORIAN, &["mission"]).await?;
    buy(owner, admitted, h, DORIAN, 7889, NpcIntentDisposition::Ok).await?;
    expect(h, 2, &[(7889, 1), (227, 0)]).await?;
    let (pos, ordinal) = object("sarina-vine-climb")?;
    use_at(owner, admitted, pos, ordinal, None).await?;
    owner
        .states
        .quest_callbacks
        .fixture_outcome_roll
        .store(70, std::sync::atomic::Ordering::Relaxed);
    let (pos, ordinal) = object("sarina-vase")?;
    use_at(owner, admitted, pos, ordinal, Some(7889)).await?;
    expect(h, 2, &[(7889, 0), (227, 0)]).await?;
    buy(owner, admitted, h, DORIAN, 7889, NpcIntentDisposition::Ok).await?;
    owner
        .states
        .quest_callbacks
        .fixture_outcome_roll
        .store(71, std::sync::atomic::Ordering::Relaxed);
    let (pos, ordinal) = object("sarina-vase")?;
    use_at(owner, admitted, pos, ordinal, Some(7889)).await?;
    expect(h, 2, &[(7889, 1), (227, 1)]).await?;
    let (pos, ordinal) = object("sarina-vine-descend")?;
    use_at(owner, admitted, pos, ordinal, None).await?;
    talk(owner, admitted, DORIAN, &["mission", "yes"]).await?;
    expect(h, 3, &[(227, 0)]).await?;

    talk(owner, admitted, DORIAN, &["mission"]).await?;
    talk(owner, admitted, OSWALD, &["invitation", "yes", "yes"]).await?;
    expect(h, 3, &[(7933, 1)]).await?;
    talk(owner, admitted, DORIAN, &["mission", "yes"]).await?;
    expect(h, 4, &[(7933, 0)]).await?;

    talk(owner, admitted, DORIAN, &["mission"]).await?;
    talk(owner, admitted, SNAKE_EYE, &["documents"]).await?;
    talk(owner, admitted, AHMET, &["documents"]).await?;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    super::qengine_kill_stories_fixtures::death(owner, admitted, "oteryn:creature.nomad", 4010)
        .await?;
    assert_eq!(
        super::questpc7_ferumbras_fixtures::value(
            owner,
            admitted,
            "oteryn:quest-progress/quest/u8_2/the_thieves_guild_quest/mission04",
        )
        .await?,
        4
    );

    talk(owner, admitted, AHMET, &["documents", "yes"]).await?;
    expect(h, 4, &[(7866, 1)]).await?;
    talk(owner, admitted, PERCYBALD, &["disguise"]).await?;
    doors([true, false, false]).await?;
    use_at(owner, admitted, chest(8117)?, 1, None).await?;
    expect(h, 4, &[(8117, 1), (7865, 0)]).await?;
    talk(
        owner,
        admitted,
        PERCYBALD,
        &[
            "test",
            "yes",
            "I don't think so, dear doctor!",
            "yes",
            "Watch out! It's a trap!",
            "yes",
            "Look! It's Lucky, the wonder dog!",
            "yes",
            "Ahhhhhh!",
            "yes",
            "Hahaha! Now drop your weapons or else...",
            "yes",
        ],
    )
    .await?;
    expect(h, 4, &[(7865, 1), (7866, 1)]).await?;
    let npc = visit(owner, admitted, NURIK).await?;
    let n = admitted.continuity.next_command_id;
    super::grizzly_npc_fixtures::wire::talk_refused(
        owner,
        admitted,
        npc,
        &[
            (n, "hi"),
            (n + 1, "dwarven bridge"),
            (n + 2, "yes"),
            (n + 3, "yes"),
            (n + 4, "yes"),
            (n + 5, "yes"),
        ],
    )
    .await?;
    expect(h, 4, &[(7865, 1), (7866, 1), (7871, 0)]).await?;
    super::bridge_disguise::activate(owner, admitted).await?;
    expect(h, 4, &[(7865, 0), (7866, 1)]).await?;
    talk(
        owner,
        admitted,
        NURIK,
        &["dwarven bridge", "yes", "yes", "yes", "yes"],
    )
    .await?;
    expect(h, 4, &[(7866, 0), (7871, 1)]).await?;
    talk(owner, admitted, DORIAN, &["mission", "yes"]).await?;
    expect(h, 5, &[(7871, 0)]).await?;
    let actor: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements
         WHERE account_id=encode($1,'hex')::uuid
         AND achievement_key='oteryn:achievement/amateur_actor'",
    )
    .bind(id(40).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(actor, 1);

    talk(owner, admitted, DORIAN, &["mission"]).await?;
    doors([true, true, false]).await?;
    use_at(owner, admitted, chest(7870)?, 1, None).await?;
    expect(h, 5, &[(7870, 1)]).await?;
    talk(owner, admitted, DORIAN, &["mission", "yes"]).await?;
    expect(h, 6, &[(7870, 0)]).await?;

    talk(owner, admitted, DORIAN, &["mission"]).await?;
    talk(owner, admitted, CHANTALLE, &["key"]).await?;
    expect(h, 6, &[(7934, 0)]).await?;
    if let Some(sex) = uniform {
        use crate::gameplay_transport::connection::UseCommand;
        use crate::gameplay_transport::item_move::{EquipmentMove, EquipmentMoveResult};
        use crate::gameplay_transport::item_view::ItemKey;
        use oteryn_protocol_oteryn::item_view::EquipmentSlot;
        super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
            h,
            owner,
            admitted,
            &[(
                "oteryn:quest-progress/quest/u7_24/the_postman_missions/rank".into(),
                5,
            )],
            207,
        )
        .await?;
        owner
            .refresh_quest_session(admitted.game_session_id, false)
            .await;
        let mut ordinal = 90100;
        super::qengine_voucher_stories_fixtures::mint(owner, admitted, 3576, 1, &mut ordinal)
            .await?;
        let (right, wrong) = if sex == 2 {
            (CHANTALLE, BERTRAM)
        } else {
            (BERTRAM, CHANTALLE)
        };
        if right == BERTRAM {
            refused_key(owner, admitted, right).await?;
        } else {
            talk(owner, admitted, right, &["key"]).await?;
        }
        expect(h, 6, &[(3576, 1), (7934, 0)]).await?;
        let item:Vec<u8>=sqlx::query_scalar("SELECT uuid_send(item_instance_id) FROM game_item_instances WHERE lifecycle=1 AND definition_production_key='oteryn:item.tibia.i3576'").fetch_one(&h.pool).await?;
        let result = crate::gameplay_transport::equipment_move::move_equipment(
            owner,
            admitted.runtime_actor.ok_or("player")?,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: ordinal,
                item_fence: admitted.item_fence,
            },
            EquipmentMove::Equip {
                item: ItemKey::Instance(item.try_into().map_err(|_| "hat")?),
                to: EquipmentSlot::Head,
            },
        )
        .await;
        assert!(
            matches!(result, EquipmentMoveResult::Committed),
            "{result:?}"
        );
        if wrong == BERTRAM {
            refused_key(owner, admitted, wrong).await?;
        } else {
            talk(owner, admitted, wrong, &["key"]).await?;
        }
        expect(h, 6, &[(7934, 0)]).await?;
        talk(owner, admitted, right, &["key"]).await?;
        expect(h, 6, &[(7934, 1)]).await?;
        refused_key(owner, admitted, right).await?;
        expect(h, 6, &[(7934, 1), (7939, 0)]).await?;
    } else {
        talk(owner, admitted, HERBERT, &["letter", "gold", "yes"]).await?;
        expect(h, 6, &[(7940, 1)]).await?;
        talk(owner, admitted, CARINA, &["precious necklace", "yes"]).await?;
        expect(h, 6, &[(7940, 0), (7939, 1)]).await?;
        talk(owner, admitted, CHANTALLE, &["key"]).await?;
        expect(h, 6, &[(7939, 0), (7934, 1)]).await?;
    }
    let (pos, ordinal) = object("fish-room-exit")?;
    use_at(owner, admitted, pos, ordinal, Some(7934)).await?;
    expect(h, 6, &[(7934, 0), (7936, 0)]).await?;
    let (pos, ordinal) = object("goldfish")?;
    use_at(owner, admitted, pos, ordinal, None).await?;
    expect(h, 6, &[(7936, 1)]).await?;
    let (pos, ordinal) = object("fish-room-exit")?;
    use_at(owner, admitted, pos, ordinal, None).await?;
    talk(owner, admitted, DORIAN, &["mission", "yes"]).await?;
    expect(h, 7, &[(7936, 0)]).await?;

    talk(owner, admitted, DORIAN, &["mission"]).await?;
    use_at(owner, admitted, chest(7935)?, 1, None).await?;
    expect(h, 7, &[(7935, 1)]).await?;
    talk(owner, admitted, DORIAN, &["mission", "yes"]).await?;
    expect(h, 8, &[(7935, 0)]).await?;
    talk(owner, admitted, DORIAN, &["mission"]).await?;
    expect(h, 8, &[(7873, 1)]).await?;
    // Miss the first window. The same lever must reset and be usable again.
    let (position, ordinal) = object("1")?;
    let started = owner.owner_now().get();
    use_at(owner, admitted, position, ordinal, None).await?;
    let map = owner.bundle_map().ok_or("cathedral")?;
    let due = map.facts.next_movement_decay_time().ok_or("lever reset")?;
    assert!(
        (started + 60_000_000..=owner.owner_now().get() + 60_000_000).contains(&due),
        "reset {due} from {started}"
    );
    assert_eq!(map.facts.expire_movement_items(due - 1), 0);
    assert_eq!(map.facts.expire_movement_items(due), 1);
    for lever in ["1", "2", "3", "4", "5", "6"] {
        let (position, ordinal) = object(lever)?;
        use_at(owner, admitted, position, ordinal, None).await?;
    }
    let (gate, _) = object("gate")?;
    teleport(
        owner,
        admitted,
        local(Position {
            x: gate.x - 1,
            ..gate
        }),
    )
    .await?;
    super::annihilator_route_fixtures::step(
        owner,
        admitted,
        oteryn_protocol_oteryn::world_spatial::StepDirection::East,
    )
    .await?;
    let destination = callbacks::callback("dark-cathedral-lever-gate")?
        .teleport
        .ok_or("gate destination")?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(admitted.runtime_actor.ok_or("actor")?)
            .map_err(debug)?
            .position(),
        local(destination)
    );
    let (pos, ordinal) = object("cathedral-note")?;
    use_at(owner, admitted, pos, ordinal, Some(7873)).await?;
    expect(h, 8, &[(7873, 0), (7404, 0)]).await?;
    talk(owner, admitted, DORIAN, &["mission", "yes"]).await?;
    expect(h, 9, &[(7404, 0)]).await?;
    doors([true, true, true]).await?;
    journal(owner, admitted, quest_index, true).await?;
    buy(owner, admitted, h, BERT, 130, NpcIntentDisposition::Ok).await?;
    expect(h, 9, &[(7404, 0), (130, 1)]).await?;

    let target = target_at(owner, admitted, chest(7404)?, 1).await?;
    let payload = encode_use_intent(&target).map_err(debug)?;
    let command = admitted.continuity.next_command_id;
    let result = wire(owner, admitted, command, 2, payload.clone()).await?;
    assert_eq!(
        decode_use_result(&result).map_err(debug)?,
        UseDisposition::Committed
    );
    expect(h, 9, &[(7404, 1), (8021, 0), (8073, 0)]).await?;
    owner
        .states
        .quest_sessions
        .lock()
        .map_err(debug)?
        .remove(&admitted.game_session_id);
    owner.admit_quest_session(admitted).await;
    assert_eq!(wire(owner, admitted, command, 2, payload).await?, result);
    for at in [chest(7404)?, chest(8021)?, chest(8073)?] {
        let target = target_at(owner, admitted, at, 1).await?;
        owner.clock_origin -= std::time::Duration::from_secs(1);
        let refused = wire(
            owner,
            admitted,
            admitted.continuity.next_command_id,
            2,
            encode_use_intent(&target).map_err(debug)?,
        )
        .await?;
        assert_eq!(
            decode_use_result(&refused).map_err(debug)?,
            UseDisposition::NothingToUse
        );
        expect(h, 9, &[(7404, 1), (8021, 0), (8073, 0)]).await?;
    }
    let fees: Vec<i64> = sqlx::query_scalar(
        "SELECT fee_gold_units FROM game_quest_reward_fees ORDER BY fee_gold_units",
    )
    .fetch_all(&h.pool)
    .await?;
    if uniform.is_some() {
        assert_eq!(fees, [1000, 1000]);
    } else {
        assert_eq!(fees, [1000, 1000, 1000, 5000]);
    }
    let completions: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes",
    )
    .bind(quest)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(completions, 1);
    let claims: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_reward_claim_mint_receipts WHERE claim_production_key=$1",
    )
    .bind(claim)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(claims, 1);

    let awards: Vec<String> = sqlx::query_scalar(
        "SELECT achievement_key FROM game_account_achievements
         WHERE account_id=encode($1,'hex')::uuid
         AND achievement_key IN ('oteryn:achievement/amateur_actor','oteryn:achievement/master_thief') ORDER BY achievement_key"
    )
    .bind(id(40).as_slice())
    .fetch_all(&h.pool).await?;
    assert_eq!(
        awards,
        [
            "oteryn:achievement/amateur_actor",
            "oteryn:achievement/master_thief"
        ]
    );
    eprintln!("POSTGRES_EXECUTED {NAME}");
    Ok(())
}

async fn expect(h: &Harness, expected_stage: i64, items: &[(u32, i64)]) -> TestResult {
    let stage: i64 = sqlx::query_scalar(
        "SELECT COALESCE((SELECT value FROM game_character_quest_tracks
          WHERE character_id=encode($1,'hex')::uuid AND track_key=$2),0)",
    )
    .bind(id(41).as_slice())
    .bind("oteryn:quest-progress/quest/u8_2/the_thieves_guild_quest/questline")
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(stage, expected_stage);
    for &(item, count) in items {
        assert_eq!(
            quantity(h, item).await?,
            count,
            "stage {stage}, item {item}"
        );
    }
    Ok(())
}

async fn quantity(h: &Harness, item: u32) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COALESCE(sum(i.quantity),0)::bigint
         FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c
         JOIN game_item_instances i ON i.item_instance_id=c.item
         WHERE i.definition_production_key=$3 AND i.lifecycle=1",
    )
    .bind(id(41).as_slice())
    .bind(id(42).as_slice())
    .bind(format!("oteryn:item.tibia.i{item}"))
    .fetch_one(&h.pool)
    .await?)
}

async fn buy(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    npc: &str,
    item: u32,
    expected: NpcIntentDisposition,
) -> TestResult {
    let entity = visit(owner, admitted, npc).await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let intent = trade_intent(
        owner,
        entity,
        npc,
        &format!("oteryn:item.tibia.i{item}"),
        NpcTradeSide::Buy,
    )
    .await?;
    let first_id = admitted.continuity.next_command_id;
    let outcome = super::grizzly_npc_fixtures::wire::trade(
        owner, admitted, h, first_id, &intent, None, false,
    )
    .await?;
    assert_eq!(outcome, [expected], "{npc}, item {item}");
    Ok(())
}

async fn talk(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: &str,
    texts: &[&str],
) -> TestResult {
    let entity = visit(owner, admitted, npc).await?;
    let mut next = admitted.continuity.next_command_id;
    say(owner, admitted, entity, &mut next, texts).await
}

async fn target_at(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    at: Position,
    ordinal: u8,
) -> TestResult<WorldObjectTarget> {
    teleport(owner, admitted, local(Position { x: at.x - 1, ..at })).await?;
    let map = owner.bundle_map().ok_or("map")?;
    let key = oteryn_world_bundle::bundle::placement_key(at.floor, at.x, at.y, ordinal)
        .ok_or("source placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
}

async fn use_at(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    at: Position,
    ordinal: u8,
    tool: Option<u16>,
) -> TestResult {
    use super::classic_quest_native_fixtures::{use_object, use_tool};
    teleport(owner, admitted, local(Position { x: at.x - 1, ..at })).await?;
    let disposition = match tool {
        Some(item) => use_tool(owner, admitted, item, at, ordinal, 0).await?,
        None => use_object(owner, admitted, at, ordinal).await?,
    };
    assert_eq!(disposition, UseDisposition::Committed, "{at:?}");
    Ok(())
}

async fn journal(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    quest_index: u32,
    completed: bool,
) -> TestResult {
    use oteryn_protocol_oteryn::quest_log::{
        QuestLogQuery, QuestLogView, decode_quest_log, encode_quest_log_query,
    };
    let payload = encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?;
    let command = admitted.continuity.next_command_id;
    let response = wire(owner, admitted, command, 22, payload).await?;
    let Some(QuestLogView::List(quests)) = decode_quest_log(&response).map_err(debug)?.view else {
        return Err("quest journal list".into());
    };
    let quest = quests
        .iter()
        .find(|q| q.quest_index == quest_index)
        .ok_or("Thieves Guild journal entry")?;
    assert_eq!(quest.completed, completed);
    Ok(())
}

async fn refused_key(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: &str,
) -> TestResult {
    let entity = visit(owner, admitted, npc).await?;
    let n = admitted.continuity.next_command_id;
    super::grizzly_npc_fixtures::wire::talk_refused(
        owner,
        admitted,
        entity,
        &[(n, "hi"), (n + 1, "key")],
    )
    .await
}
