//! Premium, a backpack, combat level and travel between distant rooms are prepared.
//! Leave the Orchid room and verify reverse entry is refused without starting The Secret Library.
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult,
    engenc_asura_dispatch_fixtures as palace,
    fixture::{Harness, debug, id, run},
    l6_paradox_native_fixtures::step,
    m39_bone_journey_fixtures::{carried, stage},
    prepare_current_session,
    quest_world_callbacks_fixtures::{local, native_journal_description},
    questpc8_authored_programmes_fixtures::{object_target, use_target},
    questpc8_mystery_geometry_fixtures::arrive,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::{
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
    item_ref_admission::NativeItemWeights,
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::{
    authored_bindings::Bindings,
    world_callbacks::{Callback, Position},
};
use oteryn_protocol_oteryn::world_object::UseDisposition::{self, Committed, Rejected};
use std::time::Instant;

#[test]
fn asura_palace_exit_quest_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "asura_palace_exit",
        256 << 20,
        journey,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED asura_palace_exit_quest_journey duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn journey() -> TestResult {
    run(async |admin| {
        Harness::create_with_admission_seed(admin, "asura_palace_exit_journey", false, false)
            .await?
            .run_clean(play)
            .await
    })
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
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("generation")?;
    let native = generation.native_gameplay().ok_or("native")?;
    let world = palace::world(native, palace::FULL_JOURNEY)?;
    let at = local(palace::start(palace::FULL_JOURNEY)?);
    let frame_binding = world.frame_binding_digest(deps.admitted.world_id);
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    deps.combat_room = Some(
        activated
            .qualified_room()
            .bundle_view(
                cells.clone(),
                frame_binding,
                world.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: at.x,
                    y: at.y,
                    floor: at.floor,
                },
            )
            .ok_or("qualified claim-set Bundle room")?,
    );
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame_binding,
        world.map_revision_digest(),
        (at.x, at.y, at.floor),
    );
    super::e2e_mkt_rows::record_activation(h, &pin).await?;
    let world_id = deps.admitted.world_id;
    let channel_id = deps.admitted.channel_id;
    let game_session_id = deps.admitted.game_session_id;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world_id,
        channel_id,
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
        .reserve_fresh_session(game_session_id)
        .map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(actor, at)
        .map_err(debug)?;
    deps.actor = actor;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(deps.admitted.game_session_id)
            .await?
            .0;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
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
            &NativeItemWeights(native),
            &crate::durability::starter_grant::StarterTemplate {
                definition: crate::durability::item_mint::TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..crate::durability::starter_grant::StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);

    let premium = super::qengine_endgame_stories_fixtures::current_premium(h).await?;
    let mut owner = deps.owner(h, &authority);
    super::quest_world_callbacks_fixtures::scenario::install_rooms(
        &mut owner,
        deps.combat_room.as_ref().ok_or("palace room")?,
        true,
    );
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), game_session_id);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    let loaded = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(std::sync::Arc::new(loaded.catalogue().clone()));
    let journal = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&loaded)?;
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(journal.content)
            .ok_or("quest log")?,
    );
    admitted.runtime_actor = Some(actor);
    deps.bind_lease(fence).await?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    route(&mut owner, &mut admitted, h).await
}

fn tile(p: Position) -> TilePos {
    TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}

async fn use_site(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    cb: &Callback,
) -> TestResult<UseDisposition> {
    let site = cb.selector.native.as_ref().ok_or("native palace site")?;
    let target = object_target(owner, tile(site.position), site.ordinal)?;
    use_target(owner, a, a.continuity.next_command_id, &target).await
}

