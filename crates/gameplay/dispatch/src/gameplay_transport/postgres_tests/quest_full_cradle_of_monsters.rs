//! Two disconnected slices. Ysbasra has no published tent placement.
//! Exercise the reward independently using the production death queue.
use super::classic_quests_fixtures as classic;
use super::fixture::{Harness, debug, id, run};
use super::quest_world_callbacks_fixtures as world;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::connection::{FirstEntryOutcome, UseCommand};
use crate::gameplay_transport::kill_reward::DrainOutcome;
use crate::gameplay_transport::quest_callbacks::QuestToolUse;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{loader, world_callbacks::Position};
use oteryn_gameplay_world::map::view::MapFacts;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use std::time::Instant;

const NAME: &str = "cradle_access_and_reward";
const MOUNT: &str = "oteryn:content.mount.mutated_abomination_mount";
const ACHIEVEMENT: &str = "oteryn:achievement/strangest_thing";

#[test]
fn cradle_access_and_reward() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            run(async |admin| {
                let h = Harness::create_quest_reward(admin, NAME, false).await?;
                let result = exercise(&h).await;
                let cleanup = h.cleanup().await;
                result?;
                cleanup
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn exercise(h: &Harness) -> TestResult {
    super::reset();
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (generation, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let active = generation.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activated).await?;
    super::tutorial_vitals_fixture::native_asset_revisions(h, active).await?;

    let reward = world::callback("cradle-of-monsters-mount-lever")?;
    let lever = reward.selector.native.as_ref().ok_or("reward lever")?;
    let battle = world::callback("cradle-of-monsters-battle-lever")?;
    assert_eq!(battle.quest, reward.quest);
    let encounter = battle
        .effects
        .encounter
        .as_ref()
        .ok_or("Cradle encounter")?;
    let boss = encounter.monsters.first().ok_or("The Monster")?;
    let beside = |p: Position| Position { x: p.x - 1, ..p };
    let bundle = world::world_cells(
        &reward,
        lever.position,
        lever.appearance,
        lever.ordinal,
        &[],
        &[],
        None,
        &[boss.position, beside(boss.position)],
    )?;
    let cells = bundle
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let start = world::local(beside(lever.position));
    let binding = activated.frame_binding().digest();
    let pin = ChannelContentPin::from_activation(
        world_id,
        activated.activation_sequence(),
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        binding,
        bundle.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        activated.qualified_room().clone(),
        native.spell_book().clone(),
        3, // Player, Ysbasra and The Monster.
    )?;
    deps.runtime
        .lock()
        .await
        .initialize_pinned_test_position(deps.actor, start)
        .map_err(debug)?;
    let premium = super::qengine_endgame_stories_fixtures::current_premium(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.premium_coordinator = Some(&premium);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    let lowered = loader::load_embedded_quest_state("content-1").map_err(debug)?;
    owner.quest_catalogue = Some(std::sync::Arc::new(lowered.catalogue().clone()));
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.runtime_actor = Some(deps.actor);
    let fence = owner
        .current_quest_fence_durable(admitted.game_session_id)
        .await?
        .ok_or("quest fence")?;
    admitted.item_fence = Some(fence.item_fence());
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;

    owner.admit_premium(id(40), admitted.game_session_id);
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    super::questpc6_fibula_route_fixtures::level(&owner, &mut admitted, encounter.minimum_level)
        .await?;

    // No published tent NPC. Place the catalogue NPC beside the player only
    // to probe the actual conversation, without fabricating an access flag.
    let [ysbasra] = classic::install(&owner, &admitted, ["oteryn:npc.ysbasra"]).await?;
    assert!(
        !classic::talk(&mut owner, &admitted, ysbasra, 1, "hi")
            .await?
            .is_empty()
    );
    let callbacks = oteryn_gameplay_quests::quest::reward_callbacks::load()?;
    let passage = callbacks
        .iter()
        .find(|row| row.quest == reward.quest && row.npc == "oteryn:npc.ysbasra")
        .ok_or("Ysbasra passage")?;
    let access = passage.storage.first().ok_or("Ingol access")?;
    let prompt = classic::talk(&mut owner, &admitted, ysbasra, 2, "passage").await?;
    assert!(
        prompt
            .iter()
            .any(|line| line.contains("Will you accept this mission?"))
    );
    assert_eq!(
        classic::progress(&owner, &admitted, &authority, &access.track).await?,
        access.minimum
    );
    assert_eq!(
        classic::talk(&mut owner, &admitted, ysbasra, 3, "yes").await?,
        passage.reply
    );
    assert_eq!(
        classic::progress(&owner, &admitted, &authority, &access.track).await?,
        access.set
    );
    let death = oteryn_gameplay_quests::quest::source_deaths::rules()?
        .iter()
        .find(|rule| rule.creature == boss.creature)
        .ok_or("Cradle death")?;
    let defeated = death.effects.first().ok_or("defeat track")?;
    let claim = reward.storage.first().ok_or("claim track")?;
    let progress =
        async |track: &str| classic::progress(&owner, &admitted, &authority, track).await;
    assert_eq!(progress(&defeated.track).await?, defeated.default);
    let completed = async || -> TestResult<bool> {
        Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM game_character_quest_states WHERE quest_key=$1 AND completed_character_revision IS NOT NULL)")
            .bind(&reward.quest).fetch_one(&h.pool).await?)
    };
    assert!(!completed().await?);
    let map = owner.bundle_map().ok_or("lab map")?;
    let use_lever = async |command_id| -> TestResult<UseDisposition> {
        let position = lever.position;
        let ordinal = lever.ordinal;
        let key = oteryn_world_bundle::bundle::placement_key(
            position.floor,
            position.x,
            position.y,
            ordinal,
        )
        .ok_or("lever placement")?;
        let mut placement = map.overlay.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        let target = WorldObjectTarget {
            placement,
            expected_revision: map.facts.object_revision(key),
        };
        *owner.states.world_gate.lock().map_err(debug)? = Default::default();
        Ok(owner
            .use_quest_callback_with_tool(
                deps.actor,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id,
                    item_fence: admitted.item_fence,
                },
                map,
                &target,
                QuestToolUse::default(),
            )
            .await
            .ok_or("mount use")?
            .disposition)
    };
    assert_eq!(use_lever(4).await?, UseDisposition::Rejected);
    assert_eq!(grants(h).await?, (0, 0, 0, 0));

    // Supply only the arena location and lethal hit, as in train5_completed_quest_mount_use.
    {
        let mut runtime = owner.runtime.lock().await;
        runtime.use_classic_creature_deaths().map_err(debug)?;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
    }
    classic::travel(&owner, &admitted, beside(boss.position)).await?;
    super::questpc6_native_goals_fixtures::capture_origin(
        &owner,
        &admitted,
        &boss.creature,
        world::local(boss.position),
        139,
        false,
    )
    .await?;
    assert_eq!(
        owner.drain_kill_rewards(admitted.game_session_id).await,
        DrainOutcome::Drained
    );

    assert!(completed().await?);
    assert_eq!(Some(progress(&defeated.track).await?), defeated.set);
    assert_eq!(grants(h).await?, (0, 0, 0, 0));
    owner.reload_quest_copy(admitted.game_session_id).await;
    classic::travel(&owner, &admitted, beside(lever.position)).await?;
    assert_eq!(use_lever(5).await?, UseDisposition::Committed);
    assert_eq!(grants(h).await?, (1, 1, 1, 1));
    assert_eq!(progress(&claim.track).await?, claim.set);
    assert_eq!(use_lever(6).await?, UseDisposition::Rejected);
    assert_eq!(grants(h).await?, (1, 1, 1, 1));
    Ok(())
}

async fn grants(h: &Harness) -> TestResult<(i64, i64, i64, i64)> {
    let key = oteryn_gameplay_quests::quest::reward_callbacks::mount_grant_key(MOUNT);
    Ok(sqlx::query_as("SELECT
        (SELECT count(*) FROM game_account_appearance_unlock_receipts WHERE unlock_key=$1 AND source_kind='quest'),
        (SELECT count(*) FROM game_account_appearance_unlocks WHERE unlock_key=$1),
        (SELECT count(*) FROM game_account_achievements WHERE achievement_key=$2),
        (SELECT count(*) FROM game_account_achievement_grant_requests WHERE achievement_key=$2 AND source_kind='oteryn:quest-mount')")
        .bind(key).bind(ACHIEVEMENT).fetch_one(&h.pool).await?)
}
