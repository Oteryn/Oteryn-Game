//! Fandom Hand of the Inquisition Outfits Quest/Spoiler and Crystal 201189f8
//! jack_springer.lua. Earn the commission and use both tradeable drops on one character.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    fixture::{Harness, debug, id},
    m39_bone_journey_fixtures::carried,
    quest_world_callbacks_fixtures::{self as world, scenario::quest_npc_scenario},
    questpc7_ferumbras_fixtures::value,
    questpc7_grave_fixtures as grave,
    questpc7_outfit_items_fixtures::{talk, use_token},
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::{SeamRooms, connection::FreshAdmissionAuthority};
use oteryn_gameplay_quests::quest::{
    grave_danger, reward_callbacks,
    world_callbacks::{Offering, Position},
};
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition, world_spatial_entities::EntityRef,
};
use std::{sync::Arc, time::Instant};

#[test]
fn earned_commission_and_both_addons() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "hand-of-the-inquisition",
        256 << 20,
        || {
            let entry = world::callback("questpc7-grave-entry")?
                .selector
                .position
                .ok_or("grave entry")?;
            let callbacks = reward_callbacks::load()?;
            let commission = callbacks
                .iter()
                .find(|c| c.key == "oteryn:quest-reward/questpc7-inquisition-commission")
                .ok_or("commission")?;
            let requirements = commission.requirements.as_ref().ok_or("eligibility")?;
            assert_eq!((requirements.min_level, requirements.premium), (250, true));
            quest_npc_scenario(
                entry,
                Some(requirements.min_level),
                requirements.premium,
                64,
                |owner, a, h| Box::pin(play(owner, a, h)),
            )
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED hand-of-the-inquisition duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

// The NPC harness supplies level, Premium, equipment and the live session.
// Install the same callback terrain and encounter capacity as questpc7-grave.
async fn grave_world(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
) -> TestResult {
    let callback = world::callback("questpc7-grave-entry")?;
    let trigger = callback.selector.position.ok_or("grave entry")?;
    let start = world::local(Position {
        x: trigger.x - 1,
        ..trigger
    });
    let map = world::world_with_objects(&callback, trigger, &grave::objects()?, &[])?;
    let (_, activated) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        a.world_id,
        "content-1",
    )?;
    let generation = owner.active_generation.ok_or("generation")?;
    assert_eq!(
        generation.identity().server_artifact_digest(),
        activated.identity().server_artifact_digest()
    );
    let cells = map
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = activated.frame_binding().digest();
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        )
        .ok_or("Grave Danger room")?;
    let pin = ChannelContentPin::from_activation(
        a.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        map.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        a.world_id,
        a.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        64,
        pin,
    )
    .map_err(debug)?;
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(a.game_session_id)
        .map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    assert_eq!(Some(actor), a.runtime_actor);
    runtime
        .initialize_pinned_test_position(actor, start)
        .map_err(debug)?;
    owner.rooms = SeamRooms::owned(Arc::new(room), false);
    owner.movement_cells = Arc::new(cells).into();
    *owner.runtime.lock().await = runtime;
    Ok(())
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    grave_world(owner, a).await?;
    let callbacks = reward_callbacks::load()?;
    let finish = callbacks
        .iter()
        .find(|c| c.key == "oteryn:quest-reward/questpc7-inquisition-complete")
        .ok_or("completion")?;
    let track = &finish.storage.first().ok_or("programme")?.track;
    let word = finish.keywords.first().ok_or("completion keyword")?;
    let outfit = &finish
        .requirements
        .as_ref()
        .ok_or("completion gate")?
        .owned_cosmetics
        .first()
        .ok_or("outfit")?
        .outfit;
    assert_eq!(value(owner, a, track).await?, -1);
    // Fresh route, including the twelve surveys, knight passages, Zelos kill,
    // Jack's report before crossing the passage (no Scarlett detour).
    // The shared route exercises old definition pins without seeding progress.
    assert_eq!(value(owner, a, grave_danger::OUTFIT).await?, -1);
    Box::pin(grave::exercise(owner, a, h, Some("after-kill"), false)).await?;
    assert_eq!(value(owner, a, grave_danger::OUTFIT).await?, 1);
    assert_eq!(value(owner, a, track).await?, 0);
    let jack = {
        let runtime = owner.runtime.lock().await;
        runtime
            .visible_entities()
            .npcs
            .into_iter()
            .find_map(|n| {
                (runtime.npc_key(n.actor) == Some(finish.npc.as_str())).then_some(EntityRef {
                    identity: n.actor.placement_identity(),
                    generation: n.generation,
                })
            })
            .ok_or("Jack Springer after report")?
    };
    // Keep direct NPC command IDs apart from the inventory wire sequence.
    let mut sequence = 2000;
    // Purchased elsewhere. Each first USE must consume exactly one item.
    check_rewards(owner, a, h, outfit, 0).await?;
    for (item, after) in [(31738, 1), (31737, 3)] {
        carry_token(owner, a, item, u64::from(item)).await?;
        assert_eq!(carried(h, item).await?, 1);
        assert_eq!(
            talk(owner, a, jack, &mut sequence, word).await?,
            NpcIntentDisposition::Rejected,
            "holding a token is insufficient"
        );
        assert_eq!(value(owner, a, track).await?, 0);
        use_token(owner, a, item).await?;
        assert_eq!(carried(h, item).await?, 0);
        check_rewards(owner, a, h, outfit, after).await?;
    }
    assert_eq!(
        talk(owner, a, jack, &mut sequence, word).await?,
        NpcIntentDisposition::Ok
    );
    assert_eq!(value(owner, a, track).await?, 3);
    // Crystal usable_outfit_items.lua:83-86 acknowledges the command but
    // refuses the duplicate addon and leaves the second Shadow Cowl intact.
    carry_token(owner, a, 31737, 31739).await?;
    use_token(owner, a, 31737).await?;
    assert_eq!(carried(h, 31737).await?, 1);
    let revision = async || -> TestResult<String> {
        Ok(sqlx::query_scalar(
            "SELECT completed_character_revision::text FROM game_character_quest_states
         WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2",
        )
        .bind(id(41).as_slice())
        .bind(&finish.quest)
        .fetch_one(&h.pool)
        .await?)
    };
    let completed = revision().await?;
    assert_eq!(
        talk(owner, a, jack, &mut sequence, word).await?,
        NpcIntentDisposition::Rejected
    );
    assert_eq!(revision().await?, completed);
    check_rewards(owner, a, h, outfit, 3).await
}

