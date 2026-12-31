//! One character, from the crypt through the Brainstealer report to Shellodon.
//! Only the separate Bigfoot recruitment prerequisite is prepared via its published transition.
use super::Dependencies;
use super::classic_quests_fixtures::{install_positions, progress, talk, travel};
use super::fixture::{Harness, debug};
use super::fixture::{id, run};
use super::m39_bone_journey_fixtures::carried;
use super::qengine_rewards_fixtures::talk_outcome;
use super::quest_world_callbacks_fixtures::{callback, input_item, local, scenario::install_rooms};
use super::too_hot_research_fixtures::use_object;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::{
    CommandId, CommandRef, ExactActorRef, MovementLocalPosition, OwnerDamageCommand,
};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::{
    encounter_phases,
    kill_reward::{DrainOutcome, KillSink, record_creature_kill},
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, EncounterPhase, Position};
use oteryn_gameplay_quests::quest::{loader, world_callbacks::Offering};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::{sync::Arc, time::Instant};
const STAGE: &str = "oteryn:quest-progress/too-hot/stage";
const RECRUITMENT: &str = "oteryn:quest-progress/quest/u9_60/bigfoots_burden/quest_line_complete";
const SHIELD: &str = "oteryn:quest-progress/too-hot/crystal-shield";
const CLEAR: &str = "oteryn:quest-progress/too-hot/brainstealer-clear";

#[test]
fn shellodon_mount_from_crypt_to_exchange() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "shellodon",
        256 << 20,
        || {
            run(async |admin| {
                let h = Harness::create_quest_reward(admin, "shellodon", true).await?;
                let result = play(&h).await;
                h.cleanup().await?;
                result
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED shellodon duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn contacts() -> TestResult<[Position; 3]> {
    let data: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/world/npc-placements/placements-00000-00055.json"
    )))?;
    let at = |key: &str| -> TestResult<Position> {
        let cell = &data["records"]
            .as_array()
            .ok_or("placements")?
            .iter()
            .map(|r| &r["declaration"])
            .find(|d| d["npc"] == key)
            .ok_or("contact")?["cell"];
        Ok(Position {
            x: cell["x"].as_u64().ok_or("x")?.try_into()?,
            y: cell["y"].as_u64().ok_or("y")?.try_into()?,
            floor: -i8::try_from(cell["floor"].as_u64().ok_or("floor")?)?,
        })
    };
    Ok([
        at("oteryn:npc.gnomystery")?,
        at("oteryn:npc.brodraem_orcbeard")?,
        at("oteryn:npc.gnomevisor")?,
    ])
}