async fn route(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let bindings = Bindings::parse(include_bytes!(
        "../../../../../../content/quests/authored-bindings/engenc-asura-palace.json"
    ))?;
    let find = |suffix: &str| {
        bindings
            .world_callbacks()
            .find(|cb| cb.key.ends_with(suffix))
            .ok_or("palace callback")
    };
    let entry = palace::callback(palace::FULL_JOURNEY)?;
    let orchid = find("/orchid/entry")?;
    let exit = find("/orchid-exit/door")?;
    let outside = exit.teleport.ok_or("door landing")?;
    let session = a.game_session_id;
    let actor = a.runtime_actor.ok_or("actor")?;
    step(owner, a, 1, 0).await?;
    assert_eq!(stage(h, &entry.storage[1].track).await?, Some(1));
    arrive(owner, a, tile(outside)).await?;
    owner
        .states
        .chat
        .admit(session, "Palace visitor", owner.owner_now());
    assert_eq!(use_site(owner, a, orchid).await?, Rejected);
    let hint = "You see the images of liches, fire and energy elementals, hydras and destroyers over the doorframe. They're dark and faint.";
    let messages = owner.states.chat.drain(session);
    assert_eq!(
        messages
            .iter()
            .filter(|line| matches!(
                line,
                oteryn_protocol_oteryn::chat::ChatLine::Private { text, .. } if text == hint
            ))
            .count(),
        1
    );
    for name in [
        "engenc-asura-native-s2",
        "engenc-asura-native-s3",
        "engenc-asura-native-s4",
    ] {
        arrive(owner, a, tile(palace::start(name)?)).await?;
        super::explorer_society_journey_fixtures::allow_next_action(owner)?;
        palace::exercise(owner, a, h, name).await?;
    }
    for cb in [find("/hydra/entry")?, orchid] {
        let encounter = cb.effects.encounter.as_ref().ok_or("encounter")?;
        let player = &encounter.players[0];
        if cb.key == orchid.key {
            assert_eq!(stage(h, &cb.storage[0].track).await?, Some(3));
            arrive(owner, a, tile(player.from)).await?;
            assert_eq!(use_site(owner, a, cb).await?, Committed);
        } else {
            arrive(
                owner,
                a,
                tile(Position {
                    x: player.from.x - 1,
                    ..player.from
                }),
            )
            .await?;
            step(owner, a, 1, 0).await?;
        }
        assert_eq!(
            encounter.monsters.len(),
            if cb.key == orchid.key { 1 } else { 3 }
        );
        let roster = {
            let runtime = owner.runtime.lock().await;
            assert_eq!(
                runtime
                    .read_actor_position(actor)
                    .map_err(debug)?
                    .position(),
                local(player.to)
            );
            runtime.visible_entities().creatures
        };
        assert_eq!(roster.len(), encounter.monsters.len());
        for (index, (defender, target)) in encounter.monsters.iter().zip(roster).enumerate() {
            super::grizzly_npc_fixtures::questpc8_campaign::lethal(
                owner,
                a,
                target.actor,
                &defender.creature,
                a.continuity.next_command_id,
                u16::try_from(index + 1)?,
            )
            .await?;
        }
    }
    let ruby = find("/orchid/ruby")?;
    assert_eq!(stage(h, &ruby.storage[0].track).await?, Some(1));
    let feathers: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_corpse_container_entries e
        JOIN game_item_instances i USING(item_instance_id)
        JOIN game_item_instances corpse ON corpse.item_instance_id=e.parent_item_instance_id
        WHERE corpse.definition_production_key='oteryn:item.tibia.i21987' AND i.definition_production_key='oteryn:item.tibia.i38634' AND i.lifecycle=1").fetch_one(&h.pool).await?;
    assert_eq!(feathers, 1);
    // No relocation past the shared Secret Library guard.
    assert_eq!(
        use_site(owner, a, exit).await?,
        Committed,
        "leave the Orchid room"
    );
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        local(outside)
    );
    assert_eq!(
        use_site(owner, a, exit).await?,
        Rejected,
        "the outside remains sealed"
    );
    let character = a.item_fence.ok_or("fence")?.character_id;
    let completed = || {
        sqlx::query_scalar::<_, bool>(
            "SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states
        WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2",
        )
        .bind(character.as_bytes().as_slice())
        .bind(&entry.quest)
        .fetch_one(&h.pool)
    };
    for (cb, item, dx) in [(find("/orchid/sapphire")?, 3029, 1), (ruby, 3030, -1)] {
        let p = cb.selector.position.ok_or("treasure")?;
        arrive(
            owner,
            a,
            tile(Position {
                x: p.x.checked_add_signed(dx).ok_or("approach")?,
                ..p
            }),
        )
        .await?;
        assert!(!completed().await?);
        assert_eq!(carried(h, item).await?, 0);
        assert_eq!(use_site(owner, a, cb).await?, Committed);
        assert_eq!(completed().await?, cb.key == ruby.key);
        assert_eq!(carried(h, item).await?, 3);
        assert_eq!(use_site(owner, a, cb).await?, Rejected);
        assert_eq!(carried(h, item).await?, 3);
    }
    owner.refresh_quest_session(session, false).await;
    let mut capabilities = a.continuity.selected_capabilities.as_slice().to_vec();
    capabilities.push(oteryn_protocol_oteryn::quest_log::CAPABILITY_QUEST_LOG_V1);
    capabilities.sort_unstable();
    capabilities.dedup();
    a.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &capabilities,
        )
        .ok_or("quest log capability")?;
    let journal =
        native_journal_description(owner, *a, "Asura Palace Quest", "Palace treasure", true)
            .await?;
    assert!(journal.contains("1/1"), "{journal}");
    Ok(())
}