async fn carry_token(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    item: u32,
    ordinal: u64,
) -> TestResult {
    let at = owner
        .runtime
        .lock()
        .await
        .read_actor_position(a.runtime_actor.ok_or("actor")?)
        .map_err(debug)?
        .position();
    let position = Position {
        x: u16::try_from(at.x)?,
        y: u16::try_from(at.y)?,
        floor: -i8::try_from(at.floor)?,
    };
    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    world::input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position,
            item: format!("oteryn:item.tibia.i{item}"),
            count: 1,
        },
        ordinal,
        true,
    )
    .await
}

async fn check_rewards(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    h: &Harness,
    outfit: &str,
    addons: u8,
) -> TestResult {
    let observed = owner
        .appearance_observation(a.runtime_actor.ok_or("actor")?, a.game_session_id, vec![])
        .await
        .ok_or("appearance")?;
    assert_eq!(
        observed
            .catalogue
            .outfits
            .iter()
            .find(|o| o.key == outfit)
            .ok_or("earned outfit")?
            .permitted_addons,
        addons
    );
    let counts: (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE achievement_key='oteryn:achievement/inquisition_s_hand'),
                count(*) FILTER (WHERE achievement_key='oteryn:achievement/inquisition_s_arm')
         FROM game_account_achievements WHERE account_id=encode($1,'hex')::uuid",
    )
    .bind(id(40).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(counts, (1, i64::from(addons == 3)));
    Ok(())
}