async fn play(h: &Harness) -> TestResult {
    let [gnome, _, visor] = contacts()?;
    let start = Position {
        y: gnome.y + 1,
        ..gnome
    };
    let lever = callback("brainstealer-lever")?;
    let layout = lever.effects.encounter.as_ref().ok_or("encounter")?;
    let portal = callback("brainstealer-access")?
        .selector
        .position
        .ok_or("portal")?;
    let lever_tile = lever.selector.position.ok_or("lever tile")?;
    let initial_level = layout.minimum_level;
    super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(|e| format!("callback authority: {e:?}"))?;
    let mut deps = Dependencies::new()?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;

    let generation = controller.active().ok_or("generation")?;
    let native = generation.native_gameplay().ok_or("native")?;
    let tile = |p: Position| TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    };
    let world = super::source_world_crop::compile_regions(
        TilePos {
            x: portal.x - 1,
            y: layout.room_min.y,
            floor: portal.floor,
        },
        TilePos {
            x: visor.x + 1,
            ..tile(start)
        },
        tile(start),
        native,
        |d| {
            [portal, lever_tile, start]
                .iter()
                .any(|p| (d.x, d.y, d.floor) == (p.x, p.y, p.floor))
        },
    )?;
    // The subject starts at the published native prerequisite level;
    // no subject quest progress is arranged by this fixture.
    let policy = generation
        .native_gameplay()
        .and_then(|n| n.progression())
        .ok_or("native progression")?
        .policy_for("profile-1", "ruleset-1", "content-1")
        .map_err(debug)?;
    let binding = crate::gameplay_transport::SessionProgressionBinding::from_content(policy);
    let xp = binding
        .policy
        .thresholds
        .iter()
        .find(|t| t.level == initial_level)
        .ok_or("native initial level threshold")?
        .minimum_experience
        .get();
    let inserted = sqlx::query("INSERT INTO game_character_progression_state VALUES(encode($1,'hex')::uuid,1,$2,$3,'profile-1','ruleset-1','content-1',$4,$5,$6,$7,$8)")
                .bind(id(41).as_slice()).bind(i64::from(initial_level)).bind(xp).bind(&binding.context.simulation).bind(&binding.context.evidence)
                .bind(&binding.context.declaration).bind(&binding.policy_revision).bind(&binding.reward_revision).execute(&h.pool).await?;
    assert_eq!(inserted.rows_affected(), 1);
    // The live actor is initialized as a Monk; the durable build carries the same
    // class, so the classed level projection is the one eligibility reads. The build
    // is the receipt-backed `none` -> `monk` choice at r1 -> r2 that the deferred
    // Character consistency guard accepts (same chain as the atelier fixture).
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for advance in [
        "UPDATE game_character_roots SET character_revision=2 WHERE character_id=encode($1,'hex')::uuid AND character_revision=1",
        "UPDATE game_character_progression_state SET character_revision=2 WHERE character_id=encode($1,'hex')::uuid AND character_revision=1",
    ] {
        let advanced = sqlx::query(advance)
            .bind(id(41).as_slice())
            .execute(&mut *tx)
            .await?;
        assert_eq!(advanced.rows_affected(), 1);
    }
    let skills = "0,0,10,0,10,0,10,0,10,0,10,0,10,0,10,0";
    let columns = "magic_level{s},mana_spent{s},fist_level{s},fist_tries{s},club_level{s},club_tries{s},sword_level{s},sword_tries{s},axe_level{s},axe_tries{s},distance_level{s},distance_tries{s},shielding_level{s},shielding_tries{s},fishing_level{s},fishing_tries{s}";
    let receipt = format!(
        "INSERT INTO game_character_build_receipts(build_occurrence_id,command_binding,policy_digest,character_id,original_character_revision,committed_character_revision,cause,level_before,level_after,experience_before,experience_after,vocation_before,{before},vocation_after,{after},stance_before,stance_after,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision,committed_at) \
                 SELECT encode($2,'hex')::uuid,$3,$4,character_id,1,2,'vocation_choice',level,level,total_experience,total_experience,'none',{skills},'monk',{skills},NULL,NULL,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision,1 \
                 FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
        before = columns.replace("{s}", "_before"),
        after = columns.replace("{s}", "_after"),
    );
    let receipted = sqlx::query(sqlx::AssertSqlSafe(receipt))
        .bind(id(41).as_slice())
        .bind(id(119).as_slice())
        .bind([119_u8; 33].as_slice())
        .bind([119_u8; 32].as_slice())
        .execute(&mut *tx)
        .await?;
    assert_eq!(receipted.rows_affected(), 1);
    let built = sqlx::query(sqlx::AssertSqlSafe(format!(
                "INSERT INTO game_character_build_state(character_id,vocation,{plain},committed_character_revision,last_build_occurrence_id) VALUES(encode($1,'hex')::uuid,'monk',{skills},2,encode($2,'hex')::uuid)",
                plain = columns.replace("{s}", ""),
            )))
            .bind(id(41).as_slice())
            .bind(id(119).as_slice())
            .execute(&mut *tx)
            .await?;
    assert_eq!(built.rows_affected(), 1);
    tx.commit().await?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;

    let frame_binding = world.frame_binding_digest(deps.admitted.world_id);
    let entry_floor = start.floor;
    let bundle_room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame_binding,
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: i32::from(start.x),
                y: i32::from(start.y),
                floor: -i16::from(entry_floor),
            },
        )
        .ok_or("qualified native Bundle room")?;
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame_binding,
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(entry_floor),
        ),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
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
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    let origin = local(start);
    runtime
        .initialize_pinned_test_position(deps.actor, origin)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    use crate::gameplay_transport::spell_premium_coordinator::{
        SpellPremiumCoordinator, purchase_fixture,
    };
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
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.premium_coordinator = Some(&premium);
    owner.movement_cells = (&cells).into();

    install_rooms(&mut owner, &bundle_room, true);
    owner.quest_catalogue = Some(Arc::new(
        loader::load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    ));
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.runtime_actor = Some(deps.actor);
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fence")?;
    // Level refresh consumes the current actor lease installed by normal first entry.
    // This fixture uses its freshly read SQL fence, never the level-8 spell-state default.
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    admitted.item_fence = Some(fence.item_fence());
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;

    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice()).bind(frame_binding.as_slice()).execute(&h.pool).await?;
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
        .map_err(|e| format!("callback admission equipment: {e:?}"))?;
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
        .map_err(|e| format!("callback starter items: {e:?}"))?;

    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.states.level_refresh.mark([fence.character_id]);
    Box::pin(owner.refresh_level_up_vitals(deps.actor, admitted.game_session_id)).await;
    owner.admit_premium(id(40), admitted.game_session_id);
    owner.admit_quest_session(&admitted).await;
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    Box::pin(journey(&mut owner, &mut admitted, h, &authority, &lever)).await
}

async fn journey(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    lever: &Callback,
) -> TestResult {
    let positions = contacts()?;
    let [gnome, keeper, contact] = install_positions(
        owner,
        admitted,
        [
            "oteryn:npc.gnomystery",
            "oteryn:npc.brodraem_orcbeard",
            "oteryn:npc.gnomevisor",
        ],
        positions,
    )
    .await?;
    let coffin = &callback("too-hot/research-coffin")?;
    let stand = Position {
        y: positions[1].y - 1,
        ..positions[1]
    };
    talk(owner, admitted, gnome, 501, "hi").await?;
    talk(owner, admitted, gnome, 502, "favour").await?;
    let _ = super::qengine_rewards_fixtures::talk(owner, admitted, gnome, 503, "yes").await?;
    assert_eq!(progress(owner, admitted, authority, STAGE).await?, 0);

    let session = admitted.game_session_id;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("fence")?;
    let recruitment = owner
        .revision_sequencer
        .acquire(fence.character_id)
        .await
        .commit_quest_transition(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            QuestTransitionRequest {
                transition_key:
                    "oteryn:quest-transition/quest/u9_60/bigfoots_burden/quest_line_complete/npc_1"
                        .into(),
                cause: QuestCause::Command(CommandRef::new(
                    session,
                    CommandId::new(500).map_err(debug)?,
                )),
            },
            Arc::clone(owner.quest_catalogue.as_ref().ok_or("catalogue")?),
        )
        .await
        .map_err(debug)?;
    assert!(
        matches!(recruitment, QuestTransitionOutcome::Committed(_)),
        "{recruitment:?}"
    );
    assert_eq!(progress(owner, admitted, authority, RECRUITMENT).await?, 2);
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    for (id, text) in [(504, "talk"), (505, "favour"), (506, "yes")] {
        talk(owner, admitted, gnome, id, text).await?;
    }
    assert_eq!(progress(owner, admitted, authority, STAGE).await?, 1);

    travel(owner, admitted, stand).await?;
    assert_eq!(
        use_object(owner, admitted, coffin, 0).await?,
        UseDisposition::Rejected
    );
    for (id, text) in [
        (508, "hi"),
        (509, "business"),
        (510, "incidents"),
        (511, "yes"),
    ] {
        talk(owner, admitted, keeper, id, text).await?;
    }
    assert_eq!(progress(owner, admitted, authority, STAGE).await?, 2);
    let _ = super::qengine_rewards_fixtures::talk(owner, admitted, keeper, 512, "report").await?;
    assert_eq!(carried(h, 32769).await?, 0);

    assert_eq!(
        use_object(owner, admitted, coffin, 0).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        use_object(owner, admitted, coffin, 1).await?,
        UseDisposition::Rejected
    );
    for (item, quantity) in [(36543, 1), (36544, 1), (36545, 5)] {
        assert_eq!(carried(h, item).await?, quantity);
    }

    let callbacks = oteryn_gameplay_quests::quest::world_callbacks::load()?;
    // Adjacent walkable approaches from the crypt fixture, relative to the authored objects.
    let south = (0, 1);
    for (family, total, approaches) in [
        (
            "m07/too-hot-column",
            "oteryn:quest-progress/m07/too_hot/columns_repaired",
            &[south, (-1, 0), south][..],
        ),
        (
            "too-hot/sarcophagus",
            "oteryn:quest-progress/too-hot/sarcophagus-total",
            &[south; 5][..],
        ),
        (
            "too-hot/marble",
            "oteryn:quest-progress/too-hot/marble-total",
            &[south, south, (1, 0), south][..],
        ),
    ] {
        for (index, &(dx, dy)) in approaches.iter().enumerate() {
            let key = format!("oteryn:quest-callback/{family}-{:02}", index + 1);
            let repair = callbacks
                .iter()
                .find(|row| row.key == key)
                .ok_or("repair callback")?;
            let at = repair.selector.position.ok_or("repair tile")?;
            let approach = Position {
                x: at.x.checked_add_signed(dx).ok_or("x")?,
                y: at.y.checked_add_signed(dy).ok_or("y")?,
                ..at
            };
            travel(owner, admitted, approach).await?;
            assert_eq!(
                use_object(owner, admitted, repair, 0).await?,
                UseDisposition::Committed,
                "{key}"
            );
            assert_eq!(
                progress(owner, admitted, authority, total).await?,
                i64::try_from(index + 1)?,
                "{key}"
            );
            if index == 0 {
                assert_eq!(
                    use_object(owner, admitted, repair, 1).await?,
                    UseDisposition::Rejected,
                    "{key} repeated"
                );
            }
        }
    }
    for item in [36543, 36544, 36545] {
        assert_eq!(carried(h, item).await?, 1);
    }

    travel(owner, admitted, stand).await?;
    talk(owner, admitted, keeper, 515, "hi").await?;
    assert_eq!(progress(owner, admitted, authority, STAGE).await?, 3);
    assert_eq!(carried(h, 32769).await?, 1);
    let _ = super::qengine_rewards_fixtures::talk(owner, admitted, keeper, 516, "report").await?;
    assert_eq!(carried(h, 32769).await?, 1);
    assert_eq!(
        use_object(owner, admitted, coffin, 1).await?,
        UseDisposition::Rejected
    );

    let start = Position {
        y: positions[2].y + 1,
        ..positions[2]
    };
    let layout = lever
        .effects
        .encounter
        .as_ref()
        .ok_or("Brainstealer layout")?;
    let Some(EncounterPhase::WardWaves(waves)) = &layout.phase else {
        return Err("Brainstealer wave binding".into());
    };
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native profiles")?;
    let actor = admitted.runtime_actor.ok_or("player")?;
    {
        let mut runtime = owner.runtime.lock().await;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
    }

    let crack = callback("too-hot/crypt-crack")?
        .selector
        .position
        .ok_or("crypt crack")?;
    travel(
        owner,
        admitted,
        Position {
            y: crack.y + 1,
            ..crack
        },
    )
    .await?;
    owner.clock_origin -= std::time::Duration::from_secs(2);
    let _ = owner
        .paced_step(
            actor,
            session,
            oteryn_protocol_oteryn::world_spatial::StepDirection::North,
        )
        .await;
    assert_eq!(progress(owner, admitted, authority, STAGE).await?, 4);
    travel(
        owner,
        admitted,
        Position {
            y: positions[0].y + 1,
            ..positions[0]
        },
    )
    .await?;
    talk(owner, admitted, gnome, 517, "hi").await?;
    let question = talk(owner, admitted, gnome, 518, "talk").await?;
    assert!(
        question.iter().any(|line| line.contains("news")),
        "{question:?}"
    );
    talk(owner, admitted, gnome, 519, "news").await?;
    assert_eq!(progress(owner, admitted, authority, STAGE).await?, 5);

    let portal = callback("brainstealer-access")?;
    let source = portal.selector.position.ok_or("entrance tile")?;
    let approach = Position {
        x: source.x - 1,
        y: source.y + 1,
        ..source
    };
    travel(owner, admitted, approach).await?;
    let _ = owner
        .paced_step(
            actor,
            session,
            oteryn_protocol_oteryn::world_spatial::StepDirection::NorthEast,
        )
        .await;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        local(approach)
    );

    travel(owner, admitted, start).await?;
    talk(owner, admitted, contact, 701, "hi").await?;
    talk(owner, admitted, contact, 702, "expecting").await?;
    assert_eq!(progress(owner, admitted, authority, SHIELD).await?, 6);
    let _ = super::qengine_rewards_fixtures::talk(owner, admitted, contact, 703, "doing").await?;
    assert_eq!(progress(owner, admitted, authority, SHIELD).await?, 6);

    travel(owner, admitted, approach).await?;
    owner.clock_origin -= std::time::Duration::from_secs(2);
    let _ = owner
        .paced_step(
            actor,
            session,
            oteryn_protocol_oteryn::world_spatial::StepDirection::NorthEast,
        )
        .await;
    let arrival = portal.teleport.ok_or("entrance destination")?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        local(arrival)
    );
    let station = layout.players.first().ok_or("first station")?;
    travel(owner, admitted, station.from).await?;
    assert!(owner.refresh_source_party_presence(actor, session).await);
    assert_eq!(
        use_object(owner, admitted, lever, 0).await?,
        UseDisposition::Committed
    );

    let observed = owner.owner_now();
    let now = observed.get();
    let queue = owner.states.attack.lock().await.kills().clone();
    let mut runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let find = |runtime: &crate::foundation::ChannelRuntimeV1,
                creature: &str,
                at: MovementLocalPosition|
     -> TestResult<ExactActorRef> {
        runtime
            .positioned_melee_census()
            .map_err(debug)?
            .into_iter()
            .find_map(|(who, pos, _)| {
                (pos.position() == at
                    && runtime.matches_live_creature_identity(who, creature.as_bytes()))
                .then_some(who)
            })
            .ok_or_else(|| format!("missing {creature} at {at:?}").into())
    };
    let boss_spawn = layout.monsters.first().ok_or("boss spawn")?;
    let boss = find(&runtime, &boss_spawn.creature, local(boss_spawn.position))?;
    let (_, maximum, _) = runtime.encounter_health_and_hits(boss).map_err(debug)?;
    let mut sequence = 800;
    let mut damage =
        |runtime: &mut crate::foundation::ChannelRuntimeV1, target, creature: &str, amount| {
            sequence += 1;
            let command = CommandId::new(sequence).map_err(debug)?;
            runtime
                .borrow_exact_actor_commit_at(now / 1_000)
                .commit_damage_for_bound_attacker(
                    target,
                    actor,
                    CommandRef::new(session, command),
                    0,
                    OwnerDamageCommand {
                        target: creature.as_bytes(),
                        occurrence: &sequence.to_be_bytes(),
                        binding: b"brainstealer-test",
                        damage: amount,
                    },
                )
                .map_err(debug)
        };
    for threshold in &waves.thresholds {
        let floor = maximum * i64::from(*threshold) / 100;
        assert_eq!(
            damage(&mut runtime, boss, &boss_spawn.creature, maximum)?.health_after,
            floor
        );
        encounter_phases::tick(&mut runtime, &states, now);
        assert_eq!(
            damage(&mut runtime, boss, &boss_spawn.creature, maximum)?.health_after,
            floor
        );
        for &spawn in &waves.add_spawns {
            let add = find(&runtime, &waves.add_creature, local(spawn))?;
            for _ in 0..waves.hits_per_ward {
                damage(&mut runtime, add, &waves.add_creature, 1)?;
            }
        }
        encounter_phases::tick(&mut runtime, &states, now);
    }
    assert_eq!(
        damage(&mut runtime, boss, &boss_spawn.creature, maximum)?.health_after,
        0
    );
    let lease = runtime
        .bound_attacker_lease(actor, session)
        .map_err(debug)?;
    record_creature_kill(
        &mut runtime,
        KillSink {
            prey: Some(&states),
            activity: &[],
            queue: &queue,
            rewards: native.reward_table(),
            charms: None,
        },
        boss,
        crate::combat::CapturedRewardPrincipal {
            character: lease.character_id(),
            lease_generation: lease.generation(),
            session,
            actor,
        },
        now / 1_000,
        Some(observed),
    );
    drop(states);
    drop(runtime);
    assert_eq!(
        Box::pin(owner.drain_kill_rewards(session)).await,
        DrainOutcome::Drained
    );
    assert_eq!(progress(owner, admitted, authority, CLEAR).await?, 1);

    travel(owner, admitted, start).await?;
    talk(owner, admitted, contact, 704, "hi").await?;
    talk_outcome(owner, admitted, contact, 7000, "shield").await?;
    assert_eq!(progress(owner, admitted, authority, SHIELD).await?, 6);
    talk(owner, admitted, contact, 705, "doing").await?;
    assert_eq!(progress(owner, admitted, authority, STAGE).await?, 6);
    let _ = super::qengine_rewards_fixtures::talk(owner, admitted, contact, 706, "doing").await?;
    assert_eq!(progress(owner, admitted, authority, SHIELD).await?, 6);
    talk(owner, admitted, contact, 7001, "shield").await?;
    assert_eq!(progress(owner, admitted, authority, SHIELD).await?, 7);
    let rewards: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i36836' AND lifecycle=1"
    ).fetch_one(&h.pool).await?;
    assert_eq!(rewards, 1);
    let achievements: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/some_like_it_hot'"
    ).fetch_one(&h.pool).await?;
    assert_eq!(achievements, 1);

    let reward: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/npc-callbacks/r4_shellodon.json"
    )))?;
    let exchange = &reward["callbacks"][0];
    let quest = exchange["quest"].as_str().ok_or("mount quest")?;
    let track = exchange["storage"][0]["track"]
        .as_str()
        .ok_or("exchange track")?;
    let completed = || {
        sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_character_quest_states WHERE quest_key=$1 AND completed_character_revision IS NOT NULL").bind(quest).fetch_one(&h.pool)
    };
    let grants = || {
        sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_account_appearance_unlocks WHERE unlock_key='oteryn:content.mount.shellodon/quest-grant'").fetch_one(&h.pool)
    };
    let achievements = || {
        sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/shell_we_take_a_ride'").fetch_one(&h.pool)
    };
    assert_eq!(carried(h, 36835).await?, 0);
    let offer = talk(owner, admitted, contact, 707, "shellodon").await?;
    assert!(
        offer.iter().any(|l| l.contains("Eldritch Crystal")),
        "{offer:?}"
    );
    talk_outcome(owner, admitted, contact, 708, "yes").await?;
    assert_eq!(progress(owner, admitted, authority, track).await?, 0);
    assert_eq!(
        (completed().await?, grants().await?, achievements().await?),
        (0, 0, 0)
    );
    // Market purchases. Leave a second crystal available to challenge the replay guard.
    for n in [80, 81] {
        input_item(
            owner,
            fence.item_fence(),
            &Offering {
                position: start,
                item: "oteryn:item.tibia.i36835".into(),
                count: 1,
            },
            n,
            true,
        )
        .await?;
    }
    assert_eq!(carried(h, 36835).await?, 2);
    talk_outcome(owner, admitted, contact, 709, "yes").await?;
    assert_eq!(carried(h, 36835).await?, 2);
    talk(owner, admitted, contact, 710, "shellodon").await?;
    let reply = talk(owner, admitted, contact, 711, "yes").await?;
    assert!(
        reply.iter().any(|line| line.contains("Shellodon")),
        "{reply:?}"
    );
    for replay in [false, true] {
        if replay {
            talk_outcome(owner, admitted, contact, 712, "shellodon").await?;
            talk_outcome(owner, admitted, contact, 713, "yes").await?;
        }
        assert_eq!(carried(h, 36835).await?, 1);
        assert_eq!(progress(owner, admitted, authority, track).await?, 1);
        assert_eq!(
            (completed().await?, grants().await?, achievements().await?),
            (1, 1, 1)
        );
    }
    eprintln!("Verified crypt, Brainstealer, Shellodon grant, achievement, refusal and replay");
    Ok(())
}
